import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncObservation
import SyncStore

// The Roadmap room's model reads the engine's views of the person's roadmaps through the domain and writes the domain's
// acts through roadmap's runner. What an act may do and what it refuses are the domain's and the kit's.
@Observable @MainActor
final class RoadmapModel {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // The engine's live view of every record of one type in one scope as `drawn` folds it, visible or not.
  typealias Records = @MainActor (ScopeRef, String) throws -> RecordsView
  // How the room waits out a band's time, and the Board the time a completed step stays where it is.
  typealias Wait = @Sendable (Duration) async throws -> Void

  // What the room reads of sync beside the records: whether Windmill can be reached, the network up and the server
  // answering, which the bar's subtitle says (10.1), roadmap's notices of the person's changes that could not land,
  // which Set Aside lists, the dismissal of one, which its Discard is, and the engine's binding (`activeBinding()`),
  // which the room's writes are planned under, read beside the account the engine's status shows, so an observer of it
  // follows a sign-in or a sign-out once the views have taken it. A room that reads none, a reader's cover or a test
  // that tells nothing of them, stands online with no notice, and plans its writes under no binding.
  struct Sync {
    let online: @MainActor () -> Bool
    let notices: @MainActor () -> [Notice]
    let dismiss: @MainActor (String) throws -> Bool
    let binding: @MainActor () -> ActiveBinding?

    static let none = Sync(online: { true }, notices: { [] }, dismiss: { _ in false }, binding: { nil })
  }

  struct ViewKey: Hashable {
    let scope: ScopeRef
    let type: String
  }

  // The room's two views of the open roadmap.
  enum Lens: String, CaseIterable {
    case board, graph
  }

  // A screen on the room's stack over the Board: All Roadmaps; a folder's page over it; every step of one of the Board's
  // groups, Locked's or Done's; a step's page with what opened it as its event names it, a Board row, the web's card, a
  // row of another step's page, the Graph's capsule of the selected step, a row of Activity, or the line the foot tells
  // once; a step's History; the list a roadmap is attached to a step from; the roadmap a step opens, gone into through
  // that step by a Board row's swipe or its page's foot; the chat with Coach about something, with the step whose page's
  // foot it grows out of, none for the Board's or the Graph's; Coach's History; or what Coach read for one answer.
  enum Visit: Hashable {
    enum Door: String {
      case card, step, graph, activity, link, swipe, foot, band
    }

    case roadmaps
    case folder(String)
    case group(BoardRead.Column.Name)
    case step(String, by: Door)
    case history(of: String)
    case attach(to: String)
    case roadmap(String, through: String, by: Door)
    case coach(RoadmapCoach.About, on: String?)
    case coachHistory
    case coachRead(ID<CoachMessage>)

    // The step whose page, History or attach list the screen is.
    var step: String? {
      switch self {
      case .roadmaps, .folder, .group, .roadmap, .coach, .coachHistory, .coachRead: nil
      case .step(let step, _), .history(let step), .attach(let step): step
      }
    }

    // The roadmap the screen has gone into.
    var roadmap: String? {
      guard case .roadmap(let roadmap, _, _) = self else { return nil }
      return roadmap
    }

    // What the chat the screen shows is about.
    var chat: RoadmapCoach.About? {
      guard case .coach(let about, _) = self else { return nil }
      return about
    }

    // Whether the screen is the one another visit asks for, by whatever door each is made.
    func shows(_ asked: Visit) -> Bool {
      if case .step(let step, _) = self, case .step(let other, _) = asked { return step == other }
      if let chat { return chat == asked.chat }
      return self == asked
    }

    // The person's roadmaps and folders, which stand over whatever roadmap is open.
    var isList: Bool {
      switch self {
      case .roadmaps, .folder: true
      case .group, .step, .history, .attach, .roadmap, .coach, .coachHistory, .coachRead: false
      }
    }

    // Whether the screen still has what it shows in the roadmap the room has open: a group's list a step in it, a step's
    // screens their step, and a roadmap gone into the step gone through, while it still leads into it. A chat keeps the
    // person's words, whatever goes. A folder's page stands while the room holds its folder (`standing(of:)`).
    func stands(in open: OpenRoadmap) -> Bool {
      switch self {
      case .roadmaps, .folder, .coach, .coachHistory, .coachRead: true
      case .group(let group): open.groups.contains { $0.id == group }
      case .step(let step, _), .history(let step), .attach(let step): open.step(step) != nil
      case .roadmap(let roadmap, let step, _): open.step(step)?.opening.map { $0.leads && $0.tree.utf8.elementsEqual(roadmap.utf8) } == true
      }
    }
  }

  // What the room shows: its bar alone while the phone's copy is not read yet, a roadmap, no roadmap, or a failed read.
  enum Phase {
    case unread, empty, open(OpenRoadmap), failed
  }

  // Whom the room shows roadmaps to, given as it is made: their owner, whose own list it reads and who writes, with what a
  // link raises over the room (`RoadmapLinks`, none where the room follows no link); the owner in a roadmap gone into from
  // another room (`outside`), whose read of the phone's copy it shows, and whether it is the subtree a step owns; or a
  // reader of one roadmap someone else shared, which a cover reads into the room (`SharedRead`) and where every act refuses.
  enum Role {
    case owner(RoadmapLinks?)
    case inside(String, subtree: Bool)
    case reader(SharedRead)
  }

  // A limit the room refuses a gesture at. Any other refusal shows nothing.
  enum Limit: Equatable {
    case keepsStartingStep, full
  }

  // A control that refused a gesture at a limit, which says so over itself (F.28, F.29): the foot's +, Find's New Step,
  // Roadmap Details' Paste Steps, or Delete N Steps.
  enum Refusing {
    case newStep, foundStep, pastedSteps, deletedSteps

    var limit: Limit {
      switch self {
      case .newStep, .foundStep, .pastedSteps: .full
      case .deletedSteps: .keepsStartingStep
      }
    }
  }

  // The gesture a write to a step came by, as its event names it: the ring that leads a Board row, the row's swipe or its
  // long-press menu, or the step's page.
  enum Door: String {
    case ring, swipe, menu, page
  }

  // What the write door answers: what an act wrote, nothing where it changed nothing, the domain's refusal, a commit that
  // failed, or a write a sign-in or a sign-out overtook, which wrote nothing either.
  enum Written<Result> {
    case committed(Result)
    case unchanged
    case refused(RoadmapRefusal)
    case failed
    case overtaken

    var committed: Result? {
      guard case .committed(let result) = self else { return nil }
      return result
    }

    var refusal: RoadmapRefusal? {
      guard case .refused(let refusal) = self else { return nil }
      return refusal
    }
  }

  // Where a gesture on a roadmap or a folder is made, as its event names it: the title menu, Roadmap Details, All Roadmaps, a
  // folder's page, the Move sheet, or the room that holds no roadmap.
  enum Place: String {
    case menu, details, list, folder, move, empty
  }

  // What the room's foot tells for six seconds, in place of what stands there: a change of the person's that met one made
  // elsewhere, told once (F.10), a write refused at a limit that no control of the screen can say on itself, a paste that
  // read nothing, and a rename that ended with its folder.
  enum Band: Equatable {
    case landed(Landed.Line)
    case refused(Limit)
    // Paste Steps found no text to read back on the clipboard, or the system was not allowed to hand it over.
    case noText
    case pasteRefused
    // The folder being renamed was deleted by another device.
    case folderGone
  }

  // What VoiceOver says of an act the room shows where it stands, with how many it has said, so the same words are said
  // twice.
  struct Said: Equatable {
    let words: String
    let count: Int
  }

  // What the hand feels of an act the room shows where it stands, with how many it has felt, so the same act done twice is
  // felt twice.
  struct Felt: Equatable {
    enum Touch {
      case success, impact
    }

    let touch: Touch
    let count: Int
  }

  // The types the domain reads one roadmap from, in its tree scope and in its owner's overlay.
  static let treeTypes = [RoadmapMeta.type, RoadmapStep.type, RoadmapLink.type, RoadmapKind.type]
  static let overlayTypes = [StepMark.type, StepPointer.type, Subtask.type, WorkspaceLink.type, StepNote.type]
  // Where the phone keeps the id of the roadmap last open, and the view each roadmap was last switched to.
  static let lastOpen = "roadmapLastOpen"
  static let lastLens = "roadmapLastLens"
  static let bandLasts = Duration.seconds(6)
  // How long a question whose folder is gone has to close before the room shows it gone.
  static let questionCloses = Duration.milliseconds(50)

  let records: Records
  // Roadmap's runner, which holds no removal: a delete is released as it is written.
  let runner: ActionRunner
  // What this phone remembers under any account or none.
  let phone: UserDefaults
  let telemetry: any Telemetry
  let wait: Wait
  // Where Paste Steps reads the copied text from.
  let clipboard: Clipboard
  // The file a launch hands New Roadmap's A File in place of the system's importer, and the one Export writes in place of
  // the system's exporter, none in the app.
  let handedFile: @MainActor () -> URL?
  let exportFile: @MainActor () -> URL?
  // The Graph of the open roadmap: its picture, its camera and its captions.
  let graph: RoadmapGraph
  // What the Board measures of itself, where a launch asks for it.
  let boardFrames: BoardFrames
  // A step that goes while its page or its History is open, deleted here or by another device, takes the stack back to
  // the Board, or to the chat it was opened over, a folder that goes its page alone, back to All Roadmaps, and so does a
  // group's list left with no step, or the last roadmap going while All Roadmaps is open; a page that holds words of a
  // step deleted elsewhere stays with them. The steps being written follow the copy, and New Step and Details go once
  // what they stand over has gone, their words kept. Roadmap Details stays on what it last read where its guide holds the
  // person's words, and else closes. A selected step that is gone is selected no longer. The Board's reading follows what
  // the room shows.
  private(set) var phase = Phase.unread {
    didSet {
      for editor in openEditors { editor.follow() }
      if [creating, stepDetails].contains(where: { $0?.stands == false }) { putStepAway() }
      details?.follow()
      folders.follow()
      if let share = root.share, share.room === self {
        if share.gone { root.share = nil } else { share.follow() }
      }
      if let selected, shown?.step(selected) == nil { self.selected = nil }
      readBoard()
      activities = [:]
      completions = nil
      let standing = standing(of: path)
      if standing != path { path = standing }
    }
  }
  // The screens open over the Board, the one on screen last. A step's page has the step's editor while it stands. A screen
  // pushed is told once: All Roadmaps, a group's list, a step's page with the group its step stands in, and a step's History
  // with what its read came to.
  var path: [Visit] = [] {
    didSet {
      if let inside, !path.contains(where: { $0.roadmap != nil }) { cameBack(from: inside) }
      seatEditors()
      guard path.count > oldValue.count, let pushed = path.last else {
        // Back from a chat to a screen that lost what it showed meanwhile.
        let standing = standing(of: path)
        if standing != path { path = standing }
        readBoard()
        root.coach?.followScreen()
        return
      }
      root.coach?.followScreen()
      switch pushed {
      case .roadmap(let tree, let step, let door): wentIn(tree, through: step, by: door)
      case .attach, .coach, .coachHistory, .coachRead: return
      case .roadmaps: telemetry.event("roadmap_sheet", properties: ["step": "open"])
      case .folder(let id):
        guard let folder = folders.folder(id) else { return }
        telemetry.event("roadmap_folder", properties: ["step": "open", "count": Self.bucket(folders.roadmaps(in: folder).count)])
      case .group(let group): telemetry.event("roadmap_board_group", properties: ["column": group.rawValue])
      case .step(let step, let door):
        guard case .open(let open) = phase, let row = open.step(step) else { return }
        telemetry.event("roadmap_board_step_open", properties: ["surface": "document", "column": row.card.column.rawValue, "door": door.rawValue])
      case .history(let step):
        guard let shown, pushed.stands(in: shown) else { return }
        activityOpened(of: step)
      }
    }
  }
  // The person's own roadmaps, the most recent first.
  private(set) var roadmaps: [ListedRoadmap] = []
  // How many of them the person's list on this phone holds, told as the list lands, before what they hold has been read: You
  // counts them.
  private(set) var rootCount = 0
  // The band every screen on the stack stands on: one for the stack, kept by the root's room, which a roadmap gone into
  // shows and ends as its own.
  var band: Band? { root.stackBand }
  private(set) var stackBand: Band?
  // The last act the hand felt, and the last VoiceOver said: one for the stack too.
  private(set) var felt: Felt?
  private(set) var said: Said?
  // The delete question standing where it was asked.
  var question: Question?
  // The control that refused a gesture at a limit, while its words stand over it.
  var refusing: Refusing?
  // The view the bar's button chose of the open roadmap: its own on this phone, the Board until it is switched (the
  // web's `ViewPrefs`). The Board's reading follows the view the room then shows.
  private(set) var lens = Lens.board {
    didSet { readBoard() }
  }
  // The step selected on the Graph, which leads its captions.
  private(set) var selected: String? {
    didSet { graph.attend(to: selected) }
  }
  // The New Roadmap sheet stands open on its draft.
  var newRoadmap: NewRoadmapDraft?
  // Paste Steps' sheet stands open on the steps it read back.
  var pasting: PastedSteps?
  // What is being written of each step whose page stands on the stack, of the step New Step makes, and of the one whose
  // Details stand open, which is its page's own where that stands under them (`StepEditor`).
  var editors: [StepEditor] = []
  var creating: StepEditor?
  var stepDetails: StepEditor?
  // Roadmap Details stands open over the open roadmap, with its guide, its kinds and its Activity.
  var details: DetailsSheet?
  // Paste Steps was chosen in Roadmap Details, and reads the clipboard once Details has gone.
  @ObservationIgnored var pastesNext = false
  // The Share sheet stands open over the open root, and the system's exporter over the open roadmap with its file.
  var share: ShareSheet?
  var exporting: RoadmapMarkdown?
  // What the Board shows of the open roadmap: its order, what Find looks for, and the steps just completed or arrived.
  let reading: BoardReading
  // The steps chosen while the Board selects several.
  var selection: BoardSelection?
  // The Kinds sheet stands open over New Step or a step's Details, whose roadmap's kinds it changes.
  var kinds: KindsSheet?
  // What the root's room tells once of a change that met one made elsewhere, and keeps of what could not land
  // (`Landing/`).
  let landed = Landed()
  // The person's folders, in the root's room: what names one, moves a roadmap and writes a guide (`Folders/`).
  @ObservationIgnored private(set) lazy var folders = RoomFolders(in: self)
  // The room stands before the person, on screen in an app in the foreground with no sheet of the shell's over it: only
  // then is a line offered to the band, and is an answer of Coach's read.
  var faces = false {
    didSet {
      guard faces else { return }
      offerLanding()
      coach?.followScreen()
    }
  }
  // Every roadmap the phone holds as the domain last read them together, which says what opens what. A screen that counts
  // from it, as a delete question counts the steps elsewhere that open what goes, draws again once it is read again.
  var account = RoadmapAccount([])
  // The engine's binding the root's room last read the phone's copy under. Every room on its stack plans its writes from
  // that read, so each runs under it: one a sign-in or a sign-out overtook writes nothing (`ReplicaChanged`).
  @ObservationIgnored var seat: ActiveBinding?
  // Each listed roadmap's tree scope as the domain last read it, which a change of marks alone reads the roadmap over.
  @ObservationIgnored var treeScopes = TreeScopes()
  // A roadmap the room opens once its list holds it, and what landing on it does: one the room made, which opens; a
  // fork's copy, which opens and closes the cover that forked it; and the person's own roadmap a link named, at the root
  // it stands in, which opens on the step the link names (Roadmap on iOS §4).
  enum Arrival {
    case made(String)
    case forked(String)
    case link(RoadmapLinks.OwnLink)

    var tree: String {
      switch self {
      case .made(let tree), .forked(let tree): tree
      case .link(let link): link.root
      }
    }
  }

  // What a sheet or a cover the room raises over its screens is, by the room on the stack that raised it.
  enum Raised {
    case newRoadmap, moveRoadmap, folderGuide, share, setAside, cover, aiAsk, review
    case paste(RoadmapModel), step(RoadmapModel), kinds(RoadmapModel), details(RoadmapModel), exporter(RoadmapModel)
  }

  // The roadmap the room waits for its list to hold, the one it opens next.
  @ObservationIgnored private(set) var arrival: Arrival?
  // The open roadmap's Activity, and each step's History, by the step, as the domain read them from the phone's copy:
  // read once for each read of the copy, however often the screens that show them are drawn.
  @ObservationIgnored var activities: [String?: ActivityRead] = [:]
  // When each Done step was completed, read from the roadmap's Activity once for each read of the copy.
  @ObservationIgnored var completions: [String: Instant]?
  // The phone's midnights while the room stands, which whatever reads `moment` is drawn again at.
  private(set) var midnights = 0
  // The observer that counts them, which ends with the room, a cover's when the cover goes.
  @ObservationIgnored var dayChanges: NotificationWatch?
  // Every view the room asked the engine for, kept so each stays live.
  @ObservationIgnored var views: [ViewKey: RecordsView] = [:]
  // The records the last read made the person's roadmaps of, which a roadmap gone into reads its workspace from, and Coach the
  // standing roadmaps (`CoachStanding.swift`): of each, its place in the list, its tree scope and the person's overlay of it,
  // both by type.
  struct Drawn {
    struct Roadmap {
      let listed: Record
      let tree: [RecordsView.Snapshot]
      let overlay: [RecordsView.Snapshot]

      var overlaid: [Record] { overlay.flatMap(\.records) }
      var firstPullComplete: Bool { (tree + overlay).allSatisfy(\.firstPullComplete) }
    }

    let listRead: Bool
    let roadmaps: [ID<RoadmapEntry>: Roadmap]
  }

  // None until every view of the person's roadmaps has loaded.
  @ObservationIgnored var drawn: Drawn?
  // The room of the roadmap gone into from this one, while its visit stands on this room's stack, and the room this one
  // was gone into from.
  var inside: RoadmapModel?
  @ObservationIgnored weak var outside: RoadmapModel?
  // The observation now live; one begun later ends the one before it.
  @ObservationIgnored var watch = 0
  // The room reads the copy and has not come to the front since the app started: which roadmap it would open on is neither
  // kept, since a first pull brings them in any order, nor told.
  @ObservationIgnored var isAhead = false
  @ObservationIgnored var reportedFailures: Set<String> = []
  @ObservationIgnored var bandTime: Task<Void, Never>?
  let role: Role
  let sync: Sync

  // Coach in the room: the root's, which a roadmap gone into asks too. A shared roadmap's cover has none, nor a room whose
  // Coach the app could not make.
  var coach: RoadmapCoach? {
    get { root === self ? ownCoach : root.coach }
    set { ownCoach = newValue }
  }
  @ObservationIgnored private var ownCoach: RoadmapCoach?

  init(records: @escaping Records, runner: ActionRunner, phone: UserDefaults, telemetry: any Telemetry = NoopTelemetry(),
       wait: @escaping Wait = { try await Task.sleep(for: $0) }, graph: RoadmapGraph? = nil, boardFrames: BoardFrames = BoardFrames(),
       role: Role = .owner(nil), sync: Sync = .none, clipboard: Clipboard = .system, handedFile: @escaping @MainActor () -> URL? = { nil },
       exportFile: @escaping @MainActor () -> URL? = { nil }) {
    self.records = records; self.runner = runner; self.phone = phone; self.telemetry = telemetry; self.wait = wait
    self.role = role; self.sync = sync; self.clipboard = clipboard; self.handedFile = handedFile; self.exportFile = exportFile
    self.graph = graph ?? RoadmapGraph(reports: GraphReports(telemetry))
    self.boardFrames = boardFrames
    reading = BoardReading(telemetry: telemetry, wait: wait)
    dayChanges = NotificationWatch(.NSCalendarDayChanged) { [weak self] in self?.midnights += 1 }
  }

  // The engine's now in the phone's zone, by which Activity and a step's History place each row's day; the phone's own
  // clock where the store cannot say it. It reads the midnights passed, so a screen laid out by it is drawn again at one.
  var moment: Moment {
    _ = midnights
    return (try? runner.moment()) ?? Moment(now: Instant(ms: Int64((Date().timeIntervalSince1970 * 1_000).rounded())), zone: DeviceZone())
  }

  // The open roadmap's Activity, or a step's History, read once for each read of the phone's copy.
  func activity(of step: String? = nil) -> ActivityRead? {
    guard let shown else { return nil }
    if let read = activities[step] { return read }
    let read = ActivityRead(shown.graph, step: step)
    activities[step] = read
    return read
  }

  // Activity or a step's History opened, told with what its read came to.
  func activityOpened(of step: String? = nil) {
    guard let read = activity(of: step) else { return }
    telemetry.event("roadmap_activity", properties: ["step": "open", "surface": step == nil ? "activity" : "history",
                                                     "read": read.rows.isEmpty ? "empty" : "loaded"])
  }

  // A row of Activity: Roadmap Details gives way to the page of its step.
  func openFromActivity(_ step: String) {
    details = nil
    path.append(.step(step, by: .activity))
  }

  // When a Done step was completed; none for a step whose mark names no moment.
  func completed(_ step: String) -> Instant? {
    if let completions { return completions[step] }
    let done = (activity()?.rows ?? []).filter { $0.kind == .completed }
    let read = Dictionary(done.map { ($0.step, $0.at) }) { latest, _ in latest }
    completions = read
    return read[step]
  }

  // 01.13b: a fold of steps added at once opened in place, told with how many it holds as a bucket.
  func unfolded(_ steps: Int) {
    telemetry.event("roadmap_activity", properties: ["step": "unfold", "surface": "activity", "count": Self.bucket(steps)])
  }

  // 01.5b: the room's first read has run half a second and its spinner shows; then how that wait ended: read, failed,
  // or left, the room put away first.
  func firstReadWaits() {
    telemetry.event("roadmap_first_read", properties: ["step": "shown"])
  }

  func firstReadEnded() {
    let outcome = switch phase {
    case .unread: "left"
    case .failed: "failed"
    case .open, .empty: "read"
    }
    telemetry.event("roadmap_first_read", properties: ["step": "ended", "outcome": outcome])
  }

  // The room is its owner's, who writes, in their own roadmaps and in one gone into; a reader's writes nothing.
  var owns: Bool {
    if case .reader = role { return false }
    return true
  }

  // What a link raises over the owner's room; none on a reader's.
  var links: RoadmapLinks? {
    guard case .owner(let links) = role else { return nil }
    return links
  }

  // The roadmap the room has open, where it has one.
  var shown: OpenRoadmap? {
    guard case .open(let open) = phase else { return nil }
    return open
  }

  // What the room shows of a roadmap: the view the bar's button chose, and of a roadmap with no step the Board, which
  // asks for the first, under either choice.
  func view(of open: OpenRoadmap) -> Lens {
    open.board.overall.total == 0 ? .board : lens
  }

  // Whether a foot draws the band: not while a field has the keyboard, and on the room's own screens not while the room
  // raises a sheet or a cover over them, where no one could see it; a foot in a sheet the room raised stands in front.
  func drawsBand(typing: Bool, inSheet: Bool) -> Bool {
    !typing && (inSheet || !root.raisesSheet)
  }

  // What the room raises over its screens: New Roadmap, a roadmap's Move, a folder's guide, Share, Set Aside, a shared
  // roadmap's cover, the ask to turn Coach on, a review of Coach's, and of any room on the stack Paste Steps, New Step or
  // a step's Details, their Kinds, Roadmap Details or the system's exporter.
  var raised: [Raised] {
    var raised: [Raised] = []
    if coach?.raisedAsk != nil { raised.append(.aiAsk) }
    if newRoadmap != nil { raised.append(.newRoadmap) }
    if folders.moving != nil { raised.append(.moveRoadmap) }
    if folders.guide != nil { raised.append(.folderGuide) }
    if share != nil { raised.append(.share) }
    if landed.listOpen { raised.append(.setAside) }
    if links?.cover != nil { raised.append(.cover) }
    if coach?.reviewing != nil { raised.append(.review) }
    for room in rooms {
      if room.pasting != nil { raised.append(.paste(room)) }
      if room.creating != nil || room.stepDetails != nil { raised.append(.step(room)) }
      if room.kinds != nil { raised.append(.kinds(room)) }
      if room.details != nil { raised.append(.details(room)) }
      if room.exporting != nil { raised.append(.exporter(room)) }
    }
    return raised
  }

  var raisesSheet: Bool { !raised.isEmpty }

  // A guide is being written in Roadmap Details or of a folder, or New Roadmap holds a name or a plan: words nothing but Save,
  // Create or Discard lets go.
  var holdsWords: Bool { newRoadmap?.holdsWords == true || folders.holdsWords || rooms.contains { $0.details?.holdsWords == true } }

  // The form holding them, which asks once everything the room raised is sent away.
  var formToAsk: OpenForm? {
    guard holdsWords else { return nil }
    return OpenForm(id: "roadmap", holdsWords: true) { [weak self] in self?.sendSheetsAway() }
  }

  // A link followed (Roadmap on iOS §4): what the room raised goes as its own Cancel or Close sends it away, an ask to
  // turn Coach on unanswered, a delete question and the name asked of a folder with it. A guide or a New Roadmap holding
  // the person's words asks before it lets them go and stays until they answer; New Step and a step's Details go with
  // their words kept on the phone. The cover is the link's to close or keep.
  func sendSheetsAway() {
    for room in rooms { room.answer(delete: false) }
    folders.naming = nil
    for sheet in raised {
      switch sheet {
      case .newRoadmap: newRoadmap?.sendAway()
      case .moveRoadmap: folders.moving = nil
      case .folderGuide: folders.closeGuide()
      case .share: share = nil
      case .setAside: landed.listOpen = false
      case .cover: break
      case .aiAsk: coach?.withdrawAsk()
      case .review: coach?.closeReview()
      case .paste(let room): room.pasting?.cancel()
      case .step(let room): room.putStepAway()
      case .kinds(let room): room.closeKinds()
      case .details(let room): room.details?.close()
      case .exporter(let room): room.exported(nil)
      }
    }
  }

  // The room opens `next` once its list holds it, in place of the roadmap it waited for.
  func expect(_ next: Arrival) {
    overtakeArrival()
    arrival = next
  }

  // Another door took the room before the roadmap it waited for opened: that roadmap opens no more, and a link's is told
  // overtaken.
  func overtakeArrival() {
    if case .link(let link) = arrival { link.tell(.overtaken, in: telemetry) }
    arrival = nil
  }

  // The bar's subtitle: on a reader's cover *Shared roadmap* before how far its owner is; in the person's own room the
  // roadmap's progress, and Offline joined to it while Windmill cannot be reached (10.1), the
  // one sign of it, since every change is written on the phone first.
  func subtitle(of open: OpenRoadmap) -> String {
    let progress = open.board.overall.progress
    guard owns else { return String(localized: "Shared roadmap · \(progress)", comment: "A shared roadmap's cover: under its name, how far its owner is") }
    guard !root.sync.online() else { return progress }
    return String(localized: "\(progress) · Offline", comment: "The bar's subtitle while the phone has no connection: the roadmap's progress")
  }

  // The app started: the room reads the phone's copy before the person comes to it, so it opens on what it holds.
  func start() {
    guard watch == 0 else { return }
    isAhead = true
    observe()
  }

  // The room came to the front. The roadmap a room read ahead opens on is the one the person has open from here on.
  func roomOpened() {
    telemetry.event("roadmap_room_opened")
    if isAhead {
      isAhead = false
      if let shown {
        phone.set(shown.listed.id, forKey: Self.lastOpen)
        if view(of: shown) == .graph { viewOpened(shown) }
      }
    }
    if watch == 0 { observe() }
  }

  // Try Again on a failed read: every view is asked for anew, and every roadmap waits to be read again.
  func retry() {
    views = [:]; phase = .unread
    observe()
  }

  // Reads what the views and the person's own room's notices hold, and again once any of them changes.
  func observe() {
    watch += 1
    let current = watch
    do { try read() }
    catch { fail(error) }
    if case .owner = role { readSetAside() }
    inside?.observe()
    links?.followPending(in: self)
    // Whether Windmill can be reached is read too: a reader's cover says it needs a connection, and a link waiting for the
    // person's list is followed once the list cannot come, as soon as the engine pulls no more.
    withObservationTracking {
      for view in views.values { _ = view.state }
      if case .owner(let links) = role { _ = (sync.notices(), sync.binding(), links?.sources.pulls()) }
      if case .reader(let shared) = role { _ = shared.sources.online() }
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.watch == current else { return }
        self.observe()
      }
    }
  }

  // Every listed roadmap is read with its tree scope and their overlay of it; while a view has yet to load, what is shown stays.
  // A roadmap made on this phone, which its `made:<tree>` row says, reads as read while its scopes boot, in any order.
  func read() throws {
    if case .reader(let shared) = role { return try shared.read(into: self) }
    if case .inside(let tree, _) = role { return try readInside(tree) }
    let reading = sync.binding()
    // Both are asked for before either is waited on, so the two load side by side.
    let entries = try snapshot(RoadmapEntry.scope, RoadmapEntry.type)
    let filing = try snapshot(RoadmapFolder.scope, RoadmapFolder.type)
    guard let list = entries, let filing else { return }
    let roots = try Repository<RoadmapEntry>.decode(list.records).count { $0.parent == nil }
    if roots != rootCount { rootCount = roots }
    var drawn: [ID<RoadmapEntry>: Drawn.Roadmap] = [:]
    var scopes: Set<ScopeRef> = [RoadmapEntry.scope]
    var loaded = true
    for listed in list.records {
      let id = ID<RoadmapEntry>(listed.id)
      scopes.formUnion([id.tree, id.overlay])
      let tree = try Self.treeTypes.compactMap { try snapshot(id.tree, $0) }
      let overlay = try Self.overlayTypes.compactMap { try snapshot(id.overlay, $0) }
      loaded = loaded && tree.count == Self.treeTypes.count && overlay.count == Self.overlayTypes.count
      drawn[id] = Drawn.Roadmap(listed: listed, tree: tree, overlay: overlay)
    }
    views = views.filter { scopes.contains($0.key.scope) }
    guard loaded else { return }

    let made = try runner.read(RoadmapEntry.scope) { try $0.devices(prefix: "made:") }
    let trees = try drawn.map { id, held in
      try RoadmapTree(id: id, listed: held.listed, scope: treeScopes.scope(of: id, in: held.tree), overlay: held.overlaid,
                      read: list.firstPullComplete && held.firstPullComplete, made: made[id.made] != nil)
    }
    let filed = try Folders(reading: filing.records)
    guard !folders.closeQuestion(reading: filed) else {
      Task { [weak self, wait] in
        guard (try? await wait(Self.questionCloses)) != nil else { return }
        self?.observe()
      }
      return
    }
    self.drawn = Drawn(listRead: list.firstPullComplete, roadmaps: drawn)
    treeScopes.keep(Set(drawn.keys))
    account = RoadmapAccount(trees, folders: filed)
    seat = reading
    // A roadmap whose tree holds no meta names nothing: one deleted elsewhere reads so while its delete reaches the phone
    // scope by scope, its tree ended before the list lets it go, and the copy read before keeps its names for Set Aside.
    landed.remembered.merge(trees.filter { $0.meta != nil }.map { ($0.id, $0) }) { _, read in read }
    let listed = roadmaps
    roadmaps = account.list()
    // §6 The landing note of a roadmap gone from the person's list goes whole, so a roadmap that never opens again keeps
    // no name of its steps on the phone.
    let gone = listed.filter { listed in !roadmaps.contains { $0.id.utf8.elementsEqual(listed.id.utf8) } }
    for roadmap in gone { _ = write(ClearLanding(tree: ID(RecordID(roadmap.id))), as: "clearLanding") }
    if list.firstPullComplete { folders.settleTwins() }
    // What Coach shows of the roadmaps is read again once the room shows them, whichever it opens.
    defer { coach?.roadmapsRead(left: !gone.isEmpty) }
    if let arrival, roadmaps.contains(where: { $0.id.utf8.elementsEqual(arrival.tree.utf8) }) {
      phone.set(arrival.tree, forKey: Self.lastOpen)
    } else if case .link(let link) = arrival {
      self.arrival = nil
      link.tell(.unknownRoadmap, in: telemetry)
    }
    // The room opens the roadmap last open, else the most recent.
    let last = phone.string(forKey: Self.lastOpen) ?? ""
    guard let listed = roadmaps.first(where: { $0.id.utf8.elementsEqual(last.utf8) }) ?? roadmaps.first else {
      phase = list.firstPullComplete ? .empty : .unread
      return
    }
    let workspaces = try StepWorkspace.read(drawn[ID(RecordID(listed.id))]?.overlaid ?? [])
    guard let open = OpenRoadmap(listed, in: account, workspaces: workspaces) else {
      phase = .unread
      return
    }
    if !isAhead, !listed.id.utf8.elementsEqual(last.utf8) { phone.set(listed.id, forKey: Self.lastOpen) }
    present(open, in: (phone.dictionary(forKey: Self.lastLens)?[listed.id] as? String).flatMap { Lens(rawValue: $0) } ?? .board)
    guard let arrival, arrival.tree.utf8.elementsEqual(listed.id.utf8) else { return }

    self.arrival = nil
    land(arrival, on: open)
  }

  // The roadmap the room waited for is the one it shows: a fork's copy closes the cover that forked it, and a link to the
  // person's own roadmap pushes the page of the step it names where the roadmap holds that step, its Board staying where
  // it holds none or the link named a subtree's.
  func land(_ arrival: Arrival, on open: OpenRoadmap) {
    switch arrival {
    case .made:
      return
    case .forked:
      links?.cover?.close(.forked)
      path = []
    case .link(let link):
      guard let step = link.address.step, link.address.tree.utf8.elementsEqual(link.root.utf8) else { return link.tell(.ok, in: telemetry) }
      guard let row = open.step(step) else { return link.tell(.unknownStep, in: telemetry) }

      link.tell(.ok, in: telemetry)
      path = [.step(row.id, by: .link)]
    }
  }

  // A roadmap gone into, as the room it was gone into from last read the phone's copy: the room shows it while it stands
  // and is read, in the view the phone last switched it to.
  func readInside(_ tree: String) throws {
    guard let outside else { return }
    (account, roadmaps, drawn) = (outside.account, outside.roadmaps, outside.drawn)
    guard let listed = account.listing(tree),
          let open = OpenRoadmap(listed, in: account, workspaces: try StepWorkspace.read(drawn?.roadmaps[ID(RecordID(tree))]?.overlaid ?? [])) else {
      phase = .unread
      return
    }
    present(open, in: (phone.dictionary(forKey: Self.lastLens)?[tree] as? String).flatMap { Lens(rawValue: $0) } ?? .board)
  }

  // The Board's reading follows the open roadmap, the view the room shows of it, and whether a chat stands over it.
  func readBoard() {
    guard let shown else { return }
    reading.read(shown, shown: view(of: shown), underChat: path.contains { $0.chat != nil })
  }

  // The room holds folders and no roadmap, so All Roadmaps is its one way to them.
  var listsFoldersAlone: Bool {
    guard case .empty = phase else { return false }
    return !folders.listed.isEmpty
  }

  // The screens that stay as what they show is read again, or the roadmap closes, a folder's page leaving alone as its folder
  // goes, and standing on the elder where its folder is read as that: every one while each still has it, a step's
  // page that holds words of a step deleted elsewhere among them; else none, but for the chats with the screens under them
  // and what still stands over the last of them. A room with no roadmap keeps its lists while they lead to a folder.
  func standing(of path: [Visit]) -> [Visit] {
    let path = path.compactMap { (visit: Visit) -> Visit? in
      guard case .folder(let folder) = visit else { return visit }
      return folders.folder(folder).map { .folder($0.id) }
    }
    let written = editors.filter { $0.isGone && $0.tree == shown?.id }.map(\.step.description)
    let stands = { (visit: Visit) -> Bool in
      guard let open = self.shown else { return visit.chat != nil || visit.isList && self.listsFoldersAlone }
      return visit.stands(in: open) || visit.step.map(written.contains) == true
    }
    guard !path.allSatisfy(stands) else { return path }
    guard let chat = path.lastIndex(where: { $0.chat != nil }) else { return [] }
    return path[...chat] + path[(chat + 1)...].prefix(while: stands)
  }

  // A roadmap read to be shown. Another opens with its Board at rest, asking nothing and choosing no steps, in the view it
  // lands on, and with no step selected; one that opens on its Graph is told.
  func present(_ open: OpenRoadmap, in lens: Lens) {
    let again = shown.map { $0.listed.id.utf8.elementsEqual(open.listed.id.utf8) } ?? false
    if !again {
      self.lens = lens
      selected = nil
      refusing = nil
      reading.forget()
      selection = nil
      kinds = nil
    }
    phase = .open(open)
    if !again { root.landed.keep(Set(root.rooms.compactMap { $0.shown?.id })) }
    hearLanding(of: open)
    guard view(of: open) == .graph else { return }
    if !again, !isAhead { viewOpened(open) }
    graph.follow(open.graph, of: open.listed.id, opened: open.graphLines)
  }

  // The bar's button: the open roadmap's other view, kept for it on this phone. A step completed a moment before leaves its
  // place on the Board at once. The Graph then follows the roadmap as the phone's copy reads it, and the time to its first
  // frame runs from the tap.
  func show(_ lens: Lens) {
    guard let shown, lens != self.lens else { return }
    reading.settling.settle()
    self.lens = lens
    if owns {
      phone.set((phone.dictionary(forKey: Self.lastLens) ?? [:]).merging([shown.listed.id: lens.rawValue]) { _, chosen in chosen }, forKey: Self.lastLens)
    }
    viewOpened(shown)
    guard view(of: shown) == .graph else { return boardFrames.opened() }
    graph.opened()
    graph.follow(shown.graph, of: shown.listed.id, opened: shown.graphLines)
  }

  // The view the open roadmap came to, told as the web tells its switch (§11): the bar button's choice, and a roadmap
  // opening on its Graph, which comes up with the roadmap's size as a bucket.
  func viewOpened(_ open: OpenRoadmap) {
    guard view(of: open) == .graph else {
      telemetry.event("roadmap_view_switch", properties: ["view": lens.rawValue])
      return
    }
    telemetry.event("roadmap_view_switch", properties: ["view": lens.rawValue, "steps": RoadmapGraph.bucket(open.board.overall.total)])
  }

  // A tap on the Graph: the step it took is the selected one, and a tap on empty canvas selects none. A tap that selects
  // another step ends a glide under way where it has got to, so the camera does not go on to the step left.
  func select(_ step: String?) {
    let row = step.flatMap { shown?.step($0) }
    if let row, row.id != selected {
      telemetry.event("roadmap_graph_select", properties: ["column": row.card.column.rawValue])
      graph.halt()
    }
    selected = row?.id
  }

  // Roadmap · iOS F.4: the list of the Up next steps, which a long press on Next opens, and the step picked from it, or by
  // a tap on Next, which is selected and brought to the centre of the canvas. Each is told as the web's What's next is,
  // with the steps Up next as a bucket.
  func nextOpened() {
    telemetry.event("roadmap_whats_next", properties: ["step": "open", "count": Self.bucket(shown?.upNext.count ?? 0)])
  }

  func pick(_ row: Row) {
    guard let row = shown?.step(row.id) else { return }
    telemetry.event("roadmap_whats_next", properties: ["step": "pick", "count": Self.bucket(shown?.upNext.count ?? 0)])
    selected = row.id
    graph.bring(row.id)
  }

  // Roadmap · iOS F.4: Fit brings the whole roadmap into view.
  func fit() {
    telemetry.event("roadmap_graph_fit", properties: ["step": "open"])
    graph.fit()
  }

  // A count as an event carries it, in the web's buckets (`countBucket`).
  static func bucket(_ count: Int) -> String {
    if count <= 1 { return String(max(0, count)) }
    if count <= 5 { return "2-5" }
    return count <= 20 ? "6-20" : "21+"
  }

  // A view of the phone's copy whose read the engine could not make, which it reads again on its own.
  struct UnreadableView: Error {}

  // What the view of one type in one scope holds, nil until it has loaded; one the engine could not read throws.
  func snapshot(_ scope: ScopeRef, _ type: String) throws -> RecordsView.Snapshot? {
    let key = ViewKey(scope: scope, type: type)
    let view = try views[key] ?? records(scope, type)
    views[key] = view
    switch view.state {
    case .loading: return nil
    case .loaded(let snapshot): return snapshot
    case .failed: throw UnreadableView()
    }
  }

  // A read of the phone's copy that failed: the room says so and offers Try Again.
  func fail(_ error: any Error) {
    phase = .failed
    report(read: error)
  }

  // Each kind of failed read reports once a launch, since a read runs with every change; a view the engine could not read
  // as storage, which the engine reports as its own storage read too.
  func report(read error: any Error) {
    let kind = switch error {
    case is DecodeError: "decode"
    case is UnreadableView: "storage"
    default: "unexpected"
    }
    guard reportedFailures.insert(kind).inserted else { return }
    telemetry.failure("roadmap_read", kind: kind)
  }

  // The room's write door: one act of the domain, run on roadmap's runner, answering what it came to. The room takes no act
  // back, so the engine keeps nothing of one once it is written.
  func write<A: ActAction>(_ act: A, as name: String) -> Written<A.Result> where A.Refusal == RoadmapRefusal {
    told(as: name) {
      switch try runner.runAct(act, binding: root.seat) {
      case .committed(let result, let receipt):
        forget(receipt.gestureId)
        return .committed(result)
      case .unchanged: return .unchanged
      case .refused(let refusal): return .refused(refusal)
      }
    }
  }

  // The same door for a gesture that is several acts, each reading what the ones before it wrote: one write, or nothing
  // written where the domain refuses any of them.
  func write(_ acts: [AnyActAction<RoadmapRefusal>], as name: String) -> Written<[any Sendable]> {
    told(as: name) {
      switch try runner.runComposed(acts, binding: root.seat) {
      case .committed(let results, let receipt):
        forget(receipt.gestureId)
        return .committed(results)
      case .unchanged: return .unchanged
      case .refused(_, let refusal): return .refused(refusal)
      }
    }
  }

  // The same door for a draft's one save. The kit saves a draft as an act of one segment and answers that segment's
  // receipt, which names the act's gesture.
  func write<E: Draftable>(_ draft: inout Draft<E>, as name: String) -> Written<Void> {
    told(as: name) {
      switch runner.save(&draft, SaveDraft<E, RoadmapRefusal>.self) {
      case .saved(let receipt?):
        forget(receipt.gestureId)
        return .committed(())
      case .saved(nil): return .unchanged
      case .refused(let refusal): return .refused(refusal)
      case .failed(let error): throw error
      }
    }
  }

  // What the door tells of a write, whoever asked for it: a refusal by its kind, said in the band where it is a roadmap's
  // limit, and a commit that failed, which is reported and shows nothing, since the phone's copy stands as it was. A
  // write a sign-in or a sign-out overtook is no failure: it wrote nothing, the engine tells its refused commit, and the
  // room shows nothing of it.
  func told<Result>(as name: String, _ run: () throws -> Written<Result>) -> Written<Result> {
    guard owns else { return .unchanged }
    do {
      let written = try run()
      if case .refused(let refusal) = written {
        telemetry.event("roadmap_write_refused", properties: ["write": name, "refusal": refusal.label])
        if case .full(let type, _, _) = refusal, type != RoadmapFolder.type { show(.refused(.full)) }
      }
      return written
    } catch is ReplicaChanged {
      return .overtaken
    } catch {
      report(error, write: name)
      return .failed
    }
  }

  // Complete: the step's mark in the person's overlay. On the Board its row stays where it is for a moment, its ring filled
  // (F.5), which VoiceOver says with the way to take it back, and the steps it brings up next then climb onto the card; on the
  // step's page Reset stands in Complete's place for the same moment (S.5). The step's page tells its acts as the web's step
  // page does.
  func complete(_ row: Row, by door: Door) {
    guard let open = shown else { return }
    let stood = reading.shown(in: open)
    guard write(MarkStep.complete(tree: open.id, step: ID(RecordID(row.id))), as: "mark").committed != nil else { return }

    feel(.success)
    reading.settling.completed(row.id, on: stood, unlocks: open.graph.unlocks(row.id))
    guard door != .page else {
      return telemetry.event("roadmap_board_step_action", properties: ["surface": "document", "action": "complete"])
    }
    telemetry.event("roadmap_board_complete", properties: ["door": door.rawValue])
    say(String(localized: "Done. Use the Reset action to take it back.",
               comment: "VoiceOver, once a step is completed on the Board: its row stays in its place for now, and its Reset action takes the completion back"))
  }

  // A second tap on the ring of a step completed a moment before, or Reset where Complete stood on its page, takes its mark
  // back (F.6, S.5). The first half second takes none, so a double tap completes once.
  func takeBack(_ row: Row, by door: Door = .ring) {
    guard let open = shown, reading.settling.takesBack(row.id) else { return }
    guard write(MarkStep.reset(tree: open.id, step: ID(RecordID(row.id))), as: "mark").committed != nil else { return }

    reading.settling.tookBack(row.id)
    feel(.impact)
    telemetry.event("roadmap_board_step_action", properties: ["surface": door == .page ? "document" : "board", "action": "reset"])
  }

  // Reset, on a Done step's page or its row in Done's list: the mark comes off and nothing is asked.
  func reset(_ step: String, by door: Door) {
    guard let open = shown, open.step(step) != nil else { return }
    guard write(MarkStep.reset(tree: open.id, step: ID(RecordID(step))), as: "mark").committed != nil else { return }

    feel(.impact)
    telemetry.event("roadmap_board_step_action", properties: ["surface": door == .page ? "document" : "board", "action": "reset"])
  }

  // Whether the open roadmap still takes a step: at its cap the control that asked says so over itself. A read of how
  // many it holds that fails takes none either, and reports as the room's failed reads do.
  func takesSteps(at control: Refusing) -> Bool {
    guard let open = shown else { return false }
    do {
      guard try runner.read(open.id.tree, { (scope: Reader) throws -> Capacity in try scope.repository(RoadmapStep.self).capacity() }).isFull else {
        return true
      }
      telemetry.event("roadmap_write_refused", properties: ["write": "CreateNode", "refusal": "full"])
      refusing = control
    } catch {
      report(read: error)
    }
    return false
  }

  // Open in Graph, in a Board row's long-press menu or a step page's … menu: the room shows the Graph with the step
  // selected and brought into view, whose picture may still be laid out (02.4, 03.7).
  func openInGraph(_ step: String, from door: Door) {
    guard let row = shown?.step(step) else { return }
    path = []
    telemetry.event("roadmap_board_step_action", properties: ["surface": door == .page ? "document" : "board", "action": "openInGraph"])
    show(.graph)
    selected = row.id
    graph.bring(row.id)
  }

  // Select in a row's long-press menu, with that row chosen, or Select Steps in the title menu, with none: the Board selects
  // several (F.31), in place of the Graph where that is the view.
  func startSelecting(_ step: String?, from door: BoardSelection.Door) {
    guard let shown, selection == nil else { return }
    show(.board)
    reading.settling.settle()
    selection = BoardSelection(Set(step.map { [$0] } ?? []), of: shown.id, in: self)
    telemetry.event("roadmap_board_select", properties: ["step": "start", "door": door.rawValue])
  }

  // Find a Step in the title menu, or the foot's Find: the Board looks for a step, in place of the Graph where that is the
  // view.
  func find() {
    show(.board)
    reading.finds = true
  }

  // The checkmark, or an act on the steps chosen, ends the selection.
  func endSelecting(via way: BoardSelection.Ending) {
    guard selection != nil else { return }
    selection = nil
    telemetry.event("roadmap_board_select", properties: ["step": "end", "via": way.rawValue])
  }

  // A roadmap chosen in the title menu or in All Roadmaps is the open one, in the view it was last switched to, and
  // the one the phone remembers; the time to a Graph's first frame runs from the tap. Choosing the open one only
  // returns to the view it shows.
  func open(_ roadmap: String, from place: Place) {
    path = []
    guard roadmaps.contains(where: { $0.id.utf8.elementsEqual(roadmap.utf8) }) else { return }
    overtakeArrival()
    if case .open(let shown) = phase, shown.listed.id.utf8.elementsEqual(roadmap.utf8) { return }

    phone.set(roadmap, forKey: Self.lastOpen)
    telemetry.event("roadmap_sheet", properties: ["step": "switch", "door": place.rawValue])
    observe()
    if shown.map({ view(of: $0) == .graph }) ?? false { graph.opened() }
  }

  // The first search of All Roadmaps in one visit is told.
  func searchedRoadmaps() {
    telemetry.event("roadmap_sheet", properties: ["step": "search"])
  }

  // New Roadmap, on All Roadmaps, on a folder's page and in the room that holds no roadmap, opens the one sheet that names it,
  // on a new draft, whose roadmap is made in that folder.
  func nameRoadmap(from place: Place, in folder: String? = nil) {
    newRoadmap = NewRoadmapDraft(in: self, filing: folder)
    telemetry.event("roadmap_sheet", properties: ["step": "new", "door": place.rawValue])
  }

  // A name as the web's room takes one before the domain reads it (`NewTreeBirth.plant`, `ReplicaSession.renameTree`):
  // without the kit's whitespace around it, which is ECMAScript's.
  static func name(typed: String) -> String { TextSpec.trimmed(typed) }

  // An act the room shows where it stands is felt.
  func feel(_ touch: Felt.Touch) {
    root.felt = Felt(touch: touch, count: (root.felt?.count ?? 0) + 1)
  }

  // And said, where VoiceOver would not hear it from what changed.
  func say(_ words: String) {
    root.said = Said(words: words, count: (root.said?.count ?? 0) + 1)
  }

  // A band stands in place of the one showing, for six seconds. A landing line's time runs once it is drawn (`seen`).
  func show(_ band: Band) {
    guard root === self else { return root.show(band) }
    letBandGo()
    stackBand = band
    if case .landed = band { return }
    timeBand()
  }

  // The band's time: it leaves once its time is over.
  func timeBand() {
    bandTime?.cancel()
    bandTime = Task { [weak self, wait] in
      guard (try? await wait(Self.bandLasts)) != nil, !Task.isCancelled else { return }
      self?.endBand()
    }
  }

  // The band leaves: its time is over, the person sent it away, or the screen took it, and a line waiting takes its place.
  func endBand() {
    guard root === self else { return root.endBand() }
    letBandGo()
    offerLanding()
  }

  // The band leaves, as a newer one replaces it or the app leaves the front.
  func letBandGo() {
    bandTime?.cancel()
    stackBand = nil
  }

  // The phone keeps what is being written of any step on the stack and to Coach.
  func keepWriting() {
    for editor in rooms.flatMap(\.openEditors) { editor.keep() }
    root.coach?.keepChats()
  }

  // The app goes to the background or the account changes: what is being written is kept, and the band goes.
  func flush() {
    keepWriting()
    root.letBandGo()
  }

  // An account change is under way: the room keeps nothing in memory of the account before, and the phone's rows saying
  // it made a roadmap go while the account's replica is still the active one, so each roadmap shows only once it is read
  // again.
  func forgetAccount() {
    landed.forget()
    folders.forgetAccount()
    _ = write(ForgetMade(), as: "forgetMade")
  }

  // The engine keeps nothing more of an act once it is written.
  func forget(_ gesture: String) {
    do { try runner.release(gesture) }
    catch { report(error, write: "release") }
  }

  // Every failed write reports under the room's one operation, with the write it was.
  func report(_ error: any Error, write name: String) {
    guard !SyncEngine.reported(error) else { return }
    telemetry.failure("roadmap_write", kind: (error as? CommitFailure)?.kind == .storeFailure ? "storage" : "unexpected", properties: ["write": name])
  }
}

extension TextSpec {
  // As much of a typed text as the domain takes, so a field stops at its limit.
  func holding(_ typed: String) -> String {
    var held = String(typed.prefix(max))
    while measure(held) > max { held.removeLast() }
    return held
  }
}

extension RoadmapRefusal {
  // A roadmap at its cap, the one limit a write meets that the room words.
  var isFull: Bool {
    guard case .full = self else { return false }
    return true
  }

  // The refusal's kind as an event carries it, in the web's words.
  var label: String {
    switch self {
    case .invalid: "invalid"
    case .gone: "gone"
    case .taken: "taken"
    case .tooLarge: "tooLarge"
    case .full: "full"
    case .roadmapGone: "roadmapGone"
    case .unreachable: "unreachable"
    case .notARoot: "notARoot"
    case .stepOpensARoadmap: "stepOpensARoadmap"
    case .depthLimit: "depthLimit"
    case .other: "other"
    }
  }
}

// One observation of the notification center on the main queue, which ends as its holder lets it go.
nonisolated final class NotificationWatch {
  let token: any NSObjectProtocol

  init(_ name: Notification.Name, _ heard: @escaping @MainActor () -> Void) {
    token = NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in MainActor.assumeIsolated(heard) }
  }

  deinit { NotificationCenter.default.removeObserver(token) }
}

extension RoadmapModel: GraphRoom {}

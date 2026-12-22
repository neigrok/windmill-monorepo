import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncStore

// The Roadmap room's model reads the engine's views of the person's roadmaps through the domain and writes the domain's
// acts through roadmap's runner. What an act may do and what it refuses are the domain's and the kit's.
@Observable @MainActor
final class RoadmapModel {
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

  // A step as the room shows it wherever it stands, on its Board row, on its own page and on a row of another step's
  // page: the domain's step and card, the kind that names its colour, and what the room offers on it.
  struct Row: Identifiable {
    let step: RoadmapDomain.Step
    let card: BoardRead.Card
    // The kind that owns the step's hue in the roadmap's legend; none where no kind wears it.
    let kind: Kind?
    // Complete is offered on an Up next step and Reset on a Done one, where the domain writes its mark: not on a step
    // that opens a roadmap, whether that roadmap stands or is gone.
    let completes: Bool
    let resets: Bool
    // Delete is offered on every step but the one the roadmap keeps.
    let deletes: Bool
    // The roadmap the step opens, or the subtree it owns, as the room shows it; none for an ordinary step.
    let opening: Opened?

    var id: String { step.id }
  }

  // One of the Board's groups that holds a step, with its rows in the domain's order, and how many steps it counts.
  struct Group: Identifiable {
    let id: BoardRead.Column.Name
    let rows: [Row]
    let count: Int

    init(id: BoardRead.Column.Name, rows: [Row], count: Int? = nil) {
      self.id = id
      self.rows = rows
      self.count = count ?? rows.count
    }
  }

  // A step on its own page: its row, the rows of the steps it requires and of the steps it opens, each in the
  // roadmap's order, and the person's workspace of it.
  struct OpenStep {
    let row: Row
    let requires: [Row]
    let opens: [Row]
    // How many steps Reset returns to Locked, where the room offers Reset: the domain's `EffectsRead.relocks`.
    let relocks: Int
    let workspace: StepWorkspace
  }

  // The room's two views of the open roadmap.
  enum Lens: String, CaseIterable {
    case board, graph
  }

  // A screen on the room's stack over the Board: All Roadmaps; every step of one of the Board's groups, Locked's or
  // Done's; a step's page with what opened it as its event names it, a Board row, the web's card, a row of another step's
  // page, the Graph's capsule of the selected step, a row of Activity, or the line the foot tells once; a step's note over
  // its page; a step's History; the list a roadmap is attached to a step from; or the roadmap a step opens, gone into
  // through that step by a Board row's swipe, the step page's Roadmap row or its foot's button.
  enum Visit: Hashable {
    enum Door: String {
      case card, step, graph, activity, link, swipe, foot, band
    }

    case roadmaps
    case group(BoardRead.Column.Name)
    case step(String, by: Door)
    case note(of: String)
    case history(of: String)
    case attach(to: String)
    case roadmap(String, through: String, by: Door)

    // The step whose page, note, History or attach list the screen is.
    var step: String? {
      switch self {
      case .roadmaps, .group, .roadmap: nil
      case .step(let step, _), .note(let step), .history(let step), .attach(let step): step
      }
    }

    // The roadmap the screen has gone into.
    var roadmap: String? {
      guard case .roadmap(let roadmap, _, _) = self else { return nil }
      return roadmap
    }

    // Whether the screen still has what it shows in the roadmap the room has open: a group's list a step in it, a step's
    // screens their step, and a roadmap gone into the step gone through, while it still leads into it.
    func stands(in open: OpenRoadmap) -> Bool {
      switch self {
      case .roadmaps: true
      case .group(let group): open.groups.contains { $0.id == group }
      case .step(let step, _), .note(let step), .history(let step), .attach(let step): open.step(step) != nil
      case .roadmap(let roadmap, let step, _): open.step(step)?.opening.map { $0.leads && $0.tree.utf8.elementsEqual(roadmap.utf8) } == true
      }
    }
  }

  // The tree scope of each roadmap the room reads, as the domain read it, beside its views' records it was read from. A
  // read whose records are the same, as after a change of marks alone, reads the roadmap again over that scope, so it
  // decodes, sorts and indexes none of its steps, links or kinds; any other read decodes again only the records that
  // changed.
  struct TreeScopes {
    private var held: [ID<RoadmapEntry>: (records: [RecordsView.Snapshot], scope: RoadmapTree.TreeScope)] = [:]

    // The tree scope of `id` that its views hold as `records`.
    mutating func scope(of id: ID<RoadmapEntry>, in records: [RecordsView.Snapshot]) throws -> RoadmapTree.TreeScope {
      if let kept = held[id], kept.records == records { return kept.scope }
      let scope = try RoadmapTree.TreeScope(records.flatMap(\.records), over: held[id]?.scope)
      held[id] = (records, scope)
      return scope
    }

    // The roadmaps the room no longer reads go.
    mutating func keep(_ read: Set<ID<RoadmapEntry>>) {
      held = held.filter { read.contains($0.key) }
    }
  }

  // The roadmap the room has open: its row in the person's list, its records as the domain reads them, and its Board.
  struct OpenRoadmap {
    let id: ID<RoadmapEntry>
    let listed: ListedRoadmap
    let tree: RoadmapTree
    let graph: FollowGraph
    let board: BoardRead
    // Every step by its id: the one row its Board group, its own page and a row of another step's page all show.
    let rows: [[UInt8]: Row]
    // Up next first; a group with no step is left out.
    let groups: [Group]
    // The person's workspace of each step that has one.
    let workspaces: [ID<RoadmapStep>: StepWorkspace]
    // Its kinds as the room shows them, wherever a kind is listed, chosen or filtered by.
    let legend: RoadmapLegend
    // Its guide and the guides of the roadmaps above it, as the domain reads them.
    let guides: [Guide]
    // The person owns it: a reader's cover offers no act on it and holds no mark of theirs.
    let owned: Bool

    // Nil for a roadmap that does not stand or is not read yet. A roadmap the person does not own, on a reader's cover,
    // offers no Complete, Reset or Delete on any step.
    init?(_ listed: ListedRoadmap, in account: RoadmapAccount, workspaces: [ID<RoadmapStep>: StepWorkspace] = [:], owned: Bool = true) {
      guard let graph = account.graph(listed.id) else { return nil }
      let (tree, board, legend) = (graph.tree, BoardRead(graph), RoadmapLegend(graph.tree))
      let openings = Dictionary(account.openings(of: listed.id).map { (Array($0.opening.node.utf8), $0) }) { first, _ in first }
      let owners = Dictionary(legend.entries.compactMap { (entry: RoadmapLegend.Entry) -> ([UInt8], Kind)? in
        entry.kind.map { (Array(entry.hue.utf8), $0) }
      }) { first, _ in first }
      let kept = EffectsRead(graph, ids: [String]()).kept
      // The names two or more of the person's roadmaps carry, which a pill says with the roadmap a subtree stands in.
      let named = openings.isEmpty ? [:] : Dictionary(account.openable(from: listed.id).map { ($0.title ?? "", 1) }, uniquingKeysWith: +)
      let shared = Set(named.filter { $0.value > 1 }.keys)
      let rows = Dictionary(board.cards.compactMap { (card: BoardRead.Card) -> ([UInt8], Row)? in
        guard let held = tree.step(card.id) else { return nil }
        let read = openings[Array(card.id.utf8)]
        let opening = read.map { Opened($0, in: account, of: held, shared: shared) }
        let marks = EffectsRead(graph, ids: [card.id]).marks == true
        return (Array(card.id.utf8), Row(
          step: held, card: card, kind: owners[Array(held.color.utf8)],
          completes: owned && card.column == .upNext && marks, resets: owned && card.column == .done && marks,
          deletes: owned && (kept.map { !$0.utf8.elementsEqual(card.id.utf8) } ?? true), opening: opening))
      }) { first, _ in first }
      id = ID(RecordID(listed.id))
      self.listed = listed
      self.tree = tree
      self.graph = graph
      self.board = board
      self.rows = rows
      self.workspaces = workspaces
      self.legend = legend
      guides = account.guides(listed.id)
      self.owned = owned
      groups = [BoardRead.Column.Name.upNext, .locked, .done].compactMap { (name: BoardRead.Column.Name) -> Group? in
        let held = (board.columns.first { $0.name == name }?.ids ?? []).compactMap { (step: String) -> Row? in rows[Array(step.utf8)] }
        return held.isEmpty ? nil : Group(id: name, rows: held)
      }
    }

    var everyStepDone: Bool { board.overall.total > 0 && board.overall.done == board.overall.total }

    // Each step that opens a roadmap, with the line the Graph draws under its caption, empty where it draws none (04.6).
    var graphLines: [String: String] {
      Dictionary(rows.values.compactMap { (row: Row) -> (String, String)? in row.opening.map { (row.id, $0.line ?? "") } }) { first, _ in first }
    }

    // The Up next steps in the Board's order, Roadmap Order: what the Graph's *Next* leads with and lists.
    var upNext: [Row] { groups.first { $0.id == .upNext }?.rows ?? [] }

    func step(_ id: String) -> Row? { rows[Array(id.utf8)] }

    // What a delete of these steps, a Reset of one or a draft's links of one would do, as the domain reads it.
    func effects(of steps: some Sequence<String>, links: EffectsRead.Links? = nil) -> EffectsRead { EffectsRead(graph, ids: Array(steps), links: links) }

    // The owner's Done mark on a step its opening sets aside, until it is detached: the steps it alone would open, which
    // stand Locked meanwhile, as the domain reads it; none on a reader's cover or where the step holds no such mark.
    func setAside(of row: Row) -> [String]? { owned ? effects(of: [row.id]).setAside : nil }

    // A step's page; none for a step the roadmap does not hold.
    func page(of step: String) -> OpenStep? {
      guard let row = self.step(step) else { return nil }
      let read = effects(of: [step])
      return OpenStep(row: row, requires: graph.followed(step).compactMap { (followed: Followed) -> Row? in self.step(followed.id) },
                      opens: read.follow.compactMap { (follower: String) -> Row? in self.step(follower) },
                      relocks: row.resets ? read.relocks.count : 0, workspace: workspaces[ID(RecordID(step))] ?? StepWorkspace())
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
  // long-press menu, the step's page, or the form that edits the step.
  enum Door: String {
    case ring, swipe, menu, page, form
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
  }

  // Where a gesture on a roadmap is made, as its event names it: the title menu, Roadmap Details, All Roadmaps, the room
  // that holds no roadmap, or a Coach proposal's Review.
  enum Place: String {
    case menu, details, list, empty, card
  }

  // What the room's foot tells for six seconds, in place of what stands there: a change of the person's that met one made
  // elsewhere, told once (F.10), a write refused at a limit that no control of the screen can say on itself, and a paste
  // that read nothing.
  enum Band: Equatable {
    case landed(Landed.Line)
    case refused(Limit)
    // Paste Steps found no text to read back on the clipboard, or the system was not allowed to hand it over.
    case noText
    case pasteRefused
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
  // A step that goes while its page, its note or its History is open, deleted here or by another device, takes the stack
  // back to the Board, and so does a group's list left with no step, or the last roadmap going while All Roadmaps is
  // open. The form and Roadmap Details follow the copy: once their roadmap is not the open one, or the step the form edits
  // is gone, one holding the person's words stays on what it last read and one holding none closes. A selected step that
  // is gone is selected no longer. A note open on its screen follows what the phone's copy now holds of it, and the
  // Board's reading what the room shows.
  private(set) var phase = Phase.unread {
    didSet {
      draft?.follow()
      details?.follow()
      if let share = root.share, share.room === self {
        if share.gone { root.share = nil } else { share.follow() }
      }
      if let selected, shown?.step(selected) == nil { self.selected = nil }
      note?.follow()
      if let shown { reading.read(shown, shown: view(of: shown)) }
      if !removedKinds.isEmpty { removedKinds = removedKinds.filter { shown?.legend.entry($0) != nil } }
      activities = [:]
      completions = nil
      guard !path.isEmpty else { return }
      if case .open(let open) = phase, path.allSatisfy({ $0.stands(in: open) }) { return }
      path = []
    }
  }
  // The screens open over the Board, the one on screen last. A screen pushed is told once: All Roadmaps, a group's list, a
  // step's page with the group its step stands in, a step's note, which opens on a draft, and a step's History with what
  // its read came to. A note's screen that leaves the stack, by Done, by Back or with its step, saves its draft.
  var path: [Visit] = [] {
    didSet {
      if let inside, !path.contains(where: { $0.roadmap != nil }) { cameBack(from: inside) }
      if let note, !path.contains(.note(of: note.step.description)) {
        note.save()
        self.note = nil
      }
      guard path.count > oldValue.count, let pushed = path.last else { return }
      switch pushed {
      case .roadmap(let tree, let step, let door): wentIn(tree, through: step, by: door)
      case .attach: telemetry.event("roadmap_tree_attach", properties: ["step": "open", "door": "page"])
      case .roadmaps: telemetry.event("roadmap_sheet", properties: ["step": "open"])
      case .group(let group): telemetry.event("roadmap_board_group", properties: ["column": group.rawValue])
      case .step(let step, let door):
        guard case .open(let open) = phase, let row = open.step(step) else { return }
        telemetry.event("roadmap_board_step_open", properties: ["surface": "document", "column": row.card.column.rawValue, "door": door.rawValue])
      case .note(let step):
        guard case .open(let open) = phase, open.step(step) != nil else { return }
        note = StepNoteDraft(of: ID(RecordID(step)), in: open.id, room: self)
        telemetry.event("roadmap_board_step_action", properties: ["surface": "document", "action": "editNote"])
      case .history(let step):
        guard let shown, pushed.stands(in: shown) else { return }
        activityOpened(of: step)
      }
    }
  }
  // The person's own roadmaps, the most recent first.
  private(set) var roadmaps: [ListedRoadmap] = []
  // The band every screen on the stack stands on: one for the stack, kept by the root's room, which a roadmap gone into
  // shows and ends as its own.
  var band: Band? { root.stackBand }
  private(set) var stackBand: Band?
  // The last act the hand felt: one for the stack too.
  private(set) var felt: Felt?
  // The delete question standing where it was asked.
  var question: Question?
  // The control that refused a gesture at a limit, while its words stand over it.
  var refusing: Refusing?
  // The view the bar's button chose of the open roadmap: its own on this phone, the Board until it is switched (the
  // web's `ViewPrefs`). The Board's reading follows the view the room then shows.
  private(set) var lens = Lens.board {
    didSet { if let shown { reading.read(shown, shown: view(of: shown)) } }
  }
  // The step selected on the Graph, which leads its captions.
  private(set) var selected: String? {
    didSet { graph.attend(to: selected) }
  }
  // The New Roadmap sheet stands open on its draft.
  var newRoadmap: NewRoadmapDraft?
  // Paste Steps' sheet stands open on the steps it read back.
  var pasting: PastedSteps?
  // The draft the step form stands open on, New Step's or Edit's.
  var draft: StepDraft? {
    didSet {
      // The words went, saved or let go: a link that waited on them is followed.
      if draft == nil, oldValue != nil { root.links?.followPending(in: root) }
    }
  }
  // The draft the note's screen stands open on.
  private(set) var note: StepNoteDraft?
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
  // The Kinds sheet stands open over the step form, whose roadmap's kinds it changes.
  var kinds: KindsSheet?
  // The kinds removed that the phone's copy is still read with: the list lets a row go as its delete is written, as the
  // system's edit mode asks, and the copy follows a moment later. A read without the kind ends it.
  var removedKinds: Set<RoadmapLegend.Subject> = []
  // What the root's room tells once of a change that met one made elsewhere, and keeps of what could not land
  // (`Landing/`).
  let landed = Landed()
  // The room stands before the person, on screen in an app in the foreground with no sheet of the shell's over it: only
  // then is a line offered to the band.
  var faces = false {
    didSet { if faces { offerLanding() } }
  }
  // Every roadmap the phone holds as the domain last read them together, which says what opens what. A screen that counts
  // from it, as a delete question counts the steps elsewhere that open what goes, draws again once it is read again.
  var account = RoadmapAccount([])
  // The engine's binding the root's room last read the phone's copy under. Every room on its stack plans its writes from
  // that read, so each runs under it: one a sign-in or a sign-out overtook writes nothing (`ReplicaChanged`).
  @ObservationIgnored var seat: ActiveBinding?
  // Each listed roadmap's tree scope as the domain last read it, which a change of marks alone reads the roadmap over.
  @ObservationIgnored var treeScopes = TreeScopes()
  // A roadmap the room opens once its list holds it, and what landing on it does: one the room made, which opens; a fork's
  // copy, which opens and closes the cover that forked it; and the person's own roadmap a link named, at the root it stands in, which opens on the step the link names (Roadmap on iOS §4).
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
    case newRoadmap, share, setAside, cover, coach, review
    case aiAsk(RoadmapCoach.AskPlace)
    case paste(RoadmapModel), stepForm(RoadmapModel), kinds(RoadmapModel), details(RoadmapModel), exporter(RoadmapModel)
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
  // Each of the person's roadmaps' overlay records as the last read held them, which a roadmap gone into reads its
  // workspace from.
  @ObservationIgnored var overlays: [ID<RoadmapEntry>: [Record]] = [:]
  // The room of the roadmap gone into from this one, while its visit stands on this room's stack, and the room this one
  // was gone into from.
  var inside: RoadmapModel?
  @ObservationIgnored weak var outside: RoadmapModel?
  // The roadmaps still to go into, one under the other, on the way `bringUp` set to a Coach proposal's roadmap; none while
  // the room is not on its way to one.
  @ObservationIgnored var bringing: [String]?
  // The observation now live; one begun later ends the one before it.
  @ObservationIgnored var watch = 0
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
    self.graph = graph ?? RoadmapGraph(telemetry: telemetry)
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

  // Whether a foot draws the band: not while the screen's foot is away, and on the room's own screens not while the room
  // raises a sheet or a cover over them, where no one could see it; a foot in a sheet the room raised stands in front.
  func drawsBand(away: Bool, inSheet: Bool) -> Bool {
    !away && (inSheet || !root.raisesSheet)
  }

  // What the room raises over its screens: New Roadmap, Share, Set Aside, a shared roadmap's cover, the ask to turn Coach on,
  // Coach's conversation or review, and of any room on the stack Paste Steps, the step form, its Kinds, Roadmap Details or
  // the system's exporter.
  var raised: [Raised] {
    var raised: [Raised] = []
    if let place = coach?.raisedAsk?.over { raised.append(.aiAsk(place)) }
    if newRoadmap != nil { raised.append(.newRoadmap) }
    if share != nil { raised.append(.share) }
    if landed.listOpen { raised.append(.setAside) }
    if links?.cover != nil { raised.append(.cover) }
    if coach?.sheet == true { raised.append(.coach) }
    if coach?.reviewing != nil { raised.append(.review) }
    for room in rooms {
      if room.pasting != nil { raised.append(.paste(room)) }
      if room.draft != nil { raised.append(.stepForm(room)) }
      if room.kinds != nil { raised.append(.kinds(room)) }
      if room.details != nil { raised.append(.details(room)) }
      if room.exporting != nil { raised.append(.exporter(room)) }
    }
    return raised
  }

  var raisesSheet: Bool { !raised.isEmpty }

  // A sheet the room raised holds the person's words: the step form's changes, or a guide being written in Roadmap Details.
  var holdsWords: Bool {
    raised.contains { sheet in
      switch sheet {
      case .stepForm(let room): room.draft?.isChanged == true
      case .details(let room): room.details?.holdsWords == true
      case .newRoadmap, .share, .setAside, .cover, .aiAsk, .coach, .review, .paste, .kinds, .exporter: false
      }
    }
  }

  // A link followed (Roadmap on iOS §4): what the room raised goes as its own Cancel or Close sends it away, an ask to turn
  // Coach on unanswered and a delete question with it, so the step form or a guide holding the person's words asks before it
  // lets them go and stays until they answer. The cover is the link's to close or keep.
  func sendSheetsAway() {
    for room in rooms { room.answer(delete: false) }
    for sheet in raised {
      switch sheet {
      case .newRoadmap: newRoadmap?.cancel()
      case .share: share = nil
      case .setAside: landed.listOpen = false
      case .cover: break
      case .aiAsk(let place): coach?.withdrawAsk(over: place)
      case .coach: coach?.sheet = false
      case .review: coach?.closeReview()
      case .paste(let room): room.pasting?.cancel()
      case .stepForm(let room): room.draft?.cancel()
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

  // The room came to the front.
  func roomOpened() {
    telemetry.event("roadmap_room_opened")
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
    if root === self, let coach {
      // Coach's records are read with the room's, so a conversation shows what the copy holds of it as it changes.
      for type in [CoachThread.type, CoachMessage.type, CoachProposal.type, CoachWriteFate.type] { _ = try? snapshot(CoachThread.scope, type) }
      coach.revision += 1
      coach.reviewAgain()
    }
    inside?.observe()
    root.goOnBringing()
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
    guard let list = try snapshot(RoadmapEntry.scope, RoadmapEntry.type) else { return }
    let made = try runner.read(RoadmapEntry.scope) { try $0.devices(prefix: "made:") }
    var trees: [RoadmapTree] = []
    var overlays: [ID<RoadmapEntry>: [Record]] = [:]
    var scopes: Set<ScopeRef> = [RoadmapEntry.scope]
    var loaded = true
    for listed in list.records {
      let id = ID<RoadmapEntry>(listed.id)
      scopes.formUnion([id.tree, id.overlay])
      let tree = try Self.treeTypes.compactMap { try snapshot(id.tree, $0) }
      let overlay = try Self.overlayTypes.compactMap { try snapshot(id.overlay, $0) }
      loaded = loaded && tree.count == Self.treeTypes.count && overlay.count == Self.overlayTypes.count
      guard loaded else { continue }
      overlays[id] = overlay.flatMap(\.records)
      trees.append(try RoadmapTree(id: id, listed: listed, scope: treeScopes.scope(of: id, in: tree), overlay: overlays[id],
                                   read: list.firstPullComplete && (tree + overlay).allSatisfy(\.firstPullComplete), made: made[id.made] != nil))
    }
    views = views.filter { scopes.contains($0.key.scope) }
    guard loaded else { return }
    self.overlays = overlays
    treeScopes.keep(Set(overlays.keys))
    account = RoadmapAccount(trees)
    seat = reading
    // A roadmap whose tree holds no meta names nothing: one deleted elsewhere reads so while its delete reaches the phone
    // scope by scope, its tree ended before the list lets it go, and the copy read before keeps its names for Set Aside.
    landed.remembered.merge(trees.filter { $0.meta != nil }.map { ($0.id, $0) }) { _, read in read }
    let listed = roadmaps
    roadmaps = account.list()
    // §6 The landing note of a roadmap gone from the person's list goes whole, so a roadmap that never opens again keeps
    // no name of its steps on the phone.
    for gone in listed where !roadmaps.contains(where: { $0.id.utf8.elementsEqual(gone.id.utf8) }) {
      _ = write(ClearLanding(tree: ID(RecordID(gone.id))), as: "clearLanding")
    }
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
    let workspaces = try StepWorkspace.read(overlays[ID(RecordID(listed.id))] ?? [])
    guard let open = OpenRoadmap(listed, in: account, workspaces: workspaces) else {
      phase = .unread
      return
    }
    if !listed.id.utf8.elementsEqual(last.utf8) { phone.set(listed.id, forKey: Self.lastOpen) }
    present(open, in: (phone.dictionary(forKey: Self.lastLens)?[listed.id] as? String).flatMap { Lens(rawValue: $0) } ?? .board)
    guard let arrival, arrival.tree.utf8.elementsEqual(listed.id.utf8) else { return }

    self.arrival = nil
    land(arrival, on: open)
  }

  // The roadmap the room waited for is the one it shows: a fork's copy closes the cover that forked it, and a link to the person's own roadmap pushes the page of the step it names where the roadmap holds that
  // step, its Board staying where it holds none or the link named a subtree's.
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
    (account, roadmaps, overlays) = (outside.account, outside.roadmaps, outside.overlays)
    guard let listed = account.listing(tree),
          let open = OpenRoadmap(listed, in: account, workspaces: try StepWorkspace.read(overlays[ID(RecordID(tree))] ?? [])) else {
      phase = .unread
      return
    }
    present(open, in: (phone.dictionary(forKey: Self.lastLens)?[tree] as? String).flatMap { Lens(rawValue: $0) } ?? .board)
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
    if !again { viewOpened(open) }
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

  // What the door tells of a write, whoever asked for it: a refusal by its kind, said in the band where it is a limit,
  // and a commit that failed, which is reported and shows nothing, since the phone's copy stands as it was. A write a
  // sign-in or a sign-out overtook is no failure: it wrote nothing, the engine tells its refused commit, and the room
  // shows nothing of it.
  func told<Result>(as name: String, _ run: () throws -> Written<Result>) -> Written<Result> {
    guard owns else { return .unchanged }
    do {
      let written = try run()
      if case .refused(let refusal) = written {
        telemetry.event("roadmap_write_refused", properties: ["write": name, "refusal": refusal.label])
        if case .full = refusal { show(.refused(.full)) }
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
  // (F.5), and the steps it brings up next then climb onto the card. The step's page tells its acts as the web's step page
  // does.
  func complete(_ row: Row, by door: Door) {
    guard let open = shown else { return }
    let stood = door == .page ? nil : reading.shown(in: open).groups
    guard write(MarkStep.complete(tree: open.id, step: ID(RecordID(row.id))), as: "mark").committed != nil else { return }

    feel(.success)
    guard let stood else { return telemetry.event("roadmap_board_step_action", properties: ["surface": "document", "action": "complete"]) }
    telemetry.event("roadmap_board_complete", properties: ["door": door.rawValue])
    reading.settling.completed(row.id, among: stood, unlocks: open.graph.unlocks(row.id))
  }

  // A second tap on the ring of a step completed a moment before takes its mark back (F.6). The first half second takes
  // none, so a double tap completes once.
  func takeBack(_ row: Row) {
    guard let open = shown, reading.settling.takesBack(row.id) else { return }
    guard write(MarkStep.reset(tree: open.id, step: ID(RecordID(row.id))), as: "mark").committed != nil else { return }

    reading.settling.tookBack(row.id)
    feel(.impact)
    telemetry.event("roadmap_board_step_action", properties: ["surface": "board", "action": "reset"])
  }

  // Reset, on a Done step's page or its row in Done's list: the mark comes off and nothing is asked.
  func reset(_ row: Row, by door: Door) {
    guard let open = shown else { return }
    guard write(MarkStep.reset(tree: open.id, step: ID(RecordID(row.id))), as: "mark").committed != nil else { return }

    feel(.impact)
    telemetry.event("roadmap_board_step_action", properties: ["surface": door == .page ? "document" : "board", "action": "reset"])
  }

  // New Step, at the Board's foot, on a roadmap with no step and on a Find that matched nothing, and Add Next Step in a Board
  // row's long-press menu raise the form on a new draft, whose step takes its id now, named as Find's words where Find asked
  // and following the step whose menu asked. A roadmap already at the steps the rule book's registry lets it hold refuses
  // where the gesture is made, and no form opens (F.28).
  func newStep(from door: StepDraft.Door, named typed: String = "", after step: String? = nil) {
    guard let open = shown, takesSteps(at: door == .find ? .foundStep : .newStep) else { return }
    let made = StepDraft(new: runner.mint(RoadmapStep.self, in: open.id.tree), after: step, of: open.id, by: door, in: self)
    if !typed.isEmpty { made.name = typed }
    draft = made
    telemetry.event("roadmap_board_create", properties: ["step": "open", "door": door.rawValue, "view": view(of: open).rawValue])
  }

  // Whether the open roadmap still takes a step: at its cap the control that asked says so over itself. A read of how many it
  // holds that fails takes none either, and reports as the room's failed reads do.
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

  // Edit, in a step page's bar or a Board row's long-press menu, raises the form over the screen on a draft of the step.
  func edit(_ step: OpenStep, from door: StepDraft.Door = .page) {
    guard case .open(let open) = phase else { return }
    draft = StepDraft(editing: step, of: open.id, by: door, in: self)
    telemetry.event("roadmap_step_edit", properties: ["step": "open", "door": door.rawValue])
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

  // New Roadmap, on All Roadmaps and in the room that holds no roadmap, opens the one sheet that names it, on a new draft.
  func nameRoadmap(from place: Place) {
    newRoadmap = NewRoadmapDraft(in: self)
    telemetry.event("roadmap_sheet", properties: ["step": "new", "door": place.rawValue])
  }

  // A name as the web's room takes one before the domain reads it (`NewTreeBirth.plant`, `ReplicaSession.renameTree`):
  // without the kit's whitespace around it, which is ECMAScript's.
  static func name(typed: String) -> String { TextSpec.trimmed(typed) }

  // The name committed in Roadmap Details: the open roadmap's name as the domain takes it. A name of blanks alone is
  // written as no name, and the roadmap then reads as one without a title.
  func rename(to typed: String) {
    guard let open = shown, write(WriteRoadmap(tree: open.id, title: Self.name(typed: typed)), as: "title").committed != nil else { return }
    telemetry.event("roadmap_sheet", properties: ["step": "rename"])
  }

  // An act the room shows where it stands is felt.
  func feel(_ touch: Felt.Touch) {
    root.felt = Felt(touch: touch, count: (root.felt?.count ?? 0) + 1)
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

  // The app leaves the front or the account changes: a note open on the screen of any room on the stack is saved as it
  // stands, the deepest first, and the band goes.
  func flush() {
    for room in rooms.reversed() { room.note?.save() }
    root.letBandGo()
  }

  // An account change is under way: the room keeps nothing in memory of the account before, and the phone's rows saying
  // it made a roadmap go while the account's replica is still the active one, so each roadmap shows only once it is read
  // again.
  func forgetAccount() {
    landed.forget()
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

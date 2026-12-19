import Foundation
import UIKit
import Observation
import Agent
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import WindmillPlatform

// Roadmap Coach in the iPhone's room (roadmap-ios.md §8; Roadmap · iOS section 11): the composer, a turn running on the
// Coach engine, the direct writes it makes with their receipts and Undo, the conversation the sheet shows, History, and what
// the AI service lets this phone ask. One composer is in the room at a time: at the foot of the Board, the Graph and a step's
// page, at the foot of the New step form, where Coach fills the form's draft (05.9 to 05.15), or at the sheet's foot while
// a conversation is open.
@Observable @MainActor final class RoadmapCoach: RoadmapTurnHost.Listener {
  // What a conversation is about: one roadmap, one step of it, or every roadmap of the person's (no roadmap); and whether
  // Coach may write there, which it does in a roadmap of the person's own alone. The sheet's subtitle, the context, the
  // profile's tools and the tool host's scope all read this one value.
  struct About: Equatable {
    let treeId: String?
    let step: String?
    let stepLabel: String?
    let writes: Bool
  }

  // Where a person opened Coach, as `roadmap_coach_opened` names it: the foot of the Board or the Graph, a step's page,
  // Ask Coach on a Board row, the sheet, or the New step form.
  enum Entry: String {
    case foot, step, row, sheet, form
  }

  // The presenters an ask to turn Coach on may stand over, one at a time: the room, the New step form, and Coach's sheet.
  enum AskPlace {
    case room, form, sheet
  }

  // What the composer holds where it stands: its words and photo, what they ask about, the conversation they go on with,
  // whether its sheet stands, and the notice in its band slot. The New step form's composer holds its own while the form
  // stands, and the room's comes back as the form closes.
  struct Composing {
    var field = ""
    var picture: CoachPictureRow?
    var about: About?
    var thread: ID<CoachThread>?
    var sheet = false
    var notice: Notice?
  }

  // What the AI service lets this phone ask, said in the band slot above the composer (11.19a to 11.21), each in the board's
  // words; the states no board draws in gym Coach's.
  enum Notice: Equatable {
    case offline
    case allowanceUsed(signedIn: Bool, renews: Instant?)
    // An allowance that refused a request with something of it left: earlier requests hold the rest until their cost is
    // confirmed, or the request needs more than is left.
    case allowanceHeld(signedIn: Bool)
    case allowanceShort(signedIn: Bool)
    case capacityUsed
    case busy
    case signIn
    case update
    case switchedOff
    case didNotAnswer
    // A file the phone could not read as a photo, the person's to choose again.
    case photo
    // A photo the library, the file or the camera could not hand over.
    case photoUnloaded

    // Engine §7's state of a refusal, from the code it came with and the allowance beside it: the day a spent allowance
    // renews, where it names one.
    init(code: String?, allowance: AiAllowance?, signedIn: Bool) {
      switch Access.forFailure(AiFailure(source: .text, code: code)) {
      case .allowanceUsed:
        switch allowance?.shortfall {
        case .held: self = .allowanceHeld(signedIn: signedIn)
        case .tooLarge: self = .allowanceShort(signedIn: signedIn)
        case .spent, nil:
          let renews = code.flatMap { allowance?.liftsAtMs(refused: $0) }.map(Instant.init(ms:))
          self = .allowanceUsed(signedIn: signedIn, renews: renews)
        }
      case .capacityUsed: self = .capacityUsed
      case .busy: self = .busy
      case .signIn: self = .signIn
      case .update: self = .update
      case .switchedOff: self = .switchedOff
      case .offline: self = .offline
      case .didNotAnswer: self = .didNotAnswer
      }
    }

    // What the band says: the board's words, and gym Coach's for an allowance held or short, which no board draws.
    var words: String {
      switch self {
      case .offline: String(localized: "Asking needs a connection.")
      case .allowanceUsed(let signedIn, let renews):
        if !signedIn { String(localized: "You have used all of your AI allowance. Sign in to continue.") }
        else if let renews {
          String(localized: "You have used all of your AI allowance. It renews on \(Date(timeIntervalSince1970: Double(renews.ms) / 1_000).formatted(.app().day().month(.wide))).",
                 comment: "Coach's notice when the allowance is spent, signed in: the day it renews")
        } else { String(localized: "You have used all of your AI allowance.") }
      case .allowanceHeld(let signedIn):
        Self.continued(String(localized: "Your earlier AI requests hold the rest of your AI allowance until their cost is confirmed, at most 10 minutes after each began."),
                       signedIn: signedIn)
      case .allowanceShort(let signedIn):
        Self.continued(String(localized: "This request needs more AI capacity than your remaining allowance."), signedIn: signedIn)
      case .capacityUsed: String(localized: "Coach’s shared free AI capacity is unavailable for today. Signing in does not bypass this limit.")
      case .busy: String(localized: "You can ask again later.")
      case .signIn: String(localized: "This phone is linked to an account. Sign in to ask Coach.")
      case .update: String(localized: "This version can’t ask Coach any more. Update Windmill to continue.")
      case .switchedOff: String(localized: "This Windmill does not have Coach. You can still read your roadmap.")
      case .didNotAnswer: String(localized: "Coach didn’t answer. Try again in a moment.")
      case .photo: String(localized: "Choose a supported photo.")
      case .photoUnloaded: String(localized: "This photo couldn’t be loaded. Try again.", comment: "Coach's notice when the library, a file or the camera could not hand over a photo")
      }
    }

    // A refusal of the allowance said signed out goes on to say how to continue.
    static func continued(_ sentence: String, signedIn: Bool) -> String {
      signedIn ? sentence : "\(sentence) \(String(localized: "Sign in to continue."))"
    }

    var reason: String {
      switch self {
      case .offline: "offline"
      case .allowanceUsed, .allowanceHeld, .allowanceShort: "allowanceUsed"
      case .capacityUsed: "capacityUsed"
      case .busy: "busy"
      case .signIn: "signIn"
      case .update: "update"
      case .switchedOff: "switchedOff"
      case .didNotAnswer: "didNotAnswer"
      case .photo, .photoUnloaded: "photo"
      }
    }
  }

  // The review sheet (11.10), in the conversation's place: the proposal it reviews, the engine's binding it was read under,
  // which its Apply runs under, and why its opening or its last Apply wrote nothing (11.14b to 11.14d).
  struct Review: Equatable {
    let proposal: ID<CoachProposal>
    let seat: ActiveBinding?
    var refused: ProposalWords.Refused?
  }

  // What the card and the review read of one proposal: its record as the device shows it, its review where its changes fold
  // over the copy as it stands, its rows, from the review or else read from the record alone, and the steps it names that
  // were deleted since.
  struct Proposal {
    let record: CoachProposal
    let state: CoachProposalState
    let review: ProposalReview?
    let rows: [ProposalReview.Row]
    let deleted: [ProposalReview.Named]

    // What a decided card says, none while it is pending.
    var outcome: ProposalWords.Outcome? {
      switch state {
      case .pending: nil
      case .applied: record.undone ? .undone : .applied
      case .rejected: .rejected
      case .stale: .stale
      case .replaced: .replaced
      }
    }
  }

  // The turn this phone runs: its records, the line the field shows in its place, and whether it was asked from the New step
  // form.
  struct Running: Equatable {
    let turn: RoadmapDomain.OpenTurn.Turn
    var line: String
    var drafting = false
  }

  // Each turn's tool host while a write of it may still be undone: the writes the band offers the Undo of, and those whose
  // Undo the engine still settles. A host closes once neither holds a write and its turn has ended.
  struct Host {
    let tools: RoadmapToolHost
    var offered: [CoachWrite] = []
    var undoing: [CoachWrite] = []
  }

  // An Apply's Undo a server still settles: the proposal it takes back, the request the engine answers, the Undo's own act,
  // held until it has, and the changes the Apply made, which the band names where it took none back.
  struct UndoingApply {
    let proposal: ID<CoachProposal>
    let request: String
    let inverse: String
    let changes: Int
  }

  // The engine and its ports: the AI client keeps the failure a turn's last request ended in, with the allowance that came
  // beside it.
  struct Engine {
    let turn: Turn
    let client: WitnessedAiClient
    let host: RoadmapTurnHost
  }

  let runner: ActionRunner
  let engine: Engine
  let profile: CoachProfile
  let telemetry: any EventTelemetry
  // The seat a turn runs under now: the account signed in, or this phone's installation, which throws where the phone
  // cannot read its account; and the installation's credential taken, minted on first use, before a turn signed out asks.
  let seat: @MainActor () throws -> Agent.Seat
  let installation: @MainActor () async throws -> Void
  let online: @MainActor () -> Bool
  // Whether Coach is turned on: while it is not, nothing leaves the phone, the allowance and the installation included.
  let services: AiServicesModel
  let freshness: @MainActor () -> SyncFreshness
  weak var room: RoadmapModel?

  // The composer's words, the photo it holds (11.16b), where the person is writing them, and what they are about.
  var field = ""
  var picture: CoachPictureRow?
  var focused = false
  var about: About?
  // The conversation the sheet shows, none for a new one before its first question, and whether the sheet stands.
  var thread: ID<CoachThread>?
  var sheet = false
  var reviewing: Review?
  var running: Running?
  // The running answer's words as the engine hands them over, ahead of its record.
  var live: (message: ID<CoachMessage>, text: String)?
  var notice: Notice?
  // The ask to turn Coach on a send raised, over the place it came from, with the suggestion's words it sends, none for the field's.
  private(set) var raisedAsk: (ask: AiAsk, over: AskPlace, words: String?)?
  // How many times the room has read its records since Coach opened: what a screen of Coach's draws again by, since it
  // reads the copy through the runner.
  var revision = 0 {
    didSet { standingRead = nil }
  }
  // The standing roadmaps as the copy stood at the last revision, which every card and the review read, and each proposal read
  // at that revision with the holds it was read with, so a streamed word folds nothing again.
  @ObservationIgnored var standingRead: StandingRoadmaps?
  @ObservationIgnored var proposalsRead: [ID<CoachProposal>: (revision: Int, released: Bool, proposal: Proposal?)] = [:]
  // Each photo this phone keeps, decoded once, by its id.
  @ObservationIgnored var images: [String: UIImage] = [:]
  // The kinds of failure a read of Coach's records has reported, once each while the room lives.
  @ObservationIgnored var readFailures: Set<String> = []
  // The question a turn took from the field, and its photo, given back if the turn is withdrawn; and the form it was asked
  // from, none in the room.
  @ObservationIgnored var asked: (question: String, picture: CoachPictureRow?, about: About?, form: StepDraft?)?
  // The New step form the composer stands in, none in the room, and the room's composer, held while it does.
  private(set) var form: StepDraft?
  @ObservationIgnored var held: Composing?
  @ObservationIgnored var hosts: [ID<CoachMessage>: Host] = [:]
  @ObservationIgnored var undoingApplies: [UndoingApply] = []
  @ObservationIgnored var sweep: Task<Void, Never>?
  // While a turn this replica marked is read back, or the seat changes, Coach holds: a question waits in the field and
  // nothing is written. A seat change may be announced more than once before it finishes.
  @ObservationIgnored var recovering = false
  @ObservationIgnored var seatChanges = 0
  // The kinds of failure a settling Undo's read has reported, once each while the room lives.
  @ObservationIgnored var followFailures: Set<String> = []
  #if DEBUG && targetEnvironment(simulator)
  // The service a Debug launch plays (`-coach-play`), told of each Stop, since a round it holds runs until then.
  @ObservationIgnored var played: PlayedAiService?
  #endif

  init(runner: ActionRunner, engine: Engine, profile: CoachProfile, telemetry: any EventTelemetry, seat: @escaping @MainActor () throws -> Agent.Seat,
       installation: @escaping @MainActor () async throws -> Void, online: @escaping @MainActor () -> Bool, services: AiServicesModel,
       freshness: @escaping @MainActor () -> SyncFreshness) {
    self.runner = runner; self.engine = engine; self.profile = profile; self.telemetry = telemetry; self.seat = seat
    self.installation = installation; self.online = online; self.services = services; self.freshness = freshness
    engine.host.listener = self
  }

  // MARK: - Opening

  // A person opens the composer, from the foot, a step's page or a Board row's Ask Coach of the room they are in, a roadmap
  // gone into among them: about the roadmap that room shows, or one of its steps. A conversation goes on while it is about
  // what the composer now asks of, and keeps what it is about; another starts anew.
  func open(in shown: RoadmapModel, about step: (id: String, label: String)? = nil, from entry: Entry) {
    guard let treeId = shown.shown?.id.description else { return }
    if let thread, let held = about(of: thread), held.treeId == treeId, step == nil || held.step == step?.id {
      about = held
    } else {
      thread = nil
      about = About(treeId: treeId, step: step?.id, stepLabel: step?.label, writes: shown.owns)
    }
    focused = true
    opened(from: entry)
  }

  // Coach opened: told by where, and the allowance read before anything is asked.
  func opened(from entry: Entry) {
    telemetry.event("roadmap_coach_opened", properties: ["entry": entry.rawValue])
    Task { await readAllowance() }
  }

  // The New step form opens (05.10b): its composer asks about the form's roadmap in a conversation of its own, one for the
  // open form, and the room's composer is held as it was.
  func enter(_ form: StepDraft) {
    guard self.form !== form else { return }
    if self.form == nil { held = composing }
    self.form = form
    composing = Composing(about: About(treeId: form.tree.description, step: nil, stepLabel: nil, writes: form.room.owns))
    focused = false
  }

  // The form closes, by Create, Cancel, Discard or a swipe: a turn it asked is stopped, and a call that still reaches the
  // host finds no form and fills nothing (`no-draft`); its band and its ask go with it. The room's composer comes back as it was.
  func leave(_ form: StepDraft) {
    guard self.form === form else { return }
    if running?.drafting == true { stop(.formClosed) }
    withdrawAsk(over: .form)
    if room?.band?.says == .draftUpdated { room?.endBand() }
    self.form = nil
    composing = held ?? Composing()
    held = nil
    focused = false
  }

  // What the composer holds where it stands now.
  var composing: Composing {
    get { Composing(field: field, picture: picture, about: about, thread: thread, sheet: sheet, notice: notice) }
    set { (field, picture, about, thread, sheet, notice) = (newValue.field, newValue.picture, newValue.about, newValue.thread, newValue.sheet, newValue.notice) }
  }

  // New Chat (11.6b): the thread empties, and the composer is focused with its suggestions.
  func newChat() {
    thread = nil
    focused = true
  }

  // History opens a conversation: the sheet shows it, and the next question continues it, about what its record says.
  func show(_ thread: ID<CoachThread>) {
    guard let held = about(of: thread) else { return }
    self.thread = thread
    about = held
    sheet = true
  }

  // What a conversation is about, as its record holds it: its roadmap and step, and whether that roadmap is the person's own.
  func about(of thread: ID<CoachThread>) -> About? {
    guard let record = (try? runner.read(CoachThread.scope) { try $0.repository(CoachThread.self).find(thread, in: .drawn) }) ?? nil else { return nil }
    guard let treeId = record.treeId else { return About(treeId: nil, step: nil, stepLabel: nil, writes: false) }
    let label = record.stepId.flatMap { room?.label(of: $0, in: treeId) }
    return About(treeId: treeId, step: record.stepId, stepLabel: label, writes: room?.account.trees.contains { $0.id == treeId } == true)
  }

  // Engine §7: before a question is sent, the allowance says whether one could be asked; while Coach is not turned on, it is
  // not read.
  func readAllowance() async {
    guard services.answers.coach.isOn, let seat = try? seat(), notice == nil || notice == .offline else { return }
    guard let profile = try? profile.profile(seat: seat.kind, about: about?.treeId, writes: about?.writes == true) else { return }
    guard let allowance = try? await engine.client.allowance(profile: profile, seat: seat), let code = try? allowance.member("code").asString() else { return }
    notice = code == "ok" ? nil : Notice(code: code, allowance: AiAllowance(service: allowance), signedIn: seat.kind == .bound)
  }

  // MARK: - Asking

  // Send (11.2): the question leaves the field and a turn opens its records and runs. With no connection, a seat the phone
  // cannot read or take, or while Coach holds, the question stays in the field and nothing is written; the band slot says why
  // where there are words for it (11.21).
  func send(_ words: String? = nil) async {
    guard running == nil, !holds, !TextSpec.isBlank(words ?? field) || (words == nil && picture != nil) else { return }
    // A read of the account's answers in flight may still change Coach's: the send waits for it before it asks.
    if services.readInFlight { await services.settle() }
    if let ask = services.ask(at: .sendToCoach) {
      let place: AskPlace = sheet ? .sheet : form != nil ? .form : .room
      raisedAsk = (ask, place, words)
      return
    }
    guard online() else { return refuse(.offline) }
    // An anonymous seat asks on the installation's credential, taken first. The seat is read again after it: a sign-in while
    // it was taken changes the copy the turn writes to, and whether a server settles its Undos.
    let seat: Agent.Seat
    do {
      if try self.seat().kind == .anon {
        do { try await installation() } catch { return refuse(online() ? .signIn : .offline) }
        // Coach turned off while the installation was taken: nothing is written, and the question stays in the field.
        guard services.ask(at: .sendToCoach) == nil else { return }
      }
      seat = try self.seat()
    } catch {
      telemetry.failure("roadmap-coach-turn", kind: "storage")
      return
    }
    // The question and its photo as the draft holds them once the phone may ask: a photo removed while the installation was
    // taken is not sent, and one added meanwhile goes with it.
    let question = words ?? field
    let picture = words == nil ? self.picture : nil
    guard running == nil, !holds, !TextSpec.isBlank(question) || picture != nil, question.utf8.count <= RoadmapLimits.questionBytes else { return }
    // A question from a composer Coach never opened has nothing to ask about: the phone's fault, and the question stays.
    guard let about = thread.flatMap(about(of:)) ?? about else {
      return telemetry.failure("roadmap-coach-turn", kind: "unexpected", properties: ["cause": "unopened"])
    }
    let profile: Profile
    do { profile = try self.profile.profile(seat: seat.kind, about: about.treeId, writes: about.writes, drafting: form != nil) } catch {
      telemetry.failure("roadmap-coach-turn", kind: "unexpected", properties: ["cause": "profile"])
      return
    }
    // A photo goes with its question once: the message names it, and this phone keeps it in its row (Roadmap Coach §9).
    let pictures = picture.map { [CoachPicture(id: $0.id, mediaType: $0.mediaType, localOnly: true)] } ?? []
    let kept = picture.map { [$0.id: $0.json] } ?? [:]
    let open: RoadmapDomain.OpenTurn = thread.map { RoadmapDomain.OpenTurn(thread: $0, question: question, pictures: pictures, kept: kept) }
      ?? RoadmapDomain.OpenTurn(about: .init(treeId: about.treeId, stepId: about.step), question: question, pictures: pictures, kept: kept)
    let turn: RoadmapDomain.OpenTurn.Turn
    do {
      switch try runner.runAct(open) {
      case .committed(let opened, _), .unchanged(let opened): turn = opened
      case .refused: thread = nil; return
      }
    } catch {
      telemetry.failure("roadmap-coach-turn", kind: "storage")
      return
    }
    // A server settles the Undos of an account's copy. The phone's own copy signed out sends nothing until a sign-in adds its
    // work, so its Undos are told as the phone draws them, though the server may still skip one once that work reaches it. A
    // seat change closes every host, so the turn's seat holds for its host's life.
    let tools = RoadmapToolHost(runner: runner, about: about.treeId, settles: seat.kind == .bound) { [weak self] receipt, undo in
      self?.told(receipt, undo, of: turn.coach)
    }
    hosts[turn.coach] = Host(tools: tools)
    engine.host.next = RoadmapTurnHost.Opened(turn: turn, about: about.treeId, step: about.step, seat: seat, tools: tools, draftStep: form?.step.description)
    asked = (question, picture, self.about, form)
    field = ""
    if picture != nil { self.picture = nil }
    notice = nil
    thread = turn.thread
    self.about = about
    running = Running(turn: turn, line: Self.line(of: form == nil ? nil : DraftStep.name), drafting: form != nil)
    if let form {
      // 05.12: Send lowers the keyboard, Draft updated and Coach's last words leave, and the turn fills the draft afresh.
      focused = false
      if room?.band?.says == .draftUpdated { room?.endBand() }
      form.asked(question, answeredBy: turn.coach)
      telemetry.event("roadmap_coach_draft", properties: ["step": "requested", "via": words == nil ? "typed" : "suggestion"])
    }
    let input = TurnInput(turnId: turn.coach.description, seat: seat, question: question,
                          pictures: picture.map { [Agent.Picture(pictureId: $0.id, mediaType: "image/jpeg", bytes: [UInt8]($0.model))] } ?? [])
    engine.client.failure = nil
    let end = await engine.turn.run(input: input, profile: profile)
    // Records the engine never took, since another turn held it or their open failed, go, and the question is back; a turn
    // it took ends as its host settled it, let go of included.
    do { try engine.host.withdrawUntaken(turn) } catch {
      if !(error is HostFailure) { telemetry.failure("roadmap-coach-turn", kind: "storage") }
    }
    finished(turn, end: end)
  }

  // Coach holds while a turn this replica marked is read back, or the seat changes.
  var holds: Bool { recovering || seatChanges > 0 }

  // The ask that stands over `place`, none where it was raised elsewhere.
  func ask(over place: AskPlace) -> AiAsk? {
    guard let raisedAsk, raisedAsk.over == place else { return nil }

    return raisedAsk.ask
  }

  // The ask answered: after Turn on the question goes with no second press, its send handed back; after Not now it stays in the field.
  @discardableResult
  func answered(_ ask: AiAsk, _ answer: AiPosition?) -> Task<Void, Never>? {
    guard let raisedAsk, raisedAsk.ask == ask else { return nil }

    self.raisedAsk = nil
    guard answer == .on else { return nil }
    return Task { await send(raisedAsk.words) }
  }

  // The place gone, its ask goes unanswered with it: the next send asks again.
  func withdrawAsk(over place: AskPlace) {
    if raisedAsk?.over == place { raisedAsk = nil }
  }

  // A turn ended: given back to the field where it never began, its refusal said where a cap or a door stopped it, with the
  // allowance that refusal came with, its sheet left as it was, and its tool host kept while a receipt of it may still be
  // undone.
  func finished(_ turn: RoadmapDomain.OpenTurn.Turn, end: TurnEnd?) {
    running = nil
    if live?.message == turn.coach { live = nil }
    let withdrawn = (try? runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).find(turn.coach, in: .drawn) }) == nil
    let asked = self.asked
    self.asked = nil
    let asker = asked?.form
    if withdrawn, let asked {
      let gone = (try? runner.read(CoachThread.scope) { try $0.repository(CoachThread.self).find(turn.thread, in: .drawn) }) == nil
      giveBack(to: asker) {
        ($0.field, $0.picture, $0.about) = (asked.question, asked.picture, asked.about)
        if gone { $0.thread = nil }
      }
    }
    if let asker, asker === form, let end, !withdrawn { ended(turn, end, in: asker, question: asked?.question ?? "") }
    if let end, end.state == .failed || withdrawn {
      let failure = engine.client.failure.flatMap { $0.code == end.code ? $0 : nil }
      let refused = Notice(code: end.code, allowance: AiAllowance(service: failure?.allowance), signedIn: (try? seat())?.kind == .bound)
      giveBack(to: asker) { $0.notice = refused }
      if withdrawn { telemetry.event("roadmap_coach_ask_refused", properties: ["reason": refused.reason, "door": asker == nil ? "room" : "form"]) }
    }
    closeIfSettled(turn.coach)
  }

  // What a turn gives back goes to the composer it was asked from: the one standing, or the room's, held behind the New step
  // form; a form that has closed since takes nothing.
  func giveBack(to asker: StepDraft?, _ change: (inout Composing) -> Void) {
    if asker === form { return change(&composing) }
    guard asker == nil, var room = held else { return }
    change(&room)
    held = room
  }

  // A turn of the New step form ended (05.9, 05.11, 05.12): Stop gives its sentence back to the field, its words stand over the
  // composer, unless the sheet already shows them, and a fill is Draft updated in the band, with Undo.
  func ended(_ turn: RoadmapDomain.OpenTurn.Turn, _ end: TurnEnd, in form: StepDraft, question: String) {
    if end.state == .stopped, field.isEmpty { field = question }
    if !end.text.isEmpty, !sheet { form.answer = turn.coach }
    guard let fill = form.coachFill, fill.message == turn.coach, !fill.written.isEmpty else { return }
    room?.show(.init(told: .draftUpdated))
    telemetry.event("roadmap_coach_draft", properties: ["step": "filled", "fields": String(fill.written.count)])
  }

  func refuse(_ notice: Notice) {
    self.notice = notice
    telemetry.event("roadmap_coach_ask_refused", properties: ["reason": notice.reason, "door": form == nil ? "room" : "form"])
  }

  // What stopped a turn, as `roadmap_coach_stopped` names it: the person's Stop, or the New step form closing under it.
  enum StopCause: String {
    case person
    case formClosed = "form_closed"
  }

  // Stop (11.2): the turn ends stopped before its next round or call.
  func stop(_ cause: StopCause = .person) {
    guard running != nil else { return }
    engine.turn.stop()
    #if DEBUG && targetEnvironment(simulator)
    played?.stopped()
    #endif
    telemetry.event("roadmap_coach_stopped", properties: ["cause": cause.rawValue])
  }

  // MARK: - What the turn tells

  // The words so far: in the room they raise the sheet; in the New step form they stand over its composer, and raise the sheet
  // only once they pass its three lines (05.11c).
  func answering(_ message: ID<CoachMessage>, text: String) {
    live = (message, text)
    if !text.isEmpty, !sheet, form == nil { sheet = true }
  }

  // A fill of the New step form's draft (05.9, 05.12): the form takes it as it stands now.
  func drafted(_ fill: DraftStep.Fill, of message: ID<CoachMessage>) {
    running?.line = Self.line(of: DraftStep.name)
    form?.fill(fill)
  }

  // The draft of the form the composer stands in, as a `draft_step` call reads it; none in the room.
  var draft: DraftedStep? { form?.drafted }

  // A proposal was minted: the conversation rises to show its card, as an answer in words does (the NOTE).
  func proposed(_ message: ID<CoachMessage>) {
    running?.line = Self.line(of: RoadmapProposals.name)
    if !sheet { sheet = true }
  }

  // A direct write landed: the band is its receipt, with Undo for six seconds (11.3); a completion is said in the Board's
  // own words (11.18).
  func wrote(_ write: CoachWrite) {
    running?.line = Self.line(of: write.receipt.ability)
    hosts[write.message]?.offered.append(write)
    room?.offer(write)
  }

  // The step line the field shows while a turn runs: the catalog's phrase of what it does now, never the model's words.
  static func line(of ability: String?) -> String {
    switch ability {
    case "get_nodes": String(localized: "Reading some steps…")
    case "find_nodes": String(localized: "Searching your roadmap…")
    case "get_progress": String(localized: "Reading your progress…")
    case "get_diagnostics": String(localized: "Checking your roadmap…")
    case "list_trees": String(localized: "Reading your roadmaps…")
    case "set_progress": String(localized: "Marking a step…")
    case "update_node": String(localized: "Changing a step…")
    case "create_node": String(localized: "Adding a step…")
    case "connect": String(localized: "Linking two steps…")
    case RoadmapProposals.name: String(localized: "Writing a proposal…")
    case DraftStep.name: String(localized: "Drafting the step…")
    default: String(localized: "Reading your roadmap…")
    }
  }

  // MARK: - Receipts and their Undo

  // The band's Undo of a receipt: the tool host takes the write back, and what it came to is told as the engine settles it,
  // or at once, as the phone draws it, on its own copy signed out, which sends nothing until a sign-in adds its work. An Undo
  // asked again of a write it is taking back asks nothing; one whose host has closed brought nothing back. An Undo that
  // throws reports under the room's own write failure (§13).
  func undo(_ write: CoachWrite) {
    guard let host = hosts[write.message] else {
      room?.show(.init(unrestored: .coachWrote(write.facts)))
      return
    }
    guard let offered = host.offered.firstIndex(of: write) else { return }
    hosts[write.message]?.offered.remove(at: offered)
    hosts[write.message]?.undoing.append(write)
    do { try host.tools.undo(write.receipt) } catch {
      room?.report(error, write: "coachUndo")
    }
  }

  // The band of a receipt ended: the engine keeps nothing more of its act.
  func forget(_ write: CoachWrite) {
    guard let host = hosts[write.message], let offered = host.offered.firstIndex(of: write) else { return }
    hosts[write.message]?.offered.remove(at: offered)
    do { try host.tools.forget(write.receipt) } catch { room?.report(error, write: "coachUndo") }
    closeIfSettled(write.message)
  }

  // The tool host of a turn told what an Undo of one of its writes came to: the band says so, and an Undo that took the write
  // back is the receipt's fate, so it reads Undone on every device.
  func told(_ receipt: WriteReceipt, _ undo: UndoOutcome, of message: ID<CoachMessage>) {
    telemetry.event("roadmap_coach_write_undone", properties: ["ability": receipt.ability, "outcome": undo.rawValue])
    guard let index = hosts[message]?.undoing.firstIndex(where: { $0.receipt == receipt }), let write = hosts[message]?.undoing.remove(at: index) else {
      return
    }
    defer { closeIfSettled(message) }
    guard undo == .undone else {
      room?.show(.init(unrestored: .coachWrote(write.facts)))
      return
    }
    do { _ = try runner.runAct(RecordWriteFate(write.message, receipt: write.index, fate: .undone)) } catch {
      room?.report(error, write: "coachUndo")
    }
    room?.show(.init(told: .coachUndone))
  }

  // The copy changed: each Undo the engine has settled since it was asked is told, a write's and an Apply's. A read that
  // throws reports once for each kind of failure while the room lives, not on every read.
  func follow() {
    for host in hosts.values where !host.undoing.isEmpty {
      do { try host.tools.follow() } catch {
        guard followFailures.insert((error as? CommitFailure)?.kind == .storeFailure ? "storage" : "unexpected").inserted else { continue }
        room?.report(error, write: "coachUndo")
      }
    }
    for undoing in undoingApplies {
      do {
        let result = try runner.inverseResult(undoing.request)
        if case .pending = result { continue }
        undoingApplies.removeAll { $0.request == undoing.request }
        tellUndo(of: undoing.proposal, result, changes: undoing.changes)
      } catch {
        guard followFailures.insert((error as? CommitFailure)?.kind == .storeFailure ? "storage" : "unexpected").inserted else { continue }
        room?.report(error, write: "coachUndo")
      }
    }
  }

  // A turn's host closes once its turn has ended and it holds no write the band offers or the engine still settles.
  func closeIfSettled(_ message: ID<CoachMessage>) {
    guard let host = hosts[message], host.offered.isEmpty, host.undoing.isEmpty, running?.turn.coach != message else { return }
    close(message)
  }

  func close(_ message: ID<CoachMessage>) {
    guard let host = hosts.removeValue(forKey: message) else { return }
    try? host.tools.close()
  }

  // Undo in the form's band (05.9b): the fields Coach wrote go back to their values just before it wrote them, the sentence
  // is back in the field with the keyboard down, the band says Undone, and the fill's receipt reads Undone in the form's
  // conversation on every device.
  // A band that offers an Undo with no fill under it, or a fill whose receipt cannot be marked, is this phone's fault.
  func undoFill() {
    let unrecorded = { self.telemetry.failure("roadmap_write", kind: "unexpected", properties: ["write": "coachUndo"]) }
    guard let form, let undone = form.undoFill() else { return unrecorded() }
    field = undone.sentence
    focused = false
    room?.show(.init(told: .draftUndone))
    telemetry.event("roadmap_coach_draft", properties: ["step": "undone"])
    let message = reported { try runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).find(undone.message, in: .drawn) } } ?? nil
    guard let index = message?.receipts?.firstIndex(where: { $0.receipt?.change == .drafted }) else { return unrecorded() }
    do {
      if case .refused = try runner.runAct(RecordWriteFate(undone.message, receipt: index, fate: .undone)) { unrecorded() }
    } catch {
      room?.report(error, write: "coachUndo")
    }
  }

  // MARK: - A photo

  // Where a photo came from, as `roadmap_coach_picture_added` names it.
  enum PhotoSource: String {
    case library, camera, file
  }

  // A photo chosen in the attach menu (11.16a) joins the composer's draft (11.16b), prepared off the main actor as gym's are:
  // its original and the copy the model reads. A file the phone cannot read as a photo is the person's to choose again.
  func attach(_ data: Data, from source: PhotoSource) async {
    let prepared = await Task.detached(priority: .userInitiated) { () -> CoachPictureRow? in
      guard let (attachment, original) = try? CoachPhotoPreparation.prepare(data) else { return nil }
      return try? CoachPhotoPreparation.modelCopy(of: original, attachment: attachment)
    }.value
    guard let prepared else {
      notice = .photo
      return telemetry.event("roadmap_coach_picture_failed", properties: ["source": source.rawValue, "reason": "unsupported"])
    }
    picture = prepared
    if notice == .photo || notice == .photoUnloaded { notice = nil }
    telemetry.event("roadmap_coach_picture_added", properties: ["source": source.rawValue])
  }

  // A photo the library, the file or the camera could not hand over: the person reads that it could not be loaded, and an
  // error the phone did not expect is reported.
  func photoFailed(from source: PhotoSource, unexpected: Bool) {
    notice = .photoUnloaded
    telemetry.event("roadmap_coach_picture_failed", properties: ["source": source.rawValue, "reason": "unloaded"])
    if unexpected { telemetry.failure("roadmap-coach-photo", kind: "unexpected") }
  }

  // The photo taken out of the draft (11.16b).
  func removePhoto() {
    guard picture != nil else { return }
    picture = nil
    telemetry.event("roadmap_coach_picture_removed")
  }

  // The photo a message sent from this phone keeps here; none on another device, which shows it unavailable.
  func kept(_ picture: CoachPicture) -> CoachPictureRow? {
    CoachPictureRow(id: picture.id, json: reported { try runner.read(CoachMessage.scope) { try $0.device(CoachPicture.rowKey(picture.id)) } } ?? nil)
  }

  // The photo a message sent from this phone keeps here, decoded once; none once its row is gone.
  func image(_ picture: CoachPicture) -> UIImage? {
    guard let kept = kept(picture) else {
      images[picture.id] = nil
      return nil
    }
    return image(of: kept)
  }

  // A photo's original, decoded once by its id: the draft's, or one a message keeps.
  func image(of row: CoachPictureRow) -> UIImage? {
    if let decoded = images[row.id] { return decoded }
    let decoded = UIImage(data: row.original)
    images[row.id] = decoded
    return decoded
  }

  // A read of Coach's records that failed reports once for each kind while the room lives, and reads as nothing.
  func reported<T>(_ read: () throws -> T) -> T? {
    do { return try read() } catch {
      if readFailures.insert(Self.kind(error)).inserted { telemetry.failure("roadmap-coach-read", kind: Self.kind(error)) }
      return nil
    }
  }

  // MARK: - Proposals

  // The card and the review of one proposal, as the copy stands at this revision, read once a revision: its rows from the
  // review where its changes fold, else from the record without opening the copy (a roadmap still arriving or gone among
  // them), and, where only the person's held deletes keep it from folding, its review with those holds gone (11.14c).
  func proposal(_ shown: Conversation.Shown, released: Bool = false) -> Proposal? {
    let record = shown.proposal
    if let read = proposalsRead[record.id], read.revision == revision, read.released == released, read.proposal?.state == shown.state { return read.proposal }
    guard let treeId = record.treeId, let standing = standingRead ?? reported({ try StandingRoadmaps(reading: runner) }) else { return nil }
    standingRead = standing
    let review = try? ProposalReview.over(released ? standing.releasingHolds : standing, treeId: treeId, changes: record.changes).get()
    let rows = review?.rows ?? ProposalReview.recorded(standing, treeId: treeId, changes: record.changes)
    let deleted = review == nil ? ProposalReview.deleted(standing, treeId: treeId, changes: record.changes) : []
    let proposal = Proposal(record: record, state: shown.state, review: review, rows: rows, deleted: deleted)
    proposalsRead[record.id] = (revision, released, proposal)
    return proposal
  }

  // The proposal the review shows, as the conversation reads it.
  func reviewed() -> Proposal? {
    guard let reviewing else { return nil }
    let shown = reported {
      try runner.read(CoachProposal.scope) { read -> Conversation.Shown? in
        try read.repository(CoachProposal.self).find(reviewing.proposal, in: .drawn).map { try Conversation.Shown($0, in: read) }
      }
    } ?? nil
    return shown.flatMap { proposal($0, released: reviewing.refused == .heldDelete) }
  }

  // Review (11.10): the review sheet in the conversation's place, over the proposal's roadmap, which the room brings up first
  // where its deepest room shows another (§10). Opening it marks out of date a proposal whose changes no longer fold (11.11c,
  // R-17), and one it cannot open yet says why, as an Apply would (11.14b to 11.14d).
  func review(_ proposal: CoachProposal) {
    guard let treeId = proposal.treeId else { return }
    room?.bringUp(treeId)
    reviewing = Review(proposal: proposal.id, seat: room?.sync.binding())
    reviewOpening(proposal.id)
    telemetry.event("roadmap_proposal_review_opened")
  }

  // The review's opening run on the copy: a proposal whose changes no longer fold becomes out of date at once; one the domain
  // refuses keeps the refusal for the foot to say.
  func reviewOpening(_ id: ID<CoachProposal>) {
    do {
      switch try runner.runAct(ReviewProposal(id)) {
      case .committed(let state, _): decided(state, door: .review)
      case .unchanged: if reviewing?.proposal == id { reviewing?.refused = nil }
      case .refused(let refusal): if reviewing?.proposal == id { reviewing?.refused = Self.refused(refusal) }
      }
    } catch {
      telemetry.failure("roadmap-coach-apply", kind: Self.kind(error))
    }
  }

  // The copy changed under an open review (a pull among the ways): where its pending proposal stops folding, the opening runs
  // again, so the proposal is out of date at once and never later rejected.
  func reviewAgain() {
    guard let reviewing, reviewing.refused == nil, let shown = reviewed(), shown.state == .pending, shown.review == nil else { return }
    reviewOpening(reviewing.proposal)
  }

  // Close (11.10): the review gives way to the conversation.
  func closeReview() {
    reviewing = nil
  }

  // Apply (11.12): only in the review, after the changes were shown, and under the binding the review was read under. The
  // act lands and settles, the review gives way to the conversation, and the room's band offers Undo; out of date or
  // replaced, the card says so; refused, nothing was written, and the review says why (11.14b to 11.14d). One a sign-in or
  // a sign-out overtook writes nothing and is no failure: the engine tells it, and the seat's change closes the review.
  func apply(_ id: ID<CoachProposal>) {
    #if DEBUG && targetEnvironment(simulator)
    if let refused = PlayedAiService.refused() {
      reviewing?.refused = refused
      return telemetry.event("roadmap_proposal_decided", properties: ["door": Door.review.rawValue, "code": refused.rawValue])
    }
    #endif
    let read = reviewed()
    let outcome: ActOutcome<CoachProposalState, RoadmapRefusal>
    do { outcome = try runner.runAct(ApplyProposal(id), binding: reviewing?.seat) } catch is ReplicaChanged {
      return
    } catch {
      return telemetry.failure("roadmap-coach-apply", kind: Self.kind(error))
    }
    switch outcome {
    case .committed(.applied, let receipt):
      decided(.applied, door: .review)
      reviewing = nil
      let arrived = read?.review?.steps.filter { $0.mark == .added }.map(\.id) ?? []
      room?.show(RoadmapModel.Band(.applied(changes: read?.rows.count ?? 0), of: receipt, act: .proposal(id), arrived: arrived))
      // The device's applying row is settled once the band offers Undo; a row a failure leaves is settled as Coach starts.
      do { _ = try runner.runAct(SettleApplying()) } catch { telemetry.failure("roadmap-coach-apply", kind: Self.kind(error)) }
    case .committed(let state, _):
      decided(state, door: .review)
      reviewing = nil
    case .unchanged:
      // Decided on another device already: nothing is written, and the card says how.
      telemetry.event("roadmap_proposal_decided", properties: ["door": Door.review.rawValue, "code": "already-decided"])
      reviewing = nil
    case .refused(let refusal):
      let refused = Self.refused(refusal)
      reviewing?.refused = refused
      telemetry.event("roadmap_proposal_decided", properties: ["door": Door.review.rawValue, "code": refused.rawValue])
    }
  }

  // Reject (11.13), on the card or the review: the record is rejected and nothing else is written.
  func reject(_ id: ID<CoachProposal>, from door: Door) {
    do {
      if case .committed(let state, _) = try runner.runAct(RejectProposal(id)) { decided(state, door: door) }
    } catch {
      telemetry.failure("roadmap-coach-apply", kind: Self.kind(error))
    }
    if reviewing?.proposal == id { reviewing = nil }
  }

  // The band's Undo of an Apply, as the engine answered it (11.24). On an account's copy a server settles it, so a later
  // write another device made may still stand in its way: what it came to is told once the engine has settled it, at once
  // or as the copy changes (`follow`), its own act held until then, as the engine forgets an Undo whose act it let go of.
  // The phone's own copy signed out sends nothing until a sign-in adds its work, so its Undo is told at once, as the phone
  // draws it.
  func undid(_ id: ID<CoachProposal>, _ result: InverseResult, changes: Int) {
    if case .pending(let request, let inverse, _) = result, (try? seat())?.kind == .bound {
      undoingApplies.append(UndoingApply(proposal: id, request: request, inverse: inverse, changes: changes))
      return
    }
    tellUndo(of: id, result, changes: changes)
  }

  // What an Apply's Undo came to: the record takes `undone` where it took something back, so the card reads Undone on every
  // device, the band says what the Undo came to, and the engine keeps nothing more of the Undo's act.
  func tellUndo(of id: ID<CoachProposal>, _ result: InverseResult, changes: Int) {
    do {
      switch try runner.runAct(ProposalUndone(id, undo: result)) {
      case .committed(let outcome, _), .unchanged(let outcome):
        telemetry.event("roadmap_proposal_undone", properties: ["outcome": outcome.rawValue])
        room?.show(outcome == .undone ? .init(told: .coachUndone) : .init(unrestored: .applied(changes: changes)))
      case .refused:
        telemetry.event("roadmap_proposal_undone", properties: ["outcome": UndoOutcome(result).rawValue])
      }
    } catch {
      telemetry.failure("roadmap-coach-apply", kind: Self.kind(error))
    }
    switch result {
    case .cancelled(_, let inverse, _), .pending(_, let inverse, _), .settled(_, let inverse, _, _, _):
      do { try runner.release(inverse) } catch { room?.report(error, write: "coachUndo") }
    case .unavailable: break
    }
  }

  // Where a decision was made: the card or the review.
  enum Door: String {
    case card, review
  }

  func decided(_ state: CoachProposalState, door: Door) {
    guard state != .pending else { return }
    telemetry.event("roadmap_proposal_decided", properties: ["decision": state.rawValue, "door": door.rawValue])
  }

  static func refused(_ refusal: RoadmapRefusal) -> ProposalWords.Refused {
    guard case .other(let refused) = refusal else { return .gone }
    return ProposalWords.Refused(rawValue: refused.code.text) ?? .gone
  }

  static func kind(_ error: any Error) -> String {
    (error as? CommitFailure)?.kind == .storeFailure ? "storage" : "unexpected"
  }

  // MARK: - Reading the records

  // The conversation the sheet shows, as the phone's copy holds it.
  var conversation: Conversation? {
    guard let thread else { return nil }
    return reported { try runner.read(CoachThread.scope) { try Conversation.read($0, thread: thread) } } ?? nil
  }

  // The moment by the phone's clock, which History's day words read.
  func now() -> Instant? {
    try? runner.moment().now
  }

  // History (11.7): every conversation, the open roadmap's first.
  func history() -> CoachHistory? {
    reported { try runner.read(CoachThread.scope) { try CoachHistory.read($0, current: room?.shown?.id.description) } }
  }

  // History's swipe (11.7b): the conversation and its proposals, held as any roadmap delete is, with the room's band, which
  // names what went, and its Undo for the hold.
  func delete(_ thread: ID<CoachThread>) {
    guard running?.turn.thread != thread else { return }
    do {
      if case .committed(_, let receipt) = try runner.runAct(DeleteConversation(thread)) {
        room?.show(.init(.deletedConversation, of: receipt, act: .conversation))
      }
    } catch { room?.report(error, write: "coachDelete") }
    if self.thread == thread { self.thread = nil }
  }

  // MARK: - The process and the seat

  // Engine §5: as the room starts, each turn this replica marks is read back, and a turn nobody ends is ended once its
  // record has stood thirty minutes by the server's clock.
  func start() {
    guard sweep == nil else { return }
    // §7: a row found `applying` names an act that landed; its proposal is settled applied.
    do { _ = try runner.runAct(SettleApplying()) } catch { telemetry.failure("roadmap-coach-apply", kind: Self.kind(error)) }
    // The photos of a conversation deleted on another device, whose messages left by a pull, leave this phone too.
    do { _ = try runner.runAct(SweepPictures()) } catch { telemetry.failure("roadmap-coach-turn", kind: Self.kind(error)) }
    sweep = Task { [weak self] in
      await self?.recover()
      while !Task.isCancelled {
        self?.endStale()
        try? await Task.sleep(for: .seconds(60))
      }
    }
  }

  func recover() async {
    guard !recovering, let seat = try? seat(), let profile = try? profile.profile(seat: seat.kind, about: nil, writes: false) else { return }
    recovering = true
    defer { recovering = false }
    let marks: [RunningMark]
    switch try? runner.runAct(RecoverMark()) {
    case .committed(let held, _)?, .unchanged(let held)?: marks = held
    default: return
    }
    for mark in marks where running == nil {
      _ = await engine.turn.recover(input: TurnInput(turnId: mark.message.description, seat: seat, question: ""), profile: profile)
    }
  }

  func endStale() {
    let fresh = freshness()
    guard fresh.live, let serverNow = fresh.serverNow else { return }
    let runningIds = (try? runner.read(CoachMessage.scope) { read in
      try read.repository(CoachMessage.self).all(in: .drawn).filter { $0.isCoach && $0.state == .running }.map(\.id)
    }) ?? []
    for id in runningIds where id != running?.turn.coach {
      _ = try? runner.runAct(InterruptStaleTurn(id, serverNow: serverNow))
    }
  }

  // Engine §5, the seat changes: a running turn ends interrupted, its pass dropped, before the seat is replaced, and Coach
  // holds until the change has finished.
  func seatWillChange() async {
    seatChanges += 1
    await engine.turn.seatWillChange()
    engine.host.seatDidChange()
    for message in Array(hosts.keys) { close(message) }
    for undoing in undoingApplies { try? runner.release(undoing.inverse) }
    undoingApplies = []
    notice = nil
    // The draft is the seat's: its words, its photo, the question a turn took, the conversation and the review open go with it,
    // and the room's composer held behind the New step form's.
    (field, picture, asked, thread, reviewing, sheet) = ("", nil, nil, nil, nil, false)
    if held != nil { held = Composing() }
    images = [:]
  }

  func seatChangeFinished() {
    seatChanges = max(0, seatChanges - 1)
  }

  func stopSweeping() {
    sweep?.cancel()
    sweep = nil
  }
}

// The product binding the engine awaits before it changes the replica the room writes to (Coach D-10).
@MainActor final class RoadmapBinding: ProductBinding {
  nonisolated let product = "roadmap"
  weak var coach: RoadmapCoach?

  func seatWillChange() async throws {
    await coach?.seatWillChange()
  }

  func seatChangeFinished() async {
    coach?.seatChangeFinished()
  }
}

extension RoadmapCoach {
  // Coach as the app composes it on the room's runner: the engine's turn over roadmap's host, the AI client on the service a
  // Debug launch plays or else the server's origin, under the account signed in or this phone's installation. A model-server
  // launch, whose server answers inside the app, and a build with no server origin ask a closed origin, so no fixture or unit
  // test reaches the AI service.
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, services: AiServicesModel) throws -> RoadmapCoach {
    let profile = try CoachProfile()
    let seat = { @MainActor () throws -> Agent.Seat in
      guard let account = try runtime.account() else { return Agent.Seat(kind: .anon, key: "installation") }
      return Agent.Seat(kind: .bound, key: account)
    }
    let host = RoadmapTurnHost(runner: runtime.roadmapRunner, profile: profile, telemetry: telemetry, seat: seat)
    let ports = CoachTelemetry(telemetry: telemetry, truncated: { [weak host] in host?.lastEnd?.truncated ?? false },
                               door: { [weak host] in host?.door ?? "room" })
    #if DEBUG && targetEnvironment(simulator)
    let played = PlayedAiService.asked(plays: runtime.settings.playsCoach)
    #else
    let played: (any AiTransport)? = nil
    #endif
    let origin = runtime.settings.modelServer ? nil : runtime.settings.baseURL
    let transport: any AiTransport = try played ?? AiURLSessionTransport(origin: origin ?? URL(string: "http://127.0.0.1:1")!, allowLoopbackHTTP: true)
    let engine = runtime.roadmapEngine
    let credentials = { @MainActor (seat: Agent.Seat) throws -> AiCredentials in
      let installation = try runtime.installation.credentials.read()
      guard seat.kind == .bound else { return AiCredentials(installation: installation) }
      return AiCredentials(session: runtime.roadmapEngine.tokens.token(for: seat.key)?.value, installation: installation)
    }
    let client = WitnessedAiClient(ServiceAiClient(transport: transport, clock: AiSystemClock(), diagnostics: ports, credentials: credentials,
                                                   connection: { engine.status.online }))
    let turn = Turn(host: host, client: client, telemetry: ports, runtime: CoachRuntime(clock: AiSystemClock(), lease: CoachBackgroundLease(), answers: services, expired: {}))
    let coach = RoadmapCoach(runner: runtime.roadmapRunner, engine: Engine(turn: turn, client: client, host: host), profile: profile, telemetry: telemetry,
                             seat: seat, installation: { if played == nil { _ = try await runtime.installation.credential() } }, online: { engine.status.online },
                             services: services, freshness: { (try? engine.read(CoachThread.scope) { try $0.freshness() }) ?? SyncFreshness() })
    #if DEBUG && targetEnvironment(simulator)
    coach.played = played
    #endif
    runtime.roadmapBinding.coach = coach
    return coach
  }
}

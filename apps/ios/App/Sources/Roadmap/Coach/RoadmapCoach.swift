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

// Roadmap Coach in the iPhone's room (roadmap-ios.md §8; Roadmap · iOS section 11): the chats the phone holds and which of
// them a door opens (`CoachChat.swift`), the one turn that runs on the Coach engine for one of them, whichever screen stands,
// the direct writes it makes with their receipts, History, and what the AI service lets this phone ask.
@Observable @MainActor final class RoadmapCoach: RoadmapTurnHost.Listener {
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
  // which its Apply runs under, and why its opening or its last Apply wrote nothing (11.14b, 11.14d).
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
    // The words Apply would replace, and once it did, those this phone kept of them.
    let words: ReplacedWords?

    // Applied and standing: what is left of it is the record of what it did (F.33, F.34).
    var isRecord: Bool { outcome == .applied }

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

  // The turn this phone runs: its records, the chat it was asked in, and the line that says what it does now.
  struct Running {
    let turn: RoadmapDomain.OpenTurn.Turn
    let chat: Chat
    var line: String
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

  // The chats of the seat, by what each is about.
  @ObservationIgnored var chats: [About: Chat] = [:]
  var running: Running?
  // How many turns ended while the app lives, by which the last of them is known.
  @ObservationIgnored var endings = 0
  var reviewing: Review?
  // The running answer's words as the engine hands them over, ahead of its record.
  var live: (message: ID<CoachMessage>, text: String)?
  // The ask to turn Coach on a send raised over its chat, with the suggestion's words it sends, none for the field's.
  private(set) var raisedAsk: (ask: AiAsk, chat: Chat, words: String?)?
  // How many times the room has read its records: what a screen of Coach's draws again by, since it reads the copy through
  // the runner.
  private(set) var revision = 0 {
    didSet { standingRead = nil }
  }
  // The standing roadmaps as the copy stood at the last revision, which every card and the review read, and each proposal read
  // at that revision, so a streamed word folds nothing again.
  @ObservationIgnored var standingRead: StandingRoadmaps?
  @ObservationIgnored var proposalsRead: [ID<CoachProposal>: (revision: Int, proposal: Proposal?)] = [:]
  // Each photo this phone keeps, decoded once, by its id.
  @ObservationIgnored var images: [String: UIImage] = [:]
  // The kinds of failure a read of Coach's records has reported, once each while the room lives.
  @ObservationIgnored var readFailures: Set<String> = []
  // The question a turn took from its chat's field, and its photo, given back if the turn is withdrawn.
  @ObservationIgnored var asked: (question: String, picture: CoachPictureRow?)?
  // The tool host of the turn that runs, which closes as the turn ends.
  @ObservationIgnored var tools: RoadmapToolHost?
  @ObservationIgnored var sweep: Task<Void, Never>?
  // While a turn this replica marked is read back, or the seat changes, Coach holds: a question waits in the field and
  // nothing is written. A seat change may be announced more than once before it finishes.
  @ObservationIgnored var recovering = false
  @ObservationIgnored var seatChanges = 0
  // The seat as the change that is under way found it.
  @ObservationIgnored var seatBefore: Agent.Seat?

  init(runner: ActionRunner, engine: Engine, profile: CoachProfile, telemetry: any EventTelemetry, seat: @escaping @MainActor () throws -> Agent.Seat,
       installation: @escaping @MainActor () async throws -> Void, online: @escaping @MainActor () -> Bool, services: AiServicesModel,
       freshness: @escaping @MainActor () -> SyncFreshness) {
    self.runner = runner; self.engine = engine; self.profile = profile; self.telemetry = telemetry; self.seat = seat
    self.installation = installation; self.online = online; self.services = services; self.freshness = freshness
    engine.host.listener = self
  }

  // MARK: - Asking

  // Engine §7: before a question is sent, the allowance says whether one could be asked about it; while Coach is not turned
  // on, it is not read.
  func readAllowance(in chat: Chat) async {
    guard services.answers.coach.isOn, let seat = try? seat(), chat.notice == nil || chat.notice == .offline else { return }
    guard let profile = try? profile.profile(seat: seat.kind, about: chat.about.treeId, writes: writes(about: chat.about)) else { return }
    guard let allowance = try? await engine.client.allowance(profile: profile, seat: seat), let code = try? allowance.member("code").asString() else { return }
    chat.notice = code == "ok" ? nil : Notice(code: code, allowance: AiAllowance(service: allowance), signedIn: seat.kind == .bound)
  }

  // Send (11.2): the question leaves the field and a turn opens its records and runs. With no connection, a seat the phone
  // cannot read or take, or while Coach holds, the question stays in the field and nothing is written; the band slot says why
  // where there are words for it (11.21).
  func send(_ words: String? = nil, in chat: Chat) async {
    guard running == nil, !holds, words.map({ !TextSpec.isBlank($0) }) ?? !chat.isBlank else { return }
    // A read of the account's answers in flight may still change Coach's: the send waits for it before it asks.
    if services.readInFlight { await services.settle() }
    if let ask = services.ask(at: .sendToCoach) {
      // The chat closed while the send waited: nothing stands to ask over, and the question stays in the field.
      if stands(chat.about, showing: chat.thread) { raisedAsk = (ask, chat, words) }
      return
    }
    guard online() else { return refuse(.offline, in: chat) }
    // An anonymous seat asks on the installation's credential, taken first. The seat is read again after it: a sign-in while
    // it was taken changes the copy the turn writes to.
    let seat: Agent.Seat
    do {
      if try self.seat().kind == .anon {
        do { try await installation() } catch { return refuse(online() ? .signIn : .offline, in: chat) }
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
    let question = words ?? chat.field
    let picture = words == nil ? chat.picture : nil
    guard running == nil, !holds, !TextSpec.isBlank(question) || picture != nil, question.utf8.count <= RoadmapLimits.questionBytes else { return }
    let about = chat.about
    let profile: Profile
    do { profile = try self.profile.profile(seat: seat.kind, about: about.treeId, writes: writes(about: about)) } catch {
      telemetry.failure("roadmap-coach-turn", kind: "unexpected", properties: ["cause": "profile"])
      return
    }
    // A photo goes with its question once: the message names it, and this phone keeps it in its row (Roadmap Coach §9).
    let pictures = picture.map { [CoachPicture(id: $0.id, mediaType: $0.mediaType, localOnly: true)] } ?? []
    let kept = picture.map { [$0.id: $0.json] } ?? [:]
    let open: RoadmapDomain.OpenTurn = chat.thread.map { RoadmapDomain.OpenTurn(thread: $0, question: question, pictures: pictures, kept: kept) }
      ?? RoadmapDomain.OpenTurn(about: .init(treeId: about.treeId, stepId: about.step), question: question, pictures: pictures, kept: kept)
    let turn: RoadmapDomain.OpenTurn.Turn
    do {
      switch try runner.runAct(open) {
      case .committed(let opened, _), .unchanged(let opened): turn = opened
      case .refused: chat.thread = nil; return
      }
    } catch {
      telemetry.failure("roadmap-coach-turn", kind: "storage")
      return
    }
    let tools = RoadmapToolHost(runner: runner, about: about.treeId)
    self.tools = tools
    engine.host.next = RoadmapTurnHost.Opened(turn: turn, about: about.treeId, step: about.step, seat: seat, tools: tools)
    asked = (question, picture)
    chat.field = ""
    if picture != nil { chat.picture = nil }
    keep(chat)
    (chat.thread, chat.ended, chat.notice) = (turn.thread, nil, nil)
    running = Running(turn: turn, chat: chat, line: Self.line(of: nil))
    let input = TurnInput(turnId: turn.coach.description, seat: seat, question: question,
                          pictures: picture.map { [Agent.Picture(pictureId: $0.id, mediaType: "image/jpeg", bytes: [UInt8]($0.model))] } ?? [])
    engine.client.failure = nil
    let end = await engine.turn.run(input: input, profile: profile)
    finished(turn, in: chat, end: end)
  }

  // Coach holds while a turn this replica marked is read back, or the seat changes.
  var holds: Bool { recovering || seatChanges > 0 }

  // The ask answered: after Turn on the question goes with no second press, its send handed back; after Not now it stays in the field.
  @discardableResult
  func answered(_ ask: AiAsk, _ answer: AiPosition?) -> Task<Void, Never>? {
    guard let raisedAsk, raisedAsk.ask == ask else { return nil }

    self.raisedAsk = nil
    guard answer == .on else { return nil }
    return Task { await send(raisedAsk.words, in: raisedAsk.chat) }
  }

  // The chat closed, its ask goes unanswered with it: the next send asks again.
  func withdrawAsk() {
    raisedAsk = nil
  }

  // A turn ended, as the engine says or as the seat it ran under is about to change: its question given back to its chat's
  // field where it never began, its refusal said there where a cap or a door stopped it, with the allowance that refusal came
  // with, its tool host closed, and how it ended kept for the foot to say where the person is elsewhere.
  func finished(_ turn: RoadmapDomain.OpenTurn.Turn, in chat: Chat, end: TurnEnd?) {
    guard running?.turn == turn else { return }
    // Records the engine never took, since another turn held it or their open failed, go, and the question is back; a turn
    // it took ends as its host settled it, let go of included.
    do { try engine.host.withdrawUntaken(turn) } catch {
      if !(error is HostFailure) { telemetry.failure("roadmap-coach-turn", kind: "storage") }
    }
    running = nil
    closeTools()
    if live?.message == turn.coach { live = nil }
    let withdrawn = (try? runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).find(turn.coach, in: .drawn) }) == nil
    let asked = self.asked
    self.asked = nil
    if withdrawn, let asked {
      let gone = (try? runner.read(CoachThread.scope) { try $0.repository(CoachThread.self).find(turn.thread, in: .drawn) }) == nil
      // Words typed since the question left stay after it.
      chat.field = ChatDraft.joined(asked.question, chat.field)
      chat.picture = asked.picture ?? chat.picture
      keep(chat)
      if gone, chat.thread == turn.thread { chat.thread = nil }
    }
    if let end, end.state == .failed || withdrawn {
      let failure = engine.client.failure.flatMap { $0.code == end.code ? $0 : nil }
      let refused = Notice(code: end.code, allowance: AiAllowance(service: failure?.allowance), signedIn: (try? seat())?.kind == .bound)
      // One that ended in a conversation the person has left for another says nothing over that one.
      if withdrawn || chat.thread == turn.thread { chat.notice = refused }
      if withdrawn { telemetry.event("roadmap_coach_ask_refused", properties: ["reason": refused.reason]) }
    }

    // A turn the person stopped has nothing to say.
    guard end?.state != .stopped else { return }
    let answered = !withdrawn && (end?.state == .completed || end?.state == .declined)
    endings += 1
    let ended = Ended(thread: withdrawn ? chat.thread : turn.thread, outcome: answered ? .ready : .failed, order: endings)
    guard !isRead(ended, in: chat) else { return }
    chat.ended = ended
    if let room, room.faces { room.say(ended.outcome.words) }
  }

  func refuse(_ notice: Notice, in chat: Chat) {
    chat.notice = notice
    telemetry.event("roadmap_coach_ask_refused", properties: ["reason": notice.reason])
  }

  // Stop (11.2): the turn ends stopped before its next round or call.
  func stop() {
    guard running != nil else { return }
    engine.turn.stop()
    telemetry.event("roadmap_coach_stopped")
  }

  // MARK: - What the turn tells

  // The words so far.
  func answering(_ message: ID<CoachMessage>, text: String) {
    live = (message, text)
  }

  // A proposal was minted.
  func proposed(_ message: ID<CoachMessage>) {
    running?.line = Self.line(of: RoadmapProposals.name)
  }

  // A direct write landed, and the engine keeps nothing more of the act.
  func wrote(_ receipt: WriteReceipt) {
    running?.line = Self.line(of: receipt.ability)
    do { try tools?.forget(receipt) } catch { room?.report(error, write: "coachWrite") }
  }

  // The step line a foot and the chat show while a turn runs: the catalog's phrase of what it does now, never the model's words.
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
    default: String(localized: "Reading your roadmap…")
    }
  }

  // The turn's tool host closes: the engine keeps nothing more of what it wrote.
  func closeTools() {
    do { try tools?.close() } catch { room?.report(error, write: "coachWrite") }
    tools = nil
  }

  // MARK: - A photo

  // Where a photo came from, as `roadmap_coach_picture_added` names it.
  enum PhotoSource: String {
    case library, camera, file
  }

  // A photo chosen in the attach menu (11.16a) joins the chat's draft (11.16b), prepared off the main actor as gym's are:
  // its original and the copy the model reads. A file the phone cannot read as a photo is the person's to choose again.
  func attach(_ data: Data, from source: PhotoSource, to chat: Chat) async {
    let prepared = await Task.detached(priority: .userInitiated) { () -> CoachPictureRow? in
      guard let (attachment, original) = try? CoachPhotoPreparation.prepare(data) else { return nil }
      return try? CoachPhotoPreparation.modelCopy(of: original, attachment: attachment)
    }.value
    guard let prepared else {
      chat.notice = .photo
      return telemetry.event("roadmap_coach_picture_failed", properties: ["source": source.rawValue, "reason": "unsupported"])
    }
    chat.picture = prepared
    if chat.notice == .photo || chat.notice == .photoUnloaded { chat.notice = nil }
    telemetry.event("roadmap_coach_picture_added", properties: ["source": source.rawValue])
  }

  // A photo the library, the file or the camera could not hand over: the person reads that it could not be loaded, and an
  // error the phone did not expect is reported.
  func photoFailed(from source: PhotoSource, unexpected: Bool, in chat: Chat) {
    chat.notice = .photoUnloaded
    telemetry.event("roadmap_coach_picture_failed", properties: ["source": source.rawValue, "reason": "unloaded"])
    if unexpected { telemetry.failure("roadmap-coach-photo", kind: "unexpected") }
  }

  // The photo taken out of the draft (11.16b).
  func removePhoto(from chat: Chat) {
    guard chat.picture != nil else { return }
    chat.picture = nil
    telemetry.event("roadmap_coach_picture_removed")
  }

  // The photo a message sent from this phone, or a draft, keeps here, by its id; none on another device, which shows it
  // unavailable.
  func kept(_ picture: String) -> CoachPictureRow? {
    CoachPictureRow(id: picture, json: reported { try runner.read(CoachMessage.scope) { try $0.device(CoachPicture.rowKey(picture)) } } ?? nil)
  }

  // The photo a message sent from this phone keeps here, decoded once; none once its row is gone.
  func image(_ picture: CoachPicture) -> UIImage? {
    guard let kept = kept(picture.id) else {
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
  // review where its changes fold, else from the record without opening the copy, a roadmap still arriving or gone among
  // them.
  func proposal(_ shown: Conversation.Shown) -> Proposal? {
    let record = shown.proposal
    if let read = proposalsRead[record.id], read.revision == revision, read.proposal?.state == shown.state { return read.proposal }
    guard let treeId = record.treeId, let standing = standingRead ?? reported({ try StandingRoadmaps(reading: runner) }) else { return nil }
    standingRead = standing
    let proposal = shown.state == .applied && !record.undone ? applied(record, to: treeId, in: standing) : suggested(record, shown.state, of: treeId, over: standing)
    proposalsRead[record.id] = (revision, proposal)
    return proposal
  }

  func suggested(_ record: CoachProposal, _ state: CoachProposalState, of treeId: String, over standing: StandingRoadmaps) -> Proposal {
    let review = try? ProposalReview.over(standing, treeId: treeId, changes: record.changes).get()
    let rows = review?.rows ?? ProposalReview.recorded(standing, treeId: treeId, changes: record.changes)
    let deleted = review == nil ? ProposalReview.deleted(standing, treeId: treeId, changes: record.changes) : []
    let words = review.flatMap { review in reported { try ReplacedWords(by: review.rows, of: treeId, over: standing, reading: runner) } }
    return Proposal(record: record, state: state, review: review, rows: rows, deleted: deleted, words: words)
  }

  func applied(_ record: CoachProposal, to treeId: String, in standing: StandingRoadmaps) -> Proposal {
    let words = reported { try runner.read(CoachProposal.scope) { try ReplacedWords(of: record.id, in: $0) } } ?? nil
    let (rows, review) = ProposalReview.applied(record.changes, to: treeId, over: words, in: standing)
    return Proposal(record: record, state: .applied, review: review, rows: rows, deleted: [], words: words)
  }

  // The proposal the review shows, as the conversation reads it.
  func reviewed() -> Proposal? {
    guard let reviewing else { return nil }
    let shown = reported {
      try runner.read(CoachProposal.scope) { read -> Conversation.Shown? in
        try read.repository(CoachProposal.self).find(reviewing.proposal, in: .drawn).map { try Conversation.Shown($0, in: read) }
      }
    } ?? nil
    return shown.flatMap { proposal($0) }
  }

  // An applied card opens its record (F.34), in the review's sheet.
  func openRecord(_ proposal: CoachProposal) {
    reviewing = Review(proposal: proposal.id, seat: room?.sync.binding())
    telemetry.event("roadmap_proposal_review_opened", properties: ["decision": CoachProposalState.applied.rawValue])
  }

  // The words a proposal replaced, copied from its record.
  func copy(_ words: String) {
    room?.clipboard.copy(words)
    telemetry.event("roadmap_proposal_words_copied")
  }

  // Review (11.10): the review sheet over the chat. Opening it marks out of date a proposal whose changes no longer fold
  // (11.11c, R-17), and one it cannot open yet says why, as an Apply would (11.14b, 11.14d).
  func review(_ proposal: CoachProposal) {
    guard proposal.treeId != nil else { return }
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

  // The room read its records again: what Coach's screens show is read again with them, a conversation gone, deleted on
  // another device among the ways, leaves its chat, and an open review follows.
  func readAgain() {
    revision += 1
    let open = chats.values.compactMap(\.thread)
    let gone = reported { try runner.read(CoachThread.scope) { read in try open.filter { try read.repository(CoachThread.self).find($0, in: .drawn) == nil } } }
    for thread in gone ?? [] { forget(thread) }
    // What this phone kept of the words its Applies replaced goes with the conversation or the roadmap it belonged to, and what
    // was typed about a roadmap goes with that one.
    do { _ = try runner.runAct(ForgetReplacedWords()) } catch { telemetry.failure("roadmap-coach-apply", kind: Self.kind(error)) }
    do { _ = try runner.runAct(ForgetChatDrafts()) } catch { room?.report(error, write: "coachDraft") }
    followSteps()
    reviewAgain()
  }

  // The copy changed under an open review: where its pending proposal stops folding, the opening runs
  // again, so the proposal is out of date at once and never later rejected.
  func reviewAgain() {
    guard let reviewing, reviewing.refused == nil, let shown = reviewed(), shown.state == .pending, shown.review == nil else { return }
    reviewOpening(reviewing.proposal)
  }

  // Close (11.10): the chat stands under the review.
  func closeReview() {
    reviewing = nil
  }

  // Apply (11.12): only in the review, after the changes were shown, and under the binding the review was read under. The
  // act lands and settles, the review closes over the chat, whose card says Applied, and the steps it added arrive on the
  // Board of the roadmap it is about, where that one stands on the stack; out of date or replaced, the card says so;
  // refused, nothing was written, and the review says why (11.14b, 11.14d). One a sign-in or a sign-out overtook writes
  // nothing and is no failure: the engine tells it, and the seat's change closes the review.
  func apply(_ id: ID<CoachProposal>) {
    #if DEBUG && targetEnvironment(simulator)
    if let refused = PlayedAiService.refused() {
      reviewing?.refused = refused
      return telemetry.event("roadmap_proposal_decided", properties: ["door": Door.review.rawValue, "code": refused.rawValue])
    }
    #endif
    let read = reviewed()
    let outcome: ActOutcome<CoachProposalState, RoadmapRefusal>
    do { outcome = try runner.runAct(ApplyKeepingWords(id), binding: reviewing?.seat) } catch is ReplicaChanged {
      return
    } catch {
      return telemetry.failure("roadmap-coach-apply", kind: Self.kind(error))
    }
    switch outcome {
    case .committed(.applied, let receipt):
      decided(.applied, door: .review)
      reviewing = nil
      room?.forget(receipt.gestureId)
      let changed = room?.rooms.first { $0.standing == read?.record.treeId }
      changed?.reading.bring(read?.review?.steps.filter { $0.mark == .added }.map(\.id) ?? [], intoView: true)
      // The device's applying row is settled at once; a row a failure leaves is settled as Coach starts.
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

  // The conversation open in a chat, as the phone's copy holds it.
  func conversation(in chat: Chat) -> Conversation? {
    guard let thread = chat.thread else { return nil }
    return reported { try runner.read(CoachThread.scope) { try Conversation.read($0, thread: thread) } } ?? nil
  }

  // The moment by the phone's clock, which History's day words read.
  func now() -> Instant? {
    try? runner.moment().now
  }

  // What Coach read for one answer (11.8).
  func calls(of message: ID<CoachMessage>) -> [CoachCall] {
    reported { try runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).find(message, in: .drawn)?.calls } }?.flatMap { $0 } ?? []
  }

  // History (11.7): every conversation, those of the roadmap it was opened over first.
  func history(under current: String?) -> CoachHistory? {
    reported { try runner.read(CoachThread.scope) { try CoachHistory.read($0, current: current) } }
  }

  // Delete, once History has asked (11.7b): the conversation goes with its proposals, and is final.
  func delete(_ thread: ID<CoachThread>) {
    guard running?.turn.thread != thread else { return }
    do {
      if case .committed(_, let receipt) = try runner.runAct(DeleteConversation(thread)) { room?.forget(receipt.gestureId) }
    } catch { room?.report(error, write: "coachDelete") }
    forget(thread)
  }

  // A conversation gone leaves its chat as a new one, and no foot says how its last turn ended.
  func forget(_ thread: ID<CoachThread>) {
    for chat in chats.values {
      if chat.thread == thread { chat.thread = nil }
      if chat.ended?.thread == thread { chat.ended = nil }
    }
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

  // Engine §5, a seat change begins, a sign-out's question among them, which the person may still call off: a running turn ends
  // interrupted, its pass dropped, before the seat is replaced, what is typed is kept, and Coach holds until the change has
  // finished.
  func seatWillChange() async {
    seatChanges += 1
    if seatChanges == 1 { seatBefore = try? seat() }
    await engine.turn.seatWillChange()
    if let running { finished(running.turn, in: running.chat, end: nil) }
    engine.host.seatDidChange()
    keepChats()
  }

  // The change has finished. One called off, refused or failed leaves the seat as it was, and the chats with it. A sign-in
  // takes what is typed into the account, after the words the account already keeps there, whose photo stays where the chat
  // holds none, and each chat begins anew. An account that left takes the chats and their pages with it.
  func seatChangeFinished() {
    seatChanges = max(0, seatChanges - 1)
    guard seatChanges == 0 else { return }
    let (before, now) = (seatBefore, try? seat())
    seatBefore = nil
    // A seat that could not be read is taken for another.
    if let before, now == before { return }
    (reviewing, raisedAsk) = (nil, nil)

    if before?.kind == .anon, now?.kind == .bound {
      for chat in chats.values {
        (chat.seat, chat.thread, chat.ended, chat.notice) = (room?.sync.binding(), nil, nil, nil)
        if let draft = keptDraft(about: chat.about) {
          if draft.text != chat.field { chat.field = ChatDraft.joined(draft.text, chat.field) }
          chat.picture = chat.picture ?? draft.picture.flatMap(kept)
        }
        keep(chat)
      }
    } else {
      room?.closeChats()
      (chats, images) = ([:], [:])
    }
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
    let ports = CoachTelemetry(telemetry: telemetry, truncated: { [weak host] in host?.lastEnd?.truncated ?? false })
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
    runtime.roadmapBinding.coach = coach
    return coach
  }
}

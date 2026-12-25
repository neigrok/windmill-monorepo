import Foundation
import UIKit
import Observation
import Agent
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncObservation
import WindmillPlatform

// Roadmap Coach in the iPhone's room (roadmap-ios.md §8; Roadmap · iOS section 11): the chats the phone holds and which of
// them a door opens (`CoachChat.swift`), the one turn that runs on the Coach engine for one of them, whichever screen stands,
// the direct writes it makes with their receipts, History, and what the AI service lets this phone ask.
@Observable @MainActor final class RoadmapCoach: RoadmapTurnHost.Listener, CapFollowing {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // What the AI service lets this phone ask, said in the band slot above the composer (11.19a to 11.21), each in the board's
  // words; the states no board draws in gym Coach's.
  enum Notice: Equatable, CoachRefusing {
    case offline
    // A cap of the allowance, and whether that is Windmill One's own.
    case allowanceUsed(signedIn: Bool, renews: Instant?, ofWindmillOne: Bool = false)
    // An allowance that refused a request with something of it left: earlier requests hold the rest until their cost is
    // confirmed, or the request needs more than is left.
    case allowanceHeld(signedIn: Bool, ofWindmillOne: Bool = false)
    case allowanceShort(signedIn: Bool, ofWindmillOne: Bool = false)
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
        let ofWindmillOne = allowance?.tier == "one"
        switch allowance?.shortfall {
        case .held: self = .allowanceHeld(signedIn: signedIn, ofWindmillOne: ofWindmillOne)
        case .tooLarge: self = .allowanceShort(signedIn: signedIn, ofWindmillOne: ofWindmillOne)
        case .spent, nil:
          let renews = code.flatMap { allowance?.liftsAtMs(refused: $0) }.map(Instant.init(ms:))
          self = .allowanceUsed(signedIn: signedIn, renews: renews, ofWindmillOne: ofWindmillOne)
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
      case .allowanceUsed(let signedIn, let renews, _):
        if !signedIn { String(localized: "You have used all of your AI allowance. Sign in to continue.") }
        else if let renews {
          String(localized: "You have used all of your AI allowance. It renews on \(Date(timeIntervalSince1970: Double(renews.ms) / 1_000).formatted(.app().day().month(.wide))).",
                 comment: "Coach's notice when the allowance is spent, signed in: the day it renews")
        } else { String(localized: "You have used all of your AI allowance.") }
      case .allowanceHeld(let signedIn, _):
        Self.continued(String(localized: "Your earlier AI requests hold the rest of your AI allowance until their cost is confirmed, at most 10 minutes after each began."),
                       signedIn: signedIn)
      case .allowanceShort(let signedIn, _):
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

    // Whether the service is asked for the allowance again while this stands: what it says may have ended since.
    var isAskedAgain: Bool {
      switch self {
      case .offline, .allowanceUsed, .allowanceHeld, .allowanceShort, .capacityUsed: true
      case .busy, .signIn, .update, .switchedOff, .didNotAnswer, .photo, .photoUnloaded: false
      }
    }

    var endsWithWindmillOne: Bool {
      switch self {
      case .allowanceUsed(_, _, let ofWindmillOne), .allowanceHeld(_, let ofWindmillOne), .allowanceShort(_, let ofWindmillOne): !ofWindmillOne
      case .capacityUsed: true
      case .offline, .busy, .signIn, .update, .switchedOff, .didNotAnswer, .photo, .photoUnloaded: false
      }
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
  struct Proposal: Equatable {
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

  // The turn this phone runs: its records, the chat it was asked in, and the line that says what it does now, none before
  // its first call.
  struct Running {
    let turn: RoadmapDomain.OpenTurn.Turn
    let chat: Chat
    var line: String?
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
  // How far the account has come to Windmill One, which a cap is judged by.
  let reach: @MainActor () -> WindmillOneReach
  weak var room: RoadmapModel?

  // The chats of the seat, by what each is about.
  @ObservationIgnored var chats: [About: Chat] = [:]
  var running: Running?
  // The turn that ended last, until its end has reached the chat, which draws the answer as it was being written till then.
  private(set) var ending: Running?
  // How many turns ended while the app lives, by which the last of them is known.
  @ObservationIgnored var endings = 0
  var reviewing: Review?
  // The running answer's words as the engine hands them over, ahead of its record.
  var live: (message: ID<CoachMessage>, text: String)?
  // The ask to turn Coach on a send raised over its chat, with the suggestion's words it sends, none for the field's.
  private(set) var raisedAsk: (ask: AiAsk, chat: Chat, words: String?)?
  // Coach's records as its views last brought them, which History, What Coach Read and every chat that stands are read from.
  private(set) var records: ConversationRecords?
  // The proposals the chats and the review have shown, by their ids, each as its changes fold over the roadmaps as they stand.
  private(set) var proposals: [ID<CoachProposal>: Proposal] = [:]
  // The view of each type of Coach's records, kept so it stays live, and the observation now live over them: one begun later
  // ends the one before it.
  @ObservationIgnored var views: [String: RecordsView] = [:]
  @ObservationIgnored var watch = 0
  // The standing roadmaps since the room last read the person's (`CoachStanding.swift`), none until they are asked for; the
  // roadmaps the turn that runs has written; and what each of `proposals` was read from over them.
  @ObservationIgnored var roadmaps: StandingRoadmaps?
  @ObservationIgnored var written: Set<String> = []
  @ObservationIgnored var folded: [ID<CoachProposal>: Conversation.Shown] = [:]
  // What the phone keeps for conversations and roadmaps that have gone waits for its copy to catch up with its log.
  @ObservationIgnored var owesForgetting = false
  // Each photo this phone keeps, decoded once, by its id; none for one it does not keep.
  @ObservationIgnored var images: [String: UIImage?] = [:]
  // The photos whose read failed, which draw as unavailable until `readShown` has them asked for again.
  private(set) var unreadPhotos: Set<String> = []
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
       freshness: @escaping @MainActor () -> SyncFreshness, reach: @escaping @MainActor () -> WindmillOneReach) {
    self.runner = runner; self.engine = engine; self.profile = profile; self.telemetry = telemetry; self.seat = seat
    self.installation = installation; self.online = online; self.services = services; self.freshness = freshness; self.reach = reach
    engine.host.listener = self
    followReach()
  }

  // MARK: - Asking

  // Engine §7: before a question is sent, the allowance says whether one could be asked about it, and once more where the
  // chat says that none could; while Coach is not turned on, it is not read.
  func readAllowance(in chat: Chat) async {
    guard services.answers.coach.isOn, let seat = try? seat(), chat.notice?.isAskedAgain ?? true else { return }
    guard let profile = try? profile.profile(seat: seat.kind, about: chat.about.treeId, writes: writes(about: chat.about)) else { return }
    guard let allowance = try? await engine.client.allowance(profile: profile, seat: seat), let code = try? allowance.member("code").asString() else { return }
    chat.notice = code == "ok" ? nil : Notice(code: code, allowance: AiAllowance(service: allowance), signedIn: seat.kind == .bound)
  }

  // A cap that stands no more goes from the chats that say it.
  func dropCaps(at come: WindmillOneReach) {
    for chat in chats.values where chat.said?.stands(at: come) == false { chat.notice = nil }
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
    let tools = RoadmapToolHost(runner: runner, about: about.treeId, standing: self)
    self.tools = tools
    engine.host.next = RoadmapTurnHost.Opened(turn: turn, about: about.treeId, step: about.step, seat: seat, tools: tools)
    asked = (question, picture)
    ending = nil
    chat.field = ""
    if picture != nil { chat.picture = nil }
    keep(chat)
    (chat.thread, chat.ended, chat.notice) = (turn.thread, nil, nil)
    running = Running(turn: turn, chat: chat)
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
    ending = running
    running = nil
    closeTools()
    let held = try? runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).find(turn.coach, in: .drawn) }
    let withdrawn = held == nil
    // One taken back leaves the chat, and one let go of as it ran is another device's to end: the chat says so at once.
    if withdrawn || held?.state == .running { stopWriting() }
    settleEnding()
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

  // An ability is called. One that has no line of its own, and one this app does not know, says none: Coach is thinking.
  func calling(_ ability: String) {
    running?.line = RoadmapAbilityName(rawValue: ability).flatMap(Self.line)
  }

  // A direct write landed, and the engine keeps nothing more of the act.
  func wrote(_ receipt: WriteReceipt) {
    do { try tools?.forget(receipt) } catch { room?.report(error, write: "coachWrite") }
  }

  // The step line a foot and the chat show while a turn runs: what Coach does now in the app's words, never the model's. No
  // turn of the iPhone fills the New step form's draft.
  static func line(of ability: RoadmapAbilityName) -> String? {
    switch ability {
    case .getTree: String(localized: "Reading your roadmap…")
    case .getNodes: String(localized: "Reading some steps…")
    case .findNodes: String(localized: "Searching your roadmap…")
    case .getProgress: String(localized: "Reading your progress…")
    case .getDiagnostics: String(localized: "Checking your roadmap…")
    case .listTrees: String(localized: "Reading your roadmaps…")
    case .setProgress: String(localized: "Marking a step…")
    case .updateNode: String(localized: "Changing a step…")
    case .createNode: String(localized: "Adding a step…")
    case .connect: String(localized: "Linking two steps…")
    case .proposeRoadmapChange: String(localized: "Writing a proposal…")
    case .draftStep: nil
    }
  }

  // The turn's tool host closes: the engine keeps nothing more of what it wrote.
  func closeTools() {
    do { try tools?.close() } catch { room?.report(error, write: "coachWrite") }
    (tools, written) = (nil, [])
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
  func kept(_ picture: String) throws -> CoachPictureRow? {
    CoachPictureRow(id: picture, json: try runner.read(CoachMessage.scope) { try $0.device(CoachPicture.rowKey(picture)) })
  }

  // The photo a message sent from this phone keeps here, asked of the store once, and again only where that read failed.
  func image(_ picture: CoachPicture) -> UIImage? {
    if let decoded = images[picture.id] { return decoded }
    guard !unreadPhotos.contains(picture.id) else { return nil }
    guard let row = reported({ try kept(picture.id) }) else {
      unreadPhotos.insert(picture.id)
      return nil
    }

    let decoded = row.flatMap { UIImage(data: $0.original) }
    images[picture.id] = .some(decoded)
    return decoded
  }

  // The photo a draft holds, decoded once.
  func image(of row: CoachPictureRow) -> UIImage? {
    if let decoded = images[row.id] { return decoded }
    let decoded = UIImage(data: row.original)
    images[row.id] = .some(decoded)
    return decoded
  }

  // MARK: - Proposals

  // The proposals before the person, on the cards of the chats that stand and in the review, each read once until it or the
  // roadmaps move. One whose chat closed stays as it was, for the page that goes, and is read again as it is next shown. One
  // whose read failed stays as it was too, and is read again as the records or the roadmaps next move or a page is next shown,
  // and so are a photo and a chat's kept draft whose read failed, and what was typed in a chat whose write did is kept.
  func readShown() {
    if !unreadPhotos.isEmpty { unreadPhotos = [] }
    for chat in chats.values {
      takeKept(chat)
      if chat.owesKeeping, chat.keeping == nil { keep(chat) }
    }
    let carded = openChats.flatMap { $0.conversation?.proposals ?? [] }
    let reviewed = reviewing.flatMap { reviewing in reported { try records?.proposal(reviewing.proposal) } ?? nil }
    for shown in carded + [reviewed].compactMap({ $0 }) where folded[shown.proposal.id] != shown {
      guard let read = reported({ try read(shown) }) else { continue }

      folded[shown.proposal.id] = shown
      if read != proposals[shown.proposal.id] { proposals[shown.proposal.id] = read }
    }
  }

  // The card and the review of one proposal over the standing roadmaps: its rows from the review where its changes fold, else
  // from the record without opening the copy, a roadmap still arriving or gone among them; none for a record that names no
  // roadmap.
  func read(_ shown: Conversation.Shown) throws -> Proposal? {
    let record = shown.proposal
    guard let treeId = record.treeId else { return nil }

    let standing = try standing()
    return shown.state == .applied && !record.undone
      ? try applied(record, to: treeId, in: standing) : try suggested(record, shown.state, of: treeId, over: standing)
  }

  func suggested(_ record: CoachProposal, _ state: CoachProposalState, of treeId: String, over standing: StandingRoadmaps) throws -> Proposal {
    let review = try? ProposalReview.over(standing, treeId: treeId, changes: record.changes).get()
    let rows = review?.rows ?? ProposalReview.recorded(standing, treeId: treeId, changes: record.changes)
    let deleted = review == nil ? ProposalReview.deleted(standing, treeId: treeId, changes: record.changes) : []
    let words = try review.map { try ReplacedWords(by: $0.rows, of: treeId, over: standing, reading: runner) }
    return Proposal(record: record, state: state, review: review, rows: rows, deleted: deleted, words: words)
  }

  func applied(_ record: CoachProposal, to treeId: String, in standing: StandingRoadmaps) throws -> Proposal {
    let words = try runner.read(CoachProposal.scope) { try ReplacedWords(of: record.id, in: $0) }
    let (rows, review) = ProposalReview.applied(record.changes, to: treeId, over: words, in: standing)
    return Proposal(record: record, state: .applied, review: review, rows: rows, deleted: [], words: words)
  }

  // The proposal the review shows.
  var reviewed: Proposal? { reviewing.flatMap { proposals[$0.proposal] } }

  // An applied card opens its record (F.34), in the review's sheet.
  func openRecord(_ id: ID<CoachProposal>) {
    reviewing = Review(proposal: id, seat: room?.sync.binding())
    readShown()
    telemetry.event("roadmap_proposal_review_opened", properties: ["decision": CoachProposalState.applied.rawValue])
  }

  // The words a proposal replaced, copied from its record.
  func copy(_ words: String) {
    room?.clipboard.copy(words)
    telemetry.event("roadmap_proposal_words_copied")
  }

  // Review (11.10): the review sheet over the chat. Opening it marks out of date a proposal whose changes no longer fold
  // (11.11c, R-17), and one it cannot open yet says why, as an Apply would (11.14b, 11.14d).
  func review(_ id: ID<CoachProposal>) {
    reviewing = Review(proposal: id, seat: room?.sync.binding())
    readShown()
    reviewOpening(id)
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

  // The copy changed under an open review: where its pending proposal stops folding, the opening runs
  // again, so the proposal is out of date at once and never later rejected.
  func reviewAgain() {
    guard let reviewing, reviewing.refused == nil, let reviewed, reviewed.state == .pending, reviewed.review == nil else { return }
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
    let read = reviewed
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
      // The card says Applied by the device's applying row until the record does. The row is settled at once; one a failure
      // leaves is settled as Coach starts.
      readApplying()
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
    (error as? CommitFailure)?.kind == .storeFailure || error is RoadmapModel.UnreadableView ? "storage" : "unexpected"
  }

  // MARK: - Reading the records

  // Reads what the views of Coach's records hold, and again once any of them changes.
  func observe() {
    watch += 1
    let current = watch
    reported { try readRecords() }
    withObservationTracking {
      for view in views.values { _ = view.state }
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.watch == current else { return }
        self.observe()
      }
    }
  }

  // Coach's records once every view of them has loaded. No view brings the rows of the Applies yet to settle, which are read
  // as the proposals move.
  func readRecords() throws {
    let threads = try drawn(CoachThread.type)
    let messages = try drawn(CoachMessage.type)
    let fates = try drawn(CoachWriteFate.type)
    let proposals = try drawn(CoachProposal.type)
    guard let threads, let messages, let fates, let proposals else { return }

    let held = proposals == records?.proposals ? records?.applying : nil
    let applying = try held ?? runner.read(CoachProposal.scope) { try $0.devices(prefix: ApplyingRow.prefix) }
    take(ConversationRecords(threads: threads, messages: messages, fates: fates, proposals: proposals, applying: applying))
  }

  // What the view of one type of Coach's records holds, none until it has loaded.
  func drawn(_ type: String) throws -> [Record]? {
    guard let view = try views[type] ?? room?.records(CoachThread.scope, type) else { return nil }
    views[type] = view
    switch view.state {
    case .loading: return nil
    case .loaded(let snapshot): return snapshot.records
    case .failed: throw RoadmapModel.UnreadableView()
    }
  }

  func readApplying() {
    guard let records, let applying = reported({ try runner.read(CoachProposal.scope) { try $0.devices(prefix: ApplyingRow.prefix) } }) else { return }
    take(ConversationRecords(threads: records.threads, messages: records.messages, fates: records.fates, proposals: records.proposals, applying: applying))
  }

  // The records as they are now: a turn that ended is drawn as it ended, a conversation gone, deleted on another device among
  // the ways, leaves its chat, and the chats that stand and an open review follow. What the phone kept for a conversation or a
  // proposal that went goes too.
  func take(_ read: ConversationRecords) {
    guard read != records else { return }
    let threadsGone = Self.gone(from: records?.threads, in: read.threads).map(ID<CoachThread>.init)
    let proposalsGone = Self.gone(from: records?.proposals, in: read.proposals).map(ID<CoachProposal>.init)
    records = read

    settleEnding()
    for thread in threadsGone { forget(thread) }
    for proposal in proposalsGone where folded.removeValue(forKey: proposal) != nil { proposals[proposal] = nil }
    followChats()
    reviewAgain()

    if !threadsGone.isEmpty || !proposalsGone.isEmpty { forgetKept() }
  }

  // The records the phone drew before and draws no more. One a send has just opened is not drawn yet, and has not gone.
  static func gone(from before: [Record]?, in now: [Record]) -> [RecordID] {
    guard let before, before != now else { return [] }
    let stands = Set(now.filter(\.isVisible).map(\.id))
    return before.filter { $0.isVisible && !stands.contains($0.id) }.map(\.id)
  }

  // The room read the person's roadmaps again: the proposals shown fold over them as they are now, what was typed about a step
  // that has gone goes on elsewhere, an open review follows, and once a roadmap `left` the list so does what was kept for it.
  func roadmapsRead(left: Bool) {
    (roadmaps, folded) = (nil, [:])
    readShown()
    followSteps()
    reviewAgain()
    if left { forgetKept() }
  }

  // The turn the chat draws as being written: the one that runs, or the one whose end has yet to reach it.
  var writing: Running? { running ?? ending }

  // The turn that ended is drawn as its message says, once the records hold that end.
  func settleEnding() {
    guard let ending, let message = reported({ try records?.message(ending.turn.coach) }) ?? nil, message.state != .running else { return }
    stopWriting()
  }

  func stopWriting() {
    if live?.message == ending?.turn.coach { live = nil }
    ending = nil
  }

  // What this phone kept of the words its Applies replaced goes with the conversation or the roadmap it belonged to, and what
  // was typed about a roadmap goes with that one: at once, or, while the copy is behind its log and cannot say what went, as
  // a later sweep finds it caught up.
  func forgetKept() {
    do { _ = try runner.runAct(ForgetReplacedWords()) } catch { telemetry.failure("roadmap-coach-apply", kind: Self.kind(error)) }
    do { _ = try runner.runAct(ForgetChatDrafts()) } catch { room?.report(error, write: "coachDraft") }
    owesForgetting = reported { try runner.read(CoachThread.scope) { try !$0.caughtUpWithItsLog() } } ?? true
  }

  // A read of Coach's records that failed reports once for each kind while the room lives, and reads as nothing.
  @discardableResult
  func reported<T>(_ read: () throws -> T) -> T? {
    do { return try read() } catch {
      if readFailures.insert(Self.kind(error)).inserted { telemetry.failure("roadmap-coach-read", kind: Self.kind(error)) }
      return nil
    }
  }

  // The moment by the phone's clock, which History's day words read.
  func now() -> Instant? {
    try? runner.moment().now
  }

  // What Coach read for one answer (11.8).
  func calls(of message: ID<CoachMessage>) -> [CoachCall] {
    (reported { try records?.message(message)?.calls } ?? nil) ?? []
  }

  // History (11.7): every conversation, those of the roadmap it was opened over first.
  func history(under current: String?) -> CoachHistory? {
    reported { try records.map { try CoachHistory($0, current: current) } } ?? nil
  }

  // Delete, once History has asked (11.7b): the conversation goes with its proposals, and is final.
  func delete(_ thread: ID<CoachThread>) {
    guard running?.turn.thread != thread else { return }
    do {
      if case .committed(_, let receipt) = try runner.runAct(DeleteConversation(thread)) { room?.forget(receipt.gestureId) }
    } catch { room?.report(error, write: "coachDelete") }
    forget(thread)
  }

  // A conversation gone leaves its chat as a new one, and no foot says how its last turn ended. Its photos go with it, and
  // those of the others are decoded as they are next drawn.
  func forget(_ thread: ID<CoachThread>) {
    images = [:]
    for chat in chats.values {
      if chat.thread == thread { chat.thread = nil }
      if chat.ended?.thread == thread { chat.ended = nil }
    }
  }

  // MARK: - The process and the seat

  // Engine §5: as the room starts, each turn this replica marks is read back, and a turn nobody ends is ended once its
  // record has stood thirty minutes by the server's clock. Coach follows its records from here on.
  func start() {
    guard sweep == nil else { return }
    // §7: a row found `applying` names an act that landed; its proposal is settled applied.
    do { _ = try runner.runAct(SettleApplying()) } catch { telemetry.failure("roadmap-coach-apply", kind: Self.kind(error)) }
    // The photos of a conversation deleted on another device, whose messages left by a pull, leave this phone too.
    do { _ = try runner.runAct(SweepPictures()) } catch { telemetry.failure("roadmap-coach-turn", kind: Self.kind(error)) }
    forgetKept()
    observe()
    sweep = Task { [weak self] in
      await self?.recover()
      while !Task.isCancelled {
        self?.endStale()
        if self?.owesForgetting == true { self?.forgetKept() }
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

  // The change has finished. One called off, refused or failed leaves the seat as it was, and the chats with it. At a sign-in
  // each chat begins anew with its row as the account now holds it: the engine joined what was typed signed out to the
  // account's own words there, or deleted it with a Discard. An account that left takes the chats and their pages with it.
  func seatChangeFinished() {
    seatChanges = max(0, seatChanges - 1)
    guard seatChanges == 0 else { return }
    let (before, now) = (seatBefore, try? seat())
    seatBefore = nil
    // A seat that could not be read is taken for another.
    if let before, now == before { return }
    (reviewing, raisedAsk, roadmaps) = (nil, nil, nil)
    // The copy now the room's may keep words of what went while the phone was elsewhere.
    owesForgetting = true

    if before?.kind == .anon, now?.kind == .bound {
      for chat in chats.values {
        // The row holds what it was given signed out, joined by the store to the account's own, so the chat takes it whole and
        // brings only what the row was never given.
        if !chat.owesKeeping { (chat.field, chat.picture) = ("", nil) }
        (chat.seat, chat.awaitsKept) = (room?.sync.binding(), true)
        (chat.thread, chat.ended, chat.notice) = (nil, nil, nil)
        keep(chat)
      }
    } else {
      room?.closeChats()
      (chats, images, proposals, folded) = ([:], [:], [:], [:])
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
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, services: AiServicesModel,
                   reach: @escaping @MainActor () -> WindmillOneReach) throws -> RoadmapCoach {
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
                             services: services, freshness: { (try? engine.read(CoachThread.scope) { try $0.freshness() }) ?? SyncFreshness() },
                             reach: reach)
    runtime.roadmapBinding.coach = coach
    return coach
  }
}

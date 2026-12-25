import Foundation
import Observation
import DomainKit
import GymDomain
import SyncCore
import SyncEngine
import SyncObservation
import SyncSchema
import WindmillPlatform

// The conversation the room is on: its messages as the engine holds them, the composer's draft as this phone keeps it, and
// the one turn the phone runs through Coach. One instance serves the room; History opens another conversation
// into it, and a fresh canvas keeps the previous one in the archive.
@Observable @MainActor final class CoachConversation {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // Where the room stands: the Coach tab, or the open workout's own stack. An ask to turn Coach on stands over one of them.
  enum Place {
    case tab, workout
  }

  let gym: GymModel
  var owner: String?
  // The words in the field, observed apart from the rest of the conversation: a letter redraws the field and Send, and the
  // conversation above them stands.
  private(set) var words = "" {
    didSet {
      let over = max(0, words.utf8.count - textLimit)
      if over != tooLongBy { tooLongBy = over }
    }
  }
  private var rest = CoachSaved()
  // The conversation on screen whole, as the archive keeps it.
  var saved: CoachSaved {
    var whole = rest
    whole.text = words
    return whole
  }
  // What the room draws of it beside its words.
  var threadId: String { rest.threadId }
  var attachment: CoachAttachment? { rest.photo }
  var phoneDrafts: [CoachPhoneDraft] { rest.phoneDrafts ?? [] }
  var onboarding: [CoachOnboardingRecord] { rest.onboarding ?? [] }
  var rejectedDrafts: [String] { rest.rejectedDrafts ?? [] }
  // The draft's photo as its file holds it; none beside a photo the draft names is one this phone no longer has.
  private(set) var photo: Data?
  // The conversation on screen as the archive holds it.
  @ObservationIgnored private var kept = CoachSaved()
  var error: String?
  var draftReadable = true
  // A question on its way to its record, drawn at its place in the conversation until the record is there.
  struct Pending {
    let place: Int
    let text: String
    let photo: (CoachAttachment, Data)?
  }

  // A send between its admission and its record, while the composer holds still.
  var sending = false
  private var asked: Pending?
  // Which conversation is on screen; its first turn gives it the engine's id and leaves it the same one.
  private(set) var canvas = 0
  // The ask to turn Coach on a send raised while Coach is not on, over the place it came from; the question waits in the field.
  private(set) var raisedAsk: (ask: AiAsk, over: Place)?
  @ObservationIgnored var messagesView: RecordsView?
  @ObservationIgnored var threadsView: RecordsView?
  @ObservationIgnored var allMessagesView: RecordsView?
  @ObservationIgnored private var follows = false

  init(gym: GymModel) { self.gym = gym }

  var archives: CoachArchives { gym.coachArchives }
  var coach: GymCoach? { gym.coach }
  var anonymous: Bool { gym.isAnonymous }
  var seat: String? {
    guard !gym.accountTransition, !gym.authPaused else { return nil }
    return gym.seat.owner
  }
  var available: Bool { seat != nil }
  var allowed: Bool { available && owner == seat }
  // The replica this phone writes: a running Coach message of another's is answering on another device (Coach §4.5).
  var replica: String? { gym.seat.replica }
  var thread: ID<CoachThread>? { rest.conversation.map { ID(RecordID($0)) } }
  var refusal: CoachTurnRefusal? { coach?.refusal }
  // A refusal the composer stays closed on, at the log's moment.
  var closed: Bool { coach?.closed(at: gym.dates.moment.now.ms) ?? false }
  var canCompose: Bool { allowed && draftReadable && !closed }
  // How far the draft runs past the question bound (Coach §4.1), in bytes; the composer refuses it as it is typed.
  private(set) var tooLongBy = 0
  // The turn in flight is this conversation's, or another's, which the band names.
  var asking: Bool { sending || (thread != nil && coach?.running?.turn.thread == thread) }
  var answeringElsewhere: Bool { coach?.running != nil && !asking }
  var stopping: Bool { asking && coach?.stopping == true }
  var reconnecting: Bool { asking && coach?.reconnecting == true }
  var textLimit: Int { CoachRules.maxQuestionBytes }
  var offline: Bool { CoachFixture.offline || gym.runtime?.gymEngine.status.online == false }

  // The conversation's messages in the order they were said, as the engine draws them.
  var messages: [CoachMessage] {
    guard case .loaded(let snapshot)? = messagesView?.state else { return [] }
    return snapshot.records.compactMap { try? CoachMessage(Fields($0)) }.inOrder
  }
  // The conversation on screen is still being read from this phone.
  var isReading: Bool { messagesView?.state == .loading }
  // Only while the send or its turn runs: a conversation emptied later, on another phone, brings no question back.
  var pending: Pending? {
    guard asking, let asked, messages.count <= asked.place else { return nil }
    return asked
  }
  var threads: [CoachThread] {
    guard case .loaded(let snapshot)? = threadsView?.state else { return [] }
    return snapshot.records.compactMap { try? CoachThread(Fields($0)) }
  }
  var allMessages: [CoachMessage] {
    guard case .loaded(let snapshot)? = allMessagesView?.state else { return [] }
    return snapshot.records.compactMap { try? CoachMessage(Fields($0)) }
  }
  // The first-run greeting stands until Coach accepts a first message; it steps aside while one is on its way.
  var showsGreeting: Bool {
    !asking && rest.acceptedFirstMessage != true && messages.isEmpty && !onboarding.contains { $0.response?.status == "completed" }
  }
  var hasConversation: Bool { saved.hasContent }
  // What the archive has yet to hold: words whose write failed, or the first ones a handoff gave the field.
  var unkept: CoachSaved? { saved.hasContent && saved != kept ? saved : nil }
  // The Coach message whose calls proposed it, as the room scrolls to its card; none when no answer here did.
  func proposalTurn(_ id: String) -> AnyHashable? {
    messages.first { message in message.calls.contains { call in call.outcome == .ok && call.created.contains { $0.id.description == id } } }?.id.description
  }
  // Why Send stands dimmed: no connection, a cap the composer stays closed on, or a draft this phone cannot read.
  var sendHint: String? {
    if offline { return CoachCopy.offline }
    if let refusal, closed { return refusal.sentence }
    return draftReadable ? nil : CoachCopy.unreadableDraft
  }

  // MARK: - The owner and its archive

  // The screen that shows the conversation has it follow its seat, as it appears: it turns to the seat before the call
  // returns, and from then on by itself, a turn after what the seat is read from changes, so changes that come together
  // end in one turn to the last. SwiftUI makes one with every room it draws and keeps the first: the others never follow.
  func follow() {
    guard !follows else { return }
    follows = true
    turnWithSeat()
  }

  private func turnWithSeat() {
    withObservationTracking { _ = seat } onChange: { [weak self] in
      Task { @MainActor [weak self] in self?.turnWithSeat() }
    }
    activate()
  }

  // The seat's own conversation and draft; while the account changes there is no seat, and the draft on screen stays
  // where it is (board 08.6) until the next seat's own replaces it.
  func activate() {
    let next = seat
    if next != owner {
      owner = next; error = nil; sending = false
      turnedTo()
      guard let next else { observe(); return }
      hold(CoachSaved()); draftReadable = true
      do { hold(try archives.read(next)) }
      catch { draftReadable = false; self.error = CoachCopy.unreadableDraft; gym.report("gym_read", error) }
    }
    observe()
  }

  // Another conversation takes the screen.
  func turnedTo() {
    canvas += 1
    asked = nil
  }

  // The views the room reads: this conversation's messages, and every thread and message for History.
  func observe() {
    guard let engine = gym.runtime?.gymEngine else { return }
    do {
      messagesView = try thread.map { try engine.records(Gym.scope, Gym.Types.message, where: "threadId", is: $0.record, .drawn) }
      threadsView = try engine.records(Gym.scope, Gym.Types.thread, .drawn)
      allMessagesView = try engine.records(Gym.scope, Gym.Types.message, .drawn)
    } catch { gym.report("gym_read", error) }
  }

  // The conversation on screen is `next`, as the archive gave it or took it.
  private func hold(_ next: CoachSaved) {
    if next.photo != rest.photo {
      do { photo = if let owner, let attachment = next.photo { try archives.photo(attachment.id, account: owner) } else { nil } }
      catch { photo = nil; gym.report("gym_read", error) }
    }
    show(next); kept = next
  }

  private func show(_ next: CoachSaved) {
    var beside = next
    beside.text = ""
    if beside != rest { rest = beside }
    if next.text != words { words = next.text }
  }

  // `photo` is the one the draft names since this change.
  @discardableResult func keep(_ next: CoachSaved, photo: Data? = nil, replacing previous: String? = nil, failure: String) -> Bool {
    guard let owner, allowed else { return false }
    do { try archives.write(next, photo: photo, account: owner, replacing: previous); hold(next); return true }
    catch { self.error = failure; gym.report("gym_action", error); return false }
  }
  func reloadDraft() {
    guard let owner, allowed else { return }
    do { hold(try archives.read(owner)); draftReadable = true; error = nil; observe() }
    catch { self.error = CoachCopy.unreadableDraft; gym.report("gym_read", error) }
  }

  // MARK: - The draft

  func edit(_ text: String) {
    guard text != saved.text else { return }
    var next = saved; next.text = text
    if !keep(next, failure: String(localized: "Your draft couldn’t be saved. Try again.")) { words = text }
  }
  func addPhoto(_ data: Data) throws {
    let (attachment, bytes) = try CoachPhotoPreparation.prepare(data)
    var next = saved; next.photo = attachment
    if keep(next, photo: bytes, failure: String(localized: "Your draft couldn’t be saved. Try again.")) { gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "photo_selected"]) }
  }
  func removePhoto() {
    var next = saved; next.photo = nil
    if keep(next, failure: String(localized: "Your draft couldn’t be saved. Try again.")) { gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": "photo_removed"]) }
  }
  // A draft an earlier version kept takes the field, and what the field held is kept in its place.
  func continueDraft(_ index: Int) {
    guard let drafts = saved.phoneDrafts, drafts.indices.contains(index) else { return }
    let draft = drafts[index]
    let previous = CoachPhoneDraft(text: saved.text, photo: saved.photo, setupChoice: saved.setupChoice)

    var next = saved
    next.text = draft.text; next.photo = draft.photo; next.setupChoice = draft.setupChoice
    next.phoneDrafts?.remove(at: index)
    if !previous.text.isEmpty || previous.photo != nil { next.phoneDrafts?.append(previous) }
    keep(next, failure: String(localized: "Your draft couldn’t be opened. Try again."))
  }
  @discardableResult func chooseSetup(_ choice: CoachSetupChoice) -> Bool {
    guard allowed, draftReadable, !asking else { return false }
    var next = saved; next.setupChoice = choice
    guard keep(next, failure: String(localized: "Your setup choice couldn’t be saved. Try again.")) else { return false }
    gym.telemetry.event("gym_setup_step", properties: ["screen": "coach", "action": choice.rawValue])
    return true
  }
  func noteOffline() {
    if offline, !asking, error == nil { error = CoachCopy.offline }
  }
  func noteOnline() {
    if MessageCause(error) == .coachOffline { error = nil }
  }

  // MARK: - A turn

  // Coach §4.1: the question and its picture go to Coach; once the turn is recorded the field clears and this conversation
  // is the thread the turn opened. A refused send keeps the draft, and Coach's refusal says why. While Coach is not turned
  // on, a send asks to turn it on first, and nothing leaves the phone.
  func send(from place: Place) {
    guard allowed, draftReadable, !asking, !answeringElsewhere, let coach, tooLongBy == 0, CoachCopy.sendable(saved.text, photo: saved.photo != nil) else { return }
    if closed { return }
    guard saved.photo == nil || self.photo != nil else { error = CoachPhotoPreparation.unavailable; return }
    let question = saved.text.trimmingCharacters(in: .whitespacesAndNewlines)
    let photo = saved.photo.flatMap { attachment in self.photo.map { (attachment, $0) } }

    // A read of the account's answers in flight may still change Coach's: the send holds still until it lands, then goes on as pressed.
    if gym.aiServices.readInFlight {
      sending = true
      asked = Pending(place: messages.count, text: question, photo: photo)
      Task {
        await gym.aiServices.settle()
        sending = false
        asked = nil
        send(from: place)
      }
      return
    }

    if let ask = gym.aiServices.ask(at: .sendToCoach) {
      raisedAsk = (ask, place)
      return
    }
    let picture: CoachPictureRow?
    do { picture = try photo.map { try CoachPhotoPreparation.modelCopy(of: $1, attachment: $0) } }
    catch { self.error = (error as? AppFailure)?.message ?? CoachPhotoPreparation.unavailable; return }
    let owner = owner, before = saved.threadId
    sending = true; error = nil
    asked = Pending(place: messages.count, text: question, photo: photo)
    Task {
      defer { sending = false }
      let turn = await coach.send(question, picture: picture, thread: thread) { turn in
        self.restore(turn, question: question, photo: photo)
      }
      guard self.owner == owner, allowed else { return }
      guard let turn else {
        asked = nil
        error = coach.error
        if coach.refusal == .absent { gym.coachUnavailable = true }
        return
      }
      adopt(turn, from: before)
    }
  }

  // The ask that stands over `place`, none where it was raised elsewhere.
  func ask(over place: Place) -> AiAsk? {
    guard let raisedAsk, raisedAsk.over == place else { return nil }

    return raisedAsk.ask
  }

  // The ask answered: after Turn on the waiting question goes with no second press (37a), after Not now it stays in the field (37b).
  func answered(_ ask: AiAsk, _ answer: AiPosition?) {
    guard let raisedAsk, raisedAsk.ask == ask else { return }

    self.raisedAsk = nil
    if answer == .on { send(from: raisedAsk.over) }
  }

  // The place gone, its ask goes unanswered with it: the next send asks again.
  func withdrawAsk(over place: Place) {
    if raisedAsk?.over == place { raisedAsk = nil }
  }

  // A turn the AI service refused before it started never happened: the question and its photo return to the field, and a
  // conversation the turn had opened for them is gone with it.
  func restore(_ turn: OpenTurn.Turn, question: String, photo: (CoachAttachment, Data)?) {
    asked = nil
    guard saved.conversation == turn.thread.description else { return }
    var next = saved
    next.text = question; next.photo = photo?.0
    let stands = (try? gym.runner.read(Gym.scope) { try $0.repository(CoachThread.self).find(turn.thread, in: .drawn) != nil }) ?? false
    if !stands { next.conversation = nil; next.threadId = UUID().uuidString }
    keep(next, photo: photo?.1, replacing: saved.threadId, failure: String(localized: "Your message couldn’t be saved. Try again."))
    observe()
  }

  // The turn's thread becomes this conversation's, under the engine's id; the field clears, since the question is a message now.
  func adopt(_ turn: OpenTurn.Turn, from previous: String) {
    guard saved.threadId == previous else { return }
    var next = saved
    next.conversation = turn.thread.description; next.threadId = turn.thread.description
    next.text = ""; next.photo = nil; next.acceptedFirstMessage = true
    keep(next, replacing: previous, failure: String(localized: "Your message couldn’t be saved. Try again."))
    observe()
  }

  func stopResponse() {
    guard asking else { return }
    coach?.stop()
  }

  // MARK: - Conversations

  // A fresh canvas: the conversation on screen stays in the archive, and the next one starts with the owner's marks alone.
  // One the archive already holds is only left, and what it keeps is neither read nor written for that.
  @discardableResult func fresh(door: String = "new_chat", seed: String = "") -> Bool {
    guard allowed, draftReadable, let owner else {
      gym.telemetry.event("gym_action", properties: ["screen": "coach", "action": "new_chat", "door": door, "outcome": "failed"])
      return false
    }
    let unkept = unkept
    do {
      try archives.change(owner) { archive in
        if let unkept { archive.keep(unkept) }
        archive.select(nil)
      }
    } catch {
      self.error = unkept == nil ? String(localized: "Your new conversation couldn’t be opened. Try again.")
        : String(localized: "Your conversation couldn’t be kept. Try again.")
      gym.report("gym_action", error)
      gym.telemetry.event("gym_action", properties: ["screen": "coach", "action": "new_chat", "door": door, "outcome": "failed"])
      return false
    }

    hold(saved.carried)
    words = seed
    turnedTo()
    if !closed { error = nil }
    observe()
    gym.telemetry.event("gym_action", properties: ["screen": "coach", "action": "new_chat", "door": door, "outcome": "ok"])
    return true
  }

  func begin(_ handoff: CoachHandoff, from place: Place) -> Bool {
    guard allowed, draftReadable, handoff.account == owner, coach?.running == nil, fresh(door: "handoff", seed: handoff.question) else { return false }
    if handoff.send { send(from: place) }
    return true
  }

  // History's door: the archived conversation of that id, or the engine thread with nothing of this phone's beside it.
  @discardableResult func open(_ id: String) -> Bool {
    guard allowed, draftReadable, let owner else { return false }
    let unkept = unkept
    do {
      let heldByEngine = try holds(id)
      let opened = try archives.change(owner) { archive in
        if let unkept { archive.keep(unkept) }
        return archive.open(id, heldByEngine: heldByEngine)
      }
      hold(opened); error = nil
      turnedTo()
      observe()
      gym.telemetry.event("gym_action", properties: ["screen": "history", "action": "open_conversation", "outcome": "ok"])
      return true
    } catch {
      self.error = String(localized: "Your conversation couldn’t be opened. Try again.")
      gym.report("gym_read", error)
      gym.telemetry.event("gym_action", properties: ["screen": "history", "action": "open_conversation", "outcome": "failed"])
      return false
    }
  }

  // Whether the engine holds a conversation of this id, read now rather than from a view that may still be loading.
  func holds(_ id: String) throws -> Bool {
    try gym.runner.read(Gym.scope) { try $0.repository(CoachThread.self).find(ID(RecordID(id)), in: .drawn) != nil }
  }

  @discardableResult func viewAnswer() -> Bool {
    guard let running = coach?.running, open(running.turn.thread.description) else {
      gym.telemetry.event("gym_action", properties: ["screen": "coach", "action": "view_answer", "outcome": "failed"])
      return false
    }
    gym.telemetry.event("gym_action", properties: ["screen": "coach", "action": "view_answer", "outcome": "ok"])
    return true
  }

  // Deleting a conversation removes its thread and messages from the engine and its draft from this phone; the one on
  // screen gives way to a fresh canvas, its unsent draft kept.
  @discardableResult func delete(_ id: String) -> Bool {
    guard allowed, let owner, coach?.running?.turn.thread.description != id else { return false }
    if (try? holds(id)) ?? false {
      guard let outcome = gym.run(DeleteConversation(thread: ID(RecordID(id))), failure: "gym_action"), outcome.refusal == nil else {
        gym.telemetry.event("gym_action", properties: ["screen": "history", "action": "delete_conversation", "outcome": "failed"])
        return false
      }
    }
    do {
      if saved.threadId == id {
        var next = saved.carried; next.text = saved.text; next.photo = saved.photo
        try archives.write(next, account: owner, replacing: id)
        hold(next)
        turnedTo()
        observe()
      } else { try archives.change(owner) { $0.remove(id) } }
    } catch {
      self.error = String(localized: "Your deleted conversation couldn’t be cleared. Try again.")
      gym.report("gym_action", error)
      gym.telemetry.event("gym_action", properties: ["screen": "history", "action": "delete_conversation", "outcome": "failed"])
      return false
    }
    gym.telemetry.event("gym_action", properties: ["screen": "history", "action": "delete_conversation", "outcome": "ok"])
    return true
  }
}

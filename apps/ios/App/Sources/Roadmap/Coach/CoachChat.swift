import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncObservation

// The chats this phone holds while Coach lives, and which of them a door opens (Roadmap · iOS F.11, F.14, F.16, F.17). A chat
// and a turn belong to no screen: the page shows one while it stands on the room's stack, and what is typed in it, and the
// turn it asked, go on without the page. What is typed outlives the app too: the phone keeps it in its own row of the roadmap
// (`ChatDraft`) until its question is sent.
extension RoadmapCoach {
  // What a chat is about: one roadmap, one step of it, or every roadmap of the person's (no roadmap).
  struct About: Hashable {
    let treeId: String?
    var step: String?

    var tree: ID<RoadmapEntry>? { treeId.map { ID(RecordID($0)) } }
  }

  // What the phone holds of the chat about one thing: the conversation open in it, none for a new one before its first
  // question; the draft, its words and the photo it holds (11.16b); how its last turn ended, until the person sees that; why
  // it could not ask or take a photo; and what the person who opened it came to do, until its page has.
  @Observable @MainActor final class Chat {
    @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
    // To ask, with the keyboard, or to read, at the answer.
    enum Purpose {
      case ask, read
    }

    let about: About
    var thread: ID<CoachThread>? { didSet { if thread != oldValue { coach?.followChats() } } }
    // The conversation as Coach's records last held it, while the chat's page stands.
    fileprivate(set) var conversation: Conversation?
    var field = "" { didSet { if field != oldValue { coach?.keepSoon(self) } } }
    var picture: CoachPictureRow? { didSet { if picture?.id != oldValue?.id { coach?.keepSoon(self) } } }
    var ended: Ended?
    // The notice with how far the account had come to Windmill One as it was said.
    private(set) var said: SaidRefusal<Notice>?
    var notice: Notice? {
      get { said?.refusal }
      set { said = newValue.map { SaidRefusal(refusal: $0, reach: coach?.reach() ?? .without) } }
    }
    @ObservationIgnored var opened: Purpose?
    // The binding the chat's draft is read and written under: the seat's it belongs to.
    @ObservationIgnored var seat: ActiveBinding?
    // No read of what the phone kept of the chat has answered yet, so nothing is written over it.
    @ObservationIgnored var awaitsKept: Bool
    // The phone has yet to keep what the chat holds, and the pause it waits for as the person types.
    @ObservationIgnored var owesKeeping = false
    @ObservationIgnored var keeping: Task<Void, Never>?
    @ObservationIgnored private weak var coach: RoadmapCoach?

    init(about: About, seat: ActiveBinding?, kept: KeptDraft?, coach: RoadmapCoach) {
      (self.about, self.seat, self.coach) = (about, seat, coach)
      (_field, _picture, awaitsKept) = (kept?.text ?? "", kept?.picture, kept == nil)
    }

    var isBlank: Bool { TextSpec.isBlank(field) && picture == nil }
  }

  // A chat's draft as the phone keeps it, its photo with it; no words and no photo where the phone keeps none.
  struct KeptDraft {
    let text: String
    let picture: CoachPictureRow?
  }

  // How a turn ended while its chat did not stand before the person: with an answer, or with none. A foot says the latest
  // until its chat is opened or asks again, and then the one before it. A relaunch forgets them, since History keeps the
  // answers.
  struct Ended: Equatable {
    enum Outcome: String {
      case ready, failed

      var words: String {
        switch self {
        case .ready: String(localized: "Answer ready", comment: "The foot of the roadmap, once Coach has answered while its chat was closed; a tap opens the answer")
        case .failed: String(localized: "Coach couldn’t finish", comment: "The foot of the roadmap, once Coach's turn ended with no answer while its chat was closed; a tap opens the chat")
        }
      }
    }

    let thread: ID<CoachThread>?
    let outcome: Outcome
    // Its place among the turns that ended.
    let order: Int
  }

  // How long a pause in typing is before the phone keeps what was typed.
  static let keepsAfter = Duration.seconds(1)

  // Where a person opened Coach, as `roadmap_coach_opened` names it: Ask Coach at the foot of the Board or the Graph, at a
  // step's page's, or on a Board row.
  enum Entry: String {
    case foot, step, row
  }

  // The chats whose pages stand on the room's stack.
  var openChats: [Chat] { (room?.stack ?? []).compactMap(\.visit.chat).compactMap { chats[$0] } }

  // Each chat that stands reads its conversation from Coach's records, with the proposals on its cards. One that closed keeps
  // what it read, for the page that goes.
  func followChats() {
    for chat in openChats {
      let read = reported { try chat.thread.flatMap { thread in try records.flatMap { try Conversation(thread, in: $0) } } } ?? nil
      if read != chat.conversation { chat.conversation = read }
    }
    readShown()
  }

  // The chat about something, made on its first use, with what the phone kept of it. The room draws nothing by which chats
  // there are, so none is told.
  func chat(about: About) -> Chat {
    if let held = chats[about] { return held }
    let chat = Chat(about: about, seat: room?.sync.binding(), kept: reported { try keptDraft(about: about) }, coach: self)
    chats[about] = chat
    return chat
  }

  // The last of the turns that ended which the person has not seen, and its chat. Which chats there are is told to no one, but
  // a foot reads how each ended as it draws, and a chat asks, and so ends, only while the foot says that it does.
  var unseen: (chat: Chat, ended: Ended)? {
    chats.values.compactMap { chat in chat.ended.map { (chat, $0) } }.max { $0.ended.order < $1.ended.order }
  }

  // Ask Coach, in a room or a roadmap gone into: the chat about the roadmap the room shows, or about the step the door stands
  // under, opens to be typed in. While a turn runs every door leads to its chat, and a foot that says how one ended leads to
  // that chat, both to be read.
  func ask(in room: RoadmapModel, about step: String? = nil, from entry: Entry) {
    guard let treeId = room.shown?.id.description else { return }
    let found: (about: About, purpose: Chat.Purpose, told: String)
    if let running {
      running.chat.thread = running.turn.thread
      found = (running.chat.about, .read, "turn")
    } else if let (chat, ended) = unseen, entry != .row {
      chat.thread = ended.thread
      found = (chat.about, .read, ended.outcome.rawValue)
    } else {
      found = (About(treeId: treeId, step: step), .ask, "ask")
    }

    let chat = chat(about: found.about)
    chat.opened = found.purpose
    room.go(to: .coach(found.about, on: entry == .step ? step : nil))
    telemetry.event("roadmap_coach_opened", properties: ["entry": entry.rawValue, "finds": found.told])
    Task { await readAllowance(in: chat) }
  }

  // History opens a conversation in its own chat, to be read, in place of the chat History was opened from: the next question
  // continues it, about what its record says.
  func show(_ thread: CoachThread, in room: RoadmapModel) {
    let chat = chat(about: About(treeId: thread.treeId, step: thread.stepId))
    if chat.thread != thread.id { chat.notice = nil }
    (chat.thread, chat.opened) = (thread.id, .read)
    room.showChat(about: chat.about)
    Task { await readAllowance(in: chat) }
  }

  // Whether Coach may write there, which it does in a roadmap of the person's own alone.
  func writes(about: About) -> Bool {
    room?.account.trees.contains { $0.id == about.treeId } == true
  }

  // The screen before the person changed: the chats that stand are read, a turn that ended is said no more once its chat
  // stands there, and what was typed in the chat left is kept, or goes on elsewhere where that chat can be opened no more.
  func followScreen() {
    followChats()
    for chat in chats.values {
      if let ended = chat.ended, isRead(ended, in: chat) { chat.ended = nil }
    }
    keepChats()
    followSteps()
  }

  func isRead(_ ended: Ended, in chat: Chat) -> Bool {
    room?.faces == true && stands(chat.about, showing: ended.thread)
  }

  // The chat's page is the screen on top of the stack, showing that conversation.
  func stands(_ about: About, showing thread: ID<CoachThread>?) -> Bool {
    room?.stack.last?.visit.chat == about && chat(about: about).thread == thread
  }

  // MARK: - What is typed, kept

  // What the phone keeps of what was typed in a chat, read whole or not at all.
  func keptDraft(about: About) throws -> KeptDraft {
    try runner.read(RoadmapEntry.scope) { (account: Reader) throws -> KeptDraft in
      let draft = try ChatDrafts(of: about.tree, in: account).draft(about: about.step)
      let picture = try draft?.picture.flatMap { CoachPictureRow(id: $0, json: try account.device(CoachPicture.rowKey($0))) }
      return KeptDraft(text: draft?.text ?? "", picture: picture)
    }
  }

  // A chat takes what the phone kept of it from the first read that answers: as it opens, as a sign-in takes it into the
  // account, and until then as the chats are read again and before its own row is written. The words kept go before those
  // typed meanwhile, once where the two are the same, and the photo kept stands where the chat holds none. Under another
  // binding the row is another seat's, and is not taken. The answer says whether the chat holds what the phone kept.
  @discardableResult
  func takeKept(_ chat: Chat) -> Bool {
    guard chat.awaitsKept else { return true }
    guard chat.seat == room?.sync.binding(), let kept = reported({ try keptDraft(about: chat.about) }) else { return false }

    chat.awaitsKept = false
    if kept.text != chat.field { chat.field = ChatDraft.joined(kept.text, chat.field) }
    chat.picture = chat.picture ?? kept.picture
    return true
  }

  // The phone keeps what is typed in a chat once the person pauses, and at once as the app leaves the front, a seat changes or
  // the words go elsewhere.
  func keepSoon(_ chat: Chat) {
    chat.owesKeeping = true
    chat.keeping?.cancel()
    chat.keeping = Task { [weak self, weak chat, wait = room?.wait] in
      guard let wait, (try? await wait(Self.keepsAfter)) != nil, !Task.isCancelled, let chat else { return }
      self?.keep(chat)
    }
  }

  // The phone's row holds the chat's draft while there is one, and none once there is not. Under another binding the words are
  // another seat's, whose row this is not. Where the row could not be read, which leaves it as it is, or a write of it failed
  // or was refused, the chat still owes it its words, which are kept as the chats are next read or kept.
  func keep(_ chat: Chat) {
    let holdsKept = takeKept(chat)
    chat.keeping?.cancel()
    (chat.keeping, chat.owesKeeping) = (nil, true)
    guard holdsKept else { return }

    let draft = ChatDraft(step: chat.about.step, text: chat.field, picture: chat.picture?.id)
    do {
      switch try runner.runAct(KeepChatDraft(draft, in: chat.about.tree, photo: chat.picture?.json), binding: chat.seat) {
      case .committed, .unchanged: chat.owesKeeping = false
      case .refused(let refusal): telemetry.event("roadmap_write_refused", properties: ["write": "coachDraft", "refusal": refusal.label])
      }
    } catch is ReplicaChanged {
      return
    } catch { room?.report(error, write: "coachDraft") }
  }

  func keepChats() {
    for chat in chats.values where chat.owesKeeping { keep(chat) }
  }

  // What was typed in a chat that can be opened no more goes on in another, after the words that one holds, its photo with
  // them where that one holds none. The chat that takes them is kept first, so the photo's row always has a draft that names it.
  func hand(_ left: Chat, to taking: Chat) {
    takeKept(left)
    guard !left.isBlank else { return }
    taking.field = ChatDraft.joined(taking.field, left.field)
    taking.picture = taking.picture ?? left.picture
    (left.field, left.picture) = ("", nil)
    keep(taking)
    keep(left)
  }

  // Roadmaps gone into went, deleted here or on another device, and the pages of their chats with them: what was typed there
  // goes on in the chat about the roadmap outside.
  func roadmapsGone(under gone: [About], into outside: String) {
    for about in gone { hand(chat(about: about), to: chat(about: About(treeId: outside))) }
  }

  // What was typed about a step that has gone goes on in the chat about its roadmap, once the chat about the step stands on the
  // stack no more.
  func followSteps() {
    guard let room else { return }
    let open = Set(room.stack.compactMap(\.visit.chat))
    let kept = reported { try runner.read(RoadmapEntry.scope) { try ChatDrafts.all(in: $0) } } ?? []
    for (tree, draft) in kept where draft.isLost(in: tree, of: room.account) {
      let about = About(treeId: tree.description, step: draft.step)
      if !open.contains(about) { hand(chat(about: about), to: chat(about: About(treeId: about.treeId))) }
    }
  }
}

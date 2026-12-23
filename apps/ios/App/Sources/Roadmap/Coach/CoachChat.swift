import Foundation
import Observation
import DomainKit
import RoadmapDomain

// The chats this phone holds while Coach lives, and which of them a door opens (Roadmap · iOS F.11, F.14, F.16, F.17). A chat
// and a turn belong to no screen: the page shows one while it stands on the room's stack, and what is typed in it, and the
// turn it asked, go on without the page.
extension RoadmapCoach {
  // What a chat is about: one roadmap, one step of it, or every roadmap of the person's (no roadmap).
  struct About: Hashable {
    let treeId: String?
    var step: String?
  }

  // What the phone holds of the chat about one thing: the conversation open in it, none for a new one before its first
  // question; the draft, its words and the photo it holds (11.16b); how its last turn ended, until the person sees that; why
  // it could not ask or take a photo; and what the person who opened it came to do, until its page has.
  @Observable @MainActor final class Chat {
    // To ask, with the keyboard, or to read, at the answer.
    enum Purpose {
      case ask, read
    }

    let about: About
    var thread: ID<CoachThread>?
    var field = ""
    var picture: CoachPictureRow?
    var ended: Ended?
    var notice: Notice?
    @ObservationIgnored var opened: Purpose?

    init(about: About) { self.about = about }

    var isBlank: Bool { TextSpec.isBlank(field) && picture == nil }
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

  // Where a person opened Coach, as `roadmap_coach_opened` names it: Ask Coach at the foot of the Board or the Graph, at a
  // step's page's, or on a Board row.
  enum Entry: String {
    case foot, step, row
  }

  // The chat about something, made on its first use. The room draws nothing by which chats there are, so none is told.
  func chat(about: About) -> Chat {
    if let held = chats[about] { return held }
    let chat = Chat(about: about)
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

  // The screen before the person changed: a turn that ended is said no more once its chat stands there.
  func followScreen() {
    for chat in chats.values {
      if let ended = chat.ended, isRead(ended, in: chat) { chat.ended = nil }
    }
  }

  func isRead(_ ended: Ended, in chat: Chat) -> Bool {
    room?.faces == true && stands(chat.about, showing: ended.thread)
  }

  // The chat's page is the screen on top of the stack, showing that conversation.
  func stands(_ about: About, showing thread: ID<CoachThread>?) -> Bool {
    room?.stack.last?.visit.chat == about && chat(about: about).thread == thread
  }

  // Roadmaps gone into went, deleted here or on another device, and the pages of their chats with them: what was typed there
  // goes on in the chat about the roadmap outside, after the words that one holds, a photo with them where that one holds none.
  func roadmapsGone(under gone: [About], into outside: String) {
    let taking = chat(about: About(treeId: outside))
    for left in gone.map({ chat(about: $0) }) where !left.isBlank {
      taking.field = TextSpec.isBlank(taking.field) ? left.field : "\(taking.field) \(left.field)"
      taking.picture = taking.picture ?? left.picture
      (left.field, left.picture) = ("", nil)
    }
  }
}

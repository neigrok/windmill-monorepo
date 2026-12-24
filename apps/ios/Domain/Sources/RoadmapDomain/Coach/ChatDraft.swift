import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// What a person typed to Coach in one chat about a roadmap and has not sent (Roadmap · iOS F.11, F.16): the words, and the
// photo beside them, by the id of the device row that keeps it. The device keeps the draft until its question is sent, so a
// closed app, a sign-in and a sign-out called off lose none of it, and no other device has it.
public struct ChatDraft: Equatable, Sendable {
  // The step the chat is about; none for the chat about the roadmap.
  public let step: String?
  public let text: String
  public let picture: String?

  public init(step: String?, text: String, picture: String?) {
    self.step = step
    self.text = text
    self.picture = picture
  }

  public var isEmpty: Bool { TextSpec.isBlank(text) && picture == nil }

  // The words typed first with those typed after them, which stand in one field.
  public static func joined(_ first: String, _ after: String) -> String {
    if TextSpec.isBlank(first) { return after }
    return TextSpec.isBlank(after) ? first : "\(first) \(after)"
  }

  // The draft with another of its chat, a second photo let go: a chat's field holds one.
  func adding(_ other: ChatDraft) -> ChatDraft {
    ChatDraft(step: step, text: RoadmapEntry.joinedWords(text, other.text), picture: picture ?? other.picture)
  }

  // Whether the step the chat is about has gone from a roadmap that stands. The device tells it once it has read what became
  // of the step, and never before.
  public func isLost(in tree: ID<RoadmapEntry>, of account: RoadmapAccount) -> Bool {
    guard let step, case .standing = account.location(of: tree.description).standing, let read = account.standingTree(tree.description) else { return false }
    return read.step(step)?.present != true
  }

  func isAbout(_ other: String?) -> Bool { step.map { Array($0.utf8) } == other.map { Array($0.utf8) } }
}

// The drafts of the chats about one roadmap and its steps, one of a chat at most, as the device's row of the roadmap holds
// them; the chat about every roadmap has a row of its own. The step stands in the row and not in its key, since its id may be
// any text. A draft another version of the app left in a form this one cannot read is none.
public struct ChatDrafts: Sendable {
  static let keyPrefix = "chatDrafts:"
  static func key(of tree: ID<RoadmapEntry>?) -> String { keyPrefix + (tree?.description ?? "all") }

  public private(set) var drafts: [ChatDraft]

  init(row: JSON?) {
    drafts = ((try? row?.asArray()) ?? []).compactMap { try? ChatDraft(json: $0) }
  }

  public init(of tree: ID<RoadmapEntry>?, in account: Reader) throws {
    self.init(row: try account.device(Self.key(of: tree)))
  }

  // Every draft the device keeps about one roadmap or its steps, by the roadmap.
  public static func all(in account: Reader) throws -> [(tree: ID<RoadmapEntry>, draft: ChatDraft)] {
    try account.devices(prefix: keyPrefix).members.filter { $0.key != key(of: nil) }.flatMap { row in
      ChatDrafts(row: row.value).drafts.map { (ID(RecordID(String(row.key.dropFirst(keyPrefix.count)))), $0) }
    }
  }

  public func draft(about step: String?) -> ChatDraft? { drafts.first { $0.isAbout(step) } }

  // The photos the drafts hold, by the rows that keep them.
  var pictures: [String] { drafts.compactMap(\.picture).map(CoachPicture.rowKey) }

  // The drafts with `draft` in the place of its chat's, or with none of that chat.
  func replacing(_ draft: ChatDraft?, about step: String?) -> ChatDrafts {
    var kept = self
    kept.drafts.removeAll { $0.isAbout(step) }
    if let draft { kept.drafts.append(draft) }
    return kept
  }

  // The drafts with those of `others`, whose words go after the ones typed in the same chat here.
  func joining(_ others: ChatDrafts) -> ChatDrafts {
    others.drafts.reduce(self) { joined, other in
      joined.replacing(joined.draft(about: other.step)?.adding(other) ?? other, about: other.step)
    }
  }

  // The row's value; none where no draft is left.
  var json: JSON? { drafts.isEmpty ? nil : .array(drafts.map(\.json)) }
}

extension ChatDraft {
  init(json: JSON) throws {
    self.init(step: try json.text(ifAny: "step"), text: try json.text("text"), picture: try json.text(ifAny: "picture"))
  }

  var json: JSON { .object(omittingNil: ["step": step.map(JSON.string), "text": .string(text), "picture": picture.map(JSON.string)]) }
}

extension CoachPicture {
  // The rows of the photos the messages and the chats' drafts name, but for the one in the draft of `chat`.
  static func named(in account: Reader, beside chat: (tree: ID<RoadmapEntry>?, step: String?)? = nil) throws -> Set<String> {
    let sent = try account.repository(CoachMessage.self).all(in: .stored).flatMap(\.pictures).map { rowKey($0.id) }
    let drafted = try account.devices(prefix: ChatDrafts.keyPrefix).members.flatMap { row -> [String] in
      let drafts = ChatDrafts(row: row.value)
      guard let chat, row.key == ChatDrafts.key(of: chat.tree) else { return drafts.pictures }
      return drafts.replacing(nil, about: chat.step).pictures
    }
    return Set(sent + drafted)
  }
}

// The device keeps a chat's draft in its row of the roadmap, in place of the one it held, or lets go of one that holds
// nothing, or whose roadmap it knows as deleted. A roadmap it holds no record of is another person's, or not here yet. A photo
// that joins the draft comes with its row, and one that leaves it goes with it, unless it left in a message or for another
// chat, which keeps it from then on.
public struct KeepChatDraft: ActAction {
  public struct Loaded {
    let kept: ChatDrafts
    let isDeleted: Bool
    let holdsPhoto: Bool
    // The photos other chats' drafts and the messages name, read as one leaves this draft.
    let named: Set<String>
  }

  public let draft: ChatDraft
  public let tree: ID<RoadmapEntry>?
  // The draft's photo as its row keeps it.
  public let photo: JSON?

  public init(_ draft: ChatDraft, in tree: ID<RoadmapEntry>?, photo: JSON?) {
    self.draft = draft
    self.tree = tree
    self.photo = photo
  }

  public func load(_ read: ActReader) throws -> Loaded {
    try read.inScope(Roadmap.scope) { (account: Reader) throws -> Loaded in
      let kept = try ChatDrafts(of: tree, in: account)
      let left = kept.draft(about: draft.step)?.picture
      let roadmap = try tree.flatMap { try account.repository(RoadmapEntry.self).record($0, in: .drawn) }
      return Loaded(kept: kept, isDeleted: roadmap?.isVisible == false,
                    holdsPhoto: try draft.picture.map { try account.device(CoachPicture.rowKey($0)) != nil } ?? true,
                    named: left == nil || left == draft.picture ? [] : try CoachPicture.named(in: account, beside: (tree, draft.step)))
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    let was = loaded.kept.draft(about: draft.step)
    let kept = !loaded.isDeleted && !draft.isEmpty ? draft : nil
    guard kept != was || (kept != nil && !loaded.holdsPhoto) else { return .unchanged(()) }

    var plan = Plan()
    plan.device(ChatDrafts.key(of: tree), loaded.kept.replacing(kept, about: draft.step).json)
    if let left = was?.picture, left != kept?.picture, !loaded.named.contains(CoachPicture.rowKey(left)) { plan.device(CoachPicture.rowKey(left), nil) }
    if let joined = kept?.picture, !loaded.holdsPhoto { plan.device(CoachPicture.rowKey(joined), photo) }
    return .write(plan, in: Roadmap.scope, ())
  }
}

// What was typed about a roadmap another device deleted goes, once the device has read the person's list whole, with the
// photos beside it. Another person's roadmap is in no list of theirs: what was typed about it stays while a conversation
// about it does.
public struct ForgetChatDrafts: ActAction {
  public init() {}

  public func load(_ read: ActReader) throws -> [String] {
    try read.inScope(Roadmap.scope) { (account: Reader) throws -> [String] in
      let kept = try account.devices(prefix: ChatDrafts.keyPrefix).members
      guard !kept.isEmpty, try account.caughtUpWithItsLog() else { return [] }
      let listed = try account.repository(RoadmapEntry.self).all(in: .drawn).map { ChatDrafts.key(of: $0.id) }
      let spoken = try account.repository(CoachThread.self).all(in: .drawn).map { thread in ChatDrafts.key(of: thread.treeId.map { ID(RecordID($0)) }) }
      let standing = Set(listed + spoken + [ChatDrafts.key(of: nil)])
      let gone = kept.filter { !standing.contains($0.key) }
      let named = Set(kept.filter { standing.contains($0.key) }.flatMap { ChatDrafts(row: $0.value).pictures })
      return gone.map(\.key) + gone.flatMap { ChatDrafts(row: $0.value).pictures }.filter { !named.contains($0) }
    }
  }

  public func decide(_ rows: [String], ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    guard !rows.isEmpty else { return .unchanged(()) }
    var plan = Plan()
    for row in rows { plan.device(row, nil) }
    return .write(plan, in: Roadmap.scope, ())
  }
}

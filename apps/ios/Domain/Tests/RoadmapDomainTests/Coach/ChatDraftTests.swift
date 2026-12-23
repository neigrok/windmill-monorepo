import DomainKit
import DomainKitTesting
@testable import RoadmapDomain
import SyncAPI
import SyncCore
import Testing

// What a person typed to Coach and has not sent, in the device's row of its roadmap: it comes back whole and on this device
// alone, its photo's row lives as long as something names it, and it goes with its roadmap.
struct ChatDraftTests {
  static func keep(_ draft: ChatDraft, about tree: ID<RoadmapEntry>?, on phone: Harness) throws {
    _ = try phone.runner.runAct(KeepChatDraft(draft, in: tree, photo: draft.picture.map { ["photo": .string($0)] }))
  }

  static func drafts(about tree: ID<RoadmapEntry>?, on phone: Harness) throws -> [ChatDraft] {
    try phone.runner.read(RoadmapEntry.scope) { try ChatDrafts(of: tree, in: $0).drafts }
  }

  // The rows of the photos the device holds.
  static func photos(on phone: Harness) throws -> [String] {
    try phone.runner.read(RoadmapEntry.scope) { try $0.devices(prefix: "picture:").members.map(\.key).sorted() }
  }

  @Test func eachChatsWordsAndPhotoComeBackWholeAndNoPushCarriesThem() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    let typed = [ChatDraft(step: nil, text: "Typed about the roadmap", picture: nil),
                 ChatDraft(step: basics.description, text: "Typed about a step ", picture: "photo0001")]

    for draft in typed { try Self.keep(draft, about: tree, on: phone) }
    try Self.keep(ChatDraft(step: nil, text: "Typed about every roadmap", picture: nil), about: nil, on: phone)
    phone.sync()

    #expect(try Self.drafts(about: tree, on: phone) == typed)
    #expect(try Self.drafts(about: nil, on: phone).map(\.text) == ["Typed about every roadmap"])
    #expect(try Self.photos(on: phone) == ["picture:photo0001"])
    #expect(!phone.server.state.json.jcsText.contains("Typed") && !phone.server.state.json.jcsText.contains("photo0001"))
  }

  @Test func aPhotoTakenOutGoesUnlessAnotherChatOrAMessageHoldsIt() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    try Self.keep(ChatDraft(step: basics.description, text: "", picture: "photo0001"), about: tree, on: phone)
    try Self.keep(ChatDraft(step: nil, text: "", picture: "photo0001"), about: tree, on: phone)
    try Self.keep(ChatDraft(step: basics.description, text: "", picture: nil), about: tree, on: phone)
    #expect(try Self.photos(on: phone) == ["picture:photo0001"], "the roadmap's chat holds it now")

    _ = try phone.runner.runAct(SweepPictures())
    #expect(try Self.photos(on: phone) == ["picture:photo0001"], "a photo not sent yet is no message's")

    let picture = CoachPicture(id: "photo0001", mediaType: "image/jpeg", localOnly: true)
    _ = try phone.runner.runAct(OpenTurn(about: .init(treeId: tree.description), question: "What is next?", pictures: [picture], kept: ["photo0001": ["photo": "photo0001"]]))
    try Self.keep(ChatDraft(step: nil, text: "", picture: "photo0002"), about: tree, on: phone)
    #expect(try Self.photos(on: phone) == ["picture:photo0001", "picture:photo0002"], "the message sent holds the first")

    try Self.keep(ChatDraft(step: nil, text: " ", picture: nil), about: tree, on: phone)
    #expect(try Self.photos(on: phone) == ["picture:photo0001"])
    #expect(try Self.drafts(about: tree, on: phone).isEmpty, "a chat that holds nothing keeps no draft")
  }

  @Test func whatWasTypedAboutARoadmapGoesWithItAndNoneIsKeptAboutOneThatIsGone() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    let draft = ChatDraft(step: basics.description, text: "Typed on the phone", picture: "photo0001")
    try Self.keep(draft, about: tree, on: phone)

    _ = try phone.runner.runAct(DeleteRoadmap(tree: tree))
    try Self.keep(draft, about: tree, on: phone)

    #expect(try Self.drafts(about: tree, on: phone).isEmpty)
    #expect(try Self.photos(on: phone).isEmpty)
  }

  @Test func whatWasTypedAboutARoadmapDeletedOnAnotherDeviceGoesOnceThisOneHasReadThat() throws {
    let phone = RoadmapsTests.phone()
    let (tree, _) = try RoadmapsTests.rooted(on: phone)
    try Self.keep(ChatDraft(step: nil, text: "Typed on the phone", picture: "photo0001"), about: tree, on: phone)
    try Self.keep(ChatDraft(step: nil, text: "Typed about every roadmap", picture: nil), about: nil, on: phone)
    let tablet = phone.device()
    phone.sync()
    _ = try phone.runner.runAct(ForgetChatDrafts())
    #expect(try Self.drafts(about: tree, on: phone).map(\.text) == ["Typed on the phone"])

    _ = try tablet.runner.runAct(DeleteRoadmap(tree: tree))
    tablet.leave()
    phone.sync()
    _ = try phone.runner.runAct(ForgetChatDrafts())

    #expect(try Self.drafts(about: tree, on: phone).isEmpty)
    #expect(try Self.photos(on: phone).isEmpty)
    #expect(try Self.drafts(about: nil, on: phone).map(\.text) == ["Typed about every roadmap"])
  }

  // A roadmap the device holds no record of is another person's, or the person's own that a sign-in has yet to bring.
  @Test func whatWasTypedAboutARoadmapThisDeviceDoesNotListStaysWhileAConversationAboutItDoes() throws {
    let phone = RoadmapsTests.phone()
    let theirs = ID<RoadmapEntry>(RecordID("t_00000000000000ff"))
    guard case .committed(let turn, _) = try phone.runner.runAct(OpenTurn(about: .init(treeId: theirs.description), question: "What is next?")) else {
      throw ContractError("no turn")
    }
    try Self.keep(ChatDraft(step: nil, text: "Typed about their roadmap", picture: nil), about: theirs, on: phone)
    phone.sync()
    _ = try phone.runner.runAct(ForgetChatDrafts())
    #expect(try Self.drafts(about: theirs, on: phone).map(\.text) == ["Typed about their roadmap"])

    _ = try phone.runner.runAct(DeleteConversation(turn.thread))
    phone.advance(ms: Constants.holdMs)
    phone.sync()
    _ = try phone.runner.runAct(ForgetChatDrafts())
    #expect(try Self.drafts(about: theirs, on: phone).isEmpty)
  }

  @Test func aDraftIsLostOnceItsStepHasGoneFromARoadmapThatStands() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    guard case .committed(let small, _) = try phone.runner.runAct(CreateStep(tree: tree, step: RoadmapStep.Changes(label: "Small task"))) else {
      throw ContractError("the step was not created")
    }
    for step in [nil, basics.description, small.description] { try Self.keep(ChatDraft(step: step, text: "Typed", picture: nil), about: tree, on: phone) }
    let lost = { () throws -> [String?] in
      let account = try StepDraftTests.account(on: phone)
      return try phone.runner.read(RoadmapEntry.scope) { try ChatDrafts.all(in: $0) }.filter { $0.draft.isLost(in: $0.tree, of: account) }.map(\.draft.step)
    }
    #expect(try lost().isEmpty)

    _ = try phone.runner.runAct(DeleteStep(tree: tree, step: small))
    #expect(try lost() == [small.description])
  }

  @Test func whereTwoSubtreesBecomeOneEachChatKeepsBothItsDraftsTheWordsHereFirst() {
    let kept: JSON = [["text": "Typed first", "picture": "photo0001"], ["step": "small000", "text": "About a step"]]
    let moved: JSON = [["text": "typed after", "picture": "photo0002"], ["step": "big00000", "text": "About another"]]
    #expect(RoadmapEntry.mergeDeviceRow("roadmap", "chatDrafts:t_0000000000000001", kept, moved) == [
      ["step": "small000", "text": "About a step"], ["text": "Typed first typed after", "picture": "photo0001"], ["step": "big00000", "text": "About another"],
    ])
  }
}

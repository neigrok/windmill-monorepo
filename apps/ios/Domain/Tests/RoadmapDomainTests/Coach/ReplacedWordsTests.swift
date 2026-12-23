import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncCore
import Testing

// The words an Apply replaces (Roadmap · iOS F.34), kept by the device that applied and by no other, and how they go: with
// their conversation, with their roadmap, whether this device deleted it or another did, and with the seat.
struct ReplacedWordsTests {
  typealias Applied = (phone: Harness, tree: ID<RoadmapEntry>, thread: ID<CoachThread>, proposal: ID<CoachProposal>)

  // A phone that applied a proposal rewriting Rig the boat, renaming Sail a triangle and removing Tie a bowline, which holds a
  // note, two subtasks and a link.
  static func applied() throws -> Applied {
    let phone = RoadmapsTests.phone()
    let (tree, ids, thread, coach) = try ApplyTests.roadmap(on: phone, [("rig", "Rig the boat"), ("knot", "Tie a bowline"), ("sail", "Sail a triangle")], links: [])
    let step = { (key: String) in ID<RoadmapStep>(RecordID(ids[key] ?? "")) }
    _ = try phone.runner.runAct(ChangeStep(tree: tree, step: step("rig"), changes: .init(description: "Step the mast and run the sheets.")))

    var note = Draft(new: StepNote(id: ID(step("knot").record)), in: tree.overlay)
    note.current.text = "The rabbit comes out of the hole."
    guard case .saved = phone.runner.save(&note, in: tree.overlay, SaveStepNote.self) else { throw ContractError("the note was not saved") }
    _ = try phone.runner.runAct(AddSubtask(tree: tree, step: step("knot"), item: .init(label: "Watch it tied")))
    _ = try phone.runner.runAct(AddSubtask(tree: tree, step: step("knot"), item: .init(label: "Tie it ten times")))
    _ = try phone.runner.runAct(AddStepLink(tree: tree, step: step("knot"), item: .init(url: "https://example.com/knots")))
    phone.sync()

    let (proposal, _) = try ApplyTests.proposed(on: phone, tree, thread: thread, coach: coach, [
      ["op": "describe", "nodeId": .string(ids["rig"] ?? ""), "description": "Step the mast, bend on the sails, then check every line."],
      ["op": "rename", "nodeId": .string(ids["sail"] ?? ""), "label": "Sail a square"],
      ["op": "remove_step", "nodeId": .string(ids["knot"] ?? "")],
    ])
    guard case .committed(.applied, _) = try phone.runner.runAct(ApplyKeepingWords(proposal)) else { throw ContractError("the Apply wrote nothing") }
    _ = try phone.runner.runAct(SettleApplying())
    phone.advance(ms: Constants.holdMs)
    phone.sync()
    return (phone, tree, thread, proposal)
  }

  static func words(on phone: Harness, _ proposal: ID<CoachProposal>) throws -> ReplacedWords? {
    try phone.runner.read(CoachProposal.scope) { try ReplacedWords(of: proposal, in: $0) }
  }

  @Test func theDeviceThatAppliesKeepsTheWordsItsApplyReplacedAndNoOtherHasThem() throws {
    let (phone, _, _, proposal) = try Self.applied()
    let words = try #require(try Self.words(on: phone, proposal))
    #expect(words.steps.map { [$0.label, $0.description, $0.note, $0.subtasks.joined(separator: ", "), $0.links.joined(separator: ", ")] } == [
      ["Rig the boat", "Step the mast and run the sheets.", "", "", ""],
      ["Sail a triangle", "", "", "", ""],
      ["Tie a bowline", "", "The rabbit comes out of the hole.", "Watch it tied, Tie it ten times", "https://example.com/knots"],
    ])

    let tablet = phone.device()
    phone.sync()
    #expect(try ApplyTests.state(on: tablet, proposal) == "applied" && Self.words(on: tablet, proposal) == nil)
  }

  @Test func theWordsGoWithTheirConversation() throws {
    let (phone, _, thread, proposal) = try Self.applied()
    _ = try phone.runner.runAct(DeleteConversation(thread))
    #expect(try Self.words(on: phone, proposal) == nil)
  }

  @Test func theWordsGoWithTheirRoadmap() throws {
    let (phone, tree, _, proposal) = try Self.applied()
    _ = try phone.runner.runAct(DeleteRoadmap(tree: tree))
    #expect(try Self.words(on: phone, proposal) == nil)
  }

  @Test func theWordsOfAConversationDeletedOnAnotherDeviceGoOnceThisOneHasReadThat() throws {
    let (phone, _, thread, proposal) = try Self.applied()
    _ = try phone.runner.runAct(ForgetReplacedWords(.orphaned))
    #expect(try Self.words(on: phone, proposal) != nil, "their conversation stands")

    let tablet = phone.device()
    phone.sync()
    _ = try tablet.runner.runAct(DeleteConversation(thread))
    tablet.advance(ms: Constants.holdMs)
    tablet.sync()
    phone.sync()
    _ = try phone.runner.runAct(ForgetReplacedWords(.orphaned))
    #expect(try Self.words(on: phone, proposal) == nil)
  }

  @Test func everyWordGoesWithTheSeat() throws {
    let (phone, _, _, proposal) = try Self.applied()
    _ = try phone.runner.runAct(ForgetReplacedWords(.all))
    #expect(try Self.words(on: phone, proposal) == nil)
  }
}

import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore
import Testing

// The words an Apply replaces (Roadmap · iOS F.34), kept by the device that applied and by no other, and how they go: with
// their conversation and with their roadmap, whether this device deleted it or another did, and with the account's sign-out.
struct ReplacedWordsTests {
  typealias Applied = (phone: Harness, tree: ID<RoadmapEntry>, thread: ID<CoachThread>, proposal: ID<CoachProposal>)

  // A phone that applied a proposal rewriting Rig the boat, its shared link among what it rewrote, renaming Sail a triangle
  // and removing Tie a bowline, which holds a note, two subtasks, a shared link and a link of the person's own.
  static func applied() throws -> Applied {
    let phone = RoadmapsTests.phone()
    let (tree, ids, thread, coach) = try ApplyTests.roadmap(on: phone, [("rig", "Rig the boat"), ("knot", "Tie a bowline"), ("sail", "Sail a triangle")], links: [])
    let step = { (key: String) in ID<RoadmapStep>(RecordID(ids[key] ?? "")) }
    _ = try phone.runner.runAct(ChangeStep(tree: tree, step: step("rig"), changes: .init(description: "Step the mast and run the sheets.",
                                                                                              links: [Step.Link(url: "https://example.com/mast", label: "The mast film")])))
    _ = try phone.runner.runAct(ChangeStep(tree: tree, step: step("knot"), changes: .init(links: [Step.Link(url: "https://example.com/bowline", label: "")])))

    var note = Draft(new: StepNote(id: ID(step("knot").record)), in: tree.overlay)
    note.current.text = "The rabbit comes out of the hole."
    guard case .saved = phone.runner.save(&note, in: tree.overlay, SaveStepNote.self) else { throw ContractError("the note was not saved") }
    _ = try phone.runner.runAct(AddSubtask(tree: tree, step: step("knot"), item: .init(label: "Watch it tied")))
    _ = try phone.runner.runAct(AddSubtask(tree: tree, step: step("knot"), item: .init(label: "Tie it ten times")))
    _ = try phone.runner.runAct(AddStepLink(tree: tree, step: step("knot"), item: .init(url: "https://example.com/knots", title: "Grandad's knot book")))
    phone.sync()

    let (proposal, _) = try ApplyTests.proposed(on: phone, tree, thread: thread, coach: coach, [
      ["op": "describe", "nodeId": .string(ids["rig"] ?? ""), "description": "Step the mast, bend on the sails, then check every line.",
       "links": [["url": "https://example.com/sails", "label": "The sails film"]]],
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

  // Each step the words hold: its name, description, note and subtasks, then the links it shared and the person's own.
  static func told(_ words: ReplacedWords?) -> [[String]] {
    (words?.steps ?? []).map { held in
      let links = { (links: [Step.Link]) in links.map { "\($0.label) \($0.url)" }.joined(separator: ", ") }
      return [held.label, held.description, held.note, held.subtasks.joined(separator: ", "), links(held.shared), links(held.links)]
    }
  }

  @Test func theDeviceThatAppliesKeepsTheWordsItsApplyReplacedAndNoOtherHasThem() throws {
    let (phone, _, _, proposal) = try Self.applied()
    #expect(Self.told(try Self.words(on: phone, proposal)) == [
      ["Rig the boat", "Step the mast and run the sheets.", "", "", "The mast film https://example.com/mast", ""],
      ["Sail a triangle", "", "", "", "", ""],
      ["Tie a bowline", "", "The rabbit comes out of the hole.", "Watch it tied, Tie it ten times", " https://example.com/bowline",
       "Grandad's knot book https://example.com/knots"],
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
    _ = try phone.runner.runAct(ForgetReplacedWords())
    #expect(try Self.words(on: phone, proposal) != nil, "their conversation stands")

    let tablet = phone.device()
    phone.sync()
    _ = try tablet.runner.runAct(DeleteConversation(thread))
    tablet.advance(ms: Constants.holdMs)
    tablet.sync()
    phone.sync()
    _ = try phone.runner.runAct(ForgetReplacedWords())
    #expect(try Self.words(on: phone, proposal) == nil)
  }

  // What stands now is the step's own words, and the earlier ones are those the device kept, while the step stands and after.
  @Test func theRecordSaysTheWordsThatStandNowAndOnceTheStepIsGoneTheEarlierOnesAlone() throws {
    let (phone, tree, _, proposal) = try Self.applied()
    let words = try Self.words(on: phone, proposal)
    let rig = try #require(words?.steps.first { $0.label == "Rig the boat" })
    let described = { () throws -> [String] in
      let record = try #require(try phone.drawn(CoachProposal.self).first { $0.id == proposal })
      let standing = try StandingRoadmaps(reading: phone.runner)
      let rows = ProposalReview.applied(record.changes, to: tree.description, over: words, in: standing).rows
      let told = try #require(rows.first { $0.id == rig.id }?.described)
      return [told.from, told.to]
    }
    _ = try phone.runner.runAct(ChangeStep(tree: tree, step: ID(RecordID(rig.id)), changes: .init(description: "My own words, typed after Apply.")))
    #expect(try described() == ["Step the mast and run the sheets.", "My own words, typed after Apply."])

    _ = try phone.runner.runAct(DeleteStep(tree: tree, step: ID(RecordID(rig.id))))
    #expect(try described() == ["Step the mast and run the sheets.", ""])
  }

  @Test func anApplyThatWritesNothingKeepsNoWords() throws {
    let phone = RoadmapsTests.phone()
    let (tree, ids, thread, coach) = try ApplyTests.roadmap(on: phone, [("dock", "Leave the dock"), ("knot", "Tie a bowline")], links: [])
    let knot = try #require(ids["knot"])
    let (proposal, _) = try ApplyTests.proposed(on: phone, tree, thread: thread, coach: coach, [["op": "rename", "nodeId": .string(knot), "label": "Tie two bowlines"]])

    phone.failNextCommit()
    #expect(throws: CommitFailure.self) { try phone.runner.runAct(ApplyKeepingWords(proposal)) }
    #expect(try Self.words(on: phone, proposal) == nil)

    _ = try phone.runner.runAct(DeleteStep(tree: tree, step: ID(RecordID(knot))))
    _ = try phone.runner.runAct(ApplyKeepingWords(proposal))
    #expect(try ApplyTests.state(on: phone, proposal) == "stale" && Self.words(on: phone, proposal) == nil)
  }

  // Keep leaves the person's own unsent work for the account's next sign-in, and no word an Apply replaced is that.
  @Test func theWordsEndWithTheAccountsSignOutThoughTheDraftsAreKept() {
    let keys = ["replaced:p000000000000001", "stepDrafts:t_0000000000000001", "chatDrafts:t_0000000000000001", "picture:photo0001"]
    let rows = keys.map { DeviceRowKey("roadmap", $0) }
    #expect(rows.filter(RoadmapEntry.endsWithSignOut.covers(_:)).map(\.key) == ["replaced:p000000000000001"])
    #expect(rows.filter(RoadmapEntry.pendingWork.covers(_:)).map(\.key) == ["stepDrafts:t_0000000000000001", "chatDrafts:t_0000000000000001"])
    #expect(!RoadmapEntry.endsWithSignOut.covers(DeviceRowKey("gym", "replaced:p000000000000001")))
  }
}

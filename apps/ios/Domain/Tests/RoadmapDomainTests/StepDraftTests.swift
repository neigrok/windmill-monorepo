import DomainKit
import DomainKitTesting
@testable import RoadmapDomain
import SyncAPI
import SyncCore
import SyncSchema
import Testing

// A step's draft: what it writes, what it follows, and the device's row that keeps it until the person confirms it or lets
// it go.
struct StepDraftTests {
  // The words of a step as a draft holds them: its name, its description, its kind, its shared links and its note.
  static func words(_ held: StepDraft.Held) -> [String] {
    [held.fields.label, held.fields.description, held.fields.color, held.fields.links.map(\.url).joined(separator: " "), held.note]
  }

  static func drafts(of tree: ID<RoadmapEntry>, on phone: Harness) throws -> [StepDraft] {
    try phone.runner.read(RoadmapEntry.scope) { (account: Reader) throws -> [StepDraft] in try StepDrafts(of: tree, in: account).drafts }
  }

  static func account(on phone: Harness) throws -> RoadmapAccount { try StandingRoadmaps(reading: phone.runner).account }

  static func keep(_ draft: StepDraft, in tree: ID<RoadmapEntry>, on phone: Harness) throws {
    guard case .committed = try phone.runner.runAct(KeepStepDraft(draft, of: draft.step, in: tree)) else { throw ContractError("the draft was not kept") }
  }

  static func confirm(_ draft: StepDraft, in tree: ID<RoadmapEntry>, on phone: Harness) throws {
    if var note = draft.note(in: tree) {
      guard case .saved = phone.runner.save(&note, in: tree.overlay, SaveStepNote.self) else { throw ContractError("the note was not saved") }
    }
    guard case .committed = try phone.runner.runComposed(draft.acts(in: tree)) else { throw ContractError("the draft was not written") }
  }

  @Test func aKeptDraftComesBackWholeAndNoPushOrPullCarriesIt() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    let tablet = phone.device()
    var edited = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: " Basics ", color: "terracotta")))
    edited.held.fields.description = "Typed on the phone"
    edited.held.note = "A typed note"
    edited.line = StepDraft.Line(renaming: "subtask0", .subtask, called: "Small task")
    var new = StepDraft(new: phone.runner.mint(RoadmapStep.self, in: tree.tree), after: basics.description)
    new.held.fields.label = "Typed name"
    new.held.fields.links = [Step.Link(url: "https://example.com", label: "Example")]
    new.held.roadmap = "t_0123456789abcdef"

    try Self.keep(edited, in: tree, on: phone)
    try Self.keep(new, in: tree, on: phone)
    phone.sync()

    let kept = try Self.drafts(of: tree, on: phone)
    #expect(Set(kept.map(\.step)) == [basics, new.step])
    #expect(kept.first { $0.step == basics } == edited)
    #expect(kept.first(where: \.isNew) == new)
    #expect(try Self.drafts(of: tree, on: tablet).isEmpty)
    #expect(!phone.server.state.json.jcsText.contains("Typed"))
  }

  @Test func aDraftFollowsTheStepWhereThePersonLeftItAloneAndKeepsWhatTheyTyped() throws {
    let standing = StepDraft.Held(fields: StepDraftFields(label: "Big task", description: "Original", color: "sky"), note: "Original note")
    var draft = StepDraft(of: ID("step0001"), holding: standing)
    draft.held.fields.description = "Typed"
    draft.held.note = "Original note, typed on"
    let changed = StepDraft.Held(fields: StepDraftFields(label: "Bigger task", description: "Changed elsewhere", color: "plum"), note: "Changed note")

    draft.line = StepDraft.Line(renaming: "subtask0", .subtask, called: "Small task")
    draft.line?.text = "Small task, typed on"

    draft.follow(changed, items: ["subtask1"])

    #expect(draft.line?.renames == nil)
    #expect(draft.line?.text == "Small task, typed on")
    #expect(Self.words(draft.held) == ["Bigger task", "Typed", "plum", "", "Original note, typed on"])
    #expect(Self.words(draft.base) == ["Bigger task", "Changed elsewhere", "plum", "", "Original note"])
    #expect(draft.isChanged)
  }

  @Test func aPartWrittenAloneLeavesTheOtherWordsStandingOverIt() {
    let standing = StepDraft.Held(fields: StepDraftFields(label: "Big task", description: "Original", color: "sky"))
    var draft = StepDraft(of: ID("step0001"), holding: standing)
    draft.held.fields.description = "Typed"
    draft.line = StepDraft.Line(.subtask)
    draft.line?.text = " Small task "
    var written = draft.base
    written.fields.color = "plum"
    written.fields.links = [Step.Link(url: "https://example.com", label: "Example")]

    let rest = draft.standing(over: written)

    #expect(Self.words(rest.base) == ["Big task", "Original", "plum", "https://example.com", ""])
    #expect(Self.words(rest.held) == ["Big task", "Typed", "plum", "https://example.com", ""])
    #expect(rest.words == ["Typed", "Small task"])
  }

  @Test func confirmingADraftWritesWhatDiffersWithItsLineAndLetsItsRowGo() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta")))
    draft.held.fields.label = "The basics "
    draft.held.note = "Start small"
    draft.line = StepDraft.Line(.link)
    draft.line?.text = "example.com/guide"
    try Self.keep(draft, in: tree, on: phone)

    try Self.confirm(draft, in: tree, on: phone)

    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).map(\.label) == ["The basics"])
    #expect(try phone.drawn(StepNote.self, in: tree.overlay).map(\.text) == ["Start small"])
    #expect(try phone.drawn(WorkspaceLink.self, in: tree.overlay).map(\.url) == ["https://example.com/guide"])
    #expect(try Self.drafts(of: tree, on: phone).isEmpty)
  }

  // The tablet deletes the step while the phone holds a note typed on it: the phone's draft stays, lost, and confirming it
  // brings the step back with the words.
  @Test func confirmingADraftOfAStepDeletedElsewhereBringsItBackWithTheWords() throws {
    let phone = RoadmapsTests.phone()
    let (tree, _) = try RoadmapsTests.rooted(on: phone)
    guard case .committed(let small, _) = try phone.runner.runAct(CreateStep(tree: tree, step: RoadmapStep.Changes(label: "Small task"))) else {
      throw ContractError("the step was not created")
    }
    let tablet = phone.device()
    phone.sync()
    var draft = StepDraft(of: small, holding: StepDraft.Held(fields: StepDraftFields(label: "Small task", color: "terracotta")))
    draft.held.note = "Typed on the phone"
    try Self.keep(draft, in: tree, on: phone)
    #expect(try draft.lost(in: tree, of: Self.account(on: phone)) == nil)
    _ = try tablet.runner.runAct(DeleteStep(tree: tree, step: small))
    tablet.leave()
    phone.sync()
    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).map(\.label) == ["Basics"])
    #expect(try Self.drafts(of: tree, on: phone) == [draft])
    #expect(try draft.lost(in: tree, of: Self.account(on: phone)) == .stepDeleted)

    draft.followDeletion()
    try Self.confirm(draft, in: tree, on: phone)

    #expect(Set(try phone.drawn(RoadmapStep.self, in: tree.tree).map(\.label)) == ["Basics", "Small task"])
    #expect(try phone.drawn(StepNote.self, in: tree.overlay).map(\.text) == ["Typed on the phone"])
    #expect(try Self.drafts(of: tree, on: phone).isEmpty)
    #expect(try draft.lost(in: ID("t_0123456789abcdef"), of: Self.account(on: phone)) == .roadmapDeleted)
  }

  @Test func aStepAndARoadmapDeletedHereTakeTheirDraftsWithThem() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    guard case .committed(let small, _) = try phone.runner.runAct(CreateStep(tree: tree, step: RoadmapStep.Changes(label: "Small task"))),
          case .committed(let made, _) = try phone.runner.runAct(CreateSubtree(tree: tree, step: small)),
          case .committed(let knots, _) = try phone.runner.runAct(CreateStep(tree: made.subtree, step: RoadmapStep.Changes(label: "Knots"))) else {
      throw ContractError("the step, its subtree or the step in it was not created")
    }
    for (step, name, held) in [(basics, "Basics", tree), (small, "Small task", tree), (knots, "Knots", made.subtree)] {
      var draft = StepDraft(of: step, holding: StepDraft.Held(fields: StepDraftFields(label: name, color: "terracotta")))
      draft.held.fields.description = "Typed"
      try Self.keep(draft, in: held, on: phone)
    }

    _ = try phone.runner.runAct(DeleteStep(tree: tree, step: small))
    #expect(try Self.drafts(of: tree, on: phone).map(\.step) == [basics])
    #expect(try Self.drafts(of: made.subtree, on: phone).isEmpty)

    _ = try phone.runner.runAct(DeleteRoadmap(tree: tree))
    #expect(try Self.drafts(of: tree, on: phone).isEmpty)
  }

  // Return writes the line alone, and the rest of the draft stays on the device.
  @Test func aLineWrittenAloneLeavesTheRestOfTheDraftKept() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta")))
    draft.held.fields.description = "Typed"
    var line = StepDraft(of: basics, holding: draft.base)
    line.line = StepDraft.Line(.subtask)
    line.line?.text = " Small task "

    guard case .committed = try phone.runner.runComposed(line.acts(in: tree, leaving: draft)) else { throw ContractError("the line was not written") }

    #expect(try phone.drawn(Subtask.self, in: tree.overlay).map(\.label) == ["Small task"])
    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).map(\.description) == [""])
    #expect(try Self.drafts(of: tree, on: phone) == [draft])
  }

  @Test func aNewStepsDraftTakesALinkAsItsOwnAndCreateWritesItAll() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    var draft = StepDraft(new: phone.runner.mint(RoadmapStep.self, in: tree.tree), after: basics.description)
    draft.held.fields.label = "Small task"
    draft.line = StepDraft.Line(.shared)
    draft.line?.text = "example.com"
    draft.takeLine()
    #expect(draft.line == nil)

    try Self.confirm(draft, in: tree, on: phone)

    let made = try #require(try phone.drawn(RoadmapStep.self, in: tree.tree).first { $0.id == draft.step })
    #expect([made.label, made.color, made.links.map(\.url).joined()] == ["Small task", "sky", "https://example.com"])
    #expect(try phone.drawn(RoadmapLink.self, in: tree.tree).map { [$0.from, $0.to] } == [[basics, draft.step]])
  }

  @Test func onlyAnAddressPastedWholeReadsAsALink() {
    let addresses = ["https://example.com/a", " http://example.com ", "example.com", "see https://example.com", "https://", "mailto:a@example.com"]
    #expect(addresses.map { StepDraft.Line.isAddress($0) } == [true, true, false, false, false, false])
  }

  // The drafts of a subtree the server joins to another follow its steps there, and a sign-out counts the row.
  @Test func theRowFollowsAJoinedSubtreeAndCountsAsUnsavedWork() throws {
    let minted = "stepDrafts:t_0000000000000001"
    let joined = "stepDrafts:t_0000000000000002"
    let held: JSON = ["label": "Big task", "description": "", "color": "sky", "links": [], "note": ""]
    let draft: JSON = ["isNew": false, "base": held, "held": held]

    #expect(RoadmapEntry.renameDeviceKey("roadmap", minted, RoadmapEntry.type, "t_0000000000000001", "t_0000000000000002") == joined)
    let merged = RoadmapEntry.mergeDeviceRow("roadmap", joined, ["step0001": draft], ["step0002": draft])
    #expect(Set(try merged.asObject().members.map(\.key)) == ["step0001", "step0002"])
    #expect(RoadmapEntry.pendingWork("roadmap", [minted: ["step0001": draft], "made:t_0000000000000001": [:]]) == [minted])
  }
}

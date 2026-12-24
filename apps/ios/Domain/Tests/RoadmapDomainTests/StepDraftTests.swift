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

  // Every draft the device lists as lost, by its reason and its words, to an account read before or as it reads now.
  static func lost(on phone: Harness, to read: RoadmapAccount? = nil) throws -> [String] {
    let account = try read ?? account(on: phone)
    return try phone.runner.read(RoadmapEntry.scope) { (list: Reader) throws -> [String] in
      try StepDrafts.lost(of: account, in: list).map { "\($0.reason.rawValue): \($0.draft.words.joined(separator: ", "))" }
    }
  }

  static func account(on phone: Harness) throws -> RoadmapAccount { try StandingRoadmaps(reading: phone.runner).account }

  static func keep(_ draft: StepDraft, in tree: ID<RoadmapEntry>, on phone: Harness) throws {
    guard case .committed = try phone.runner.runAct(KeepStepDraft(draft, of: draft.step, in: tree)) else { throw ContractError("the draft was not kept") }
  }

  static func drawn(_ tree: ID<RoadmapEntry>, on phone: Harness) throws -> [String] {
    try phone.drawn(RoadmapStep.self, in: tree.tree).map { "\($0.label) | \($0.description) | \($0.links.map { "\($0.label) \($0.url)" }.joined(separator: ", "))" }.sorted()
  }

  // What an act writes, carried out as the room does, and the draft it leaves.
  @discardableResult
  static func take(_ act: StepDraft.Act, of draft: StepDraft, stands: Bool = true, in tree: ID<RoadmapEntry>, on phone: Harness) throws -> StepDraft? {
    guard let taken = draft.taking(act, stands: stands, in: tree) else { throw ContractError("the draft did not take the act") }
    for each in taken {
      switch each.write {
      case nil: break
      case .note(var note):
        guard case .saved = phone.runner.save(&note, in: tree.overlay, SaveStepNote.self) else { throw ContractError("the note was not saved") }
      case .acts(let acts, of: _):
        guard case .committed = try phone.runner.runComposed(acts) else { throw ContractError("the draft was not written") }
      }
    }
    return taken.last?.left
  }

  // *Small task* made on the phone and deleted on the tablet, as the phone reads it after a sync.
  static func smallTaskGone(from tree: ID<RoadmapEntry>, on phone: Harness) throws -> ID<RoadmapStep> {
    guard case .committed(let small, _) = try phone.runner.runAct(CreateStep(tree: tree, step: RoadmapStep.Changes(label: "Small task"))) else {
      throw ContractError("the step was not created")
    }
    let tablet = phone.device()
    phone.sync()
    _ = try tablet.runner.runAct(DeleteStep(tree: tree, step: small))
    tablet.leave()
    phone.sync()
    return small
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

    // The note reached the step as it was typed, and none of it waits any more.
    draft.follow(StepDraft.Held(fields: changed.fields, note: "Original note, typed on"), items: ["subtask1"])
    #expect(draft.words == ["Typed", "Small task, typed on"])
  }

  @Test func aDraftBegunBeforeTheKeptOneWasReadStandsOverItFieldByField() {
    var kept = StepDraft(of: ID("step0001"), holding: StepDraft.Held(fields: StepDraftFields(label: "Big task", description: "Original", color: "sky"), note: "Original note"))
    kept.held.fields.label = "Kept name"
    kept.held.fields.description = "Kept"
    kept.held.note = "Original note, kept"
    kept.line = StepDraft.Line(.subtask)
    kept.line?.text = "Kept subtask"

    let now = StepDraft.Held(fields: StepDraftFields(label: "Bigger task", description: "Original", color: "plum"), note: "Changed note")
    var begun = StepDraft(of: ID("step0001"), holding: now)
    begun.held.fields.description = "Typed"
    begun.line = StepDraft.Line(.link)

    let joined = begun.joining(kept, items: [])
    #expect(Self.words(joined.held) == ["Kept name", "Typed", "plum", "", "Original note, kept"])
    #expect(Self.words(joined.base) == ["Bigger task", "Original", "plum", "", "Original note"])
    #expect(joined.words == ["Kept name", "Typed", "Original note, kept", "Kept subtask"])

    begun.held.note = "Changed note, typed on"
    begun.line?.text = "example.com"
    let typedOn = begun.joining(kept, items: [])
    #expect(typedOn.words == ["Kept name", "Typed", "Changed note, typed on", "example.com"])
    #expect(typedOn.base.note == "Changed note", "the note merges by the text it was typed over")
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

    try Self.take(.confirm, of: draft, in: tree, on: phone)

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
    let left = try Self.take(.confirm, of: draft, stands: false, in: tree, on: phone)

    #expect(left?.isChanged == false)
    #expect(Set(try phone.drawn(RoadmapStep.self, in: tree.tree).map(\.label)) == ["Basics", "Small task"])
    #expect(try phone.drawn(StepNote.self, in: tree.overlay).map(\.text) == ["Typed on the phone"])
    #expect(try draft.lost(in: ID("t_0123456789abcdef"), of: Self.account(on: phone)) == .roadmapDeleted)
  }

  // A step comes back before its note is written. While it is gone a failed write leaves no note under it, and one that
  // fails once it is back leaves the note typed on the step, to be confirmed there.
  @Test func aStepDeletedElsewhereComesBackBeforeItsNote() throws {
    let phone = RoadmapsTests.phone()
    let (tree, _) = try RoadmapsTests.rooted(on: phone)
    let small = try Self.smallTaskGone(from: tree, on: phone)
    var draft = StepDraft(of: small, holding: StepDraft.Held(fields: StepDraftFields(label: "Small task", color: "terracotta")))
    draft.held.note = "Typed note"
    draft.followDeletion()
    try Self.keep(draft, in: tree, on: phone)

    phone.failNextCommit()
    #expect(throws: (any Error).self) { try Self.take(.confirm, of: draft, stands: false, in: tree, on: phone) }
    #expect(try phone.drawn(StepNote.self, in: tree.overlay).isEmpty)
    #expect(try Self.lost(on: phone) == ["stepDeleted: Small task, Typed note"])

    guard case .acts(let acts, of: _)? = draft.taking(.confirm, stands: false, in: tree)?.first?.write else {
      throw ContractError("the step does not come back first")
    }
    _ = try phone.runner.runComposed(acts)
    let kept = try Self.drafts(of: tree, on: phone)
    #expect(try Self.drawn(tree, on: phone) == ["Basics |  | ", "Small task |  | "])
    #expect(kept.map(\.words) == [["Typed note"]])

    try Self.take(.confirm, of: kept[0], in: tree, on: phone)
    #expect(try phone.drawn(StepNote.self, in: tree.overlay).map(\.text) == ["Typed note"])
    #expect(try Self.drafts(of: tree, on: phone).isEmpty)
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

  // Return writes the line alone, and a choice its own part. The rest of the draft stays unconfirmed, on the device too.
  @Test func aLineAndAChoiceAreWrittenAloneAndTheRestOfTheDraftIsKept() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta")))
    draft.held.fields.description = "Typed"
    draft.line = StepDraft.Line(.subtask)
    draft.line?.text = " Small task "

    let next = try #require(try Self.take(.line, of: draft, in: tree, on: phone))
    #expect(next.line == StepDraft.Line(.subtask) && next.words == ["Typed"])
    let left = try #require(try Self.take(.kind("plum"), of: next, in: tree, on: phone))

    #expect(left.words == ["Typed"])
    #expect(try phone.drawn(Subtask.self, in: tree.overlay).map(\.label) == ["Small task"])
    #expect(try phone.drawn(RoadmapStep.self, in: tree.tree).map { [$0.color, $0.description] } == [["plum", ""]])
    #expect(try Self.drafts(of: tree, on: phone) == [left])
  }

  // Once the step went elsewhere nothing but the check writes, which brings it back: a subtask, a link and a choice are
  // not taken, and the words on the line stay.
  @Test func whileTheStepIsGoneOnlyTheCheckWrites() throws {
    let phone = RoadmapsTests.phone()
    let (tree, _) = try RoadmapsTests.rooted(on: phone)
    let small = try Self.smallTaskGone(from: tree, on: phone)
    var draft = StepDraft(of: small, holding: StepDraft.Held(fields: StepDraftFields(label: "Small task", color: "terracotta")))
    draft.line = StepDraft.Line(.shared)
    draft.line?.text = "example.com"
    draft.followDeletion()

    for act in [StepDraft.Act.line, .note, .name, .kind("plum"), .steps([], .requires), .steps([], .opens)] {
      #expect(draft.taking(act, stands: false, in: tree) == nil)
    }
    draft.leaveLine()
    #expect(draft.line?.text == "example.com")
    draft.line = StepDraft.Line(.subtask)
    draft.line?.text = "Buy a rope"
    #expect(draft.taking(.line, stands: false, in: tree) == nil)
    #expect(try Self.drawn(tree, on: phone) == ["Basics |  | "])

    #expect(try Self.take(.confirm, of: draft, stands: false, in: tree, on: phone)?.isChanged == false)
    #expect(try Self.drawn(tree, on: phone) == ["Basics |  | ", "Small task |  | "])
    #expect(try phone.drawn(Subtask.self, in: tree.overlay).map(\.label) == ["Buy a rope"])
  }

  // The links a step shares have no ids: each is told by its address and its title, so a second link of one address is
  // renamed in its own place, and one that went elsewhere takes nothing else with it.
  @Test func aSharedLinkIsRenamedAndDroppedAsItself() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    let first = Step.Link(url: "https://example.com", label: "First")
    let second = Step.Link(url: "https://example.com", label: "Second")
    let guide = Step.Link(url: "https://example.com/guide", label: "Guide")
    guard case .committed = try phone.runner.runAct(ChangeStep(tree: tree, step: basics, changes: RoadmapStep.Changes(links: [first, second, guide]))) else {
      throw ContractError("the links were not written")
    }
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta", links: [first, second, guide])))
    draft.line = StepDraft.Line(renaming: second.url, .shared, called: second.label)
    draft.line?.text = "Second, renamed"
    #expect(draft.line?.place(in: draft.base.fields.links) == 1)

    var left = try #require(try Self.take(.line, of: draft, in: tree, on: phone))
    #expect(try Self.drawn(tree, on: phone) == ["Basics |  | First https://example.com, Second, renamed https://example.com, Guide https://example.com/guide"])

    // *Guide* goes elsewhere while its menu stands open here: its Delete finds nothing to let go.
    left.follow(StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta", links: [first])), items: [])
    let dropped = try #require(left.taking(.dropLink(guide), stands: true, in: tree))
    #expect(dropped.map { $0.write == nil } == [true])
    #expect(dropped.map { $0.left?.held.fields.links } == [[first]])
  }

  // A link being renamed that went elsewhere lets its line go, though another of its address stands; one titled anew
  // elsewhere, the only one of its address, takes the title typed here.
  @Test func aLinkBeingRenamedIsFollowedAsItself() {
    let first = Step.Link(url: "https://example.com", label: "First")
    let second = Step.Link(url: "https://example.com", label: "Second")
    let step = { (links: [Step.Link]) in StepDraft.Held(fields: StepDraftFields(label: "Big task", color: "sky", links: links)) }
    var gone = StepDraft(of: ID("step0001"), holding: step([first, second]))
    gone.line = StepDraft.Line(renaming: second.url, .shared, called: second.label)
    gone.line?.text = "Typed title"
    var titled = StepDraft(of: ID("step0001"), holding: step([first]))
    titled.line = StepDraft.Line(renaming: first.url, .shared, called: first.label)
    titled.line?.text = "Typed title"

    gone.follow(step([first]), items: [])
    titled.follow(step([Step.Link(url: "https://example.com", label: "Changed elsewhere")]), items: [])

    #expect(gone.line == nil)
    #expect(titled.line == StepDraft.Line(.shared, text: "Typed title", renames: "https://example.com", was: "Changed elsewhere"))
  }

  // The check in Details writes the name without the blanks around it, and the draft then holds nothing more to confirm.
  @Test func aNameConfirmedAloneLeavesNoBlankToConfirm() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta")))
    draft.held.fields.label = "The basics "

    let left = try #require(try Self.take(.name, of: draft, in: tree, on: phone))

    #expect([left.held.fields.label, left.base.fields.label] == ["The basics", "The basics"])
    #expect(try Self.drawn(tree, on: phone) == ["The basics |  | "])
    draft.held.fields.label = "  "
    #expect(draft.taking(.name, stands: true, in: tree) == nil)
  }

  // Words typed in a subtree are lost with it, once the step that owns it is deleted on the tablet.
  @Test func wordsInASubtreeAreLostWithTheStepThatOwnedIt() throws {
    let phone = RoadmapsTests.phone()
    let (tree, _) = try RoadmapsTests.rooted(on: phone)
    guard case .committed(let small, _) = try phone.runner.runAct(CreateStep(tree: tree, step: RoadmapStep.Changes(label: "Small task"))),
          case .committed(let made, _) = try phone.runner.runAct(CreateSubtree(tree: tree, step: small)),
          case .committed(let knots, _) = try phone.runner.runAct(CreateStep(tree: made.subtree, step: RoadmapStep.Changes(label: "Knots"))) else {
      throw ContractError("the step, its subtree or the step in it was not created")
    }
    let tablet = phone.device()
    phone.sync()
    var draft = StepDraft(of: knots, holding: StepDraft.Held(fields: StepDraftFields(label: "Knots", color: "terracotta")))
    draft.held.fields.description = "Typed in the subtree"
    try Self.keep(draft, in: made.subtree, on: phone)
    let account = try Self.account(on: phone)
    let going = try phone.runner.read(RoadmapEntry.scope) { (list: Reader) in try StepDrafts.going(with: small, of: tree, in: account, from: list) }
    let goingWithAll = try phone.runner.read(RoadmapEntry.scope) { (list: Reader) in try StepDrafts.going(of: tree, in: account, from: list) }
    #expect(going == [draft] && goingWithAll == [draft])
    #expect(try Self.lost(on: phone).isEmpty)

    _ = try tablet.runner.runAct(DeleteStep(tree: tree, step: small))
    tablet.leave()
    phone.sync()

    #expect(try Self.lost(on: phone) == ["roadmapDeleted: Typed in the subtree"])
  }

  // A phone that has yet to bring the person's list knows nothing of what went from it, though a roadmap made here stands;
  // and once the list has come, neither does what the phone read of the roadmaps before it.
  @Test func nothingIsLostUntilThePersonsListHasCome() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    let back = phone.device()
    _ = try back.runner.runAct(CreateRoadmap(title: "Made here"))
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta")))
    draft.held.fields.description = "Typed before the sign-out"
    try Self.keep(draft, in: tree, on: back)
    let early = try Self.account(on: back)
    #expect(try Self.lost(on: back).isEmpty)
    phone.sync()
    back.sync()
    #expect(try Self.lost(on: back, to: early).isEmpty)
    #expect(try Self.lost(on: back).isEmpty)

    _ = try phone.runner.runAct(DeleteRoadmap(tree: tree))
    phone.leave()
    back.sync()

    #expect(try Self.lost(on: back) == ["roadmapDeleted: Typed before the sign-out"])
  }

  // Words listed as lost stay listed while the phone has yet to read a roadmap the tablet has just made.
  @Test func aRoadmapOnItsWayHidesNothingThatIsLost() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    let tablet = phone.device()
    phone.sync()
    var draft = StepDraft(of: basics, holding: StepDraft.Held(fields: StepDraftFields(label: "Basics", color: "terracotta")))
    draft.held.fields.description = "Typed before it went"
    try Self.keep(draft, in: tree, on: phone)
    _ = try tablet.runner.runAct(DeleteRoadmap(tree: tree))
    tablet.leave()
    phone.sync()
    let early = try Self.account(on: phone)
    #expect(try Self.lost(on: phone, to: early) == ["roadmapDeleted: Typed before it went"])

    _ = try tablet.runner.runAct(CreateRoadmap(title: "Made elsewhere"))
    tablet.leave()
    phone.sync()

    #expect(try Self.lost(on: phone, to: early) == ["roadmapDeleted: Typed before it went"])
  }

  @Test func aNewStepsDraftTakesALinkAsItsOwnAndCreateWritesItAll() throws {
    let phone = RoadmapsTests.phone()
    let (tree, basics) = try RoadmapsTests.rooted(on: phone)
    var draft = StepDraft(new: phone.runner.mint(RoadmapStep.self, in: tree.tree), after: basics.description)
    draft.held.fields.label = "Small task"
    draft.line = StepDraft.Line(.shared)
    draft.line?.text = "example.com"
    draft.leaveLine()
    #expect(draft.line == nil)
    draft.line = StepDraft.Line(.shared)
    draft.line?.text = "no address"
    draft.leaveLine()
    #expect(draft.line == nil)

    try Self.take(.confirm, of: draft, in: tree, on: phone)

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
    #expect([minted, "made:t_0000000000000001"].filter { RoadmapEntry.pendingWork.covers(DeviceRowKey("roadmap", $0)) } == [minted])
  }

  // Both seats of one phone hold a draft of one step: the account's changed its name and its note, the one typed signed out its
  // description, its note and a new subtask.
  @Test func twoDraftsOfOneStepKeepEveryWordOfBoth() throws {
    let held = { (label: String, description: String, note: String) -> JSON in
      ["label": .string(label), "description": .string(description), "color": "sky", "requires": [], "opens": [], "links": [], "note": .string(note)]
    }
    let account: JSON = ["isNew": false, "base": held("Big task", "", "Old note"), "held": held("Bigger task", "", "Typed signed in")]
    let signedOut: JSON = ["isNew": false, "base": held("Big task", "About it", "Older note"), "held": held("Big task", "About it, at length", "Typed signed out"),
                           "line": ["kind": "subtask", "text": "Small task", "was": ""]]
    let key = "stepDrafts:t_0000000000000001"

    let joined = RoadmapEntry.adoptDeviceRows("roadmap", [key: ["step0001": signedOut]], [key: ["step0001": account]])
    #expect(joined == [key: ["step0001": [
      "isNew": false, "base": held("Big task", "About it", "Old note"),
      "held": held("Bigger task", "About it, at length", "Typed signed in\n\nTyped signed out"), "line": ["kind": "subtask", "text": "Small task", "was": ""],
    ]]])
  }
}

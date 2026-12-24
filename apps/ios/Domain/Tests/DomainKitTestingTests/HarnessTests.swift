import DomainKit
import DomainKitTesting
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncStore
import SyncTesting
import Testing

// §14.3 over the real engine in step mode: saves and their races, holds and Undo, the engine's refusals at commit, a
// failed commit, and the notices a server refusal leaves. A sticky is the probe card as a product would write it to the
// model server, every field inside its registry domain.
struct HarnessTests {
  static func phone() throws -> Harness {
    Harness(registry: try Corpus.probeRegistry(), start: Probe.start)
  }

  static func sticky(_ h: Harness, _ title: String) throws -> Draft<Sticky> {
    var draft = Draft(new: Sticky(id: h.runner.mint(Sticky.self)), placed: .bottom)
    draft.current.title = title
    try #require(saved(h.runner.save(&draft, SaveSticky.self)))
    return draft
  }

  @Test func immediateRemovalPolicyCommitsTheWholeGestureAndKeepsTheDefaultHeld() throws {
    let held = try HarnessTests.phone()
    let heldFirst = try HarnessTests.sticky(held, "One"), heldSecond = try HarnessTests.sticky(held, "Two")
    let heldReceipt = try #require(try held.runner.run(RemoveStickies(ids: [heldFirst.id, heldSecond.id])).receipt)
    #expect(heldReceipt.releaseAt == Probe.start.ms + Constants.holdMs)
    #expect(try held.drawn(Sticky.self).isEmpty && held.stored(Sticky.self).map(\.id) == [heldFirst.id, heldSecond.id])
    #expect(try held.runner.cancelHeld(heldReceipt.gestureId))
    #expect(try held.drawn(Sticky.self).map(\.id) == [heldFirst.id, heldSecond.id])

    let immediate = Harness(holdRemovals: false, registry: try Corpus.probeRegistry(), start: Probe.start)
    let other = immediate.device()
    let first = try HarnessTests.sticky(immediate, "One"), second = try HarnessTests.sticky(immediate, "Two")
    immediate.sync()
    let remove = RemoveStickies(ids: [first.id, second.id])
    immediate.failNextCommit()
    #expect(throws: (any Error).self) { try immediate.runner.run(remove) }
    #expect(try immediate.drawn(Sticky.self).map(\.id) == [first.id, second.id])
    let receipt = try #require(try immediate.runner.run(remove).receipt)
    #expect(receipt.releaseAt == nil && immediate.undoOffers().isEmpty)
    #expect(try immediate.drawn(Sticky.self).isEmpty && immediate.stored(Sticky.self).isEmpty)
    #expect(try !immediate.runner.cancelHeld(receipt.gestureId))
    immediate.sync()
    #expect(try other.drawn(Sticky.self).isEmpty)
    let next = try HarnessTests.sticky(other, "Next")
    #expect(try other.runner.run(Remove<Sticky, ProbeRefusal>(next.id)).receipt?.releaseAt == nil)
  }

  // §7.1 and §7.2 over the real engine: a removal still held is out of sight and still listed among every record of its
  // type and of its scope, dead in `drawn` under the removal's stamp and alive in `stored`; each record carries the stamps
  // of its registers, and the confirmed read is the server's row with its `seq`.
  @Test func aHeldRemovalIsListedAmongEveryRecordAndTheConfirmedReadKeepsTheServersSeq() throws {
    let a = try HarnessTests.phone()
    let (kept, dropped) = (try HarnessTests.sticky(a, "Kept"), try HarnessTests.sticky(a, "Dropped"))
    a.sync()
    let removal = try #require(try a.runner.run(Remove<Sticky, ProbeRefusal>(dropped.id)).receipt)
    let ids = [kept.id, dropped.id].sorted()
    let (drawn, stored, scope, found, confirmed, visible) = try a.runner.read(Probe.scope) {
      (read: Reader) throws -> ([Record], [Record], [Record], [Record?], [Record?], [ID<Sticky>]) in
      let stickies = read.repository(Sticky.self)
      return (try stickies.records(in: .drawn), try stickies.records(in: .stored), try read.records(in: .drawn),
              try ids.map { try stickies.record($0, in: .drawn) }, try ids.map { try read.confirmed(Sticky.self, $0) },
              try stickies.all(in: .drawn).map(\.id))
    }
    #expect(drawn == found)
    #expect(scope == drawn)
    #expect(visible == [kept.id])
    #expect(drawn.map(\.isVisible) == ids.map { $0 == kept.id })
    #expect(stored.map(\.isVisible) == [true, true])
    #expect(drawn.first { $0.id == dropped.id.record }?.life == Life(.dead, removal.stamp))
    let rows = a.server.rows(Probe.scope, of: "acct-1")
    #expect(confirmed.map { $0?.seq } == rows.map { (row: Row) -> Int64? in row.seq })
    #expect(confirmed.map { $0?.stamps } == rows.map { (row: Row) -> [String: Stamp]? in row.lattice.fields.mapValues(\.stamp) })
    #expect(stored.map(\.stamps) == confirmed.map { $0?.stamps ?? [:] })
  }

  struct RemoveStickies: Action {
    let ids: [ID<Sticky>]
    var scope: ScopeRef { Probe.scope }
    func load(_ read: Reader) throws {}
    func decide(_ loaded: Void, ids: IDSource) -> Decision<Void, ProbeRefusal> {
      var plan = Plan()
      for id in self.ids { plan.remove(id) }
      return .write(plan)
    }
  }

  @Test func aSecondEditorSeesStaleBeforeAnythingIsSentAndKeepsMine() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let new = try HarnessTests.sticky(a, "Push")
    a.sync()
    b.sync()
    var mine = try #require(try a.runner.open(new.id))
    var theirs = try #require(try b.runner.open(new.id))
    mine.current.title = "Push A"
    theirs.current.body = "from b"
    theirs.current.title = "Push B"
    #expect(saved(b.runner.save(&theirs, SaveSticky.self)))
    b.sync()
    a.sync()
    #expect(refused(a.runner.save(&mine, SaveSticky.self)) == .refused(Refused(.stale, subject: new.id.ref, path: .predicted)))
    let drawn = try #require(try a.runner.open(new.id))
    mine = mine.rebased(onto: drawn.current)
    #expect(mine.touched == ["title"])
    #expect(saved(a.runner.save(&mine, SaveSticky.self)))
    a.sync()
    b.sync()
    #expect(try b.drawn(Sticky.self).map(\.fields) == [["title": "Push A", "body": "from b", "size": .null, "tier": "draft"]])
  }

  // Both devices save before either sends; the first device's sender runs first, so the second's guard finds a newer
  // stamp and its write returns as a notice holding what it wrote.
  @Test func aRaceNeitherDeviceCouldSeeReturnsAsAStaleNotice() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let new = try HarnessTests.sticky(a, "Push")
    a.sync()
    var mine = try #require(try a.runner.open(new.id))
    var theirs = try #require(try b.runner.open(new.id))
    mine.current.title = "Push A"
    theirs.current.title = "Push B"
    #expect(saved(a.runner.save(&mine, SaveSticky.self)))
    #expect(saved(b.runner.save(&theirs, SaveSticky.self)))
    a.sync()
    let notices = try b.notices(ProbeRefusal.self)
    let current: JSON = ["t": "card", "id": new.id.json, "field": "title", "current": "1800000000000:1:r_34ubof9vzm4w"]
    #expect(notices.map(\.refusal) == [.refused(Refused(.stale, subject: new.id.ref, detail: current, path: .notice))])
    #expect(notices.map { $0.values(of: new.id.ref) } == [["title": "Push B"]])
    #expect(try a.notices(ProbeRefusal.self).isEmpty)
    #expect(try b.drawn(Sticky.self).map(\.title) == ["Push A"])
  }

  @Test func aHeldRemovalKeepsItsSlotUntilItsHoldReleases() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let first = try HarnessTests.sticky(a, "One")
    let second = try HarnessTests.sticky(a, "Two")
    let third = try HarnessTests.sticky(a, "Three")
    a.sync()
    let removal = try a.runner.run(Remove<Sticky, ProbeRefusal>(first.id))
    let receipt = try #require(removal.receipt)
    #expect(receipt.releaseAt == Probe.start.ms + Constants.holdMs)
    #expect(a.undoOffers().map(\.id) == [receipt.gestureId])
    #expect(try a.drawn(Sticky.self).map(\.id) == [second.id, third.id])
    #expect(try a.stored(Sticky.self).map(\.id) == [first.id, second.id, third.id])
    let capacity = try a.runner.read(Probe.scope) { try $0.repository(Sticky.self).capacity() }
    #expect(capacity.used == 3 && capacity.cap == 3 && capacity.isFull)
    var fourth = Draft(new: Sticky(id: a.runner.mint(Sticky.self)), placed: .bottom)
    fourth.current.title = "Four"
    let atCommit = Refused(.cap, subject: fourth.id.ref, detail: ["type": "card", "cap": 3], path: .predicted)
    #expect(refused(a.runner.save(&fourth, SaveSticky.self)) == .refused(atCommit))
    #expect([1, 0].map { capacity.refusal(growing: $0, subject: fourth.id.ref) } == [atCommit, nil])
    a.sync()
    b.sync()
    #expect(try b.drawn(Sticky.self).map(\.id) == [first.id, second.id, third.id])
    a.advance(ms: Constants.holdMs)
    #expect(a.undoOffers() == [])
    a.sync()
    b.sync()
    #expect(try b.drawn(Sticky.self).map(\.id) == [second.id, third.id])
    #expect(saved(a.runner.save(&fourth, SaveSticky.self)))
  }

  @Test func undoInsideTheWindowBringsTheRecordBack() throws {
    let a = try HarnessTests.phone()
    let first = try HarnessTests.sticky(a, "One")
    let removal = try #require(try a.runner.run(Remove<Sticky, ProbeRefusal>(first.id)).receipt)
    #expect(try a.drawn(Sticky.self).isEmpty)
    #expect(try a.runner.cancelHeld(removal.gestureId))
    #expect(try a.drawn(Sticky.self).map(\.id) == [first.id])
    #expect(a.undoOffers() == [])
    #expect(unchanged(try a.runner.run(Remove<Sticky, ProbeRefusal>(ID("absent00")))) != nil)
  }

  @Test func aKeyedRewriteInsideTheWindowRetiresTheHeldRemoval() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let today = ID<Day>(try a.runner.moment().today)
    var day = try a.runner.open(today, orNew: Day(id: today))
    day.current.score = 7
    #expect(saved(a.runner.save(&day, SaveDraft<Day, ProbeRefusal>.self)))
    a.sync()
    let removal = try #require(try a.runner.run(Remove<Day, ProbeRefusal>(today)).receipt)
    var again = try a.runner.open(today, orNew: Day(id: today))
    #expect(again.isNew)
    again.current.score = 3
    guard case .saved(let rewrite?) = a.runner.save(&again, SaveDraft<Day, ProbeRefusal>.self) else {
      Issue.record("the rewrite did not commit")
      return
    }
    #expect(rewrite.retired == [removal.gestureId])
    #expect(a.undoOffers() == [])
    a.sync()
    b.sync()
    #expect(try b.drawn(Day.self).map(\.fields) == [["score": 3]])
  }

  // A record that is one fact: a save of what its phone already holds is still the newest fact, so it wins whole over
  // another phone's older save, stamped with its own moment; a save inside the phone's delete window retires the removal.
  @Test func aWholeSaveIsTheNewestFactOnEveryPhone() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let day = ID<Fact>(RecordID("2027-01-10"))
    var onA = try a.runner.open(day, orNew: Fact(id: day))
    onA.current.value = 80
    #expect(saved(a.runner.save(&onA, SaveDraft<Fact, ProbeRefusal>.self)))
    a.sync()
    a.advance(ms: 60_000)
    var onB = try b.runner.open(day, orNew: Fact(id: day))
    onB.current.value = 82
    #expect(saved(b.runner.save(&onB, SaveDraft<Fact, ProbeRefusal>.self)))
    a.advance(ms: 60_000)
    #expect(!onA.isDirty)
    #expect(saved(a.runner.save(&onA, SaveDraft<Fact, ProbeRefusal>.self)))
    a.sync()
    let newest: [String: JSON] = ["value": 80, "at": JSON(Probe.start.ms + 120_000)]
    #expect(onA.current.fields == newest)
    #expect(try a.drawn(Fact.self).map(\.fields) == [newest] && b.drawn(Fact.self).map(\.fields) == [newest])

    let removal = try #require(try a.runner.run(Remove<Fact, ProbeRefusal>(day)).receipt)
    var again = try a.runner.open(day, orNew: Fact(id: day))
    again.current.value = 81
    guard case .saved(let rewrite?) = a.runner.save(&again, SaveDraft<Fact, ProbeRefusal>.self) else {
      Issue.record("the save inside the delete window did not commit")
      return
    }
    #expect(rewrite.retired == [removal.gestureId] && a.undoOffers() == [])
  }

  // The engine refuses at commit a gesture too large to push, and writes a notice holding it. The save's refusal is the
  // one report: the runner dismisses that notice, so a draft saved again at every pause piles up none.
  @Test func aGestureTooLargeToPushIsRefusedOnceAndTheDraftKeepsIt() throws {
    let a = try HarnessTests.phone()
    var draft = Draft(new: Scrawl(id: a.runner.mint(Scrawl.self)))
    draft.current.label = String(repeating: "x", count: Constants.pushMaxBytes)
    for _ in 1...2 {
      #expect(refused(a.runner.save(&draft, SaveDraft<Scrawl, ProbeRefusal>.self))
        == .refused(Refused(.tooLarge, subject: draft.id.ref, path: .predicted)))
    }
    #expect(draft.isNew && draft.touched == ["label"])
    #expect(try a.notices(ProbeRefusal.self).isEmpty)
    #expect(try a.stored(Scrawl.self).isEmpty)
  }

  @Test func aFailedCommitWritesNothingAndTheDraftStaysAsItWas() throws {
    let a = try HarnessTests.phone()
    var draft = Draft(new: Sticky(id: a.runner.mint(Sticky.self)), placed: .bottom)
    draft.current.title = "Push"
    a.failNextCommit()
    #expect(failed(a.runner.save(&draft, SaveSticky.self)) is CommitFailure)
    #expect(draft.isNew && draft.touched == ["title"])
    #expect(try a.drawn(Sticky.self).isEmpty)
    #expect(saved(a.runner.save(&draft, SaveSticky.self)))
    #expect(!draft.isNew && !draft.isDirty)
  }

  @Test func aMoveWritesOneKeyAndADropInPlaceWritesNothing() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let one = try HarnessTests.sticky(a, "One")
    let two = try HarnessTests.sticky(a, "Two")
    let three = try HarnessTests.sticky(a, "Three")
    #expect(unchanged(try a.runner.run(Move<Sticky, ProbeRefusal>(two.id, below: one.id))) != nil)
    let moved = try a.runner.run(Move<Sticky, ProbeRefusal>(three.id, below: nil))
    #expect(moved.receipt != nil)
    a.sync()
    b.sync()
    #expect(try b.drawn(Sticky.self).map(\.id) == [three.id, one.id, two.id])
    #expect(try a.runner.run(Move<Sticky, ProbeRefusal>(ID("absent00"), below: nil)).refusal
      == .refused(Refused(.unknownRecord, subject: RecordRef(type: "card", id: "absent00"), path: .predicted)))
  }

  @Test func aMoveBelowARowDeletedElsewhereIsRefusedNamingIt() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let one = try HarnessTests.sticky(a, "One")
    let two = try HarnessTests.sticky(a, "Two")
    a.sync()
    b.sync()
    _ = try b.runner.run(Remove<Sticky, ProbeRefusal>(one.id))
    b.advance(ms: Constants.holdMs)
    b.sync()
    #expect(try a.runner.run(Move<Sticky, ProbeRefusal>(two.id, below: one.id)).refusal
      == .refused(Refused(.unknownRecord, subject: one.id.ref, path: .predicted)))
    var placed = Draft(new: Sticky(id: a.runner.mint(Sticky.self)), placed: .below(one.id.record))
    placed.current.title = "Three"
    #expect(refused(a.runner.save(&placed, SaveSticky.self)) == .refused(Refused(.unknownRecord, subject: one.id.ref, path: .predicted)))
    #expect(placed.isNew && placed.isDirty)
  }

  @Test func leavingTheAppSendsTheHold() throws {
    let a = try HarnessTests.phone()
    let b = a.device()
    let first = try HarnessTests.sticky(a, "One")
    a.sync()
    _ = try a.runner.run(Remove<Sticky, ProbeRefusal>(first.id))
    a.leave()
    b.sync()
    #expect(try b.drawn(Sticky.self).isEmpty)
  }
}

// §8.4, §9.3 and §7.1 over the real engine: a command with its specs and prediction, an executor's own record and every
// refusal of its save, a device row, and the reader's first-pull flag.
struct HarnessCommandTests {
  static func phone() throws -> Harness {
    Harness(registry: try Corpus.probeRegistry(), start: Probe.start, rules: ProbeServerRules())
  }

  @Test func aCommandSendsItsArgumentsNormalisedAndDrawsItsPrediction() throws {
    let a = try HarnessCommandTests.phone()
    let b = a.device()
    let id = a.runner.mint(Run.self)
    let started = try a.runner.run(StartRun(id: id, label: "  Tempo\u{2003}"))
    #expect(started.receipt != nil)
    #expect(try a.drawn(Run.self).map(\.fields) == [["startedAt": JSON(Probe.start.ms), "label": "Tempo"]])
    a.sync()
    b.sync()
    #expect(try b.drawn(Run.self).map(\.fields) == [["startedAt": JSON(Probe.start.ms), "label": "Tempo"]])
    let pasted = try a.runner.run(StartRun(id: a.runner.mint(Run.self), label: "Te\u{0}mpo"))
    #expect(pasted.refusal == .violation(Violation(rule: "probe.start.label", path: "label", reason: .nul)))
  }

  @Test func aCreateLeavesANilTimeFieldToTheEngine() throws {
    let a = try HarnessCommandTests.phone()
    let b = a.device()
    let run = a.runner.mint(Run.self)
    #expect(try a.runner.run(StartRun(id: run, label: "Tempo")).receipt != nil)
    a.sync()
    let lap = try Lap.decoding(a.runner.mint(Lap.self).record, ["runId": run.json, "weight": 60])
    #expect(try a.runner.run(LogLap(lap: lap)).receipt != nil)
    #expect(try a.drawn(Lap.self).map(\.fields) == [["runId": run.json, "at": JSON(Probe.start.ms), "weight": 60]])
    a.sync()
    b.sync()
    #expect(try a.notices(ProbeRefusal.self).isEmpty)
    #expect(try b.drawn(Lap.self).map(\.fields) == [["runId": run.json, "at": JSON(Probe.start.ms), "weight": 60]])
  }

  // The executor records each refusal of its save: a replay's taken record, and the violation the save throws.
  @Test func anExecutorCreatesItsOwnRecordAndReadsEveryRefusalOfItsSaveInOneChannel() throws {
    let a = try HarnessCommandTests.phone()
    var sticky = Sticky(id: a.runner.mint(Sticky.self))
    sticky.title = "From Coach"
    let untitled = Sticky(id: a.runner.mint(Sticky.self))
    let runs = try [sticky, sticky, untitled].map { try a.runner.run(CreateSticky(save: SaveSticky(creating: $0, placed: .bottom))) }
    #expect(runs.map { $0.receipt != nil } == [true, false, false])
    #expect(runs.map(unchanged) == [nil, .refused(Refused(.idTaken, subject: sticky.id.ref, path: .predicted)),
                                    .violation(Violation(rule: "card.title", path: "title", reason: .blank))])
    #expect(try a.drawn(Sticky.self).map(\.title) == ["From Coach"])
  }

  // §14.2: an act's intents in the tree its board creates settle on the server and reach a second device, which pulls
  // the tree as the board governing it arrives.
  @Test func anActOverAProductScopeAndTheTreeItCreatesSettlesOnEveryDevice() throws {
    let a = try HarnessCommandTests.phone()
    let board = ID<Board>("b_00000002")
    let outcome = try a.runner.runAct(GrowBoard(board: board, title: "Child"))
    guard case .committed = outcome else {
      Issue.record("the act did not commit")
      return
    }
    a.sync()
    let b = a.device()
    a.sync()
    #expect(try b.drawn(Meta.self, in: .tree("b_00000002")).map(\.title) == ["Child"])
    #expect(try b.drawn(Board.self).map(\.id) == [board])
    #expect(try a.stored(Meta.self, in: .tree("b_00000002")).map(\.title) == ["Child"])
  }

  // §8.4 and engine E-7: a command with scoped effects draws its predictions in every scope they name until its result
  // arrives, and then the server's writes stand in each, on every device.
  @Test func aCommandWithScopedEffectsDrawsItsPredictionsInEveryScopeTheyName() throws {
    let a = try HarnessCommandTests.phone()
    let (parent, child) = (ID<Board>("b_00000001"), ID<Board>("b_00000002"))
    let (parentTree, childTree) = (ScopeRef.tree("b_00000001"), ScopeRef.tree("b_00000002"))
    #expect(try a.runner.run(CreateBoard(board: parent)).receipt != nil)
    a.sync()
    #expect(try a.runner.run(Branch(parent: parent, child: child, title: "Child")).receipt != nil)
    #expect(try a.drawn(Board.self).map(\.id) == [parent, child])
    #expect(try a.drawn(Meta.self, in: parentTree).map(\.title) == ["Child"])
    #expect(try a.drawn(Meta.self, in: childTree).map(\.title) == ["Child"])
    let b = a.device()
    a.sync()
    #expect(try a.notices(ProbeRefusal.self).isEmpty)
    #expect(try b.drawn(Meta.self, in: parentTree).map(\.title) == ["Child"])
    #expect(try b.drawn(Meta.self, in: childTree).map(\.title) == ["Child"])
  }

  @Test func aDeviceRowWrittenAloneCommitsAndReadsBack() throws {
    let a = try HarnessCommandTests.phone()
    #expect(try a.runner.run(RackUp(rack: ["slot": 2])).receipt != nil)
    #expect(try a.runner.read(Probe.scope) { try $0.device("rack") } == ["slot": 2])
    a.sync()
    #expect(try a.runner.read(Probe.scope) { try $0.firstPullComplete() })
  }

  struct StartRun: Action {
    let id: ID<Run>
    let label: String
    var scope: ScopeRef { Probe.scope }

    func load(_ read: Reader) throws -> Moment { read.moment }

    func decide(_ moment: Moment, ids: IDSource) throws(Violation) -> Decision<Void, ProbeRefusal> {
      let command = ProbeStart(args: ["id": id.json, "label": .string(label), "startedAt": JSON(moment.now.ms), "join": false])
      let predicted: [String: JSON] = ["startedAt": JSON(moment.now.ms), "label": "Tempo"]
      return .write(try Plan(running: command, predicting: [.create(Run.self, id, predicted)]))
    }
  }

  struct LogLap: Action {
    let lap: Lap
    var scope: ScopeRef { Probe.scope }

    func load(_ read: Reader) throws -> Moment { read.moment }

    func decide(_ moment: Moment, ids: IDSource) throws(Violation) -> Decision<Void, ProbeRefusal> {
      var plan = Plan()
      plan.create(try Valid(lap, at: moment))
      return .write(plan)
    }
  }

  // An executor's own record; a refusal of its save is its result, as a Coach turn records it.
  struct CreateSticky: Action {
    let save: SaveSticky
    var scope: ScopeRef { save.scope }

    func load(_ read: Reader) throws -> SaveDraftLoaded<Sticky> { try save.load(read) }

    func decide(_ loaded: SaveDraftLoaded<Sticky>, ids: IDSource) -> Decision<ProbeRefusal?, ProbeRefusal> {
      switch save.decision(loaded, ids: ids) {
      case .write(let plan, _): .write(plan, nil)
      case .unchanged: .unchanged(nil)
      case .refuse(let refusal): .unchanged(refusal)
      }
    }
  }

  // A board, then the title of the tree it governs, in one act.
  struct GrowBoard: ActAction {
    let board: ID<Board>
    let title: String

    func load(_ read: ActReader) throws -> Moment {
      try read.inScope(Probe.scope) { (_: Reader) -> Void in () }
      return read.moment
    }

    func decide(_ moment: Moment, ids: ActIDSource) throws(Violation) -> ActDecision<Void, ProbeRefusal> {
      var created = Plan()
      created.create(try Valid(Board(id: board), at: moment))
      var titled = Plan()
      titled.update(try Valid(Meta(id: ID("meta"), title: title), at: moment), fields: ["title"])
      return .write(ActPlan([ScopedPlan(Probe.scope, created), ScopedPlan(.tree(board.record.description), titled)]), ())
    }
  }

  struct CreateBoard: Action {
    let board: ID<Board>
    var scope: ScopeRef { Probe.scope }

    func load(_ read: Reader) throws -> Moment { read.moment }

    func decide(_ moment: Moment, ids: IDSource) throws(Violation) -> Decision<Void, ProbeRefusal> {
      var plan = Plan()
      plan.create(try Valid(Board(id: board), at: moment))
      return .write(plan)
    }
  }

  // `probe.branch` creates the child board and titles the parent's tree and the child's; the plan predicts all three.
  struct Branch: Action {
    let parent: ID<Board>
    let child: ID<Board>
    let title: String
    var scope: ScopeRef { Probe.scope }

    func load(_ read: Reader) throws {}

    func decide(_ loaded: Void, ids: IDSource) throws(Violation) -> Decision<Void, ProbeRefusal> {
      let command = ProbeBranch(args: ["parent": parent.json, "child": child.json, "title": .string(title)])
      let titled: [String: JSON] = ["title": .string(title)]
      let predictions: [Prediction] = [
        .create(Board.self, child, [:]),
        .write(Meta.self, ID("meta"), titled, in: .tree("b_00000001")),
        .write(Meta.self, ID("meta"), titled, in: .tree("b_00000002")),
      ]
      return .write(try Plan(running: command, predicting: predictions))
    }
  }

  struct RackUp: Action {
    let rack: JSON
    var scope: ScopeRef { Probe.scope }

    func load(_ read: Reader) throws {}

    func decide(_ loaded: Void, ids: IDSource) throws(Violation) -> Decision<Void, ProbeRefusal> {
      var plan = Plan()
      plan.device("rack", rack)
      return .write(plan)
    }
  }
}

// The probe card as a product writes it to a server: every field it writes stays inside its registry domain.
struct Sticky: ProductEntity, Draftable, Removable, Ordered {
  static let type = "card"
  static let scope = Probe.scope
  static let orderField = "ord"
  static let savesGuarded = true
  static let heldRemoval = true

  let id: ID<Sticky>
  var title = ""
  var body = ""
  var size: Double?
  var tier = "draft"

  init(id: ID<Sticky>) {
    self.id = id
  }

  init(_ r: Fields) throws(DecodeError) {
    id = ID(r.id)
    title = try r.string("title", default: "")
    body = try r.string("body", default: "")
    size = try r.optionalDouble("size")
    tier = try r.string("tier", default: "draft")
  }

  var fields: [String: JSON] { ["title": .string(title), "body": .string(body), "size": .of(size), "tier": .string(tier)] }

  static let checks: [Check<Sticky>] = [
    Check("title") { s, _ in s.title = try Card.title.apply(s.title, at: "title") },
    Check("body") { s, _ in s.body = try Card.body.apply(s.body, at: "body") },
    Check("size") { s, _ in s.size = try Card.size.apply(s.size, at: "size") },
    Check("tier") { s, _ in s.tier = try Card.tier.apply(s.tier, at: "tier") },
  ]
}

typealias SaveSticky = SaveDraft<Sticky, ProbeRefusal>

// The probe run with no check on its label, so nothing keeps a save inside the registry's bound.
struct Scrawl: ProductEntity, Draftable {
  static let type = "run"
  static let scope = Probe.scope
  static let savesGuarded = false

  let id: ID<Scrawl>
  var label: String?

  init(id: ID<Scrawl>) {
    self.id = id
  }

  init(_ r: Fields) throws(DecodeError) {
    id = ID(r.id)
    label = try r.optionalString("label")
  }

  var fields: [String: JSON] { ["label": .of(label)] }

  static let checks: [Check<Scrawl>] = []
}

// §9.5 over the real engine, signed in and out: a run, an act and a composed act planned under the engine's binding
// before a sign-in or a sign-out, and committed after it, are refused with the engine's `ReplicaChanged`, and nothing of
// them is written in the replica that stands now. Planned again under the binding standing, each lands.
struct PlannedBindingTests {
  @Test func aWritePlannedBeforeASignInOrASignOutIsRefusedAndWritesNothing() async throws {
    let registry = try Corpus.probeRegistry()
    let transport = ScriptedTransport()
    let connectivity = SwitchedConnectivity()
    let engine = try SyncEngine(config: EngineConfig(appVersion: "1", surface: .ios, drivesLoops: false),
                                store: try Store.inMemory(registry: registry), transport: transport, tokens: InMemoryTokenStore(),
                                forkGuard: InMemoryForkGuardStore(), clock: SimClock(wallMs: Probe.start.ms).engineClock,
                                random: SeededRandomSource(seed: 3), connectivity: connectivity)
    let replicas = try SyncReplicas([engine])
    let runner = ActionRunner(replica: engine, registry: registry, zone: FixedZone(offsetSeconds: 0))
    let boards = { () throws -> [ID<Board>] in try runner.read(Probe.scope) { try $0.repository(Board.self).all(in: .drawn).map(\.id) } }
    let refused = { (binding: ActiveBinding, board: ID<Board>) in
      #expect(throws: ReplicaChanged.self) { try runner.run(HarnessCommandTests.CreateBoard(board: board), binding: binding) }
      #expect(throws: ReplicaChanged.self) {
        try runner.runAct(HarnessCommandTests.GrowBoard(board: board, title: "Late"), binding: binding)
      }
      #expect(throws: ReplicaChanged.self) {
        try runner.runComposed([AnyActAction(HarnessCommandTests.GrowBoard(board: board, title: "Late"))], binding: binding)
      }
    }
    #expect(try runner.run(HarnessCommandTests.CreateBoard(board: ID("b_00000001"))).receipt != nil)

    let anon = engine.activeBinding()
    transport.willAnswerHello(200, ["serverTime": JSON(Probe.start.ms), "epoch": "ep-1", "as": "A", "schema": JSON(registry.version),
                                    "minSchema": JSON(registry.minVersion), "registry": "probe", "holdsRecords": ["probe": false]])
    #expect(try await replicas.signIn(account: "A", token: SessionToken("token-A")).isComplete)
    refused(anon, ID("b_00000002"))
    #expect(try boards() == [ID("b_00000001")])
    guard case .committed = try runner.runAct(HarnessCommandTests.GrowBoard(board: ID("b_00000002"), title: "Child"), binding: engine.activeBinding()) else {
      Issue.record("the act planned under the binding standing did not commit")
      return
    }
    #expect(try boards() == [ID("b_00000001"), ID("b_00000002")])

    let bound = engine.activeBinding()
    connectivity.set(online: false)
    try await replicas.signOut().finish(.keep)
    refused(bound, ID("b_00000003"))
    #expect(try boards() == [])
    #expect(try runner.run(HarnessCommandTests.CreateBoard(board: ID("b_00000003")), binding: engine.activeBinding()).receipt != nil)
    #expect(try boards() == [ID("b_00000003")])
  }
}

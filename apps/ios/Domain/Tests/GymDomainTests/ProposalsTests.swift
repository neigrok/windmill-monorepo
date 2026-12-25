import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncSchema
import SyncModelServer
import SyncTesting
import Testing

struct ProposalsTests {
  // Random proposals over routines of up to eight movements, repeats among them: the count is what the sheet draws.
  @Test func theCountIsTheRowsDrawnOverRandomProposals() throws {
    var state: UInt64 = 20261105
    func random(_ below: Int) -> Int {
      state = state &* 6364136223846793005 &+ 1442695040888963407
      return Int((state >> 33) % UInt64(below))
    }
    let movements = (0..<12).map { ID<Exercise>(RecordID("movement\($0)")) }
    for _ in 0..<2000 {
      let base = (0..<(1 + random(8))).map { _ in RoutineEntry(exerciseId: movements[random(12)], sets: [SetTarget(reps: 5, weightKg: 60)], restSeconds: nil) }
      var proposed = base.filter { _ in random(5) > 0 }
      for _ in 0..<random(3) { proposed.insert(RoutineEntry(exerciseId: movements[random(12)], sets: [SetTarget(reps: 8, weightKg: 40)], restSeconds: nil), at: random(proposed.count + 1)) }
      for at in proposed.indices where random(5) == 0 { proposed[at] = RoutineEntry(exerciseId: proposed[at].exerciseId, sets: [SetTarget(reps: 3, weightKg: 70)], restSeconds: nil) }
      for _ in 0..<random(3) where proposed.count > 1 { let moved = proposed.remove(at: random(proposed.count)); proposed.insert(moved, at: random(proposed.count + 1)) }
      let changes = RoutineChange.lines(from: base, to: proposed)
      let routine = Routine(id: Self.routineId, name: "Lower A", entries: base)
      let proposal = Proposal(id: Self.proposalId, routineId: Self.routineId, intent: "revise", proposedName: random(2) == 0 ? "Lower A" : "Lower B", summary: "", changes: changes)
      #expect(ProposalDiff(proposal, routine: routine).blocks.count == proposal.countChanges(comparedTo: routine), "\(changes)")
    }
  }

  static let now: Int64 = 1_800_000_000_000
  static let exerciseId = ID<Exercise>(RecordID("custom01"))
  static let routineId = ID<Routine>(RecordID("routine1"))
  static let proposalId = ID<Proposal>(RecordID("proposal1"))
  static let before = [RoutineEntry(exerciseId: exerciseId, sets: [SetTarget(reps: 5, weightKg: 80)], restSeconds: 90)]
  static let after = [RoutineEntry(exerciseId: exerciseId, sets: [SetTarget(reps: 5, weightKg: 85)], restSeconds: 120)]

  static func phone(account: String? = "acct-1") throws -> Harness {
    let h = Harness(registry: Gym.registry, start: Instant(ms: now), account: account, rules: GymServerRules(),
                    deviceHooks: DeviceHooks(commandResultWrites: RoutineRemovalReceipt.resultWrites))
    _ = try h.runner.run(CreateExercise(Exercise(id: exerciseId, name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))
    var routine = Draft(new: Routine(id: routineId, name: "Strength", entries: before))
    try #require(saved(h.runner.save(&routine, SaveRoutine.self)))
    h.sync()
    return h
  }

  static func propose(_ h: Harness, removing: Bool = false) throws {
    let action = ProposeRoutine(id: proposalId, routineId: routineId, name: "Stronger", entries: after, summary: "More load", removing: removing)
    #expect(try committed(h.runner.run(action)) == proposalId)
    h.sync()
    #expect(try h.drawn(Proposal.self).map(\.id) == [proposalId])
    #expect(try h.notices(GymRefusal.self).isEmpty)
  }

  @Test(arguments: [false, true])
  func receiptCommitsWithItsCommandAndSurvivesUntilAcknowledged(refused: Bool) throws {
    let h = try Self.phone(); try Self.propose(h, removing: true)
    let proposal = try #require(try h.stored(Proposal.self).first)
    h.failNextCommit()
    #expect(throws: (any Error).self) { try h.runner.run(ApplyProposalKeepingReceipt(Self.proposalId)) }
    #expect(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).isEmpty && $0.commands().isEmpty })
    #expect(try h.stored(Routine.self).map(\.id) == [Self.routineId])
    #expect(try h.runner.run(ApplyProposalKeepingReceipt(Self.proposalId)).receipt != nil)
    #expect(try unchanged(h.runner.run(ApplyProposalKeepingReceipt(Self.proposalId))) != nil)
    let replica = try h.runner.read(Gym.scope) { $0.replica }
    #expect(try unchanged(h.runner.run(AcknowledgeRoutineRemoval(Self.proposalId, replica: replica))) != nil)
    #expect(try h.runner.read(Gym.scope) { try $0.commands().count } == 1)
    let pending = try #require(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).first })
    #expect(pending.outcome == .pending && pending.proposal.fields == proposal.fields && pending.proposal.state == "pending")
    if refused { h.server.refuse(code: .invalid) }
    h.sync()
    let receipt = try #require(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).first })
    #expect(receipt.outcome == (refused ? .refused : .applied))
    #expect(receipt.proposal.fields == proposal.fields && receipt.proposal.baseName == proposal.baseName && receipt.proposal.settledAt == nil)
    #expect(try unchanged(h.runner.run(AcknowledgeRoutineRemoval(Self.proposalId, replica: "another-replica"))) != nil)
    #expect(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).count } == 1)
    h.failNextCommit()
    #expect(throws: (any Error).self) { try h.runner.run(AcknowledgeRoutineRemoval(Self.proposalId, replica: replica)) }
    #expect(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).count } == 1)
    #expect(try h.runner.run(AcknowledgeRoutineRemoval(Self.proposalId, replica: replica)).receipt != nil)
    #expect(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).isEmpty })
  }

  // A settled removal is recorded once: the write that marks it returns it, later runs return nothing, and a new Apply after
  // a refusal writes a new receipt to record again.
  @Test(arguments: [false, true])
  func aSettledRemovalIsRecordedOnce(refused: Bool) throws {
    let h = try Self.phone(); try Self.propose(h, removing: true)
    let replica = try h.runner.read(Gym.scope) { $0.replica }
    let record = { try h.runner.run(RecordRoutineRemovalOutcomes(replica: replica)) }
    #expect(try h.runner.run(ApplyProposalKeepingReceipt(Self.proposalId)).receipt != nil)
    #expect(try unchanged(record()) == [])
    if refused { h.server.refuse(code: .invalid) }
    h.sync()
    #expect(try unchanged(h.runner.run(RecordRoutineRemovalOutcomes(replica: "another-replica"))) == [])
    #expect(try committed(record())?.map { "\($0.proposal.id) \($0.outcome)" } == ["proposal1 \(refused ? "refused" : "applied")"])
    #expect(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).map(\.recorded) } == [true])
    #expect(try unchanged(record()) == [])
    guard refused else { return }
    #expect(try h.runner.run(ApplyProposalKeepingReceipt(Self.proposalId)).receipt != nil)
    #expect(try h.runner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).map(\.recorded) } == [false])
    h.sync()
    #expect(try committed(record())?.map { "\($0.proposal.id) \($0.outcome)" } == ["proposal1 applied"])
  }

  @Test func proposalGuardsAdmitItsDiffAndApplyPredictsBothRecordsWhilePending() throws {
    let a = try Self.phone()
    try Self.propose(a)
    #expect(try a.stored(Proposal.self).map(\.state) == ["pending"])
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
    #expect(try a.drawn(Proposal.self).map(\.state) == ["applied"])
    #expect(try a.drawn(Routine.self).map(\.name) == ["Stronger"])
    #expect(try a.drawn(Routine.self).map(\.entries) == [Self.after])
    #expect(try a.stored(Routine.self).map(\.name) == ["Stronger"])
    #expect(try a.stored(Proposal.self).map(\.state) == ["applied"])
    a.sync()
    #expect(try a.stored(Routine.self).map(\.name) == ["Stronger"])
    #expect(try a.stored(Routine.self).map(\.entries) == [Self.after])
    #expect(try a.stored(Proposal.self).map(\.state) == ["applied"])
    #expect(try a.notices(GymRefusal.self).isEmpty)
    #expect(try unchanged(a.runner.run(ApplyProposal(Self.proposalId))) != nil)
  }

  @Test func dismissPredictionSettlesOnlyTheProposalAndIsIdempotent() throws {
    let a = try Self.phone(); try Self.propose(a)
    #expect(try a.runner.run(DismissProposal(Self.proposalId)).receipt != nil)
    #expect(try a.drawn(Proposal.self).map(\.state) == ["dismissed"])
    #expect(try a.stored(Proposal.self).map(\.state) == ["dismissed"])
    #expect(try a.drawn(Routine.self).map(\.name) == ["Strength"])
    a.sync()
    #expect(try a.stored(Proposal.self).map(\.state) == ["dismissed"])
    #expect(try a.stored(Routine.self).map(\.entries) == [Self.before])
    #expect(try unchanged(a.runner.run(DismissProposal(Self.proposalId))) != nil)
  }

  @Test func heldRoutineDeletionRefusesDependentProposalWorkAndUndoRestoresIt() throws {
    let a = try Self.phone(); try Self.propose(a)
    let removal = try #require(try a.runner.run(DeleteRoutine(Self.routineId)).receipt)
    #expect(try a.drawn(Routine.self).isEmpty)
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).refusal == .gone(Self.routineId.ref, .predicted))
    let action = ProposeRoutine(id: ID("proposal2"), routineId: Self.routineId, name: "Later", entries: Self.after, summary: "")
    #expect(try a.runner.run(action).refusal == .gone(Self.routineId.ref, .predicted))
    #expect(try a.runner.cancelHeld(removal.gestureId))
    #expect(try a.drawn(Proposal.self).map(\.state) == ["pending"])
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
    a.sync()
    #expect(try a.stored(Routine.self).map(\.name) == ["Stronger"])
  }

  // An edit the log has not confirmed moves the routine under the proposal: Apply is refused before anything is sent, as
  // the log refuses it once the edit lands, and turning it down stays open.
  @Test func anEditTheLogHasNotConfirmedRefusesApplyBeforeItIsSent() throws {
    let a = try Self.phone(); try Self.propose(a)
    var routine = try #require(try a.runner.open(Self.routineId))
    routine.current.name = "Strength B"
    #expect(saved(a.runner.save(&routine, SaveRoutine.self)))
    let changed = GymRefusal(Refused(Gym.Codes.proposalSuperseded, subject: Self.proposalId.ref, detail: ["reason": "routine-changed"], path: .predicted))
    #expect(try a.runner.read(Gym.scope) { try ProposalState($0, id: Self.proposalId).outOfDate })
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).refusal == changed)
    #expect(try a.runner.read(Gym.scope) { try $0.commands().isEmpty })
    a.sync()
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).refusal != nil)
    #expect(try a.drawn(Routine.self).map(\.name) == ["Strength B"])
  }

  // Signed out, Apply settles the proposal on the phone and keeps the routine's old name and the count of changes, as the log
  // keeps them once it answers, and a proposal made after it applies in its turn.
  @Test func aSignedOutPhoneAppliesProposalsAsTheLogDoesAtSignIn() throws {
    let signedOut = try Self.phone(account: nil), account = try Self.phone()
    let later = ID<Proposal>(RecordID("proposal2"))
    for phone in [signedOut, account] {
      let first = ProposeRoutine(id: Self.proposalId, routineId: Self.routineId, name: "Stronger", entries: Self.after, summary: "More load")
      #expect(try committed(phone.runner.run(first)) == Self.proposalId)
      #expect(try phone.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
      account.sync()

      let second = ProposeRoutine(id: later, routineId: Self.routineId, name: nil, entries: Self.before, summary: "Back to 80")
      #expect(try committed(phone.runner.run(second)) == later)
      #expect(try phone.runner.run(ApplyProposal(later)).receipt != nil)
    }
    account.sync()

    #expect(try account.notices(GymRefusal.self).isEmpty)
    for phone in [signedOut, account] {
      let settled = try phone.drawn(Proposal.self).map { "\($0.id) \($0.state) \($0.baseName ?? "none") \($0.changeCount ?? 0)" }
      #expect(settled == ["proposal1 applied Strength 2", "proposal2 applied Stronger 1"])
      #expect(try phone.drawn(Routine.self).map { "\($0.name) \($0.entries == Self.before)" } == ["Stronger true"])
    }
  }

  // Signed out, a proposal goes out of date for the writes that would make the log refuse it at sign-in, and in its words: a
  // newer proposal of the routine, a new name, new movements, or a name changed and changed back. Neither decision is written.
  @Test func aSignedOutPhoneSetsAsideWhatTheLogWould() throws {
    func edit(_ phone: Harness, _ change: (inout Routine) -> Void) throws {
      var routine = try #require(try phone.runner.open(Self.routineId))
      change(&routine.current)
      #expect(saved(phone.runner.save(&routine, SaveRoutine.self)))
    }
    let writes: [(reason: String, write: (Harness) throws -> Void)] = [
      ("replaced", { phone in
        let newer = ProposeRoutine(id: ID("proposal2"), routineId: Self.routineId, name: "Strongest", entries: Self.after, summary: "")
        _ = try committed(phone.runner.run(newer))
      }),
      ("routine-changed", { phone in try edit(phone) { $0.name = "Strength B" } }),
      ("routine-changed", { phone in try edit(phone) { $0.entries = Self.after } }),
      ("routine-changed", { phone in try edit(phone) { $0.name = "Strength B" }; try edit(phone) { $0.name = "Strength" } }),
    ]
    for (reason, write) in writes {
      let signedOut = try Self.phone(account: nil), account = try Self.phone()
      for phone in [signedOut, account] {
        let proposal = ProposeRoutine(id: Self.proposalId, routineId: Self.routineId, name: "Stronger", entries: Self.after, summary: "More load")
        #expect(try committed(phone.runner.run(proposal)) == Self.proposalId)
        #expect(try phone.runner.read(Gym.scope) { try !ProposalState($0, id: Self.proposalId).outOfDate })
        try write(phone)
      }
      account.sync()

      let refusal = GymRefusal(Refused(Gym.Codes.proposalSuperseded, subject: Self.proposalId.ref, detail: ["reason": .string(reason)], path: .predicted))
      for phone in [signedOut, account] {
        #expect(try phone.runner.read(Gym.scope) { try ProposalState($0, id: Self.proposalId).outOfDate })
        #expect(try phone.runner.run(ApplyProposal(Self.proposalId)).refusal == refusal)
        #expect(try phone.runner.run(DismissProposal(Self.proposalId)).refusal == refusal)
      }
      #expect(try signedOut.runner.read(Gym.scope) { try $0.commands().isEmpty })
    }
  }

  // Signed out, a removal settles with no receipt to wait on: the routine goes, and the proposal keeps its name.
  @Test func aSignedOutRemovalKeepsNoReceipt() throws {
    let phone = try Self.phone(account: nil)
    #expect(try committed(phone.runner.run(ProposeRoutine(id: Self.proposalId, routineId: Self.routineId, name: nil, entries: [], summary: "", removing: true))) == Self.proposalId)
    #expect(try phone.runner.run(ApplyProposalKeepingReceipt(Self.proposalId)).receipt != nil)

    #expect(try phone.drawn(Routine.self).isEmpty)
    #expect(try phone.drawn(Proposal.self).map { "\($0.id) \($0.state) \($0.baseName ?? "none")" } == ["proposal1 applied Strength"])
    #expect(try phone.runner.read(Gym.scope) { try $0.device(RoutineRemovalReceipt.key) } == nil)
    #expect(try unchanged(phone.runner.run(ApplyProposalKeepingReceipt(Self.proposalId))) != nil)
  }

  @Test func aConcurrentRoutineEditRefusesProposalCreationAsAStaleNotice() throws {
    let a = try Self.phone(), b = a.device()
    a.sync()
    let proposal = ProposeRoutine(id: Self.proposalId, routineId: Self.routineId, name: "Stronger", entries: Self.after, summary: "More load")
    #expect(try committed(b.runner.run(proposal)) == Self.proposalId)
    var routine = try #require(try a.runner.open(Self.routineId))
    routine.current.name = "Changed"
    #expect(saved(a.runner.save(&routine, SaveRoutine.self)))
    a.sync()
    let notices = try b.notices(GymRefusal.self)
    #expect(notices.map(\.refusal) == [.stale(Self.proposalId.ref, .notice)])
    #expect(notices.first?.values(of: Self.proposalId.ref)["proposedName"] == "Stronger")
    #expect(try b.drawn(Proposal.self).isEmpty)
    #expect(try b.drawn(Routine.self).map(\.name) == ["Changed"])
  }

  @Test func failedCommandCommitRetainsThePendingProposalAndWholePriorRoutine() throws {
    let a = try Self.phone(); try Self.propose(a)
    a.failNextCommit()
    #expect(throws: (any Error).self) { try a.runner.run(ApplyProposal(Self.proposalId)) }
    #expect(try a.drawn(Proposal.self).map(\.state) == ["pending"])
    #expect(try a.drawn(Routine.self).map(\.name) == ["Strength"])
    #expect(try a.drawn(Routine.self).map(\.entries) == [Self.before])
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
    a.sync()
    #expect(try a.stored(Proposal.self).map(\.state) == ["applied"])
    #expect(try a.stored(Routine.self).map(\.entries) == [Self.after])
  }

  @Test func serverRefusalRetractsBothApplyPredictionsAndRetainsItsReason() throws {
    let a = try Self.phone(); try Self.propose(a)
    a.server.refuse(code: Gym.Codes.proposalSuperseded, detail: ["reason": "routine-changed"])
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
    #expect(try a.drawn(Routine.self).map(\.entries) == [Self.after])
    a.sync()
    #expect(try a.drawn(Proposal.self).map(\.state) == ["pending"])
    #expect(try a.drawn(Routine.self).map(\.name) == ["Strength"])
    #expect(try a.drawn(Routine.self).map(\.entries) == [Self.before])
    let notice = try #require(try a.notices(GymRefusal.self).first)
    guard case .proposalSuperseded(let refusal) = notice.refusal else { Issue.record("missing proposal refusal"); return }
    #expect(refusal.path == .notice && refusal.detail == ["reason": "routine-changed"])
  }

  @Test func removalPredictsRoutineDeathThenCascadesWithoutChangingTheFrozenPlan() throws {
    let a = try Self.phone()
    let sessionId = ID<Session>(RecordID("session1"))
    _ = try a.runner.run(StartSession(id: sessionId, routineId: Self.routineId)); a.sync()
    try Self.propose(a, removing: true)
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
    #expect(try a.drawn(Proposal.self).map(\.state) == ["applied"])
    #expect(try a.drawn(Routine.self).isEmpty)
    a.sync()
    #expect(try a.drawn(Routine.self).isEmpty && a.drawn(Proposal.self).isEmpty)
    let session = try #require(try a.drawn(Session.self).first)
    #expect(session.routineId == nil && session.historyRoutineId == Self.routineId)
    #expect(session.plan == SessionPlan(routine: "Strength", entries: Self.before))
  }

  @Test(arguments: [false, true])
  func removalPredictionPreservesBornAndAcceptsOrRollsBack(refused: Bool) throws {
    let a = try Self.phone(); try Self.propose(a, removing: true)
    let before = try #require(try a.runner.read(Routine.scope) { try $0.repository(Routine.self).record(Self.routineId, in: .drawn) })
    #expect(try a.runner.run(ApplyProposal(Self.proposalId)).receipt != nil)
    let pending = try #require(try a.runner.read(Routine.scope) { try $0.repository(Routine.self).record(Self.routineId, in: .drawn) })
    #expect(!pending.isVisible && pending.life?.isAlive == false)
    #expect(try #require(pending.life).stamp > #require(before.life).stamp)
    #expect(pending.born == before.born)
    #expect(try a.drawn(Routine.self).isEmpty)
    if refused { a.server.refuse(code: .invalid) }
    a.sync()
    if refused {
      #expect(try a.runner.read(Routine.scope) { try $0.repository(Routine.self).record(Self.routineId, in: .drawn) } == before)
      #expect(try a.drawn(Proposal.self).map(\.state) == ["pending"])
      #expect(try a.notices(GymRefusal.self).map(\.refusal) == [GymRefusal(Refused(.invalid, subject: Self.proposalId.ref, path: .notice))])
    } else {
      #expect(try a.runner.read(Routine.scope) { try $0.repository(Routine.self).record(Self.routineId, in: .drawn) } == nil)
      #expect(try a.drawn(Routine.self).isEmpty)
      #expect(try a.notices(GymRefusal.self).isEmpty)
    }
  }

  @Test func clientFieldsExcludeServerMetadataAndPreserveProvenance() throws {
    let p = try Proposal(form: ["id": "proposal1", "fields": ["routineId": "routine1", "intent": "revise", "proposedName": "A", "changes": [],
      "door": "mcp", "connection": "connection", "agent": "agent", "baseRevision": 3, "baseName": "Original", "changeCount": 7,
      "threadId": "thread1", "state": "applied", "settledAt": 123]])
    #expect(p.baseRevision == 3 && p.baseName == "Original" && p.changeCount == 7 && p.settledAt == Instant(ms: 123))
    #expect(p.provenance == .mcp(connection: "connection", agent: "agent"))
    #expect(p.fields == ["routineId": "routine1", "intent": "revise", "proposedName": "A", "summary": "", "changes": [], "door": "mcp", "connection": "connection", "agent": "agent"])
    let legacy = try Proposal(form: ["id": "proposal1", "fields": ["routineId": "routine1", "intent": "remove", "changes": []]])
    #expect(legacy.baseRevision == nil && legacy.baseName == nil && legacy.changeCount == nil && legacy.state == "pending")
    #expect(legacy.provenance == .ask(threadId: nil))
  }

  @Test func routineCreationKeepsItsExactSnapshotWhenTheRoutineIsGone() throws {
    let snapshot: JSON = ["id": "routine1", "name": "Original", "position": 0, "revision": 1,
                          "entries": [["position": 1, "exerciseId": "bench-press"]]]
    let value = try RoutineCreation(form: ["id": "routine1", "fields": ["snapshot": snapshot]])
    #expect(value.id == ID("routine1") && value.snapshot == snapshot)
    #expect(try RoutineCreation(form: ["id": "routine1", "fields": [:]]).snapshot == nil)
    #expect(try RoutineCreation(form: ["id": "routine1", "fields": ["snapshot": .null]]).snapshot == nil)
  }

  @Test func everyProposalFieldAgreesWithTheCurrentRegistry() throws {
    let value = Proposal(id: ID("proposal1"), routineId: ID("routine1"), intent: "revise", proposedName: "Strength", summary: "A load change",
                         changes: [RoutineChange(kind: "added", exerciseId: ID("bench-press"), after: EntryTargets(sets: [SetTarget(reps: 5, weightKg: 80)]))])
    try RegistryCheck.entity(Proposal.self, sample: value, book: GymRules.book, registry: Gym.registry)
    try RegistryCheck.command(ApplyProposal.Command.self, book: GymRules.book, registry: Gym.registry)
    try RegistryCheck.command(DismissProposal.Command.self, book: GymRules.book, registry: Gym.registry)
  }

  @Test(arguments: try Contract.vectors("gym/domain/proposals-actions.json"))
  func vector(_ vector: Vector) throws {
    let corpus = ProductCorpus(GymRules.book)
    let input = try vector.input.member("input")
    let result: JSON
    switch try vector.input.member("action").asString() {
    case "ProposeRoutine":
      let fields = try Fields(input)
      let value = ProposeRoutine(id: try fields.ref("id", Proposal.self), routineId: try fields.ref("routineId", Routine.self),
                                name: try fields.string("name", default: ""), entries: try fields.list("entries", of: RoutineEntry.self),
                                summary: try fields.string("summary", default: ""), removing: try fields.bool("removing", default: false))
      result = try corpus.decision(of: value, vector, result: \.json, refusal: \.form)
    case "ApplyProposal": result = try corpus.decision(of: ApplyProposal(ID(try RecordID(json: input.member("id")))), vector, result: { _ in .null }, refusal: \.form)
    case "DismissProposal": result = try corpus.decision(of: DismissProposal(ID(try RecordID(json: input.member("id")))), vector, result: { _ in .null }, refusal: \.form)
    case "Diff":
      let fields = try Fields(input)
      let changes = try ProposalRules.changesBetween(base: fields.list("base", of: RoutineEntry.self), proposed: fields.list("proposed", of: RoutineEntry.self))
      result = ["changes": .array(changes.map(\.json))]
    case "ChangeCount":
      let base = try Routine(form: input.member("base")), proposal = try Proposal(form: input.member("proposal"))
      result = ["changeCount": JSON(proposal.countChanges(comparedTo: base))]
    case "ChangeBlocks":
      let routine = try input["routine"].map { try Routine(form: $0) }
      let each = try Set((input["each"]?.asArray() ?? []).map { ID<Exercise>(RecordID(try $0.asString())) })
      let units = GymUnits(reading: try input["units"]?.asString())
      let diff = ProposalDiff(try Proposal(form: input.member("proposal")), routine: routine, each: each)
      result = ["unchanged": JSON(diff.unchanged), "blocks": .array(diff.blocks.map { block in
        ["kind": .string(block.kind.rawValue), "exerciseId": .of(block.exerciseId?.record.string), "fields": .array(block.fields.map { field in
          let line = field.english(in: units)
          let state = switch line.sides { case .changed: "changed"; case .same: "same"; case .new: "new"; case .gone: "gone" }
          return ["label": .string(line.label), "before": .of(line.sides.before), "after": .of(line.sides.after), "state": .string(state)]
        })]
      })]
    case "Metadata":
      let p = try Proposal(form: input)
      let provenance: JSON = switch p.provenance {
      case .ask(let threadId): ["door": "ask", "threadId": .of(threadId)]
      case .mcp(let connection, let agent): ["door": "mcp", "connection": .string(connection), "agent": .string(agent)]
      case .other(let door, let connection, let agent): ["door": .string(door), "connection": .string(connection), "agent": .string(agent)]
      }
      result = ["baseRevision": .of(p.baseRevision), "baseName": .of(p.baseName), "changeCount": .of(p.changeCount), "state": .string(p.state), "provenance": provenance]
    case "RoutineCreation": result = ["snapshot": try RoutineCreation(form: input).snapshot ?? .null]
    case "StateRefusal", "OutOfDate":
      let proposal = try input["proposal"].flatMap { $0.isNull ? nil : try Proposal(form: $0) }
      let routine = try input["routine"].flatMap { $0.isNull ? nil : try Routine(form: $0) }
      let confirmed = try input["confirmedRoutine"].map { try Routine(form: $0) } ?? routine
      let moment = Moment(now: Instant(ms: try vector.input.member("now").asInteger()), zone: FixedZone(offsetSeconds: 0))
      let state = ProposalState(proposal: proposal, routine: routine, moment: moment, routineVisible: try input["routineVisible"]?.asBool() ?? true,
                                confirmedRoutine: confirmed)
      if try vector.input.member("action").asString() == "OutOfDate" { result = ["outOfDate": .bool(state.outOfDate)]; break }
      result = ["refusal": state.refusal(for: ID("proposal1"), applying: try input.member("applying").asBool())?.form ?? .null]
    case "ValidateProposal":
      let moment = Moment(now: Instant(ms: try vector.input.member("now").asInteger()), zone: FixedZone(offsetSeconds: 0))
      do { result = ["fields": .object(fields: try Valid(Proposal(form: input), at: moment).value.fields)] }
      catch let violation as Violation { result = ["violation": violation.form] }
    default: throw ContractError("unknown proposal vector \(vector)")
    }
    #expect(result == vector.expect, "\(vector)\n  got    \(result.jcsText)\n  expect \(vector.expect.jcsText)")
  }
}

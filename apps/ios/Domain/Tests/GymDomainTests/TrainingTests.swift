import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncModelServer
import SyncSchema
import SyncTesting
import Testing

struct TrainingTests {
  static let now: Int64 = 1_800_000_000_000
  static let sessionID = ID<Session>(RecordID("session1"))
  static let exerciseID = ID<Exercise>(RecordID("custom01"))

  static func phone(holdRemovals: Bool = true) -> Harness {
    Harness(holdRemovals: holdRemovals, registry: SyncSchema.registry, start: Instant(ms: now), rules: GymServerRules())
  }

  static func exercise(_ h: Harness) throws {
    _ = try h.runner.run(CreateExercise(Exercise(id: exerciseID, name: "Squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))
    h.sync()
  }

  static func start(_ h: Harness, id: ID<Session> = sessionID) throws -> ID<Session> {
    try #require(committed(h.runner.run(StartSession(id: id))))
  }

  static func set(_ h: Harness, session: ID<Session> = sessionID, weight: Double = 80, reps: Int = 5,
                  note: String = "") -> TrainingSet {
    TrainingSet(id: h.runner.mint(TrainingSet.self), sessionId: session, exerciseId: exerciseID,
                weightKg: weight, reps: reps, note: note, completedAt: Instant(ms: h.clock.nowMs()))
  }

  @Test func nonFiniteTypedDraftsWriteNothingAndLeaveTheirIdentityAvailable() throws {
    let phone = Self.phone()
    try Self.exercise(phone)
    _ = try Self.start(phone)
    phone.sync()
    let original = Self.set(phone)
    let sessions = try phone.stored(Session.self)
    for weight in [Double.nan, .infinity, -.infinity] {
      var draft = original
      draft.weightKg = weight
      let outcome = try phone.runner.run(AppendSet(draft))
      #expect(outcome.refusal?.form == ["invalid": ["rule": "set.weightKg", "path": "weightKg", "reason": "notANumber"]])
      #expect(try phone.stored(TrainingSet.self).isEmpty)
      #expect(try phone.drawn(TrainingSet.self).isEmpty)
      #expect(try phone.stored(Session.self) == sessions)
      phone.sync()
      #expect(try phone.stored(TrainingSet.self).isEmpty)
    }
    #expect(try committed(phone.runner.run(AppendSet(original))) == original.id)
    phone.sync()
    #expect(try phone.stored(TrainingSet.self).map(\.id) == [original.id])
  }

  @Test func unreadableFrozenPlansRetainExactJSONAndDoNotHideSessionFacts() throws {
    let values = Session(id: Self.sessionID, startedAt: Instant(ms: 1000)).fields
    let malformed: [JSON] = [false, 42, [], ["routine": 42, "entries": []],
                             ["routine": "legacy", "entries": "broken", "extra": ["e\u{301}", .null]]]
    for plan in malformed {
      var fields = values; fields["plan"] = plan
      let session = try Session(Fields(type: Session.type, id: Self.sessionID.record, values: fields))
      #expect(session.planUnreadable && session.plan == nil && session.name == nil)
      #expect(session.fields == fields)
      #expect(SessionRules.drawn(session, sets: [], now: Instant(ms: Self.now)).fields["plan"] == plan)
      #expect(try SessionRules.finish(session, sets: [], at: Instant(ms: 2000)).fields["plan"] == plan)
      #expect(throws: DecodeError.self) { try SessionPlan.decode(plan) }
    }
    #expect(try !Session(Fields(type: Session.type, id: Self.sessionID.record, values: values)).planUnreadable)
    var invalid = values; invalid["startedAt"] = "broken"; invalid["plan"] = false
    #expect(throws: DecodeError.self) { try Session(Fields(type: Session.type, id: Self.sessionID.record, values: invalid)) }
  }

  @Test func aStartWhileAWorkoutIsDrawnOpenIsRefusedOnThePhoneAndWritesNothing() throws {
    let a = Self.phone(), b = a.device()
    let one = ID<Session>(RecordID("session1")), two = ID<Session>(RecordID("session2"))
    _ = try Self.start(a, id: one); a.sync()
    #expect(try b.runner.run(StartSession(id: two)).refusal == .sessionOpen(Refused(Gym.Codes.sessionOpen, subject: two.ref, path: .predicted)))
    #expect(try b.runner.read(Gym.scope) { try $0.commands().isEmpty })
    #expect(try b.drawn(Session.self).map(\.id) == [one])
    _ = try a.runner.run(FinishSession(id: one)); a.sync()
    #expect(try committed(b.runner.run(StartSession(id: two))) == two)
  }

  // A workout is open until four hours past its own last set, whenever it began, and no set of another workout keeps it open.
  @Test func aStartIsRefusedUntilTheOpenWorkoutsOwnLastSetIsFourHoursOld() throws {
    let a = Self.phone()
    try Self.exercise(a)
    _ = try Self.start(a)
    let second = ID<Session>(RecordID("session2")), third = ID<Session>(RecordID("session3"))

    a.advance(ms: SessionRules.staleAfterMs - 1)
    _ = try a.runner.run(AppendSet(Self.set(a)))
    a.sync()

    a.advance(ms: SessionRules.staleAfterMs - 1)
    #expect(try a.runner.run(StartSession(id: second)).refusal == .sessionOpen(Refused(Gym.Codes.sessionOpen, subject: second.ref, path: .predicted)))
    a.advance(ms: 1)
    #expect(try committed(a.runner.run(StartSession(id: second))) == second)

    _ = try a.runner.run(AppendSet(Self.set(a, session: second)))
    _ = try a.runner.run(FinishSession(id: second))
    #expect(try committed(a.runner.run(StartSession(id: third))) == third)
  }

  // A set holds its id and its number while the log stores it: one of another workout, and one deleted a moment ago, which
  // Undo may bring back.
  @Test func aSetOfAnotherWorkoutAndAHeldDeletedSetStillHoldTheirIds() throws {
    let a = Self.phone()
    try Self.exercise(a)
    _ = try Self.start(a)
    let earlier = Self.set(a)
    _ = try a.runner.run(AppendSet(earlier))
    _ = try a.runner.run(FinishSession(id: Self.sessionID))

    let open = try Self.start(a, id: ID(RecordID("session2")))
    let deleted = Self.set(a, session: open)
    _ = try a.runner.run(AppendSet(deleted))
    a.sync()
    #expect(try a.runner.run(DeleteSet(deleted.id)).receipt != nil)

    for taken in [earlier.id, deleted.id] {
      let again = TrainingSet(id: taken, sessionId: open, exerciseId: Self.exerciseID, weightKg: 100, reps: 3, completedAt: Instant(ms: a.clock.nowMs()))
      #expect(try a.runner.run(AppendSet(again)).refusal == .taken(taken.ref, .predicted))
    }

    let next = Self.set(a, session: open)
    let found = try a.runner.read(Gym.scope) { try AppendSet(next).load($0) }
    #expect(found.sets.map(\.id) == [deleted.id] && found.drawnSets.isEmpty && found.recorded(next.id) == nil)
    #expect(SetRules.nextNumber(found.sets, sessionId: open, exerciseId: Self.exerciseID) == 2)
    #expect(try committed(a.runner.run(AppendSet(next))) == next.id)
  }

  // Recovery and adoption hold the whole log and ask the same checks, so the workout it hands out is the one an action reads.
  @Test func theWholeLogHandsOutTheWorkoutAnActionReads() throws {
    let a = Self.phone()
    try Self.exercise(a)
    _ = try Self.start(a)
    let earlier = Self.set(a)
    _ = try a.runner.run(AppendSet(earlier))
    _ = try a.runner.run(FinishSession(id: Self.sessionID))

    let open = try Self.start(a, id: ID(RecordID("session2")))
    let kept = Self.set(a, session: open), deleted = Self.set(a, session: open, reps: 8)
    _ = try a.runner.run(AppendSet(kept))
    _ = try a.runner.run(AppendSet(deleted))
    a.sync()
    _ = try a.runner.run(DeleteSet(deleted.id))
    _ = try a.runner.run(DiscardSession(Self.sessionID))

    let free = a.runner.mint(TrainingSet.self), names = [earlier.id, kept.id, deleted.id, free, kept.id]
    let facts = { (workout: FoundWorkout) -> [String] in
      let recorded = names.map { workout.recorded($0).map { "\($0.id) \($0.reps)" } ?? "free" }
      return ["\(workout.id) stored \(workout.stored?.isOpen as Any) drawn \(workout.drawn?.isOpen as Any)", "sets \(workout.sets.map(\.reps).sorted())",
              "drawn sets \(workout.drawnSets.map(\.reps).sorted())", "named \(recorded.joined(separator: ", "))"]
    }
    let named = "named \(earlier.id) 5, \(kept.id) 5, \(deleted.id) 8, free, \(kept.id) 5"
    let expected = [
      ["session1 stored Optional(false) drawn nil", "sets [5]", "drawn sets [5]", named],
      ["session2 stored Optional(true) drawn Optional(true)", "sets [5, 8]", "drawn sets [5]", named],
      ["session3 stored nil drawn nil", "sets []", "drawn sets []", named],
    ]

    let ids = ["session1", "session2", "session3"].map { ID<Session>(RecordID($0)) }
    let read = try a.runner.read(Gym.scope) { read in try ids.map { facts(try FoundWorkout(read, id: $0, naming: names)) } }
    let handedOut = try a.runner.read(Gym.scope) { read in
      let log = try TrainingState(read)
      return ids.map { facts(log.workout($0, naming: names)) }
    }
    #expect(read == expected)
    #expect(handedOut == expected)
  }

  // Two phones start with no connection: the start the account takes first opens the workout, and the other is refused
  // `session-open`, its sets folded into that notice, never into the open workout.
  @Test func aStartThatLosesARaceIsRefusedAndItsSetsAreHeldInItsNotice() throws {
    let a = Self.phone(), b = a.device(); try Self.exercise(a)
    let one = ID<Session>(RecordID("session1")), two = ID<Session>(RecordID("session2"))
    #expect(try Self.start(a, id: one) == one)
    #expect(try Self.start(b, id: two) == two)
    let pending = Self.set(b, session: two)
    #expect(try committed(b.runner.run(AppendSet(pending))) == pending.id)
    let start = try #require(try b.runner.read(Gym.scope) { try $0.commands().first })
    #expect(start.command.args["joinOpenSession"] == false)
    a.sync()
    #expect(try a.drawn(Session.self).map(\.id) == [one] && b.drawn(Session.self).map(\.id) == [one])
    #expect(try a.drawn(TrainingSet.self).isEmpty && b.drawn(TrainingSet.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).isEmpty)
    let notice = try #require(try b.notices(GymRefusal.self).first)
    #expect(try b.notices(GymRefusal.self).count == 1)
    #expect(notice.refusal == .sessionOpen(Refused(Gym.Codes.sessionOpen, subject: two.ref, path: .notice)))
    #expect(notice.notice.content.command?.args["id"] == two.json)
    #expect(notice.values(of: pending.id.ref) == pending.fields)
  }

  @Test func aPendingStartAcceptsSetsAndSerialsAppearOnlyAfterAdmission() throws {
    let a = Self.phone(); try Self.exercise(a)
    _ = try Self.start(a)
    let first = Self.set(a), second = Self.set(a)
    #expect(try committed(a.runner.run(AppendSet(first))) == first.id)
    #expect(try committed(a.runner.run(AppendSet(second))) == second.id)
    #expect(try a.drawn(TrainingSet.self).allSatisfy { $0.setNumber == nil })
    a.sync()
    let admitted = try a.drawn(TrainingSet.self)
    #expect(Set(admitted.map(\.id)) == [first.id, second.id])
    #expect(Set(admitted.compactMap(\.setNumber)) == [1, 2])
    #expect(try a.notices(GymRefusal.self).isEmpty)
  }

  @Test func serialsAdvanceFromStandingMaximumAcrossPhonesAndMovementGroups() throws {
    let a = Self.phone(), b = a.device(); try Self.exercise(a)
    _ = try Self.start(a); a.sync()
    let one = Self.set(a), two = Self.set(b)
    _ = try a.runner.run(AppendSet(one)); _ = try b.runner.run(AppendSet(two)); a.sync()
    #expect(Set(try a.drawn(TrainingSet.self).compactMap(\.setNumber)) == [1, 2])
    let third = Self.set(a)
    _ = try a.runner.run(AppendSet(third)); a.sync()
    #expect(try a.drawn(TrainingSet.self).first { $0.id == third.id }?.setNumber == 3)
    #expect(try a.drawn(TrainingSet.self) == b.drawn(TrainingSet.self))
  }

  @Test func sessionPlanRemainsFrozenAfterRoutineEditAndDeletion() throws {
    let a = Self.phone(); try Self.exercise(a)
    let routineID = a.runner.mint(Routine.self)
    var draft = Draft(new: Routine(id: routineID, name: "Original", entries: [RoutineEntry(exerciseId: Self.exerciseID, sets: [SetTarget(reps: 5, weightKg: 100)], restSeconds: 120)]))
    #expect(saved(a.runner.save(&draft, SaveRoutine.self))); a.sync()
    _ = try a.runner.run(StartSession(id: Self.sessionID, routineId: routineID)); a.sync()
    let original = try #require(try a.drawn(Session.self).first)
    #expect(original.name == "Original" && original.historyRoutineId == routineID)
    draft.current.name = "Edited"; draft.current.entries = [RoutineEntry(exerciseId: Self.exerciseID)]
    #expect(saved(a.runner.save(&draft, SaveRoutine.self))); a.sync()
    #expect(try a.drawn(Session.self).first?.plan == original.plan)
    _ = try a.runner.run(DeleteRoutine(routineID)); a.advance(ms: Constants.holdMs); a.sync()
    let after = try #require(try a.drawn(Session.self).first)
    #expect(after.plan == original.plan && after.name == "Original" && after.routineId == nil && after.historyRoutineId == routineID)
  }

  @Test func staleDrawingDoesNotWriteAndStartCreatesAnotherSession() throws {
    let a = Self.phone(); _ = try Self.start(a); a.sync()
    a.advance(ms: SessionRules.staleAfterMs - 1)
    #expect(try a.runner.read(Session.scope) { try TrainingLog($0).liveHint })
    a.advance(ms: 1)
    let log = try a.runner.read(Session.scope) { try TrainingLog($0) }
    #expect(log.open == nil && !log.liveHint)
    #expect(log.drawnSessions.first?.finishedAt == Instant(ms: Self.now))
    #expect(log.drawnSessions.first?.closedBy == "stale")
    #expect(try a.stored(Session.self).first?.finishedAt == nil)
    let next = ID<Session>(RecordID("session2"))
    #expect(try Self.start(a, id: next) == next); a.sync()
    #expect(try a.drawn(Session.self).count == 2)
    #expect(try a.runner.read(Session.scope) { try TrainingLog($0).open?.id } == next)
  }

  @Test func lateSetAtTheStaleBoundaryLandsAndOneMillisecondLaterRefuses() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    let initial = Self.set(a); _ = try a.runner.run(AppendSet(initial)); a.sync()
    a.advance(ms: SessionRules.staleAfterMs)
    _ = try Self.start(a, id: ID(RecordID("session2"))); a.sync()
    let stale = try #require(try a.drawn(Session.self).first { $0.id == Self.sessionID })
    #expect(stale.closedBy == "stale" && stale.finishedAt == initial.completedAt)
    let atBoundary = Self.set(a)
    #expect(try committed(a.runner.run(AppendSet(atBoundary))) == atBoundary.id)
    a.sync()
    #expect(try a.drawn(Session.self).first { $0.id == Self.sessionID }?.finishedAt == atBoundary.completedAt)
    a.advance(ms: SessionRules.staleAfterMs + 1)
    #expect(try a.runner.run(AppendSet(Self.set(a))).refusal != nil)
  }

  @Test func explicitlyFinishedSessionRejectsAppendAndStillAllowsCorrectionAndDeletion() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    let value = Self.set(a, note: "old")
    _ = try a.runner.run(AppendSet(value)); a.sync()
    _ = try a.runner.run(FinishSession(id: Self.sessionID)); a.sync()
    let append = try a.runner.run(AppendSet(Self.set(a)))
    #expect(append.refusal != nil)
    var old = try #require(try a.drawn(TrainingSet.self).first)
    old.weightKg = 82.125; old.reps = 6; old.note = "new"
    _ = try a.runner.run(CorrectSet(old)); a.sync()
    let corrected = try #require(try a.drawn(TrainingSet.self).first)
    #expect(corrected.weightKg == 82.13 && corrected.reps == 6 && corrected.note == "new")
    #expect(corrected.setNumber == 1 && corrected.completedAt == value.completedAt)
    let delete = try #require(try a.runner.run(DeleteSet(corrected.id)).receipt)
    #expect(delete.releaseAt == a.clock.nowMs() + Constants.holdMs)
    #expect(try a.drawn(TrainingSet.self).isEmpty)
    #expect(try a.runner.cancelHeld(delete.gestureId))
    #expect(try a.drawn(TrainingSet.self) == [corrected])
    _ = try a.runner.run(DeleteSet(corrected.id)); a.advance(ms: Constants.holdMs); a.sync()
    #expect(try a.stored(TrainingSet.self).isEmpty)
  }

  @Test func correctionOfferAcceptsAdmissionSerialAndRejectsConcurrentEditableChanges() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    let appended = Self.set(a)
    _ = try a.runner.run(AppendSet(appended))
    let original = try #require(try a.drawn(TrainingSet.self).first)
    #expect(original.setNumber == nil)
    a.sync()
    var offered = original; offered.weightKg = 62.5
    #expect(try a.runner.run(CorrectSet(offered, original: original)).receipt != nil)
    let corrected = try #require(try a.drawn(TrainingSet.self).first)
    #expect(corrected.weightKg == 62.5 && corrected.setNumber == 1 && corrected.completedAt == original.completedAt)
    var concurrent = corrected; concurrent.note = "Another correction"
    _ = try a.runner.run(CorrectSet(concurrent))
    var stale = corrected; stale.reps = 8
    #expect(try a.runner.run(CorrectSet(stale, original: corrected)).refusal == .stale(original.id.ref, .predicted))
    #expect(try a.drawn(TrainingSet.self).first == concurrent)
    let changedIdentity = TrainingSet(id: corrected.id, sessionId: ID("different-session"), exerciseId: corrected.exerciseId,
                                     weightKg: 62.5, reps: 5, completedAt: corrected.completedAt, setNumber: corrected.setNumber)
    #expect(try a.runner.run(CorrectSet(changedIdentity, original: corrected)).refusal != nil)
    #expect(try a.drawn(TrainingSet.self).first == concurrent)
  }

  @Test func discardIsHeldUndoRestoresItsSetsAndReleaseCascadesTheirDeath() throws {
    let a = Self.phone(), b = a.device(); try Self.exercise(a); _ = try Self.start(a)
    let value = Self.set(a); _ = try a.runner.run(AppendSet(value)); a.sync()
    #expect(try a.runner.run(DiscardSession(Self.sessionID)).refusal != nil)
    _ = try a.runner.run(FinishSession(id: Self.sessionID)); a.sync()
    let before = try a.drawn(Session.self), beforeSets = try a.drawn(TrainingSet.self)
    let removal = try #require(try a.runner.run(DiscardSession(Self.sessionID)).receipt)
    #expect(removal.releaseAt == a.clock.nowMs() + Constants.holdMs)
    #expect(try a.drawn(Session.self).isEmpty)
    #expect(try a.runner.cancelHeld(removal.gestureId))
    #expect(try a.drawn(Session.self) == before && a.drawn(TrainingSet.self) == beforeSets)
    let again = try #require(try a.runner.run(DiscardSession(Self.sessionID)).receipt)
    a.sync(); #expect(try b.drawn(Session.self) == before)
    a.advance(ms: Constants.holdMs); a.sync()
    #expect(try a.drawn(Session.self).isEmpty && b.drawn(Session.self).isEmpty)
    #expect(try a.drawn(TrainingSet.self).isEmpty && b.drawn(TrainingSet.self).isEmpty)
    #expect(try a.runner.cancelHeld(again.gestureId) == false)
  }

  @Test func discardingAnOpenWorkoutFinishesAndRemovesItAsOneAct() throws {
    let a = Self.phone(holdRemovals: false), b = a.device()
    try Self.exercise(a)
    _ = try Self.start(a)
    _ = try a.runner.run(AppendSet(Self.set(a)))
    a.sync()

    a.failNextCommit()
    #expect(throws: (any Error).self) { try a.runner.runAct(DiscardOpenSession(Self.sessionID)) }
    #expect(try a.drawn(Session.self).map(\.isOpen) == [true] && a.drawn(TrainingSet.self).map(\.weightKg) == [80])

    _ = try a.runner.run(AppendSet(Self.set(a, weight: 85)))
    guard case .committed = try a.runner.runAct(DiscardOpenSession(Self.sessionID)) else { Issue.record("the open workout was not discarded"); return }
    #expect(try a.drawn(Session.self).isEmpty)
    #expect(try b.drawn(Session.self).map(\.isOpen) == [true])

    a.sync()
    #expect(try a.drawn(TrainingSet.self).isEmpty && b.drawn(Session.self).isEmpty && b.drawn(TrainingSet.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).isEmpty)
    guard case .unchanged = try a.runner.runAct(DiscardOpenSession(Self.sessionID)) else { Issue.record("a discarded workout is already as asked"); return }
  }

  @Test func aWorkoutStartedAndDiscardedOfflineLeavesTheAccountNothingToRefuse() throws {
    let a = Self.phone(holdRemovals: false), b = a.device()
    try Self.exercise(a)
    _ = try Self.start(a)
    _ = try a.runner.run(AppendSet(Self.set(a)))
    a.advance(ms: 60_000)
    guard case .committed = try a.runner.runAct(DiscardOpenSession(Self.sessionID)) else { Issue.record("the open workout was not discarded"); return }
    let next = try Self.start(a, id: ID("session2"))

    a.sync()
    #expect(try a.notices(GymRefusal.self).isEmpty)
    #expect(try a.drawn(Session.self).map(\.id) == [next])
    #expect(try b.drawn(Session.self).map(\.id) == [next])
    #expect(try b.drawn(TrainingSet.self).isEmpty)
  }

  @Test func anOpenWorkoutFinishedOnAnotherDeviceIsStillDiscarded() throws {
    let a = Self.phone(holdRemovals: false), b = a.device()
    try Self.exercise(a)
    _ = try Self.start(a)
    _ = try a.runner.run(AppendSet(Self.set(a)))
    a.sync()

    _ = try a.runner.run(FinishSession(id: Self.sessionID))
    a.advance(ms: 60_000)
    #expect(try b.drawn(Session.self).map(\.isOpen) == [true])
    guard case .committed = try b.runner.runAct(DiscardOpenSession(Self.sessionID)) else { Issue.record("the workout open here was not discarded"); return }
    a.sync()
    #expect(try a.drawn(Session.self).isEmpty && b.drawn(Session.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).isEmpty && b.notices(GymRefusal.self).isEmpty)

    _ = try Self.start(a, id: ID("session2"))
    _ = try a.runner.run(FinishSession(id: ID("session2")))
    a.sync()
    guard case .committed = try b.runner.runAct(DiscardOpenSession(ID("session2"))) else { Issue.record("the finished workout was not discarded"); return }
    a.sync()
    #expect(try a.drawn(Session.self).isEmpty && b.drawn(Session.self).isEmpty)
    #expect(try b.notices(GymRefusal.self).isEmpty)
  }

  @Test func anOpenWorkoutDiscardedOnTwoDevicesIsGoneOnBoth() throws {
    let a = Self.phone(holdRemovals: false), b = a.device()
    try Self.exercise(a)
    _ = try Self.start(a)
    a.sync()

    guard case .committed = try a.runner.runAct(DiscardOpenSession(Self.sessionID)),
          case .committed = try b.runner.runAct(DiscardOpenSession(Self.sessionID)) else { Issue.record("each device discards the workout it shows open"); return }
    a.sync()
    #expect(try a.drawn(Session.self).isEmpty && b.drawn(Session.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).isEmpty)
    #expect(try b.notices(GymRefusal.self).map(\.refusal) == [GymRefusal(Refused(.unknownRecord, subject: Self.sessionID.ref, path: .notice))])
    let log = try b.runner.read(Session.scope) { try TrainingLog($0) }
    #expect(try b.notices(GymRefusal.self).map { PhoneFinishes().answers($0, in: log) } == [true])

    // The same refusal on a phone that still draws the workout is news there.
    let held = TrainingLog(sessions: [Session(id: Self.sessionID, startedAt: Instant(ms: Self.now))], sets: [], moment: log.moment, catalogue: log.catalogue)
    #expect(try b.notices(GymRefusal.self).map { PhoneFinishes().answers($0, in: held) } == [false])
  }

  // The refusals of a finish and of a discard's finish read the same. What this phone drew while the finish waited tells them
  // apart: a workout it finished is news, one it discarded is not, nor one it discarded after finishing it.
  @Test func aRefusedFinishIsNewsOnlyWhereTheWorkoutWasFinishedAndNotDiscarded() throws {
    let a = Self.phone(holdRemovals: false), b = a.device()
    try Self.exercise(a)
    var finishes = PhoneFinishes()
    let told = {
      let read = try b.runner.read(Session.scope) { (try TrainingLog($0), try $0.queuedFinishes(), try $0.removedFinishes(among: $0.queuedFinishes())) }
      let notices = try b.notices(GymRefusal.self)
      finishes.follow(read.0, queued: read.1, removed: read.2, notices: notices)
      return notices.filter { !$0.notice.isDismissed && !finishes.answers($0, in: read.0) }.compactMap(\.subject?.id.description)
    }
    let workoutOnBoth = { (id: String) throws -> ID<Session> in
      let id = try Self.start(a, id: ID(RecordID(id)))
      a.sync()
      return id
    }

    let finished = try workoutOnBoth("finished-here")
    _ = try b.runner.run(FinishSession(id: finished))
    #expect(try told() == [] && finishes.workouts == [finished])
    _ = try a.runner.runAct(DiscardOpenSession(finished))
    a.sync()
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished])

    let discarded = try workoutOnBoth("discarded-here")
    _ = try b.runner.runAct(DiscardOpenSession(discarded))
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished])
    _ = try a.runner.runAct(DiscardOpenSession(discarded))
    a.sync()
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished])

    let both = try workoutOnBoth("finished-then-discarded")
    _ = try b.runner.run(FinishSession(id: both))
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished, both])
    _ = try b.runner.run(DiscardSession(both))
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished])
    _ = try a.runner.runAct(DiscardOpenSession(both))
    a.sync()
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished])

    let taken = try workoutOnBoth("finish-taken")
    _ = try b.runner.run(FinishSession(id: taken))
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished, taken])
    a.sync()
    #expect(try told() == ["finished-here"] && finishes.workouts == [finished])
  }

  @Test func importReceiptDistinguishesAnOmittedAndAnEmptyNoteDespiteIdenticalPrediction() throws {
    let a = Self.phone(); try Self.exercise(a)
    let id = a.runner.mint(TrainingSet.self)
    let omitted = ImportedSet(id: id, exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now - 500))
    let action = ImportSession(id: Self.sessionID, startedAt: Instant(ms: Self.now - 1000), finishedAt: Instant(ms: Self.now), sets: [omitted])
    _ = try a.runner.run(action); a.sync()
    #expect(try a.drawn(TrainingSet.self).first?.setNumber == 1)
    _ = try a.runner.run(action); a.sync()
    #expect(try a.notices(GymRefusal.self).isEmpty)
    let explicit = ImportedSet(id: id, exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now - 500), note: "")
    _ = try a.runner.run(ImportSession(id: Self.sessionID, startedAt: Instant(ms: Self.now - 1000), finishedAt: Instant(ms: Self.now), sets: [explicit])); a.sync()
    let notices = try a.notices(GymRefusal.self)
    #expect(notices.count == 1)
    #expect(notices.first?.refusal == GymRefusal(Refused(Gym.Codes.payloadConflict, subject: Self.sessionID.ref, path: .notice)))
    #expect(try a.drawn(Session.self).count == 1 && a.drawn(TrainingSet.self).count == 1)
  }

  @Test func importReceiptReplaysAfterSetDeletionAndClockRollback() throws {
    let a = Self.phone(); try Self.exercise(a)
    let set = ImportedSet(id: ID("set00001"), exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now - 500))
    let action = ImportSession(id: Self.sessionID, startedAt: Instant(ms: Self.now - 1000), finishedAt: Instant(ms: Self.now), sets: [set])
    #expect(try a.runner.run(action).receipt != nil); a.sync()
    let before = try a.drawn(Session.self)
    _ = try a.runner.run(DeleteSet(set.id)); a.advance(ms: Constants.holdMs); a.sync()
    #expect(try a.drawn(TrainingSet.self).isEmpty)
    a.clock.jump(ms: -Constants.holdMs - 1000)
    #expect(try a.runner.run(action).receipt != nil); a.sync()
    #expect(try a.drawn(Session.self) == before && a.drawn(TrainingSet.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).isEmpty)
  }

  @Test func correctionReceiptReplaysAfterSetDeletionAndClockRollback() throws {
    let a = Self.phone(); try Self.exercise(a)
    let set = ImportedSet(id: ID("set00001"), exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now - 500))
    let start = Instant(ms: Self.now - 1000), finish = Instant(ms: Self.now)
    _ = try a.runner.run(ImportSession(id: Self.sessionID, startedAt: start, finishedAt: finish, sets: [set])); a.sync()
    let corrected = CorrectedSet(id: set.id, exerciseId: set.exerciseId, setNumber: 1, weightKg: 90, reps: 6, completedAt: set.completedAt)
    let action = CorrectSession(id: Self.sessionID, requestId: "request1", startedAt: start, finishedAt: finish, routineName: "Corrected", sets: [corrected])
    #expect(try a.runner.run(action).receipt != nil); a.sync()
    let before = try a.drawn(Session.self)
    _ = try a.runner.run(DeleteSet(set.id)); a.advance(ms: Constants.holdMs); a.sync()
    #expect(try a.drawn(TrainingSet.self).isEmpty)
    a.clock.jump(ms: -Constants.holdMs - 1000)
    #expect(try a.runner.run(action).receipt != nil); a.sync()
    #expect(try a.drawn(Session.self) == before && a.drawn(TrainingSet.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).isEmpty)
  }

  @Test func completedSessionCorrectionPreservesOmittedDetailsReplacesSerialAndDropsMissingSets() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    let one = Self.set(a, note: "kept"), two = Self.set(a)
    _ = try a.runner.run(AppendSet(one)); _ = try a.runner.run(AppendSet(two)); a.sync()
    _ = try a.runner.run(FinishSession(id: Self.sessionID)); a.sync()
    let kept = CorrectedSet(id: one.id, exerciseId: Self.exerciseID, setNumber: 7, weightKg: 82, reps: 6, completedAt: one.completedAt)
    _ = try a.runner.run(CorrectSession(id: Self.sessionID, requestId: "request1", startedAt: Instant(ms: Self.now), finishedAt: Instant(ms: Self.now), routineName: "Corrected", sets: [kept])); a.sync()
    let set = try #require(try a.drawn(TrainingSet.self).first)
    #expect(try a.drawn(TrainingSet.self).count == 1)
    #expect(set.id == one.id && set.setNumber == 7 && set.note == "kept")
    #expect(set.weightKg == 82 && set.reps == 6)
    #expect(try a.drawn(Session.self).first?.name == "Corrected")
    let cleared = CorrectedSet(id: one.id, exerciseId: Self.exerciseID, setNumber: 7, weightKg: 82, reps: 6, completedAt: one.completedAt, note: "")
    _ = try a.runner.run(CorrectSession(id: Self.sessionID, requestId: "request2", startedAt: Instant(ms: Self.now), finishedAt: Instant(ms: Self.now), routineName: nil, sets: [cleared])); a.sync()
    #expect(try a.drawn(TrainingSet.self).first?.note == "")
  }

  @Test(arguments: [false, true])
  func correctionRemovalPredictionPreservesBornAndAcceptsOrRollsBack(refused: Bool) throws {
    let a = Self.phone(); try Self.exercise(a)
    let start = Instant(ms: Self.now - 60_000), finish = Instant(ms: Self.now)
    let one = ImportedSet(id: ID("set00001"), exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now - 1000))
    let two = ImportedSet(id: ID("set00002"), exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now - 500))
    #expect(try a.runner.run(ImportSession(id: Self.sessionID, startedAt: start, finishedAt: finish, sets: [one, two])).receipt != nil)
    a.sync()
    let before = try #require(try a.runner.read(Session.scope) { try $0.repository(TrainingSet.self).record(two.id, in: .drawn) })
    let kept = CorrectedSet(id: one.id, exerciseId: Self.exerciseID, setNumber: 1, weightKg: 80, reps: 5, completedAt: one.completedAt)
    #expect(try a.runner.run(CorrectSession(id: Self.sessionID, requestId: "request1", startedAt: start, finishedAt: finish, routineName: nil, sets: [kept])).receipt != nil)
    let pending = try #require(try a.runner.read(Session.scope) { try $0.repository(TrainingSet.self).record(two.id, in: .drawn) })
    #expect(!pending.isVisible && pending.life?.isAlive == false)
    #expect(try #require(pending.life).stamp > #require(before.life).stamp)
    #expect(pending.born == before.born)
    #expect(try a.drawn(TrainingSet.self).map(\.id) == [one.id])
    if refused { a.server.refuse(code: .invalid) }
    a.sync()
    if refused {
      #expect(try a.runner.read(Session.scope) { try $0.repository(TrainingSet.self).record(two.id, in: .drawn) } == before)
      #expect(Set(try a.drawn(TrainingSet.self).map(\.id)) == [one.id, two.id])
      #expect(try a.notices(GymRefusal.self).map(\.refusal) == [GymRefusal(Refused(.invalid, subject: Self.sessionID.ref, path: .notice))])
    } else {
      #expect(try a.runner.read(Session.scope) { try $0.repository(TrainingSet.self).record(two.id, in: .drawn) } == nil)
      #expect(try a.drawn(TrainingSet.self).map(\.id) == [one.id])
      #expect(try a.notices(GymRefusal.self).isEmpty)
    }
  }

  @Test func correctingAHeldDeletedSetRefusesAndUndoKeepsTheUnchangedSet() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    let value = Self.set(a); _ = try a.runner.run(AppendSet(value)); a.sync()
    var editing = try #require(try a.drawn(TrainingSet.self).first)
    let removal = try #require(try a.runner.run(DeleteSet(editing.id)).receipt)
    editing.weightKg = 90
    #expect(try a.runner.run(CorrectSet(editing)).refusal == .gone(editing.id.ref, .predicted))
    #expect(try a.runner.cancelHeld(removal.gestureId))
    #expect(try a.drawn(TrainingSet.self).first?.weightKg == 80)
  }

  @Test func aFinishAfterTheClockStepsBackLandsAtTheLastSetAndTheLogKeepsIt() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    a.clock.jump(ms: 60_000)
    let last = Self.set(a); _ = try a.runner.run(AppendSet(last)); a.sync()
    a.clock.jump(ms: -120_000)
    #expect(try a.runner.run(FinishSession(id: Self.sessionID, finishedAt: Instant(ms: a.clock.nowMs()))).refusal
      == .badInstant(Refused(Gym.Codes.badInstant, subject: Self.sessionID.ref, path: .predicted)))
    #expect(try a.runner.run(FinishSession(id: Self.sessionID)).receipt != nil)
    a.sync()
    #expect(try a.notices(GymRefusal.self).isEmpty)
    #expect(try a.stored(Session.self).map(\.finishedAt) == [last.completedAt])
  }

  @Test func finishingAHeldDiscardedStaleSessionRefusesAndUndoKeepsTheSession() throws {
    let a = Self.phone(); _ = try Self.start(a); a.sync()
    a.advance(ms: SessionRules.staleAfterMs)
    let removal = try #require(try a.runner.run(DiscardSession(Self.sessionID)).receipt)
    #expect(try a.runner.run(FinishSession(id: Self.sessionID)).refusal == .gone(Self.sessionID.ref, .predicted))
    #expect(try a.runner.cancelHeld(removal.gestureId))
    #expect(try a.stored(Session.self).first?.finishedAt == nil)
  }

  @Test func correctingSessionWithAHeldDeletedSetRetainsUndoAndDefersToServer() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a)
    let value = Self.set(a); _ = try a.runner.run(AppendSet(value)); a.sync()
    _ = try a.runner.run(FinishSession(id: Self.sessionID)); a.sync()
    let prior = try #require(try a.drawn(TrainingSet.self).first)
    let removal = try #require(try a.runner.run(DeleteSet(prior.id)).receipt)
    let kept = CorrectedSet(id: prior.id, exerciseId: prior.exerciseId, setNumber: try #require(prior.setNumber), weightKg: 90, reps: 5, completedAt: prior.completedAt)
    let result = try a.runner.run(CorrectSession(id: Self.sessionID, requestId: "request1", startedAt: Instant(ms: Self.now), finishedAt: Instant(ms: Self.now), routineName: nil, sets: [kept]))
    #expect(result.receipt != nil)
    #expect(try a.drawn(TrainingSet.self).isEmpty)
    #expect(try a.runner.cancelHeld(removal.gestureId))
    a.sync()
    var corrected = prior; corrected.weightKg = 90
    #expect(try a.drawn(TrainingSet.self) == [corrected])
    #expect(try a.notices(GymRefusal.self).isEmpty)
  }

  @Test func failedImportCommitLeavesNoSessionOrSetsAndTheRetryStoresAll() throws {
    let a = Self.phone(); try Self.exercise(a)
    let one = a.runner.mint(TrainingSet.self), two = a.runner.mint(TrainingSet.self)
    let sets = [one, two].map { ImportedSet(id: $0, exerciseId: Self.exerciseID, weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now)) }
    let action = ImportSession(id: Self.sessionID, startedAt: Instant(ms: Self.now), finishedAt: Instant(ms: Self.now), sets: sets)
    a.failNextCommit()
    #expect(throws: (any Error).self) { try a.runner.run(action) }
    #expect(try a.drawn(Session.self).isEmpty && a.drawn(TrainingSet.self).isEmpty)
    #expect(try committed(a.runner.run(action)) == Self.sessionID); a.sync()
    #expect(try a.drawn(Session.self).map(\.id) == [Self.sessionID])
    #expect(Set(try a.drawn(TrainingSet.self).map(\.id)) == [one, two])
    #expect(Set(try a.drawn(TrainingSet.self).compactMap(\.setNumber)) == [1, 2])
  }

  @Test func failedCommandCommitLeavesNoPredictionAndCanRetryTheSameIdentity() throws {
    let a = Self.phone(); a.failNextCommit()
    #expect(throws: (any Error).self) { try a.runner.run(StartSession(id: Self.sessionID)) }
    #expect(try a.drawn(Session.self).isEmpty && a.stored(Session.self).isEmpty)
    #expect(try Self.start(a) == Self.sessionID); a.sync()
    #expect(try a.drawn(Session.self).map(\.id) == [Self.sessionID])
  }

  @Test func failedSetCommitKeepsPriorSessionAndNoHalfWrittenSet() throws {
    let a = Self.phone(); try Self.exercise(a); _ = try Self.start(a); a.sync()
    let value = Self.set(a); a.failNextCommit()
    #expect(throws: (any Error).self) { try a.runner.run(AppendSet(value)) }
    #expect(try a.drawn(TrainingSet.self).isEmpty)
    #expect(try a.drawn(Session.self).map(\.id) == [Self.sessionID])
    _ = try a.runner.run(AppendSet(value)); a.sync()
    #expect(try a.drawn(TrainingSet.self).map(\.id) == [value.id])
  }

  @Test func aRefusedStartRetractsItsPendingPredictionAndRetainsItsNotice() throws {
    let a = Self.phone(); a.server.refuse(code: .invalid)
    _ = try Self.start(a)
    #expect(try a.drawn(Session.self).count == 1)
    a.sync()
    #expect(try a.drawn(Session.self).isEmpty && a.stored(Session.self).isEmpty)
    #expect(try a.notices(GymRefusal.self).count == 1)
  }

  @Test func entitiesAgreeWithRegistryAndSerialNeverEntersClientWrites() throws {
    let sample = TrainingSet(id: ID(RecordID("set00001")), sessionId: Self.sessionID, exerciseId: Self.exerciseID,
                             weightKg: 80, reps: 5, completedAt: Instant(ms: Self.now), setNumber: 9)
    try RegistryCheck.entity(TrainingSet.self, sample: sample, book: GymRules.book, registry: SyncSchema.registry)
    #expect(sample.fields["setNumber"] == nil)
    try RegistryCheck.entity(Session.self, registry: SyncSchema.registry)
    try RegistryCheck.command(StartSessionCommand.self, book: GymRules.book, registry: SyncSchema.registry)
    try RegistryCheck.command(FinishSessionCommand.self, book: GymRules.book, registry: SyncSchema.registry)
    try RegistryCheck.command(ImportSessionCommand.self, book: GymRules.book, registry: SyncSchema.registry)
    try RegistryCheck.command(CorrectSessionCommand.self, book: GymRules.book, registry: SyncSchema.registry)
  }

  @Test(arguments: try Contract.vectors("gym/domain/training-actions.json"))
  func action(_ vector: Vector) throws {
    let corpus = ProductCorpus(GymRules.book), input = try vector.input.member("input")
    if let read = vector.input["read"] {
      let result = try corpus.read(vector, in: Session.scope) { reader in
        switch try read.asString() {
        case "TrainingLog":
          let log = try TrainingLog(reader), id = ID<Session>(try RecordID(json: input.member("sessionId")))
          return ["sessions": .array(log.drawnSessions.map { ["id": $0.id.json, "fields": .object(fields: $0.fields)] }),
                  "sets": .array(log.sets(session: id).map { value in
                    var fields = value.fields
                    if let number = value.setNumber { fields["setNumber"] = JSON(number) }
                    return ["id": value.id.json, "fields": .object(fields: fields)]
                  }), "open": log.open?.id.json ?? .null, "liveHint": .bool(log.liveHint),
                  "volumeKg": .of(log.volumeKg(session: id)), "topE1rm": .of(log.topE1rm(session: id))]
        case "SessionRules":
          switch try input.member("operation").asString() {
          case "drawn":
            let session = try Session(form: input.member("session"))
            let drawn = SessionRules.drawn(session, sets: try reader.repository(TrainingSet.self).all(in: .drawn), now: reader.moment.now)
            return ["id": drawn.id.json, "fields": .object(fields: drawn.fields)]
          case "crosses": return .bool(SessionRules.crosses(Instant(ms: try input.member("startedAt").asInteger()), Instant(ms: try input.member("finishedAt").asInteger()), other: try Session(form: input.member("session"))))
          case "canStartAt": return .bool(SessionRules.canStartAt(Instant(ms: try input.member("startedAt").asInteger()), now: reader.moment.now))
          case "canFinishAt": return .bool(SessionRules.canFinishAt(try Session(form: input.member("session")), sets: try reader.repository(TrainingSet.self).all(in: .stored), at: Instant(ms: try input.member("finishedAt").asInteger())))
          case let operation: throw ContractError("unclaimed session rule \(operation)")
          }
        case "SetRules": return .of(SetRules.nextNumber(try reader.repository(TrainingSet.self).all(in: .stored), sessionId: ID(try RecordID(json: input.member("sessionId"))), exerciseId: ID(try RecordID(json: input.member("exerciseId")))))
        case let name: throw ContractError("unclaimed training read \(name)")
        }
      }
      #expect(result == vector.expect, "\(vector)\n  got    \(result.jcsText)\n  expect \(vector.expect.jcsText)")
      return
    }
    let result: JSON
    let name = try vector.input.member("action").asString()
    let recorded = name.hasSuffix(".recorded")
    switch recorded ? String(name.dropLast(".recorded".count)) : name {
    case "StartSession":
      result = try corpus.decision(of: StartSession(id: ID(try RecordID(json: input.member("id"))), routineId: try input["routineId"].map { ID(try RecordID(json: $0)) }, startedAt: try input["startedAt"].map { Instant(ms: try $0.asInteger()) }), vector, result: \.json, refusal: \.form)
    case "FinishSession":
      result = try corpus.decision(of: FinishSession(id: ID(try RecordID(json: input.member("id"))), finishedAt: try input["finishedAt"].map { Instant(ms: try $0.asInteger()) }), vector, result: { _ in .null }, refusal: \.form)
    case "AppendSet": result = try Self.door(AppendSet(Self.trainingSet(try input.member("set"))), recorded, vector, corpus, result: \.json)
    case "CorrectSet": result = try Self.door(CorrectSet(Self.trainingSet(try input.member("set"))), recorded, vector, corpus, result: { _ in .null })
    case "DiscardSession": result = try corpus.decision(of: DiscardSession(ID(try RecordID(json: input.member("id")))), vector, result: { _ in .null }, refusal: \.form)
    case "DeleteSet": result = try corpus.decision(of: DeleteSet(ID(try RecordID(json: input.member("id")))), vector, result: { _ in .null }, refusal: \.form)
    case "ImportSession":
      let sets = try input.member("sets").asArray().map { json in
        ImportedSet(id: ID(try RecordID(json: json.member("id"))), exerciseId: ID(try RecordID(json: json.member("exerciseId"))), weightKg: try json.member("weightKg").asDouble(), reps: Int(try json.member("reps").asInteger()), completedAt: Instant(ms: try json.member("completedAt").asInteger()), note: try json["note"]?.asString())
      }
      result = try Self.door(ImportSession(id: ID(try RecordID(json: input.member("id"))), startedAt: Instant(ms: try input.member("startedAt").asInteger()), finishedAt: Instant(ms: try input.member("finishedAt").asInteger()), sets: sets, routineId: try input["routineId"].map { ID(try RecordID(json: $0)) }), recorded, vector, corpus, result: \.json)
    case "CorrectSession":
      let sets = try input.member("sets").asArray().map { json in
        CorrectedSet(id: ID(try RecordID(json: json.member("id"))), exerciseId: ID(try RecordID(json: json.member("exerciseId"))), setNumber: Int(try json.member("setNumber").asInteger()), weightKg: try json.member("weightKg").asDouble(), reps: Int(try json.member("reps").asInteger()), completedAt: Instant(ms: try json.member("completedAt").asInteger()), note: try json["note"]?.asString())
      }
      result = try Self.door(CorrectSession(id: ID(try RecordID(json: input.member("sessionId"))), requestId: input.member("requestId").asString(), startedAt: Instant(ms: try input.member("startedAt").asInteger()), finishedAt: Instant(ms: try input.member("finishedAt").asInteger()), routineName: input.member("routineName").isNull ? nil : input.member("routineName").asString(), sets: sets, preserveOtherSets: input["preserveOtherSets"] == .bool(true)), recorded, vector, corpus, result: { _ in .null })
    case let action: throw ContractError("unclaimed training action \(action)")
    }
    #expect(result == vector.expect, "\(vector)\n  got    \(result.jcsText)\n  expect \(vector.expect.jcsText)")
  }

  // `<Action>.recorded` is the action's replay of facts already recorded, never held to the load floor.
  static func door<A: EntersLoads>(_ action: A, _ recorded: Bool, _ vector: Vector, _ corpus: ProductCorpus,
                                   result: (A.Result) -> JSON) throws -> JSON {
    if recorded { return try corpus.decision(of: action.recorded, vector, result: result, refusal: \.form) }
    return try corpus.decision(of: action, vector, result: result, refusal: \.form)
  }

  static func trainingSet(_ input: JSON) throws -> TrainingSet {
    let f = try input.member("fields")
    return TrainingSet(id: ID(try RecordID(json: input.member("id"))), sessionId: ID(try RecordID(json: f.member("sessionId"))), exerciseId: ID(try RecordID(json: f.member("exerciseId"))), weightKg: try f.member("weightKg").asDouble(), reps: Int(try f.member("reps").asInteger()), note: try f["note"]?.asString() ?? "", completedAt: Instant(ms: try f.member("completedAt").asInteger()), setNumber: try f["setNumber"].map { Int(try $0.asInteger()) })
  }
}

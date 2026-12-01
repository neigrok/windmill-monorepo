import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncSchema
import Testing

struct WorkoutAdoptionTests {
  @Test func finishedAnonymousWorkoutSupersedesTheWholeChainExactlyOnce() throws {
    let h = Harness(registry: SyncSchema.registry, start: Instant(ms: TrainingTests.now), account: nil)
    let session = h.runner.mint(Session.self), start = Instant(ms: TrainingTests.now - 10_000)
    _ = try h.runner.run(StartSession(id: session, startedAt: start))
    let exercise = SeedExercises.all.first!
    let set = TrainingSet(id: h.runner.mint(TrainingSet.self), sessionId: session, exerciseId: exercise.id,
      weightKg: 60, reps: 8, note: "Durable full set", completedAt: Instant(ms: start.ms + 1_000))
    _ = try h.runner.run(AppendSet(set))
    var corrected = set; corrected.weightKg = 62.5
    #expect(try h.runner.run(CorrectSet(corrected)).receipt != nil)
    _ = try h.runner.run(FinishSession(id: session, finishedAt: Instant(ms: start.ms + 2_000)))
    h.failNextCommit()
    #expect(throws: (any Error).self) { try h.runner.run(AdoptWorkout(session, mode: .prepare)) }
    #expect(try h.drawn(TrainingSet.self).first?.fields == corrected.fields)
    #expect(try h.runner.read(Gym.scope) { try SignedOutWorkout.read($0).isEmpty })
    #expect(try h.runner.read(Gym.scope) { try $0.commands().filter { $0.command.name == Gym.Commands.start }.count } == 1)
    let result = try h.runner.run(AdoptWorkout(session, mode: .prepare))
    #expect(result.receipt != nil)
    let commands = try h.runner.read(Gym.scope) { try $0.commands() }
    #expect(commands.count == 1 && commands.first?.command.name == Gym.Commands.importSession)
    let importedSets = try #require(commands.first?.command.args["sets"]).asArray()
    #expect(importedSets.first?["weightKg"] == .of(62.5))
    #expect(try h.runner.run(AdoptWorkout(session, mode: .prepare)).receipt == nil)
    let snapshot = try h.runner.read(Gym.scope) { try SignedOutWorkout.read($0) }
    #expect(snapshot.count == 1 && snapshot[0].sets[0].weightKg == 62.5)
    #expect(try SignedOutWorkout(snapshot[0].json) == snapshot[0])
    #expect(try h.drawn(TrainingSet.self).map(\.id) == [set.id])
  }

  // A copy an earlier build saved names each set's rpe, which a set no longer has; it reads as the same workout.
  @Test func aCopyAnEarlierBuildSavedReadsWithoutAFieldItsSetsNoLongerHave() throws {
    let session = Session(id: ID("saved-session"), startedAt: Instant(ms: TrainingTests.now - 10_000), finishedAt: Instant(ms: TrainingTests.now),
                          closedBy: "finish")
    let set = TrainingSet(id: ID("saved-set-1"), sessionId: session.id, exerciseId: SeedExercises.all.first!.id, weightKg: 60, reps: 8,
                          note: "Kept note", completedAt: Instant(ms: TrainingTests.now - 9_000))
    let copy = SignedOutWorkout(session: session, sets: [set])
    guard case .object(var saved) = copy.json, case .array(let rows)? = saved["sets"], case .object(var row)? = rows.first else {
      Issue.record("The copy saved no set"); return
    }
    row["rpe"] = 8; saved["sets"] = .array([.object(row)])
    #expect(try SignedOutWorkout(.object(saved)) == copy)
    #expect(try SignedOutWorkout(.object(saved)).importAction.sets.map(\.json) == [["id": "saved-set-1", "exerciseId": set.exerciseId.json,
      "weightKg": 60, "reps": 8, "completedAt": .of(set.completedAt), "note": "Kept note"]])
  }

  @Test func openAnonymousWorkoutKeepsItsStartAndDurableRecoverySnapshot() throws {
    let h = Harness(registry: SyncSchema.registry, start: Instant(ms: TrainingTests.now), account: nil)
    let id = h.runner.mint(Session.self)
    _ = try h.runner.run(StartSession(id: id))
    let set = TrainingSet(id: h.runner.mint(TrainingSet.self), sessionId: id, exerciseId: SeedExercises.all.first!.id,
      weightKg: 20, reps: 5, completedAt: Instant(ms: TrainingTests.now))
    _ = try h.runner.run(AppendSet(set))
    #expect(try h.runner.run(AdoptWorkout(id, mode: .prepare)).refusal == nil)
    let snapshot = try h.runner.read(Gym.scope) { try SignedOutWorkout.read($0) }
    #expect(snapshot.count == 1 && snapshot[0].session.isOpen)
    #expect(snapshot[0].importAction.finishedAt == set.completedAt)
    #expect(snapshot[0].sets == [set])
    #expect(try h.drawn(TrainingSet.self) == [set])
    #expect(try h.runner.run(AdoptWorkout(id, mode: .prepare)).refusal == nil)
    #expect(try h.runner.read(Gym.scope) { try SignedOutWorkout.read($0) } == snapshot)
    let start = try h.runner.read(Gym.scope) { try $0.commands().first }
    #expect(start?.command.args["joinOpenSession"] == false)
    #expect(try h.runner.run(AdoptWorkout(id, mode: .keep)).refusal != nil)
    #expect(try h.runner.read(Gym.scope) { try $0.commands().count } == 1)
  }

  // An open copy holds the proposals waiting on it for the account, which reissues them once it takes the workout; they stay
  // queued behind the copy's start, which does not join, so a refused start folds them into its notice.
  @Test func anOpenCopyHoldsTheProposalsWaitingOnItAndAFinishedOneNone() throws {
    func signedOutWorkout() throws -> Harness {
      let h = Harness(registry: SyncSchema.registry, start: Instant(ms: WorkoutPlanTests.now), account: nil)
      for (id, equipment) in [("squat001", "barbell"), ("pullup01", "bodyweight"), ("facepull", "cable")] {
        _ = try h.runner.run(CreateExercise(Exercise(id: ID(RecordID(id)), name: id, pattern: "pull", equipment: equipment, stepKg: 2.5)))
      }
      var routine = Draft(new: Routine(id: WorkoutPlanTests.routineId, name: "Upper A", entries: WorkoutPlanTests.entries))
      try #require(saved(h.runner.save(&routine, SaveRoutine.self)))
      _ = try #require(committed(h.runner.run(StartSession(id: WorkoutPlanTests.sessionId, routineId: WorkoutPlanTests.routineId))))
      return h
    }
    let h = try signedOutWorkout()
    let id = WorkoutPlanTests.sessionId
    let proposal = ID<WorkoutProposal>(RecordID("wproposal1"))
    let entries = Array(WorkoutPlanTests.entries.reversed())
    #expect(try h.runner.run(ProposeWorkout(id: proposal, sessionId: id, entries: entries, summary: "Sore shoulder")).receipt != nil)
    #expect(try h.runner.run(AdoptWorkout(id, mode: .prepare)).refusal == nil)
    let held = try #require(try h.runner.read(Gym.scope) { try SignedOutWorkout.read($0) }.first)
    #expect(held.proposals.map(\.id) == [proposal] && held.proposals[0].document == entries)
    #expect(try SignedOutWorkout(held.json) == held)
    #expect(try h.stored(WorkoutProposal.self).map(\.id) == [proposal])
    #expect(try h.notices(GymRefusal.self).isEmpty)

    let finishing = try signedOutWorkout()
    #expect(try finishing.runner.run(ProposeWorkout(id: proposal, sessionId: id, entries: entries, summary: "Sore shoulder")).receipt != nil)
    _ = try finishing.runner.run(FinishSession(id: id, finishedAt: Instant(ms: WorkoutPlanTests.now)))
    #expect(try finishing.runner.run(AdoptWorkout(id, mode: .prepare)).refusal == nil)
    #expect(try finishing.runner.read(Gym.scope) { try SignedOutWorkout.read($0) }.first?.proposals == [])
  }

  @Test func aStaleAnonymousWorkoutImportsAtItsLastSet() throws {
    let h = Harness(registry: SyncSchema.registry, start: Instant(ms: TrainingTests.now), account: nil)
    let id = h.runner.mint(Session.self), start = Instant(ms: TrainingTests.now - SessionRules.staleAfterMs - 20_000)
    _ = try h.runner.run(StartSession(id: id, startedAt: start))
    let set = TrainingSet(id: h.runner.mint(TrainingSet.self), sessionId: id, exerciseId: SeedExercises.all.first!.id,
      weightKg: 20, reps: 5, completedAt: Instant(ms: start.ms + 1_000))
    _ = try h.runner.run(AppendSet(set))
    #expect(try h.runner.run(AdoptWorkout(id, mode: .prepare)).refusal == nil)
    let command = try h.runner.read(Gym.scope) { try $0.commands().first }
    #expect(command?.command.name == Gym.Commands.importSession)
    #expect(command?.command.args["finishedAt"] == .of(set.completedAt))
  }
}

import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
import Testing

// The workouts saved for a sign-in, in gym's store under its two rules of engine §7.10 (`SignedOutWorkout.pendingWork` and
// `adoptDeviceRows`): each sign-in joins them to the account's own, and every question that can delete them counts them.
struct SavedWorkoutTests {
  static let now: Int64 = 1_800_000_000_000
  let store: Store
  let runner: ActionRunner
  let identities = Identities(random: SeededRandomSource(seed: 42))

  init() throws {
    let hooks = DeviceHooks(pendingWork: SignedOutWorkout.pendingWork, adoptRows: SignedOutWorkout.adoptDeviceRows)
    store = try Store.inMemory(registry: Gym.registry, deviceHooks: hooks)
    let engine = try SyncEngine(config: EngineConfig(appVersion: "1", surface: .ios, drivesLoops: false), store: store,
                                transport: ScriptedTransport(), tokens: InMemoryTokenStore(), forkGuard: InMemoryForkGuardStore(),
                                clock: SimClock(wallMs: Self.now).engineClock, random: SeededRandomSource(seed: 17),
                                connectivity: SwitchedConnectivity())
    runner = ActionRunner(replica: engine, registry: Gym.registry, zone: FixedZone(offsetSeconds: 0))
  }

  // One finished workout trained signed out and saved for the sign-in that follows.
  func trainSignedOut(minutesAgo: Int64) throws -> ID<Session> {
    let session = runner.mint(Session.self), start = Instant(ms: Self.now - minutesAgo * 60_000)
    _ = try runner.run(StartSession(id: session, startedAt: start))
    _ = try runner.run(AppendSet(TrainingSet(id: runner.mint(TrainingSet.self), sessionId: session, exerciseId: SeedExercises.all.first!.id,
                                             weightKg: 60, reps: 8, note: "Easy", completedAt: Instant(ms: start.ms + 1_000))))
    _ = try runner.run(FinishSession(id: session, finishedAt: Instant(ms: start.ms + 2_000)))
    _ = try runner.run(AdoptWorkout(session, mode: .prepare))
    return session
  }

  func signIn() throws {
    #expect(try store.signIn(account: "A", holdsRecords: ["gym": true], decisions: ["gym": .add], counted: [:], identities: identities).value.complete)
  }

  func saved() throws -> Set<ID<Session>> { Set(try runner.read(Gym.scope) { try SignedOutWorkout.read($0).map(\.session.id) }) }

  @Test func aSecondSignInWithAddKeepsTheWorkoutsSavedForTheFirst() throws {
    let first = try trainSignedOut(minutesAgo: 60)
    try signIn()
    #expect(try saved() == [first])
    _ = try store.signOut(choice: .keep, counted: nil, identities: identities)

    let second = try trainSignedOut(minutesAgo: 30)
    #expect(try saved() == [second])
    try signIn()

    #expect(try saved() == [first, second])
  }

  // Beside the workout's own import: the sign-in's question counts it as the row it is, and so does the sign-out's.
  @Test func aSavedWorkoutIsCountedAtTheSignInAndAtTheSignOut() throws {
    _ = try trainSignedOut(minutesAgo: 60)
    #expect(try store.signInWork(holdsRecords: ["gym": true]).value.map(\.pending) == [1])

    try signIn()
    let question = try store.signOut(choice: nil, counted: nil, identities: identities).value
    #expect(question.ready == 1 && question.pending == 1)
  }

  // A sign-in and a sign-out count the row that holds the saved workouts while it stands, so it goes with the last of them.
  @Test func theLastSavedWorkoutDiscardedLeavesNoRowForAQuestionToCount() throws {
    let sessions = try [60, 30].map { try trainSignedOut(minutesAgo: $0) }
    var counted: [[Int]] = []
    var rows: [Bool] = []
    for session in sessions {
      _ = try runner.run(DiscardSignedOutWorkout(session))
      counted.append(try store.signInWork(holdsRecords: ["gym": true]).value.map(\.pending))
      rows.append(try runner.read(Gym.scope) { try $0.device(SignedOutWorkout.key) != nil })
    }

    #expect(counted == [[1], [0]])
    #expect(rows == [true, false])
  }

  // The rule over the rows two seats of one phone hold: a workout of each, one both hold, and a row that is not the copies'.
  @Test func aSignInJoinsTheSavedWorkoutsOneByOneTheAccountsStandingWhereBothHoldOne() {
    let account: JSON.Object = ["rack:adoption": ["earlier1": ["sets": 1], "shared01": ["sets": 2]], "rack:activity": "the account's"]
    let signedOut: JSON.Object = ["rack:adoption": ["shared01": ["sets": 9], "later001": ["sets": 3]], "rack:activity": "signed out",
                                  "rack:other": "signed out"]
    let joined: JSON.Object = ["rack:adoption": ["earlier1": ["sets": 1], "shared01": ["sets": 2], "later001": ["sets": 3]],
                               "rack:activity": "the account's", "rack:other": "signed out"]

    #expect(SignedOutWorkout.adoptDeviceRows("gym", signedOut, account) == joined)
    #expect(SignedOutWorkout.adoptDeviceRows("gym", signedOut, [:]) == signedOut)
    #expect(SignedOutWorkout.adoptDeviceRows("gym", [:], account) == account)
    #expect(SignedOutWorkout.adoptDeviceRows("roadmap", signedOut, account) == nil)
  }
}

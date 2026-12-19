import Foundation
import Testing
import DomainKit
import DomainKitTesting
import GymDomain
import SyncSchema
import SyncCore
import SyncEngine
import SyncModelServer
import SyncStore
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct RenameMovementTests {
  func fixture(account: String? = nil) -> (Harness, GymModel) {
    let harness = Harness(holdRemovals: false, registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: account,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    return (harness, GymModel(runner: harness.runner, aiServices: .answered(on: [])))
  }

  @Test func nameRefusalsNoChangeAndCounterMatchAndroidCodePoints() {
    #expect(NameField.movement.problem(" \n\t ") == "Name it to save it.")
    #expect(NameField.movement.problem(String(repeating: "a", count: 61)) == "Use 60 characters or fewer.")
    #expect(NameField.movement.problem("  Row \n") == nil)
    #expect(!NameField.movement.changed(from: "Row", to: " Row \n"))
    #expect(NameField.movement.changed(from: "Row", to: "Renamed row"))
    #expect(NameField.movement.counter(String(repeating: "a", count: 47)) == nil)
    #expect(NameField.movement.counter(String(repeating: "a", count: 48)) == "48/60")
    let scalars = String(repeating: "😀", count: 61)
    #expect(NameField.movement.capped(scalars) == String(repeating: "😀", count: 60))
    #expect(NameField.movement.counter(NameField.movement.capped(scalars)) == "60/60")
  }

  // A name counts as the domain stores it, composed: 31 decomposed é are 62 code points as typed and 31 as saved, so the
  // field keeps all of them, shows no counter and saves them; 61 stop at the 60th, whole.
  @Test func aDecomposedNameCountsAsItComposes() throws {
    let scalars = { (text: String) in text.unicodeScalars.map(\.value) }
    let decomposed = String(repeating: "e\u{301}", count: 31)
    #expect(NameField.movement.problem(decomposed) == nil && NameField.movement.counter(decomposed) == nil)
    #expect(scalars(NameField.movement.capped(decomposed)) == scalars(decomposed))
    #expect(scalars(NameField.movement.trimmed(" e\u{301} ")) == [0xE9])
    let long = String(repeating: "e\u{301}", count: 61)
    #expect(NameField.movement.problem(long) == "Use 60 characters or fewer.")
    #expect(scalars(NameField.movement.capped(long)) == scalars(String(repeating: "e\u{301}", count: 60)))
    #expect(NameField.movement.counter(NameField.movement.capped(long)) == "60/60")
    let (_, gym) = fixture()
    let exercise = Exercise(id: gym.runner.mint(Exercise.self), name: "Original", pattern: "isolation", equipment: .machine, stepKg: 5)
    gym.run(CreateExercise(exercise))
    #expect(gym.renameMovement(exercise, to: String(repeating: "e\u{301}", count: 40)))
    #expect(try scalars(#require(gym.catalogue.find(exercise.id)).name) == Array(repeating: 0xE9, count: 40))
  }

  // A paste of 100 000 scalars caps as quickly as a typed name. 50 000 spaces the rule trims, then words, keep the spaces
  // and fifteen words with the space after them, since the next letter would make 61; 50 000 decomposed é keep 60 of
  // them, whole; one letter under 99 999 acute accents composes with the first and keeps 60.
  @Test func aHugePasteCapsAtTheRuleQuickly() {
    let scalars = { (text: String) in text.unicodeScalars.map(\.value) }
    let spaces = String(repeating: " ", count: 50_000)
    var capped: [String] = []
    let elapsed = ContinuousClock().measure {
      capped = [spaces + String(repeating: "Row ", count: 12_500), String(repeating: "e\u{301}", count: 50_000),
                "a" + String(repeating: "\u{301}", count: 99_999)].map(NameField.movement.capped)
    }
    #expect(capped.map(scalars) == [scalars(spaces + String(repeating: "Row ", count: 15)),
                                    scalars(String(repeating: "e\u{301}", count: 60)),
                                    scalars("a" + String(repeating: "\u{301}", count: 60))])
    #expect(capped.map(NameField.movement.counter) == ["59/60", "60/60", "60/60"])
    #expect(elapsed < .seconds(2))
  }

  // A name can measure less as it grows: L with a macron is two characters until a dot below composes all three into Ḹ.
  // The cap stops at the first scalar past the rule, the macron here, though the dot below would bring the name back to 60.
  @Test func aNameStopsAtTheFirstScalarPastTheRule() {
    let scalars = { (text: String) in text.unicodeScalars.map(\.value) }
    let name = String(repeating: "a", count: 59) + "L\u{304}\u{323}b"
    #expect((59...63).map { NameField.movement.rule.measure(String(String.UnicodeScalarView(name.unicodeScalars.prefix($0)))) }
            == [59, 60, 61, 60, 61])
    #expect(scalars(NameField.movement.capped(name)) == scalars(String(repeating: "a", count: 59) + "L"))
  }

  // The field trims as the save does: composed first, then ECMAScript whitespace, so U+FEFF and NBSP go and U+0085 stays.
  @Test func theFieldTrimsAsTheMovementNameSaves() throws {
    let scalars = { (text: String) in text.unicodeScalars.map(\.value) }
    let typed = ["\u{FEFF}Row\u{FEFF}", "\u{A0}Row\u{A0}", "\u{85}Row\u{85}", " e\u{301}\u{A0}", "\u{FEFF}\u{A0} \u{FEFF}", "\u{85}"]
    #expect(typed.map { scalars(NameField.movement.trimmed($0)) } == [
      scalars("Row"), scalars("Row"), scalars("\u{85}Row\u{85}"), [0xE9], [], [0x85],
    ])
    for text in typed where NameField.movement.problem(text) == nil {
      #expect(try scalars(ExerciseRules.name.apply(text, at: "name")) == scalars(NameField.movement.trimmed(text)))
    }
    #expect(typed.map(NameField.movement.problem) == [nil, nil, nil, nil, "Name it to save it.", nil])
    #expect(throws: Violation.self) { _ = try ExerciseRules.name.apply("\u{FEFF}\u{A0} \u{FEFF}", at: "name") }
  }

  // A load reads by its equipment: a barbell's total, a dumbbell pair's weight per hand, one dumbbell's own weight, the
  // weight added to the body, and the external weight of anything else. Dumbbells default to two; nothing else counts.
  @Test func eachEquipmentSaysWhatItsLoadMeans() {
    let basis = [MovementEquipment("barbell"), MovementEquipment("dumbbell"), MovementEquipment("dumbbell", loadCount: 1),
                 MovementEquipment("bodyweight"), MovementEquipment("machine"), MovementEquipment("cable", loadCount: 2),
                 MovementEquipment("kettlebell"), MovementEquipment("other"), MovementEquipment(nil), MovementEquipment("sled")]
    #expect(basis.map { "\($0.title) | \($0.choice) | \($0.unit) | \($0.loadCount) | \($0.each ? "each" : "whole")" } == [
      "Barbell | Barbell | kg total | 1 | whole", "Dumbbells | Dumbbells | kg each | 2 | each",
      "One dumbbell | Dumbbells | kg | 1 | whole", "Bodyweight | Bodyweight | kg added | 1 | whole",
      "Machine | Machine | kg | 1 | whole", "Cable | Cable | kg | 1 | whole", "Kettlebell | Kettlebell | kg | 1 | whole",
      "Other | Other | kg | 1 | whole", " |  | kg | 1 | whole", "Sled | Sled | kg | 1 | whole",
    ])
    #expect(basis.map(\.symbol) == ["figure.strengthtraining.traditional", "dumbbell.fill", "dumbbell.fill",
      "figure.strengthtraining.functional", "figure.strengthtraining.functional", "figure.strengthtraining.functional",
      "dumbbell", nil, nil, nil])
    #expect(basis.map(\.signed) == [false, false, false, true, false, false, false, true, false, false])
    #expect(basis.map(\.help) == [
      "Enter the total weight, including the bar.", "Enter the weight of one dumbbell. Volume counts both.",
      "Enter the dumbbell’s weight. Volume counts one dumbbell.",
      "Enter the added weight, or a negative number for help from a band. 0 means bodyweight only. Volume counts only the added weight.",
      "Enter the external weight you lift.", "Enter the external weight you lift.", "Enter the external weight you lift.",
      "Enter the external weight you lift.", "Enter the external weight you lift.", "Enter the external weight you lift.",
    ])
    #expect(MovementEquipment.choices == ["barbell", "dumbbell", "machine", "cable", "kettlebell", "bodyweight"])
  }

  @Test func anonymousCatalogueAndCustomRenamesStayOnDevice() throws {
    let (harness, gym) = fixture()
    let seed = try #require(gym.catalogue.find(ID("back-squat")))
    #expect(gym.renameMovement(seed, to: "My squat"))
    #expect(gym.catalogue.find(seed.id)?.name == "My squat")
    #expect(gym.catalogue.find(seed.id)?.aliases == ["Back Squat"])
    let custom = Exercise(id: gym.runner.mint(Exercise.self), name: "Custom squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)
    gym.run(CreateExercise(custom))
    #expect(gym.renameMovement(custom, to: " Renamed squat "))
    let renamed = try #require(gym.catalogue.find(custom.id))
    #expect(renamed.id == custom.id && renamed.name == "Renamed squat" && renamed.aliases == ["Custom squat"])
    #expect(MovementPickerOptions.matching(query: "custom squat", catalogue: gym.catalogue.exercises, selected: [], log: gym.log).matches.first?.id == custom.id)
    harness.sync(); gym.refresh()
    #expect(harness.server.rows(Gym.scope, of: nil).isEmpty)
  }

  @Test func renameKeepsRoutinePlanSetAndRecordIdentities() throws {
    let (harness, gym) = fixture()
    let exercise = Exercise(id: gym.runner.mint(Exercise.self), name: "Custom press", pattern: "press", equipment: "barbell", stepKg: 2.5)
    gym.run(CreateExercise(exercise))
    var routine = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Press day", entries: [RoutineEntry(exerciseId: exercise.id, sets: [SetTarget(reps: 8, weightKg: 60)])]))
    _ = gym.save(&routine)
    let sessionId = gym.runner.mint(Session.self)
    gym.run(StartSession(id: sessionId, routineId: routine.current.id))
    let now = try gym.runner.moment().now
    let set = TrainingSet(id: gym.runner.mint(TrainingSet.self), sessionId: sessionId, exerciseId: exercise.id, weightKg: 60, reps: 8, completedAt: now)
    gym.run(AppendSet(set)); harness.advance(ms: 1_000); gym.run(FinishSession(id: sessionId))
    let history = gym.sessions, sets = gym.sets, routines = gym.routines
    let before = try #require(gym.log).progress.movement(exercise.id)
    #expect(gym.renameMovement(exercise, to: "Renamed press"))
    #expect(gym.catalogue.find(exercise.id)?.name == "Renamed press")
    #expect(gym.sessions == history && gym.sets == sets && gym.routines == routines)
    #expect(try #require(gym.log).progress.movement(exercise.id) == before)
    #expect(gym.sessions.first?.plan?.entries.first?.exerciseId == exercise.id)
  }

  @Test func failedRenameKeepsTheSameMovementAndCanRetryWithoutAnotherIdentity() throws {
    let (harness, gym) = fixture()
    let exercise = Exercise(id: gym.runner.mint(Exercise.self), name: "Original", pattern: "isolation", equipment: "machine", stepKg: 5)
    gym.run(CreateExercise(exercise))
    harness.failNextCommit()
    #expect(!gym.renameMovement(exercise, to: "Renamed"))
    #expect(gym.error == "Gym could not save this change. Try again." && gym.catalogue.find(exercise.id) == exercise)
    #expect(gym.renameMovement(exercise, to: "Renamed"))
    #expect(gym.catalogue.exercises.filter { $0.id == exercise.id }.map(\.name) == ["Renamed"])
  }

  @Test func noChangeAndInvalidNameNeverWriteAndAccountTransitionRefuses() throws {
    let (_, gym) = fixture()
    let exercise = Exercise(id: gym.runner.mint(Exercise.self), name: "Original", pattern: "isolation", equipment: "machine", stepKg: 5)
    gym.run(CreateExercise(exercise))
    #expect(!gym.renameMovement(exercise, to: " Original \n"))
    #expect(gym.catalogue.find(exercise.id) == exercise)
    #expect(!gym.renameMovement(exercise, to: " \n") && gym.error == "Name it to save it.")
    #expect(!gym.renameMovement(exercise, to: String(repeating: "x", count: 61)) && gym.error == "Use 60 characters or fewer.")
    gym.accountChanging = true
    #expect(!gym.renameMovement(exercise, to: "Renamed") && gym.error == "Wait for the account change to finish.")
    #expect(gym.catalogue.find(exercise.id) == exercise)
  }

  @Test func alreadyGoneMovementKeepsTheRenameRefusal() {
    let (_, gym) = fixture()
    let missing = Exercise(id: ID("missing-movement"), name: "Gone", pattern: "isolation", equipment: "machine", stepKg: 5)
    #expect(!gym.renameMovement(missing, to: "Renamed"))
    #expect(gym.refusal != nil && gym.error == "This is no longer available.")
  }

  @Test func staleRenamePreservesTheLatestNameAndAlias() throws {
    let (_, gym) = fixture()
    let exercise = Exercise(id: gym.runner.mint(Exercise.self), name: "Original", pattern: "isolation", equipment: "machine", stepKg: 5)
    gym.run(CreateExercise(exercise))
    #expect(gym.renameMovement(exercise, to: "First rename"))
    #expect(!gym.renameMovement(exercise, to: "Stale rename"))
    #expect(gym.error == "That movement changed. Review its name.")
    #expect(gym.catalogue.find(exercise.id)?.name == "First rename")
    #expect(gym.catalogue.find(exercise.id)?.aliases == ["Original"])
  }

  @Test func accountRenameMakesFormerNameSearchableBeforeAndAfterSync() async throws {
    let transport = JournalModelTransport(), store = try Store.inMemory(registry: SyncSchema.registry)
    let tokens = InMemoryTokenStore()
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios), store: store,
                                transport: transport, tokens: tokens, forkGuard: InMemoryForkGuardStore(),
                                clock: .system, random: SeededRandomSource(seed: 17), connectivity: SwitchedConnectivity())
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-server", "https://gym.invalid"], bundle: .tests), engine: engine,
                             auth: NativeAuth(baseURL: URL(string: "https://gym.invalid")), runner: runner, revocations: InMemoryTokenStore())
    defer { try? engine.leave() }
    let identity = transport.identity(email: "movement-owner@example.com")
    _ = try await runtime.gymEngine.signIn(account: identity.account, token: identity.token)
    let gym = GymModel(runner: runtime.runner, aiServices: .answered(on: []), runtime: runtime)
    let seed = try #require(gym.catalogue.find(ID("back-squat")))
    #expect(gym.renameMovement(seed, to: "My squat"))
    #expect(gym.catalogue.find(seed.id)?.aliases == ["Back Squat"])
    let immediate = MovementPickerOptions.matching(query: "back squat", catalogue: gym.catalogue.exercises, selected: [], log: gym.log)
    #expect(immediate.matches.map(\.id) == [seed.id] && immediate.matches.first?.alias == "Back Squat")
    await engine.start(); await engine.flushOnLeave(); engine.foreground()
    let scope = ScopeKey(.product(account: identity.account, name: "gym")), key = RecordKey(ExerciseName.type, seed.id.record)
    #expect(transport.state.withLock { $0.server.state.rows[scope]?[key]?.lattice.fields["aliases"]?.value } == .array([.string("Back Squat")]))
    for _ in 0..<100 where gym.catalogue.find(seed.id)?.aliases.contains("Back Squat") != true {
      try await Task.sleep(for: .milliseconds(5)); gym.refresh()
    }
    let renamed = try #require(gym.catalogue.find(seed.id))
    #expect(renamed.name == "My squat" && renamed.id == seed.id && renamed.aliases.contains("Back Squat"))
    let search = MovementPickerOptions.matching(query: "back squat", catalogue: gym.catalogue.exercises, selected: [], log: gym.log)
    #expect(search.matches.map(\.id) == [seed.id] && search.matches.first?.alias == "Back Squat")
  }
}

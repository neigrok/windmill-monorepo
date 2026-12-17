import Foundation
import Testing
import DomainKit
import DomainKitTesting
import GymDomain
import SyncCore
@testable import Windmill

@Suite(.serialized) @MainActor struct SetEditorTests {
  // The decimal pad's text reads in any separator and any script's digits; a sign reads only where the basis is signed, and
  // the load stays within the load bound, 2,000 kg of zero, at the hundredth.
  @Test func aTypedLoadReadsAnySeparatorAndScriptItsSignOnlyWhereSignedAndStaysInBounds() {
    let typed = ["16", "12.5", "12,5", ".5", "5.", "102.256", "2000", "2000.004", "−12.5", "-7,5", "-0", "", " ", ".", "-", "1.2.3",
                 "1,2.3", "1e2", "12a", "2000.01", "−2000.01", "٣", "١٢٫٥", "۱۲٫۵", "12٫5", "\u{200F}−١٢٫٥", "٫", "١٢٫٥٫"]
    #expect(typed.map { LoadText.parse($0, signed: true) } == [16, 12.5, 12.5, 0.5, 5, 102.26, 2000, 2000, -12.5, -7.5, 0,
                                                              nil, nil, nil, nil, nil, nil, nil, nil, nil, nil, 3, 12.5, 12.5,
                                                              12.5, -12.5, nil, nil])
    #expect(["−12.5", "-7,5", "-0", "12,5"].map { LoadText.parse($0, signed: false) } == [nil, nil, nil, 12.5])
  }

  // The field writes a load in the locale's separator, and reads back every load it writes, in every locale's separator.
  @Test(arguments: ["de_DE", "en_US", "fr_FR", "ar_SA", "ar_EG", "fa_IR", "ps_AF", "ur_IN"])
  func theFieldReadsBackTheLoadItWritesInTheLocale(identifier: String) {
    let locale = Locale(identifier: identifier)
    #expect([LoadText.typed(12.5, locale: locale), LoadText.typed(-5, locale: locale)] == ["12" + (locale.decimalSeparator ?? ".") + "5", "−5"])
    for load in [12.5, -12.5, 0, 102.25, -500] {
      #expect(LoadText.parse(LoadText.typed(load, locale: locale), signed: true, locale: locale) == load)
    }
  }

  @Test func repsWheelRunsOneToNinetyNineAndKeepsACountOutsideIt() {
    #expect(RepsWheel.counts(around: 8) == Array(1...99))
    #expect(RepsWheel.counts(around: 120) == Array(1...99) + [120])
  }

  @Test func draftAcceptsSignedLoadsAndAClearedNoteAndRefusesEachBoundInOrder() throws {
    let workouts = WorkoutStateTests(), (_, gym) = try workouts.fixture()
    let draft = SetFixDraft(workouts.value(gym, session: workouts.finished(gym)), account: nil)
    draft.weightKg = -20.5; draft.reps = 99; draft.note = ""
    #expect(draft.problem == nil)
    #expect([draft.value.weightKg, Double(draft.value.reps)] == [-20.5, 99] && draft.value.note == "")
    draft.weightKg = .nan; #expect(draft.problem == "That is not a number yet.")
    draft.weightKg = 500.01; #expect(draft.problem == nil)
    draft.weightKg = .greatestFiniteMagnitude; #expect(draft.problem == nil)
    draft.weightKg = -500; draft.reps = 100; #expect(draft.problem == "Whole reps, 1–99.")
    draft.reps = 0; #expect(draft.problem == "Whole reps, 1–99.")
    draft.reps = 1; draft.note = String(repeating: "é", count: 2_001)
    #expect(draft.problem == "A set note runs to \(4_000.formatted(.number.locale(.app))) bytes.")
    draft.note = String(repeating: "é", count: 2_000); #expect(draft.problem == nil)
  }

  @Test func noteCounterAppearsFromThirtyTwoHundredUTF8Bytes() throws {
    let workouts = WorkoutStateTests(), (_, gym) = try workouts.fixture()
    func bytes(_ count: Int) -> String { "\(count.formatted(.number.locale(.app))) of \(4_000.formatted(.number.locale(.app))) bytes" }
    let draft = SetFixDraft(workouts.value(gym, session: workouts.finished(gym)), account: nil)
    draft.note = String(repeating: "é", count: 1_599)
    #expect(draft.noteBytes == 3_198 && draft.noteCounter == nil && draft.problem == nil)
    draft.note += "a"
    #expect(draft.noteBytes == 3_199 && draft.noteCounter == nil)
    draft.note += "a"
    #expect(draft.noteBytes == 3_200 && draft.noteCounter == bytes(3_200) && draft.problem == nil)
    draft.note = String(repeating: "😀", count: 1_000)
    #expect(draft.noteBytes == 4_000 && draft.noteCounter == bytes(4_000) && draft.problem == nil)
    draft.note += "a"
    #expect(draft.noteBytes == 4_001 && draft.noteCounter == bytes(4_001) && !draft.save(gym))
  }

  @Test func fixSetsAndClearsTheNoteOfTheSameSet() throws {
    let workouts = WorkoutStateTests(), (_, gym) = try workouts.fixture(), workout = try workouts.begin(gym)
    workout.logSet()
    let old = try #require(workout.sets.first), draft = SetFixDraft(old, account: gym.account)
    draft.note = "Private set note"
    #expect(draft.save(gym))
    let changed = try #require(workout.sets.first)
    #expect(changed.note == "Private set note")
    #expect(changed.id == old.id && changed.completedAt == old.completedAt && changed.setNumber == old.setNumber)
    draft.note = ""; #expect(draft.save(gym))
    #expect(workout.sets.first?.note == "")
  }

  @Test func failedFixRetainsDraftAndOriginalWhileRetryLeavesTargetsAlone() throws {
    let workouts = WorkoutStateTests(), (harness, gym) = try workouts.fixture()
    let plan = try workouts.routine(gym, scheme: [SetTarget(reps: 5, weightKg: 40)]), workout = try workouts.begin(gym, routine: plan)
    workout.logSet()
    let original = try #require(workout.sets.first), draft = SetFixDraft(original, account: gym.account)
    draft.weightKg = 42.5; draft.reps = 6; draft.note = "Private correction"
    harness.failNextCommit()
    #expect(!draft.save(gym) && !draft.busy && draft.failure == "The log didn’t answer — that set wasn’t changed.")
    #expect(workout.sets == [original] && draft.value.weightKg == 42.5 && draft.value.note == "Private correction")
    #expect(draft.save(gym) && draft.failure == nil && workout.sets == [draft.value])
    #expect(gym.routines.first?.entries == plan.entries && workout.session?.plan == SessionPlan(plan))
  }

  @Test func aBarbellFixBelowZeroIsRefusedNamingTheLoadItKeeps() throws {
    let workouts = WorkoutStateTests(), (_, gym) = try workouts.fixture(), workout = try workouts.begin(gym)
    workout.logSet()
    let logged = try #require(workout.sets.first), raise = SetFixDraft(logged, account: gym.account)
    raise.weightKg = 75
    #expect(raise.save(gym))
    let original = try #require(workout.sets.first), draft = SetFixDraft(original, account: gym.account)
    draft.weightKg = -5
    #expect(!draft.save(gym))
    #expect(draft.failure == "Enter 0 or more, or cancel to keep 75")
    #expect(workout.sets == [original])
  }

  @Test func fixAcceptsAdmissionSerialButRetainsDraftWhenAnotherCorrectionArrives() throws {
    let workouts = WorkoutStateTests(), (harness, gym) = try workouts.fixture(anonymous: false), workout = try workouts.begin(gym)
    workout.logSet()
    let original = try #require(workout.sets.first), draft = SetFixDraft(original, account: gym.account)
    #expect(original.setNumber == nil)
    draft.weightKg = 62.5
    harness.sync(); gym.refresh(); workout.reconcile()
    #expect(workout.sets.first?.setNumber == 1 && draft.save(gym))
    #expect(draft.original.weightKg == 62.5 && draft.original.setNumber == 1)
    var other = try #require(workout.sets.first); other.note = "Another correction"
    #expect(gym.run(CorrectSet(other))?.receipt != nil)
    draft.reps = 8
    #expect(!draft.save(gym) && draft.reps == 8 && draft.weightKg == 62.5)
    #expect(gym.refusal == .stale(original.id.ref, .predicted) && draft.failure == "This changed elsewhere. Review the latest version.")
    #expect(workout.sets == [other])
  }

  @Test func finishedCorrectionKeepsSessionAndRetriesStorageFailureThenRefusesAStaleDraft() throws {
    let logs = TrainingLogUITests(), (harness, gym) = logs.fixture()
    let value = try logs.session(gym, daysAgo: 1)
    let original = try #require(gym.sets.first { $0.sessionId == value.id }), draft = SetFixDraft(original, account: nil)
    draft.weightKg = 80; draft.reps = 8; draft.note = "Private note"
    harness.failNextCommit()
    #expect(!draft.save(gym) && draft.failure == "The log didn’t answer — that set wasn’t changed.")
    #expect(gym.sets.first { $0.id == original.id } == original)
    #expect(draft.save(gym) && draft.failure == nil)
    #expect(gym.sets.first { $0.id == original.id } == draft.value && draft.original == draft.value)
    #expect(gym.sessions.first { $0.id == value.id } == value)
    let stale = SetFixDraft(original, account: nil); stale.weightKg = 80
    #expect(!stale.save(gym) && gym.refusal == .stale(original.id.ref, .predicted))
    #expect(stale.failure == "This changed elsewhere. Review the latest version.")
  }

  @Test func fixAndDeleteRefuseAnotherAccountsLogAndWriteNothing() throws {
    let logs = TrainingLogUITests(), (_, gym) = logs.fixture()
    let value = try logs.session(gym, daysAgo: 1)
    let original = try #require(gym.sets.first { $0.sessionId == value.id }), draft = SetFixDraft(original, account: "another-account")
    draft.weightKg = 62.5
    #expect(!draft.save(gym) && draft.failure == "The workout changed. Check the current set")
    draft.failure = nil
    #expect(!draft.delete(gym) && draft.failure == "The workout changed. Check the current set")
    #expect(gym.sets.filter { $0.sessionId == value.id } == [original])
  }

  @Test func deletePersistsTheSetRemoval() throws {
    let logs = TrainingLogUITests(), (_, gym) = logs.fixture()
    let value = try logs.session(gym, daysAgo: 1)
    let original = try #require(gym.sets.first { $0.sessionId == value.id }), draft = SetFixDraft(original, account: nil)
    #expect(draft.delete(gym) && draft.failure == nil)
    #expect(gym.sets.filter { $0.sessionId == value.id }.isEmpty && GymModel(runner: gym.runner, aiServices: .answered(on: [])).sets.isEmpty)
  }

  @Test func goneFixClosesWithoutRecreatingSet() throws {
    let workouts = WorkoutStateTests(), (_, gym) = try workouts.fixture(), workout = try workouts.begin(gym)
    workout.logSet()
    let old = try #require(workout.sets.first), draft = SetFixDraft(old, account: gym.account)
    #expect(gym.run(DeleteSet(old.id))?.receipt != nil)
    draft.note = "Gone draft"
    #expect(draft.save(gym) && workout.sets.isEmpty && !draft.busy)
    #expect(gym.error == "That set is no longer here." && draft.failure == nil)
  }
}

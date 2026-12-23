import Testing
import DomainKit
import GymDomain
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

// One workout open on two phones of an account, this one offline while the other discards it: what this phone's band says
// once it is back online.
@Suite(.serialized) @MainActor struct FinishedElsewhereTests {
  struct Phones {
    let here: AppModel
    let elsewhere: AppModel
    let connectivity: SwitchedConnectivity
    let workout: ID<Session>

    // The other phone's discard reaches the server, then this phone's finish does and is refused.
    @MainActor func discardElsewhereAndReconnect(_ gym: GymModel) async throws {
      elsewhere.gym.workout.discard(workout)
      let store = try #require(elsewhere.runtime).gymEngine.store
      #expect(await WorkoutStateTests.until { (try? store.read { try $0.device().activeReplica.outbox.allSatisfy { $0.state == .acked } }) == true })

      connectivity.set(online: true)
      #expect(await WorkoutStateTests.until { gym.refresh(); return gym.recoveryNotices.map(\.subject) == [workout.ref] })
      #expect(!gym.sessions.contains { $0.id == workout })
    }
  }

  func phones() async throws -> Phones {
    let server = JournalModelTransport(), connectivity = SwitchedConnectivity()
    let identity = server.identity(email: "two-phones@example.com")
    let here = try LineageFlowTests().fixture(server, connectivity: connectivity)
    try await here.signIn(identity)
    await here.runtime?.gymEngine.start()
    let workout = try #require(here.gym.startWorkout(following: ID("bench-press")))
    #expect(here.gym.workout.logSet())
    try await AppModelTests().workoutSettled(here, workout)

    let elsewhere = try LineageFlowTests().fixture(server, seed: 123)
    try await elsewhere.signIn(identity)
    await elsewhere.runtime?.gymEngine.start()
    #expect(await WorkoutStateTests.until { elsewhere.refresh(); return elsewhere.gym.openSession?.id == workout })

    connectivity.set(online: false)
    #expect(await WorkoutStateTests.until { here.runtime?.gymEngine.status.online == false })
    return Phones(here: here, elsewhere: elsewhere, connectivity: connectivity, workout: workout)
  }

  @Test func aWorkoutFinishedHereAndDiscardedElsewhereIsToldUntilDismissed() async throws {
    let phones = try await phones(), gym = phones.here.gym
    gym.workout.finish()
    #expect(gym.workout.receipt?.session.id == phones.workout)

    try await phones.discardElsewhereAndReconnect(gym)

    let band = GymTransient(gym: gym), shown = try #require(band.shown)
    #expect(shown.text == "This is no longer available." && shown.dismissible)
    band.dismissal(shown)?()
    #expect(band.shown == nil)
  }

  @Test func itIsToldOverTheNextWorkoutToo() async throws {
    let phones = try await phones(), gym = phones.here.gym
    gym.workout.finish()
    gym.workout.closeReceipt()
    let next = try #require(gym.startWorkout(following: ID("bench-press")))

    try await phones.discardElsewhereAndReconnect(gym)

    #expect(GymTransient(gym: gym).shown?.text == "This is no longer available.")
    #expect(gym.openSession?.id == next)
  }

  @Test func itIsToldAfterARelaunch() async throws {
    let phones = try await phones()
    phones.here.gym.workout.finish()
    phones.here.gym.stop()
    let relaunched = GymModel(runner: phones.here.runner, aiServices: .answered(on: []), runtime: phones.here.runtime)
    #expect(relaunched.workout.receipt == nil && relaunched.queuedFinishes == [phones.workout])

    try await phones.discardElsewhereAndReconnect(relaunched)

    #expect(GymTransient(gym: relaunched).shown?.text == "This is no longer available.")
  }

  @Test func aWorkoutDiscardedOnBothPhonesSaysNothing() async throws {
    let phones = try await phones(), gym = phones.here.gym
    gym.workout.discard(phones.workout)
    #expect(gym.queuedFinishes == [phones.workout] && !gym.sessions.contains { $0.id == phones.workout })

    try await phones.discardElsewhereAndReconnect(gym)

    #expect(GymTransient(gym: gym).shown == nil)
  }
}

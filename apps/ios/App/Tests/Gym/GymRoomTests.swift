import SwiftUI
import Testing
import UIKit
import DomainKit
import DomainKitTesting
import GymDomain
import SyncEngine
@testable import Windmill

@Suite @MainActor struct GymRoomTests {
  // An empty gym opens on Coach's first word: the routines it would leave at once are never seen, and the setup and the tab
  // are each told once an opening, whatever the open room hears after it: the log's first lists, or a routine written beside
  // it. A gym that holds a routine opens on its routines and offers nothing. The app builds the runtime: the test bundle links
  // its own copy of the engine, whose changes no room of the app observes.
  @Test func anEmptyGymOpensOnCoachAndCountsNoOtherTab() async throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), service = "works.windmill.gym-room-tests.\(UUID())"
    let preferences = try #require(UserDefaults(suiteName: service)), recorder = TelemetryRecorder()
    defer { preferences.removePersistentDomain(forName: service); try? FileManager.default.removeItem(at: directory) }
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests), directory: directory, service: service)
    let app = try AppModel(runtime: runtime, preferences: preferences, telemetry: recorder)

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.isHidden = false
    defer { window.isHidden = true; window.rootViewController = nil; app.gym.stop() }

    func open() {
      window.rootViewController = UIViewController()
      recorder.entries.withLock { $0.removeAll() }
      window.rootViewController = UIHostingController(rootView: GymRoom(gym: app.gym, app: app))
    }
    // What the room has told since it opened, its views having had their turn with what it heard last.
    func told() async throws -> [String] {
      #expect(await WorkoutStateTests.until { recorder.entries.withLock { $0.contains { $0.name == "gym_screen_viewed" } } })
      try await Task.sleep(for: .milliseconds(500))
      return recorder.entries.withLock { entries in
        entries.filter { ["gym_screen_viewed", "gym_setup_step"].contains($0.name) }
          .map { "\($0.name) \($0.properties["screen"] ?? "") \($0.properties["action"] ?? "")" }
      }
    }

    #expect(app.gym.historyKnown && !app.gym.hasData)
    open()
    let first = try await told()
    app.gym.start()
    #expect(app.gym.scopeViews.contains { $0.state == .loading })
    #expect(await WorkoutStateTests.until { app.gym.scopeViews.allSatisfy { $0.state != .loading } })
    let listed = try await told()
    #expect(first == ["gym_setup_step coach shown", "gym_screen_viewed coach "])
    #expect(listed == ["gym_setup_step coach shown", "gym_screen_viewed coach "])

    open()
    let second = try await told()
    var routine = Draft(new: Routine(id: ID("big-routine"), name: "Big routine", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(runtime.gymRunner.save(&routine, SaveRoutine.self)))
    #expect(await WorkoutStateTests.until { app.gym.hasData })
    let heard = try await told()
    #expect(second == ["gym_setup_step coach shown", "gym_screen_viewed coach "])
    #expect(heard == ["gym_setup_step coach shown", "gym_screen_viewed coach "])

    open()
    let holding = try await told()
    #expect(holding == ["gym_screen_viewed routines "])
  }

  // The hidden workout's accessory goes where the tab bar goes (Figma Gym · iOS 03.5), by the one rule both iOS 26 branches
  // draw from: never on a tab whose front screen hides the bar, never without a hidden workout.
  @Test func theAccessoryStandsOnlyWhereTheTabBarDoes() {
    let tabs: [GymRoom.Tab] = [.routines, .log, .coach]
    #expect(tabs.map { GymRoom.accessoryStands(workoutHidden: true, tab: $0, hiddenTabBars: [.log]) } == [true, false, true])
    #expect(tabs.map { GymRoom.accessoryStands(workoutHidden: true, tab: $0, hiddenTabBars: []) } == [true, true, true])
    #expect(tabs.map { GymRoom.accessoryStands(workoutHidden: false, tab: $0, hiddenTabBars: []) } == [false, false, false])
  }

  // A receipt hands the finished workout on: Done to its detail and Keep it to its detail under Keep your log. The picker's
  // written program goes to Coach's composer unsent, or to You while the session has lapsed.
  @Test func aReceiptHandsTheWorkoutOn() {
    var routing = GymRoomRouting()
    let session = ID<Session>("finished")
    #expect(routing.receive(.detail(session), needsSignIn: false) == [.log(session: session)])
    #expect(routing.receive(.detail(nil), needsSignIn: true) == [.log(session: nil)])
    #expect(routing.receive(.keep(session), needsSignIn: false) == [.log(session: session), .keep])
    #expect(routing.receive(.writtenProgram, needsSignIn: true) == [.openYou])
    #expect(routing.receive(.writtenProgram, needsSignIn: false)
            == [.ask("Help me turn my written program into a routine.", send: false)])
    #expect(routing == GymRoomRouting())
  }

  // A door Coach opened over the workout opens once the workout is hidden: Keep with the routines it made, You, the routine
  // it made, or a new routine in Routines, whether or not the session has lapsed.
  @Test func aDoorCoachOpenedOverTheWorkoutOpensBehindIt() {
    var routing = GymRoomRouting()
    let routine = ID<Routine>("coach-made")
    for lapsed in [true, false] {
      #expect([WorkoutHandoff.keepRoutines, .you, .windmillOne, .routine(routine), .buildRoutine].map { routing.receive($0, needsSignIn: lapsed) }
              == [[.keepRoutines], [.openYou], [.windmillOne], [.routine(routine)], [.buildRoutine]])
    }
    #expect(routing == GymRoomRouting())
  }

  // The receipt's Coach asks at once, signed in or out; under a lapsed session it opens Keep your log and asks once, when
  // that sheet closes signed in, and never after a sheet that closed signed out, even when a later sign-in succeeds.
  @Test func shareWithCoachWaitsForTheSignInItOpened() {
    var asking = GymRoomRouting()
    #expect(asking.receive(.coach, needsSignIn: false) == [.ask("Check my last workout.", send: true)])

    var adopted = GymRoomRouting()
    #expect(adopted.receive(.coach, needsSignIn: true) == [.keep])
    #expect(adopted.accountClosed(needsSignIn: false) == [.ask("Check my last workout.", send: true)])
    #expect(adopted.accountClosed(needsSignIn: false) == [])

    var cancelled = GymRoomRouting()
    #expect(cancelled.receive(.coach, needsSignIn: true) == [.keep])
    #expect(cancelled.accountClosed(needsSignIn: true) == [])
    #expect(cancelled.accountClosed(needsSignIn: false) == [])
  }

  // Sign in to share closes the share into You; You closing signed in brings the same share back, once.
  @Test func signInToShareReturnsToTheShare() {
    var routing = GymRoomRouting()
    let session = ID<Session>("shared")
    #expect(routing.shareClosed() == [])
    routing.signInToShare(session)
    #expect(routing.shareClosed() == [.openYou])
    #expect(routing.accountClosed(needsSignIn: false) == [.share(session)])
    #expect(routing.accountClosed(needsSignIn: false) == [])

    routing.signInToShare(session)
    #expect(routing.accountClosed(needsSignIn: true) == [])
    #expect(routing.shareClosed() == [])
  }

  // A proposal's Routines row opens the conversation at its card when the conversation holds it, and its card on a sheet
  // when it does not.
  @Test func aProposalsRowOpensItsCardWhereItStands() {
    #expect(GymRoomRouting.review("proposal", inConversation: true) == .revealProposal("proposal"))
    #expect(GymRoomRouting.review("proposal", inConversation: false) == .proposalSheet("proposal"))
  }
}

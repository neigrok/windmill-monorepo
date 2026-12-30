import XCTest
import SwiftUI
import Vision
import DomainKit
import DomainKitTesting
import GymDomain
import SyncAPI
import SyncCore
import SyncModelServer
import SyncSchema
import SyncEngine
import SyncStore
import SyncTesting
import Synchronization

// Every view of a type under a view, the view itself included.
@MainActor func views<V: UIView>(_ view: UIView, _ type: V.Type) -> [V] {
  if let match = view as? V { return [match] }
  return view.subviews.flatMap { views($0, type) }
}

// Every view controller under a controller, the controller itself included.
@MainActor func controllers(_ controller: UIViewController) -> [UIViewController] {
  [controller] + controller.children.flatMap(controllers)
}

// A set of a movement in a session, logged at the epoch unless a time is given.
func trainingSet(_ id: String, of exercise: ID<Exercise> = ID("back-squat"), in session: ID<Session> = ID("session"),
                 kg: Double, reps: Int, at ms: Int64 = 0) -> TrainingSet {
  TrainingSet(id: ID(RecordID(id)), sessionId: session, exerciseId: exercise, weightKg: kg, reps: reps, completedAt: Instant(ms: ms))
}
@testable import Windmill

@MainActor final class WorkoutRenderingTests: XCTestCase {
  // The set the host holds, and the focus the host sees, so a test steps on what the host holds rather than on time.
  @Observable final class SetBox {
    var load: Double
    var reps = 8
    var focused = false
    init(load: Double) { self.load = load }
  }
  struct SetNumbersProbe: View {
    @Bindable var box: SetBox
    let basis: MovementEquipment
    @FocusState var focused: Bool
    var body: some View {
      Form {
        LoadRow(load: $box.load.optional, kind: .logged, basis: basis, focus: $focused, identifier: "probe-load")
        RepsWheel(reps: $box.reps, identifier: "probe-reps")
      }
        .onChange(of: focused) { _, value in box.focused = value }
    }
  }
  // The workout's screen, telling the rest each of its updates shows it.
  struct RestProbe: View {
    let gym: GymModel
    let shown: (RestAhead?) -> Void
    var body: some View {
      WorkoutScreen(gym: gym).task(id: gym.workout.restAhead) { shown(gym.workout.restAhead) }
    }
  }
  var models: [GymModel] = []
  // The screens a test hosted that something still holds.
  let hostedScreens = NSHashTable<UIViewController>.weakObjects()

  // A workout holds its gym unowned, so the models go once the screens that read them have gone.
  override func tearDown() async throws {
    try await waitUntil { self.hostedScreens.allObjects.isEmpty }
    XCTAssertEqual(hostedScreens.allObjects.count, 0, "A hosted screen outlived its test")
    models = []
    try await super.tearDown()
  }
  func fixture(planned: Bool = true, count: Int = 3, restSeconds: Int? = nil) throws -> (Harness, GymModel) {
    let at = Instant(ms: Int64(Date().timeIntervalSince1970 * 1_000) - 937_000)
    let harness = Harness(holdRemovals: false, registry: Gym.registry, start: at, account: nil,
                          rules: GymServerRules())
    let gym = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    models.append(gym)
    let started: ID<Session>?
    if planned {
      var draft = Draft(new: Routine(id: gym.runner.mint(Routine.self), name: "Lower A", entries: [
        RoutineEntry(exerciseId: ID("back-squat"), sets: Array(repeating: SetTarget(reps: 5, weightKg: 100), count: 4), restSeconds: restSeconds),
        RoutineEntry(exerciseId: ID("romanian-deadlift"), sets: Array(repeating: SetTarget(reps: 6, weightKg: 82.5), count: 3)),
      ]))
      guard case .saved = gym.save(&draft) else { XCTFail("Fixture routine failed"); return (harness, gym) }
      started = gym.startWorkout(routineId: draft.current.id)
    } else { started = gym.startWorkout(following: ID("back-squat")) }
    guard let id = started else { XCTFail("Fixture start failed"); return (harness, gym) }
    for index in 0..<count {
      let set = TrainingSet(id: gym.runner.mint(TrainingSet.self), sessionId: id, exerciseId: ID("back-squat"),
                            weightKg: index == 0 ? 80 : 100, reps: index == 0 ? 3 : 5,
                            completedAt: Instant(ms: at.ms + Int64(index) * 60_000))
      XCTAssertNil(gym.run(AppendSet(set))?.refusal)
    }
    gym.workout.reconcile()
    return (harness, gym)
  }

  // Polls on the main actor, the run loop turning between reads, until the condition holds or five seconds pass.
  func waitUntil(_ condition: @escaping () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(5)
    while ContinuousClock.now < deadline {
      if condition() { return }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  // onSE draws the view at an iPhone SE's 375 × 667, set where the suite phone's status bar covers 20 pt of it, as the SE's does.
  func host<V: View>(_ view: V, appearance: UIUserInterfaceStyle, onSE: Bool = false) throws -> UIWindow {
    let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.overrideUserInterfaceStyle = appearance
    let hosted = UIHostingController(rootView: view.environment(\.scenePhase, .active))
    hostedScreens.add(hosted)
    window.rootViewController = onSE ? UIViewController() : hosted
    window.makeKeyAndVisible()
    if onSE, let phone = window.rootViewController {
      phone.addChild(hosted); phone.view.addSubview(hosted.view); hosted.didMove(toParent: phone)
      hosted.view.frame = CGRect(x: 0, y: phone.view.safeAreaInsets.top - 20, width: 375, height: 667)
    }
    return window
  }

  func capture<V: View>(_ view: V, name: String, appearance: UIUserInterfaceStyle,
                        type: DynamicTypeSize = .large, bottom: Bool = false,
                        verify: () -> Void = {}) async throws {
    let window = try host(view.environment(\.dynamicTypeSize, type), appearance: appearance)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await Task.sleep(for: .milliseconds(450))
    window.layoutIfNeeded()
    verify()
    if bottom {
      func scrolls(_ view: UIView) -> [UIScrollView] {
        (view as? UIScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls)
      }
      if let scroll = scrolls(window).max(by: { $0.contentSize.height < $1.contentSize.height }) {
        // The rows at the end are measured as they come, so the end moves until they stand.
        try await waitUntil {
          let end = max(0, scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom)
          if abs(scroll.contentOffset.y - end) < 1 { return true }
          scroll.setContentOffset(CGPoint(x: 0, y: end), animated: false)
          return false
        }
      }
    }
    let image = snapshot(window, name: name)
    let directory = URL.documentsDirectory.appending(path: "WorkoutScreenshots")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    try XCTUnwrap(image.pngData()).write(to: directory.appending(path: name + ".png"))
    XCTAssertEqual(image.size, window.bounds.size)
  }

  // The two screenshot walks below draw every workout screen for design review and assert only that each drew; like the
  // design capture suite they run when the runner sees WM_DESIGN_CAPTURE=1.
  func skipUnlessCapturing() throws {
    try XCTSkipUnless(ProcessInfo.processInfo.environment["WM_DESIGN_CAPTURE"] == "1", "Set WM_DESIGN_CAPTURE=1 to draw the workout screens")
  }

  func testEveryWorkoutScreenInLightAndDark() async throws {
    try skipUnlessCapturing()
    for (name, appearance) in [("light", UIUserInterfaceStyle.light), ("dark", .dark)] {
      let (_, gym) = try fixture()
      try await capture(WorkoutScreen(gym: gym), name: "live-" + name, appearance: appearance)
      try await capture(WorkoutAssembly(workout: gym.workout, add: {}), name: "assembly-" + name, appearance: appearance)
      try await capture(WorkoutMovementPicker(gym: gym, workout: gym.workout), name: "movements-" + name, appearance: appearance)
      try await capture(NavigationStack { CreateMovementSheet(gym: gym, draft: .constant(MovementCreationDraft(id: gym.runner.mint(Exercise.self), name: "New movement")), purpose: .workout, account: gym.account, anonymous: gym.isAnonymous, onCreated: { _ in }) }.modifier(GymPage()), name: "create-movement-" + name, appearance: appearance)
      try await capture(RepsWheelSheet(title: "Set 4", movement: "Back squat", reps: 5, commit: { _ in }), name: "wheel-" + name, appearance: appearance)
      let set = try XCTUnwrap(gym.workout.sets.last)
      try await capture(SetEditor(gym: gym, set: set, identifier: "workout-fix"), name: "fix-" + name, appearance: appearance)
      let (_, free) = try fixture(planned: false, count: 5)
      free.workout.finish()
      let receipt = try XCTUnwrap(free.workout.receipt)
      try await capture(WorkoutReceipt(gym: free, receipt: receipt), name: "receipt-" + name, appearance: appearance)
      free.seat.isAnonymous = false
      receipt.review = try JSONDecoder().decode(WorkoutReview.self, from: Data(#"{"record":{"kind":"e1rm","exerciseId":"back-squat","value":116.7,"weightKg":100,"reps":5,"previous":110.8,"previousAt":1790000000000},"against":{"routine":"Lower A","movements":[{"exerciseId":"back-squat","now":{"sets":4,"reps":5,"weightKg":100},"before":{"sets":4,"reps":5,"weightKg":95}}]}}"#.utf8))
      try await capture(WorkoutReceipt(gym: free, receipt: receipt), name: "receipt-review-" + name, appearance: appearance)
      try await capture(WorkoutReceipt(gym: free, receipt: receipt), name: "receipt-coach-" + name, appearance: appearance, bottom: true)
      let (_, slight) = try fixture(planned: false, count: 1)
      slight.workout.finish()
      try await capture(WorkoutReceipt(gym: slight, receipt: try XCTUnwrap(slight.workout.receipt)), name: "early-receipt-" + name, appearance: appearance)
      let (_, empty) = try fixture(planned: false, count: 0)
      empty.workout.remove(ID("back-squat"))
      try await capture(WorkoutScreen(gym: empty), name: "empty-" + name, appearance: appearance)
      gym.workout.select(ID("back-squat"))
      gym.seat.isAnonymous = false; gym.seat.authPaused = true
      try await capture(WorkoutScreen(gym: gym), name: "lapsed-" + name, appearance: appearance)
      gym.seat.authPaused = false
      let readFault = GymStoreFault(), readRuntime = try GymModelTests().runtime(failing: readFault)
      let unreadable = GymModel(runner: readRuntime.gymRunner, aiServices: .answered(on: []), runtime: readRuntime); models.append(unreadable)
      let originalRoutine = try XCTUnwrap(gym.routines.first)
      var readRoutine = Draft(new: Routine(id: unreadable.runner.mint(Routine.self), name: originalRoutine.name, entries: originalRoutine.entries))
      guard case .saved = unreadable.save(&readRoutine) else { XCTFail("Read-failure fixture routine failed"); return }
      let readSession = unreadable.runner.mint(Session.self)
      let readStart = Instant(ms: try unreadable.runner.moment().now.ms - 937_000)
      XCTAssertNil(try XCTUnwrap(unreadable.run(StartSession(id: readSession, routineId: readRoutine.current.id, startedAt: readStart))).refusal)
      unreadable.workout.restore()
      for index in 0..<3 {
        let value = TrainingSet(id: unreadable.runner.mint(TrainingSet.self), sessionId: readSession, exerciseId: ID("back-squat"),
                                weightKg: index == 0 ? 80 : 100, reps: index == 0 ? 3 : 5,
                                completedAt: Instant(ms: readStart.ms + Int64(index) * 60_000))
        XCTAssertNil(try XCTUnwrap(unreadable.run(AppendSet(value))).refusal)
      }
      unreadable.workout.reconcile()
      let retainedSets = unreadable.workout.sets, retainedWalk = unreadable.workout.walk
      XCTAssertTrue(unreadable.workout.canLog)
      readFault.point.withLock { $0 = .read }
      defer { readFault.point.withLock { $0 = nil } }
      unreadable.refresh()
      try await capture(WorkoutScreen(gym: unreadable), name: "read-failed-" + name, appearance: appearance) {
        XCTAssertTrue(unreadable.readFailed)
        XCTAssertEqual(unreadable.error, "Gym could not be read from this phone. Try again.")
        XCTAssertFalse(unreadable.workout.canLog)
        XCTAssertEqual(unreadable.workout.sets, retainedSets)
        XCTAssertEqual(unreadable.workout.walk, retainedWalk)
      }
      readFault.point.withLock { $0 = nil }
      unreadable.workout.retryRead()
      XCTAssertFalse(unreadable.readFailed)
      XCTAssertNil(unreadable.error)
      XCTAssertTrue(unreadable.workout.canLog)
      XCTAssertEqual(unreadable.workout.sets, retainedSets)
      XCTAssertEqual(unreadable.workout.walk, retainedWalk)
      XCTAssertNil(gym.run(DeleteSet(set.id))?.refusal)
      try await capture(WorkoutScreen(gym: gym), name: "delete-" + name, appearance: appearance)
      let connectivity = SwitchedConnectivity(), transport = ModelBackend()
      let runtime = try AppRuntime.inMemory(transport, seed: 24, connectivity: connectivity), engine = runtime.gymEngine
      let identity = transport.identity(email: "workout-capture@example.com")
      let admission = try await runtime.replicas.signIn(account: identity.account, token: identity.token)
      XCTAssertTrue(admission.isComplete)
      connectivity.set(online: false)
      for _ in 0..<100 where engine.status.online { try await Task.sleep(for: .milliseconds(2)) }
      XCTAssertFalse(engine.status.online)
      let offline = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime); models.append(offline)
      XCTAssertNotNil(offline.startWorkout(following: ID("back-squat")))
      offline.workout.weightKg = 100; offline.workout.logSet()
      XCTAssertEqual(offline.workout.sets.count, 1)
      try await capture(WorkoutScreen(gym: offline), name: "offline-" + name, appearance: appearance)
      let fault = WorkoutFaultTransport(), failedRuntime = try WorkoutStateTests.faultRuntime(fault)
      let failedIdentity = fault.base.identity(email: "failed-push-capture@example.com")
      let failedAdmission = try await failedRuntime.replicas.signIn(account: failedIdentity.account, token: failedIdentity.token)
      XCTAssertTrue(failedAdmission.isComplete)
      let failed = GymModel(runner: failedRuntime.gymRunner, aiServices: .answered(on: []), runtime: failedRuntime); models.append(failed)
      XCTAssertNotNil(failed.startWorkout(following: ID("back-squat")))
      failed.workout.logSet()
      fault.failure.withLock { $0 = 503 }
      await failedRuntime.gymEngine.flushOnLeave()
      let pushFailed = { failedRuntime.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
      for _ in 0..<100 where !pushFailed() { try await Task.sleep(for: .milliseconds(2)) }
      XCTAssertTrue(pushFailed())
      try await capture(WorkoutScreen(gym: failed), name: "server-behind-" + name, appearance: appearance)
    }
  }

  // VoiceOver hears each ledger row's place and its numbers in words: a logged set as it was lifted, the current and
  // planned rows as the load the plan expects by the plan's reps, and an open target past the plan. A logged set's note
  // follows its numbers.
  func testLedgerRowsSpeakTheirPlaceAndNumbersInWords() {
    let ledger = MovementLedger(sets: [trainingSet("first", kg: 100, reps: 1)],
                                plan: RoutineEntry(exerciseId: ID("back-squat"), sets: [SetTarget(reps: 1, weightKg: 100), SetTarget(reps: 5, weightKg: 102.5), SetTarget(reps: 5), SetTarget()]),
                                lastTime: LastTime(exerciseId: ID("back-squat")))
    XCTAssertEqual(ledger.rows.map { WorkoutLedgerRow(row: $0, unsent: $0.set?.id == ID("first")).spoken }, [
      "Set 1, logged, 100 kilograms, 1 rep, on this phone",
      "Set 2, current, 102.5 kilograms, 5 reps", "Set 3, planned, 20 kilograms, 5 reps", "Set 4, planned, 20 kilograms, max reps",
    ])
    var smooth = trainingSet("first", kg: 100, reps: 5), heavy = trainingSet("second", kg: 110, reps: 5)
    smooth.note = "Smooth last rep"; heavy.note = "Left knee"
    let noted = MovementLedger(sets: [smooth, heavy], plan: nil, lastTime: LastTime(exerciseId: ID("back-squat")))
    XCTAssertEqual(noted.rows.map { WorkoutLedgerRow(row: $0, unsent: $0.set?.id == ID("second")).spoken }, [
      "Set 1, logged, 100 kilograms, 5 reps, Smooth last rep", "Set 2, logged, 110 kilograms, 5 reps, on this phone, Left knee",
      "Set 3, current, open target",
    ])
    let unread = MovementLedger(sets: [], plan: RoutineEntry(exerciseId: ID("back-squat"), sets: [SetTarget(), SetTarget()]),
                                lastTime: LastTime(exerciseId: ID("back-squat"), isComplete: false))
    XCTAssertEqual(unread.rows.map { WorkoutLedgerRow(row: $0, unsent: false).spoken },
                   ["Set 1, current, no load yet, max reps", "Set 2, planned, no load yet, max reps"])
    let open = MovementLedger(sets: [], plan: nil, lastTime: LastTime(exerciseId: ID("back-squat")))
    XCTAssertEqual(open.rows.map { WorkoutLedgerRow(row: $0, unsent: false).spoken }, ["Set 1, current, open target"])
  }

  // A row still to lift reads the load the plan expects, a dash while there is none, and never the word last; the set
  // logged before it changes nothing.
  func testRowsStillToLiftReadThePlansExpectedLoad() {
    let bench = ID<Exercise>("bench-press"), plan = RoutineEntry(exerciseId: bench, sets: Array(repeating: SetTarget(), count: 3))
    let first = trainingSet("first", of: bench, kg: 22.5, reps: 5)
    let earlier = Session(id: ID("earlier"), startedAt: Instant(ms: 0), finishedAt: Instant(ms: 600_000), closedBy: "finish")
    let lastTime = LastTime(exerciseId: bench, session: earlier, sets: [
      trainingSet("last", of: bench, in: earlier.id, kg: 100, reps: 5, at: 1),
    ])
    let afterOne = MovementLedger(sets: [first], plan: plan, lastTime: lastTime)
    XCTAssertEqual(afterOne.rows.map(\.reading), ["22.5 × 5", "100 × max", "100 × max"])
    let opening = MovementLedger(sets: [], plan: plan, lastTime: lastTime)
    XCTAssertEqual(opening.rows.map(\.reading), ["100 × max", "100 × max", "100 × max"])
    let firstTime = MovementLedger(sets: [], plan: plan, lastTime: LastTime(exerciseId: bench))
    XCTAssertEqual(firstTime.rows.map(\.reading), ["20 × max", "20 × max", "20 × max"])
    let unread = MovementLedger(sets: [], plan: plan, lastTime: LastTime(exerciseId: bench, isComplete: false))
    XCTAssertEqual(unread.rows.map(\.reading), ["— × max", "— × max", "— × max"])
    let unreadAfterOne = MovementLedger(sets: [first], plan: plan, lastTime: LastTime(exerciseId: bench, isComplete: false))
    XCTAssertEqual(unreadAfterOne.rows.map(\.reading), ["22.5 × 5", "— × max", "— × max"])
    XCTAssertEqual([afterOne, opening, firstTime, unread, unreadAfterOne].flatMap(\.rows).filter { $0.reading.contains("last") }, [])
  }

  // The ledgers of 03.34a–c, drawn for design review as their boards have no fixture of their own: reality over the plan,
  // a first time with no plan load and no history, and a last time not read yet, whose loads are placeholder bars; and a
  // ledger whose sets have notes, one past the two lines a row gives it.
  func testLedgerRowsOfThe0334Boards() async throws {
    try skipUnlessCapturing()
    let bench = ID<Exercise>("dumbbell-bench-press")
    let reality = MovementLedger(sets: [trainingSet("first", of: bench, kg: 16, reps: 8), trainingSet("second", of: bench, kg: 18, reps: 7)],
                                 plan: RoutineEntry(exerciseId: bench, sets: Array(repeating: SetTarget(reps: 8, weightKg: 16), count: 3)),
                                 lastTime: LastTime(exerciseId: bench))
    let firstTime = MovementLedger(sets: [], plan: RoutineEntry(exerciseId: bench, sets: Array(repeating: SetTarget(reps: 10), count: 3)),
                                   lastTime: LastTime(exerciseId: bench))
    let unread = MovementLedger(sets: [], plan: RoutineEntry(exerciseId: bench, sets: Array(repeating: SetTarget(reps: 8), count: 3)),
                                lastTime: LastTime(exerciseId: bench, isComplete: false))
    var short = trainingSet("first", of: bench, kg: 16, reps: 8), long = trainingSet("second", of: bench, kg: 18, reps: 7)
    short.note = "Smooth last rep"
    long.note = "Left shoulder clicked on the last two reps, so elbows closer in next time and a slower way down, then see whether 18 stays"
    let noted = MovementLedger(sets: [short, long], plan: reality.plan, lastTime: reality.lastTime)
    XCTAssertEqual(reality.rows.map(\.reading), ["16 × 8", "18 × 7", "16 × 8"])
    XCTAssertEqual(firstTime.rows.map(\.reading), ["20 × 10", "20 × 10", "20 × 10"])
    XCTAssertEqual(unread.rows.map(\.load), [nil, nil, nil])
    for (board, ledger) in [("03.34a-ledger-reality", reality), ("03.34b-ledger-first-time", firstTime), ("03.34c-ledger-unread", unread), ("ledger-noted", noted)] {
      for (name, appearance) in [("light", UIUserInterfaceStyle.light), ("dark", .dark)] {
        let card = LedgerCard(ledger: ledger, unsent: [], editable: false, open: { _ in }) { EmptyView() }
          .padding(RoomSpace.inset).frame(maxHeight: .infinity, alignment: .top).background(GymPalette.canvas)
        try await capture(card, name: board + "-" + name, appearance: appearance)
      }
    }
  }

  // How the ledger's card stands on its page: as tall as its rows, or as tall as the room down to the page's foot, 8 pt above
  // the rack, its rows running on under its edge; and whether its last row, the current one, shows whole at its foot.
  struct CardFit: Equatable {
    enum Height: Equatable { case rows(CGFloat), room }
    let height: Height
    let endsOnTheLastRow: Bool
  }
  func ledgerCard(in window: UIWindow) throws -> (fit: CardFit, frame: CGRect) {
    let pager = try XCTUnwrap(controllers(try XCTUnwrap(window.rootViewController)).lazy.compactMap { $0 as? UIPageViewController }.first)
    let ledger = try XCTUnwrap(views(pager.view, UICollectionView.self).first)
    let card = ledger.convert(ledger.bounds, to: window), room = pager.view.convert(pager.view.bounds, to: window).maxY - card.minY
    let fit = CardFit(height: abs(card.height - room) < 1 ? .room : .rows(card.height.rounded()),
                      endsOnTheLastRow: abs(ledger.contentOffset.y + card.height - ledger.contentSize.height) < 1)
    return (fit, card)
  }

  // The card once the ledger has stopped moving: its frame unchanged over two looks a tenth of a second apart, and its
  // scroll at its last row, or what it is after four seconds. A slow runner scrolls the ledger home later than a fixed wait.
  func settledLedgerCard(in window: UIWindow) async throws -> (fit: CardFit, frame: CGRect) {
    try await Task.sleep(for: .milliseconds(300))
    window.layoutIfNeeded()
    var card = try ledgerCard(in: window)
    for _ in 0..<40 {
      try await Task.sleep(for: .milliseconds(100))
      window.layoutIfNeeded()
      let next = try ledgerCard(in: window)
      let still: Bool = abs(next.frame.minY - card.frame.minY) < 0.5 && abs(next.frame.height - card.frame.height) < 0.5
      card = next
      if still && next.fit.endsOnTheLastRow { break }
    }
    return card
  }

  // The ledger's card is as tall as its rows up to the page's foot, 8 pt above the rack, its current row whole (L.1–L.3).
  func testTheLedgerCardIsAsTallAsItsRowsUpToTheRack() async throws {
    var cards: [String: CardFit] = [:]
    for (name, logged, type, onSE) in [("3 rows", 2, DynamicTypeSize.large, false), ("7 rows", 6, .large, false), ("7 rows on SE", 6, .large, true),
                                       ("3 rows at xxxLarge", 2, .xxxLarge, false), ("7 rows at xxxLarge", 6, .xxxLarge, false),
                                       ("3 rows at AX3", 2, .accessibility3, false)] {
      let (_, gym) = try fixture(planned: false, count: logged)
      XCTAssertEqual(gym.workout.ledger(ID("back-squat")).rows.count, logged + 1)
      let window = try host(WorkoutScreen(gym: gym).environment(\.dynamicTypeSize, type), appearance: .dark, onSE: onSE)
      defer { window.isHidden = true; window.rootViewController = nil }
      cards[name] = try await settledLedgerCard(in: window).fit
    }
    XCTAssertEqual(cards, [
      "3 rows": CardFit(height: .rows(132), endsOnTheLastRow: true),
      "7 rows": CardFit(height: .room, endsOnTheLastRow: true),
      "7 rows on SE": CardFit(height: .room, endsOnTheLastRow: true),
      "3 rows at xxxLarge": CardFit(height: .rows(132), endsOnTheLastRow: true),
      "7 rows at xxxLarge": CardFit(height: .room, endsOnTheLastRow: true),
      "3 rows at AX3": CardFit(height: .room, endsOnTheLastRow: true),
    ])
  }

  // A note written on a logged set stands under its numbers: the card grows by it, and where the card is at its full height
  // the current row still stands whole at its foot. The card opened again on its notes stands as it stood.
  func testANoteOnASetTakesItsOwnLineAndLeavesTheCurrentRowWhole() async throws {
    var cards: [String: [CardFit]] = [:]
    for (name, logged) in [("3 rows", 2), ("7 rows", 6)] {
      let (_, gym) = try fixture(planned: false, count: logged)
      let window = try host(WorkoutScreen(gym: gym), appearance: .dark)
      defer { window.isHidden = true; window.rootViewController = nil }
      let bare = try await settledLedgerCard(in: window).fit

      for (set, note) in zip(gym.workout.sets.suffix(2), ["Smooth last rep", String(repeating: "Left knee ", count: 20)]) {
        let draft = SetFixDraft(set, account: gym.account)
        draft.note = note
        XCTAssertTrue(draft.save(gym))
      }
      let noted = try await settledLedgerCard(in: window).fit

      let reopened = try host(WorkoutScreen(gym: gym), appearance: .dark)
      defer { reopened.isHidden = true; reopened.rootViewController = nil }
      cards[name] = [bare, noted, try await settledLedgerCard(in: reopened).fit]
    }

    let short = try XCTUnwrap(cards["3 rows"])
    guard case .rows(let grown) = short[1].height else { return XCTFail("The card is as tall as its rows") }
    XCTAssertGreaterThan(grown, 132)
    XCTAssertEqual(short, [132, grown, grown].map { CardFit(height: .rows($0), endsOnTheLastRow: true) })
    XCTAssertEqual(cards["7 rows"], Array(repeating: CardFit(height: .room, endsOnTheLastRow: true), count: 3))
  }

  // A line stands under every row of the ledger but the last, whose foot is the card's own edge (L.1).
  func testTheLedgerDrawsNoLineUnderItsLastRow() async throws {
    let (_, gym) = try fixture(planned: false, count: 2)
    let window = try host(WorkoutScreen(gym: gym), appearance: .dark)
    defer { window.isHidden = true; window.rootViewController = nil }
    let card = try await settledLedgerCard(in: window).frame

    let format = UIGraphicsImageRendererFormat()
    format.scale = 3; format.preferredRange = .standard
    let middle = CGRect(x: card.midX.rounded(), y: card.minY, width: 1, height: card.height)
    let column = UIGraphicsImageRenderer(bounds: middle, format: format).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
    let image = try XCTUnwrap(column.cgImage)
    let bytes = try XCTUnwrap(image.dataProvider?.data) as Data
    let pixels = (0..<image.height).map { y in bytes[y * image.bytesPerRow..<y * image.bytesPerRow + 4] }

    let lined = pixels.indices.filter { !pixels[$0].elementsEqual(pixels[0]) }.map { $0 / Int(RoomSpace.minimumTarget * format.scale) }
    XCTAssertEqual(Set(lined).sorted(), [0, 1])
  }

  // A band over the rack takes room from the page: a capped card shrinks with it and brings its current row back to its
  // foot, and grows back as the band goes, the row still whole.
  func testACappedLedgerKeepsItsCurrentRowWholeAsTheRacksBandComesAndGoes() async throws {
    let (_, gym) = try fixture(planned: false, count: 6)
    let window = try host(WorkoutScreen(gym: gym), appearance: .dark)
    defer { window.isHidden = true; window.rootViewController = nil }
    var cards: [(fit: CardFit, frame: CGRect)] = []
    for message in [nil, "The workout changed. Check the current set.", nil] {
      gym.workout.message = message
      cards.append(try await settledLedgerCard(in: window))
    }
    XCTAssertLessThan(cards[1].frame.height, cards[0].frame.height - RoomSpace.minimumTarget / 2, "The band takes room from the card")
    for (back, before) in [(cards[2].frame.minY, cards[0].frame.minY), (cards[2].frame.height, cards[0].frame.height),
                           (cards[2].frame.minX, cards[0].frame.minX), (cards[2].frame.width, cards[0].frame.width)] as [(CGFloat, CGFloat)] {
      XCTAssertEqual(back, before, accuracy: 0.5, "The card grows back to where it stood")
    }
    XCTAssertEqual(cards.map(\.fit), Array(repeating: CardFit(height: .room, endsOnTheLastRow: true), count: 3))
  }

  // The rack stands whole at the screen's foot, and keeps its place while a band comes, says more and goes, or stands there
  // from the first layout on. At accessibility sizes the band takes the room between the bar and the rack, and no more.
  func testTheRackStandsWholeAndStillWhateverItsBandSays() async throws {
    let messages = [[nil, GymModel.unreadable, WorkoutState.orderUnread, nil], ["The plan changed on another phone. Check the current set before you go on.", nil]]
    for (phone, onSE) in [("the suite's phone", false), ("an SE", true)] {
      for type in [DynamicTypeSize.large, .accessibility1, .accessibility3, .accessibility5] {
        var rest: CGRect?
        for said in messages {
          let (_, gym) = try fixture()
          gym.workout.message = said[0]
          let window = try host(WorkoutScreen(gym: gym).environment(\.dynamicTypeSize, type), appearance: .light, onSE: onSE)
          defer { window.isHidden = true; window.rootViewController = nil }

          for message in said {
            let place = "\(phone), \(type), \(message ?? "no band")"
            gym.workout.message = message
            let stand = try await settledRack(in: window)
            if rest == nil {
              rest = stand.load
              let foot = try onSE ? XCTUnwrap(window.rootViewController?.children.first).view.frame.maxY : window.bounds.height - window.safeAreaInsets.bottom
              let log = try XCTUnwrap(try recognizedWords(in: window, attachment: place).last { $0.text == "Log set" }, place)
              let words = (1 - log.box.midY) * window.bounds.height
              XCTAssertEqual(words, foot - RoomSpace.inset - 32, accuracy: 5, "\(place): Log set, 64 points high, stands whole over the screen's foot")
            }
            XCTAssertEqual(stand.load, rest, place)

            guard type.isAccessibilitySize, message != nil else { continue }
            let sentence = try XCTUnwrap(stand.sentence, place)
            let size = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(type))
            let line = UIFont.preferredFont(forTextStyle: .footnote, compatibleWith: size).lineHeight
            XCTAssertGreaterThanOrEqual(sentence.minY, stand.barFoot, "\(place): the band stands under the bar")
            XCTAssertGreaterThanOrEqual(sentence.height, line.rounded(.down), "\(place): a line of it is in sight")
          }
        }
      }
    }
  }

  // Where the rack's load, the sentence of a band that may scroll, and the bar's foot stand in the window.
  struct RackStand: Equatable {
    let load: CGRect
    let sentence: CGRect?
    let barFoot: CGFloat
  }

  func rackStand(in window: UIWindow) throws -> RackStand {
    let pager = try XCTUnwrap(controllers(try XCTUnwrap(window.rootViewController)).lazy.compactMap { $0 as? UIPageViewController }.first)
    let load = try XCTUnwrap(views(window, UITextField.self).first)
    let bar = try XCTUnwrap(views(window, UINavigationBar.self).first)
    let sentence = views(window, UIScrollView.self).first { !$0.isDescendant(of: pager.view) }
    return RackStand(load: load.convert(load.bounds, to: window), sentence: sentence.map { $0.convert($0.bounds, to: window) },
                     barFoot: bar.convert(bar.bounds, to: window).maxY)
  }

  // The rack once it has stopped moving: unchanged over two looks a tenth of a second apart, or as it is after four seconds.
  func settledRack(in window: UIWindow) async throws -> RackStand {
    try await Task.sleep(for: .milliseconds(300))
    window.layoutIfNeeded()
    var stand = try rackStand(in: window)
    for _ in 0..<40 {
      try await Task.sleep(for: .milliseconds(100))
      window.layoutIfNeeded()
      let next = try rackStand(in: window), still = next == stand
      stand = next
      if still { break }
    }
    return stand
  }

  // What a band that comes, and then grows, does to a load being typed in Edit sets, and how the list stands once it has gone.
  struct TypingUnderABand: Equatable {
    var standsWhole = true
    let listMoves: Bool
    var standsWholeAsTheBandGrows = true
    let listMovesAsTheBandGrows: Bool
    var selected = "100"
    var listStaysAsTheBandGoes = true
  }

  // A band that comes sends the list up until the well of the load being typed stands whole right above it, and so does one
  // that grows. A well that stands free stays where it is, as does one scrolled behind the title bar, and nothing moves back
  // as the band goes.
  func testALoadBeingTypedInEditSetsStandsWholeOverABandThatComes() async throws {
    var seen: [String: TypingUnderABand] = [:]
    for (name, type, keyboardUnderTheWell, behindTheBar) in [("at the foot", DynamicTypeSize.large, 8.0, false), ("at the foot, largest text", .accessibility5, 8, false),
                                                             ("free", .large, 200, false), ("behind the title bar", .large, 8, true)] {
      let (_, gym) = try fixture(count: 0)
      let sheet = EditSetsSheet(gym: gym, workout: gym.workout, exerciseId: ID("back-squat"), opening: 1)
      let window = try host(sheet.environment(\.dynamicTypeSize, type), appearance: .light)
      defer { window.isHidden = true; window.rootViewController = nil }
      try await waitUntil { views(window, UITextField.self).first?.text == "100" }
      let field = try XCTUnwrap(views(window, UITextField.self).first)
      let list = try XCTUnwrap(sequence(first: field as UIView, next: \.superview).lazy.compactMap { $0 as? UIScrollView }.first)
      let size = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(type))
      let outset = (UIFontMetrics(forTextStyle: .body).scaledValue(for: 36, compatibleWith: size) - field.bounds.height) / 2
      let wellFoot = { field.convert(field.bounds, to: window).maxY + outset }
      let standsWhole = { (moved: Bool) in
        let over = list.convert(list.bounds, to: window).maxY - list.adjustedContentInset.bottom - wellFoot()
        return moved ? (0...2).contains(over) : over >= 0
      }

      // The keyboard's room, held by hand: the field asks for no keyboard of its own.
      field.inputView = UIView()
      try await waitUntil { field.becomeFirstResponder() }
      let screen = try XCTUnwrap(window.rootViewController)
      screen.additionalSafeAreaInsets.bottom = window.bounds.height - window.safeAreaInsets.bottom - wellFoot() - keyboardUnderTheWell
      try await settle(list)
      if behindTheBar { list.contentOffset.y += wellFoot() - list.convert(list.bounds, to: window).minY - list.adjustedContentInset.top }
      try await settle(list)
      let typing = list.contentOffset.y, room = list.adjustedContentInset.bottom

      gym.error = "Saved."
      try await waitUntil { list.adjustedContentInset.bottom > room }
      try await settle(list)
      let banded = list.contentOffset.y, bandRoom = list.adjustedContentInset.bottom
      let wholeUnderTheBand = standsWhole(banded != typing)

      gym.error = "Saved on this phone. The rest waits for a connection, goes out by itself as soon as there is one, and is named here until then."
      try await waitUntil { list.adjustedContentInset.bottom > bandRoom }
      try await settle(list)
      let grown = list.contentOffset.y
      let wholeUnderTheGrownBand = standsWhole(grown != banded)
      let selected = field.selectedTextRange.flatMap { field.text(in: $0) } ?? ""

      gym.error = nil
      try await waitUntil { list.adjustedContentInset.bottom == room }
      try await settle(list)
      seen[name] = TypingUnderABand(standsWhole: wholeUnderTheBand, listMoves: banded != typing, standsWholeAsTheBandGrows: wholeUnderTheGrownBand,
                                    listMovesAsTheBandGrows: grown != banded, selected: selected, listStaysAsTheBandGoes: list.contentOffset.y == grown)
    }

    XCTAssertEqual(seen, ["at the foot": TypingUnderABand(listMoves: true, listMovesAsTheBandGrows: true),
                          "at the foot, largest text": TypingUnderABand(listMoves: true, listMovesAsTheBandGrows: true),
                          "free": TypingUnderABand(listMoves: false, listMovesAsTheBandGrows: false),
                          "behind the title bar": TypingUnderABand(listMoves: false, listMovesAsTheBandGrows: false)])
  }

  // The list once it has stopped moving: unchanged over two looks a tenth of a second apart, or as it is after four seconds.
  func settle(_ list: UIScrollView) async throws {
    var stood: [CGFloat] = []
    for _ in 0..<40 {
      try await Task.sleep(for: .milliseconds(100))
      list.window?.layoutIfNeeded()
      let stands = [list.contentOffset.y, list.adjustedContentInset.bottom]
      if stands == stood { return }
      stood = stands
    }
  }

  // Coach opens over a load being typed, whatever its text reads as: the field has let go of it by the time Coach stands, and going
  // back finds the load on the rack and in the field.
  func testCoachOpensOverALoadBeingTypedAndTheRackKeepsIt() async throws {
    let (_, gym) = try fixture(), workout = gym.workout
    let window = try host(WorkoutScreen(gym: gym), appearance: .dark)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await waitUntil { views(window, UITextField.self).first?.text == "100" }
    let field = try XCTUnwrap(views(window, UITextField.self).first)
    let stack = try XCTUnwrap(window.rootViewController.map(controllers)?.compactMap { $0 as? UINavigationController }.first)

    var kept = [String]()
    for typed in ["82.5", "", "1e"] {
      try await waitUntil { field.becomeFirstResponder() && workout.typingLoad }
      field.selectAll(nil)
      if typed.isEmpty { field.deleteBackward() }
      for key in typed { field.insertText(String(key)) }

      let coach = try XCTUnwrap(stack.topViewController?.navigationItem.leadingItemGroups.flatMap(\.barButtonItems).first { $0.title == "Coach" })
      XCTAssertTrue(UIApplication.shared.sendAction(try XCTUnwrap(coach.action), to: coach.target, from: coach, for: nil))
      try await waitUntil { stack.viewControllers.count == 2 && stack.transitionCoordinator == nil && !workout.typingLoad }

      stack.popViewController(animated: false)
      try await waitUntil { stack.viewControllers.count == 1 && !field.isFirstResponder }
      kept.append("typed '\(typed)': rack \(workout.weightKg), field \(field.text ?? "-")")
    }

    XCTAssertEqual(kept, ["typed '82.5': rack 82.5, field 82.5", "typed '': rack 82.5, field 82.5", "typed '1e': rack 82.5, field 82.5"])
  }

  // The screen reports the rest's end on time with another screen over the ledger's clock. It waits for a rest from the update
  // that shows it one, and reports none already behind, so the clock reaches the target only after that update.
  func testARestEndsOnTimeUnderAScreenOverTheRack() async throws {
    let (harness, gym) = try fixture(restSeconds: 120)
    harness.advance(ms: 600_000)
    var awaited: RestAhead?
    let window = try host(RestProbe(gym: gym) { awaited = $0 }, appearance: .dark)
    defer { window.isHidden = true; window.rootViewController = nil }
    func shown<Screen: UIViewController>(_ kind: Screen.Type) -> Screen? {
      window.rootViewController.map(controllers)?.lazy.compactMap { $0 as? Screen }.first
    }
    try await waitUntil { shown(UIPageViewController.self) != nil }
    let stack = try XCTUnwrap(shown(UINavigationController.self)), ledger = try XCTUnwrap(shown(UIPageViewController.self))
    stack.pushViewController(UIViewController(), animated: false)
    try await waitUntil { ledger.viewIfLoaded?.window == nil }
    XCTAssertNil(ledger.viewIfLoaded?.window)

    XCTAssertTrue(gym.workout.logSet())
    harness.advance(ms: 119_700)
    try await waitUntil { awaited != nil && awaited == gym.workout.restAhead }
    XCTAssertEqual(awaited, gym.workout.restAhead)
    XCTAssertEqual(gym.workout.restReaches, 0)
    harness.advance(ms: 300)
    try await waitUntil { gym.workout.restReaches == 1 }
    XCTAssertEqual(gym.workout.restReaches, 1)
  }

  // The rack speaks its numeral in the movement's load basis and Log set with the whole set it logs.
  func testTheRackSpeaksItsLoadInItsBasis() {
    XCTAssertEqual([MovementEquipment("barbell"), MovementEquipment("dumbbell"), MovementEquipment("dumbbell", loadCount: 1), MovementEquipment("bodyweight")]
      .map { WorkoutRack.spokenWeight(100, basis: $0) }, ["Weight, 100 kg total", "Weight, 100 kg each", "Weight, 100 kg", "Weight, 100 kg added"])
    XCTAssertEqual([WorkoutRack.spokenLog(100, reps: 5), WorkoutRack.spokenLog(67.5, reps: 1)],
                   ["Log set, 100 kilograms, 5 reps", "Log set, 67.5 kilograms, 1 rep"])
  }

  // Fix set's numbers are one decimal-pad field and one native wheel: the field opens on the load, a typed load in either
  // separator lands, and an empty one gives way to the load before it; the wheel holds the reps alone.
  func testFixSetTypesTheLoadAndTurnsOneRepsWheel() async throws {
    let box = SetBox(load: -5)
    let window = try host(SetNumbersProbe(box: box, basis: MovementEquipment("other")), appearance: .light)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await waitUntil { views(window, UITextField.self).first?.text == "−5" }
    let pickers = views(window, UIPickerView.self)
    XCTAssertEqual(pickers.count, 1)
    let picker = try XCTUnwrap(pickers.first)
    XCTAssertEqual(picker.numberOfComponents, 1)
    XCTAssertEqual(picker.numberOfRows(inComponent: 0), 99)
    XCTAssertEqual(picker.selectedRow(inComponent: 0), 7)
    let field = try XCTUnwrap(views(window, UITextField.self).first)
    XCTAssertEqual(field.keyboardType, .decimalPad)
    XCTAssertEqual(field.text, "−5")
    for (typed, expected) in [("12,5", 12.5), ("", 12.5), ("abc", 12.5), ("-7.25", -7.25)] {
      try await waitUntil { field.becomeFirstResponder() }
      try await waitUntil { box.focused }
      XCTAssertTrue(box.focused)
      field.selectAll(nil)
      if typed.isEmpty { field.deleteBackward() } else { field.insertText(typed) }
      try await waitUntil { box.load == expected }
      try await waitUntil { field.resignFirstResponder() }
      try await waitUntil { !box.focused && field.text == LoadText.typed(expected) }
      XCTAssertFalse(box.focused)
      XCTAssertEqual(box.load, expected, "after typing \(typed)")
      XCTAssertEqual(field.text, LoadText.typed(expected))
    }
    picker.selectRow(11, inComponent: 0, animated: false)
    picker.delegate?.pickerView?(picker, didSelectRow: 11, inComponent: 0)
    try await waitUntil { box.reps == 12 }
    XCTAssertEqual(box.reps, 12)
  }

  // A key counts whenever it comes: the first replaces the load even before the field has reported its focus, the last is
  // kept as the field lets go, and an emptied field still gives back the load it opened on.
  func testALoadTypedAsTheFieldTakesFocusOrLetsGoIsKept() async throws {
    let box = SetBox(load: -5)
    let window = try host(SetNumbersProbe(box: box, basis: MovementEquipment("other")), appearance: .light)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await waitUntil { views(window, UITextField.self).first?.text == "−5" }
    let field = try XCTUnwrap(views(window, UITextField.self).first)

    try await waitUntil { field.becomeFirstResponder() }
    XCTAssertFalse(box.focused, "The first key comes before the field has reported its focus")
    field.insertText("1")
    try await waitUntil { box.load == 1 }
    XCTAssertEqual(box.load, 1)
    try await waitUntil { box.focused }
    XCTAssertTrue(box.focused)
    field.insertText("2")
    try await waitUntil { box.load == 12 }
    XCTAssertEqual(box.load, 12)

    field.selectAll(nil); field.deleteBackward()
    try await waitUntil { box.load == -5 }
    XCTAssertEqual(box.load, -5)

    field.insertText("20")
    XCTAssertTrue(field.resignFirstResponder())
    try await waitUntil { !box.focused }
    XCTAssertFalse(box.focused)
    window.layoutIfNeeded()
    XCTAssertEqual(box.load, 20)
    XCTAssertEqual(field.text, LoadText.typed(20))
  }

  func testUnavailableEstimateNeverRendersAnIneligibilityClaim() async throws {
    for unavailable in [false, true] {
      let helpers = TrainingLogUITests(), (_, gym) = helpers.fixture()
      _ = try helpers.session(gym, daysAgo: 100)
      _ = try helpers.session(gym, daysAgo: 1, kg: unavailable ? .greatestFiniteMagnitude : 60, reps: unavailable ? 2 : 11)
      let log = try XCTUnwrap(gym.log), exercise = SeedExercises.all.first!.id
      let progress = log.progress.movement(exercise)
      let view = MovementRecordScreen(gym: gym, exerciseID: exercise, selected: nil)
      let window = try host(List { view.strength(progress, log: log, dates: gym.dates) }.modifier(GymPage()), appearance: .light)
      try await Task.sleep(for: .milliseconds(250)); window.layoutIfNeeded()
      let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
      let request = VNRecognizeTextRequest()
      request.recognitionLevel = .accurate; request.recognitionLanguages = ["en-US"]
      try VNImageRequestHandler(cgImage: XCTUnwrap(image.cgImage)).perform([request])
      let text = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ").lowercased()
      XCTAssertTrue(text.contains("12 weeks"))
      XCTAssertEqual(text.contains("no eligible estimate"), !unavailable)
      window.isHidden = true; window.rootViewController = nil
    }
  }

  func testLargeNumeralsAtLargeAndLargestText() async throws {
    try skipUnlessCapturing()
    for (name, type) in [("large", DynamicTypeSize.xxxLarge), ("AX", .accessibility5)] {
      for (skin, appearance) in [("light", UIUserInterfaceStyle.light), ("dark", .dark)] {
        let (_, gym) = try fixture()
        gym.workout.weightKg = -500
        try await capture(WorkoutScreen(gym: gym), name: "live-\(name)-\(skin)", appearance: appearance, type: type)
        try await capture(RepsWheelSheet(title: "Set 4", movement: "Pull-up", reps: 5, commit: { _ in }), name: "wheel-\(name)-\(skin)", appearance: appearance, type: type)
        try await capture(SetEditor(gym: gym, set: try XCTUnwrap(gym.sets.last), identifier: "workout-fix"), name: "fix-\(name)-\(skin)", appearance: appearance, type: type)
      }
    }
  }

  // The longest line the workout says above the rack, its movement order unread, still leaves Log set in reach.
  func testWorkoutWarningLeadsTheRackAtLargestText() async throws {
    let fault = GymStoreFault(), runtime = try GymModelTests().runtime(failing: fault)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime); models.append(gym)
    XCTAssertNotNil(gym.startWorkout(following: ID("back-squat")))
    fault.point.withLock { $0 = .read }
    defer { fault.point.withLock { $0 = nil } }
    gym.workout.restore()
    XCTAssertEqual(gym.workout.message, WorkoutState.orderUnread)
    let window = try host(WorkoutScreen(gym: gym).environment(\.dynamicTypeSize, .accessibility5), appearance: .light)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await Task.sleep(for: .milliseconds(450))
    window.layoutIfNeeded()
    var captures = 0
    func visibleText() throws -> String {
      defer { captures += 1 }
      return try recognizedWords(in: window, attachment: "workout-warning-AX5-\(captures)").map(\.text).joined(separator: " ").lowercased()
        .split(separator: " ").filter { $0 != "x" }.joined(separator: " ")
    }
    func scrolls(_ view: UIView) -> [UIScrollView] {
      (view as? UIScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls)
    }
    let unscrolled = try visibleText()
    for phrase in ["workout is saved", "log set"] {
      XCTAssertTrue(unscrolled.contains(phrase), "The warning hid ‘\(phrase)’ before any scroll: \(unscrolled)")
    }
    var rendered = unscrolled
    for scroll in scrolls(window) where scroll.contentSize.height > scroll.bounds.height {
      let end = scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom
      for offset in stride(from: CGFloat(40), through: end + 40, by: 40) {
        scroll.setContentOffset(CGPoint(x: 0, y: min(offset, end)), animated: false)
        try await Task.sleep(for: .milliseconds(100))
        rendered += " " + (try visibleText())
      }
    }
    for phrase in ["movement order", "could not be read"] {
      XCTAssertTrue(rendered.contains(phrase), "The warning never showed ‘\(phrase)’: \(rendered)")
    }
  }

  // A wide load keeps its unit beside it: at large text the numeral's full size would push the unit past the rack's edge,
  // so it shrinks to its row, and both read back inside the rack's insets.
  func testAWideLoadKeepsItsUnitInsideTheRackAtLargeText() async throws {
    let (_, gym) = try fixture()
    gym.workout.weightKg = 1234.5
    let window = try host(WorkoutScreen(gym: gym).environment(\.dynamicTypeSize, .xxxLarge), appearance: .dark)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await Task.sleep(for: .milliseconds(450))
    window.layoutIfNeeded()
    let words = try recognizedWords(in: window, attachment: "wide-load-xxxLarge")
    let numeral = try XCTUnwrap(words.first { $0.text.contains("1234.5") }, "The numeral never read back: \(words.map(\.text))")
    let unit = try XCTUnwrap(words.first { $0.text.lowercased().contains("kg") }, "The unit never read back: \(words.map(\.text))")
    let inset = RoomSpace.inset / window.bounds.width
    XCTAssertGreaterThanOrEqual(numeral.box.minX, inset - 0.015, "The numeral starts inside the rack: \(numeral)")
    XCTAssertLessThanOrEqual(unit.box.maxX, 1 - inset + 0.015, "The unit ends inside the rack: \(unit)")
  }

  // The window as drawn, kept as an attachment under its name.
  func snapshot(_ window: UIWindow, name: String) -> UIImage {
    let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
    let attachment = XCTAttachment(image: image)
    attachment.name = name; attachment.lifetime = .keepAlways; add(attachment)
    return image
  }

  // The words a window shows, read back by Vision top to bottom with their boxes in the window's unit square.
  func recognizedWords(in window: UIWindow, attachment name: String) throws -> [(text: String, box: CGRect)] {
    let image = snapshot(window, name: name)
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["en-US"]
    try VNImageRequestHandler(cgImage: XCTUnwrap(image.cgImage)).perform([request])
    return (request.results ?? []).sorted { $0.boundingBox.minY > $1.boundingBox.minY }
      .compactMap { result in result.topCandidates(1).first.map { ($0.string, result.boundingBox) } }
  }

  // A change the host makes while the load is focused is kept as the field lets go: the text follows the host, and only an
  // unreadable text writes back, the load the field opened on. Each step waits on what the host holds, and a focus change
  // UIKit refuses mid-transition is asked again, so no step leans on how fast the simulator runs.
  func testAChangeMadeWhileTheLoadIsFocusedIsKeptAsItLetsGo() async throws {
    let box = SetBox(load: 60)
    let window = try host(SetNumbersProbe(box: box, basis: MovementEquipment("barbell")), appearance: .light)
    defer { window.isHidden = true; window.rootViewController = nil }
    try await waitUntil { views(window, UITextField.self).first?.text == "60" }
    let field = try XCTUnwrap(views(window, UITextField.self).first)
    XCTAssertEqual(field.text, "60")
    try await waitUntil { field.becomeFirstResponder() }
    try await waitUntil { box.focused }
    XCTAssertTrue(box.focused)
    field.selectAll(nil); field.insertText("65")
    try await waitUntil { box.load == 65 }
    XCTAssertEqual(box.load, 65)
    box.load = 90
    try await waitUntil { field.text == "90" }
    XCTAssertEqual(field.text, "90")
    XCTAssertTrue(field.isFirstResponder, "The field holds its focus while the host changes the load")
    try await waitUntil { field.resignFirstResponder() }
    try await waitUntil { !box.focused }
    XCTAssertFalse(box.focused)
    XCTAssertEqual(box.load, 90)
    XCTAssertEqual(field.text, "90")
    try await waitUntil { field.becomeFirstResponder() }
    try await waitUntil { box.focused }
    XCTAssertTrue(box.focused)
    field.selectAll(nil); field.deleteBackward()
    XCTAssertEqual(field.text, "")
    try await waitUntil { field.resignFirstResponder() }
    try await waitUntil { !box.focused && field.text == "90" }
    XCTAssertFalse(box.focused)
    XCTAssertEqual(box.load, 90, "An emptied field restores the load it opened on")
    XCTAssertEqual(field.text, "90")
  }

  func testDynamicPaletteResolvesOffMainThreadInBothAppearances() async {
    let colours = [GymPalette.canvas, GymPalette.card, GymPalette.accent,
                   GymPalette.onAccent, GymPalette.done, GymPalette.record].map { UIColor($0) }
    let result = await Task.detached { @Sendable in
      let onMain = ({ @Sendable in Thread.isMainThread })()
      let values = [UIUserInterfaceStyle.dark, .light].map { appearance in
        let traits = UITraitCollection(userInterfaceStyle: appearance)
        return colours.map { colour -> UInt32? in
          var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
          guard colour.resolvedColor(with: traits).getRed(&red, green: &green, blue: &blue, alpha: &alpha), alpha == 1 else { return nil }
          return UInt32((red * 255).rounded()) << 16 | UInt32((green * 255).rounded()) << 8 | UInt32((blue * 255).rounded())
        }
      }
      return (onMain, values)
    }.value
    XCTAssertFalse(result.0)
    XCTAssertEqual(result.1[0], [0x0b1111, 0x161c1d, 0x5fcdb4, 0x1b1408, 0x9aa859, 0xd9b04c])
    XCTAssertEqual(result.1[1], [0xebe7e3, 0xf8f6f4, 0x106b5f, 0xffffff, 0x7d8c43, 0x6e5217])
  }

  func testKeepAwakeStopsAtFinishAndRestoresPriorValue() async throws {
    let (_, gym) = try fixture()
    let prior = UIApplication.shared.isIdleTimerDisabled
    let window = try host(WorkoutScreen(gym: gym), appearance: .dark)
    defer { window.isHidden = true; window.rootViewController = nil; UIApplication.shared.isIdleTimerDisabled = prior }
    try await waitUntil { UIApplication.shared.isIdleTimerDisabled }
    XCTAssertTrue(UIApplication.shared.isIdleTimerDisabled)
    XCTAssertNil(gym.run(FinishSession(id: try XCTUnwrap(gym.openSession?.id)))?.refusal)
    try await waitUntil { UIApplication.shared.isIdleTimerDisabled == prior }
    XCTAssertEqual(UIApplication.shared.isIdleTimerDisabled, prior)
  }
}

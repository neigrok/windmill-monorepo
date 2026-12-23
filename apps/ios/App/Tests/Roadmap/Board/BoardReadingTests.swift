import Foundation
import Testing
import DomainKit
import RoadmapDomain
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct BoardReadingTests {
  // A phone's engine in step mode on the model server, the runner roadmap's actions take, and what the phone remembers.
  func phone() -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "acct-1",
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "board-reading-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry()) -> RoadmapModel {
    RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                 telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
  }

  // *Learn to sail* with three steps completed a minute apart, so Done, newest first, has an order.
  func learnToSail(on engine: SteppedEngine, _ runner: ActionRunner) throws -> CreateRoadmap.Result {
    let planted = try RoadmapFixture.plantLearnToSail(runner, done: [])
    for step in ["choose", "parts", "rig"] {
      engine.advance(ms: 60_000)
      try RoadmapFixture.complete(step, of: planted, by: runner)
      engine.sync()
    }
    engine.advance(ms: 60_000)
    return planted
  }

  // The model reads again until the room holds what `holds` asks of it.
  func reads(_ model: RoadmapModel, on engine: SteppedEngine, until holds: (RoadmapModel) -> Bool) async {
    for _ in 0..<100 where !holds(model) {
      await engine.settleViews()
      model.observe()
    }
    #expect(holds(model))
  }

  // The Board as the reading keeps it: each group by its steps' labels in order.
  func board(_ model: RoadmapModel) -> [String] {
    guard let open = model.shown else { return ["nothing open"] }
    return model.reading.shown(in: open).groups.map { (group: RoadmapModel.Group) -> String in
      "\(group.id.rawValue): " + group.rows.map(\.step.label).joined(separator: ", ")
    }
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock { $0.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" } }
  }

  func step(_ label: String, in model: RoadmapModel) throws -> String {
    try #require(model.shown?.tree.index.nodes.first { $0.label == label }?.id)
  }

  // Roadmap · iOS 02.7: the order of Up next and Locked is the domain's, Roadmap Order at rest and the newest or the
  // oldest made first once chosen, steps made in one moment in the roadmap's order; Done stays newest completed first.
  // Each choice is told.
  @Test func theSortOrdersUpNextAndLockedAndLeavesDoneNewestCompletedFirst() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let id = { (key: String) -> ID<RoadmapStep> in sail.steps.first { $0.key == key }!.id }
    guard case .committed = try runner.runAct(CreateStep(tree: sail.tree, step: RoadmapStep.Changes(label: "Heave to"), prerequisites: [id("parts")])) else {
      Issue.record("Heave to was not made")
      return
    }
    engine.advance(ms: 60_000)
    guard case .committed = try runner.runAct(CreateStep(tree: sail.tree, step: RoadmapStep.Changes(label: "Reef the main"), prerequisites: [id("read")])) else {
      Issue.record("Reef the main was not made")
      return
    }
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 10 }
    let done = "done: Rig the boat, Name the boat parts, Choose a sailing course"
    // The steps planted in one moment stand in the roadmap's order, as the domain's stable sort leaves them.
    let authored = { (labels: [String]) -> String in
      (model.shown?.tree.index.nodes.map(\.label) ?? []).filter { labels.contains($0) }.joined(separator: ", ")
    }
    let (planted, lockedPlanted) = (authored(["Read the wind", "Tie a bowline"]), authored(["Leave the dock", "Sail a triangle", "Sail solo"]))

    #expect(board(model) == ["upNext: Read the wind, Tie a bowline, Heave to", "locked: Leave the dock, Reef the main, Sail a triangle, Sail solo", done])
    model.reading.pick(.newest)
    #expect(board(model) == ["upNext: Heave to, " + planted, "locked: Reef the main, " + lockedPlanted, done])
    model.reading.pick(.oldest)
    #expect(board(model) == ["upNext: \(planted), Heave to", "locked: \(lockedPlanted), Reef the main", done])
    model.reading.pick(.oldest)
    model.reading.pick(.roadmap)
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_sort") } == [
      "roadmap_board_sort sort=newest", "roadmap_board_sort sort=oldest", "roadmap_board_sort sort=roadmap",
    ])
  }

  // F.22: Find offers the kinds steps wear, and a kind picked joins its field: the Board keeps the kind's steps, in their
  // groups, while the roadmap's progress stays whole, and words narrow them further. Closing Find lets every kind go.
  @Test func findsKindsNarrowTheGroupsWhileFindIsUpAndNeverTheProgress() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
    let open = try #require(model.shown)
    #expect(open.legend.inUse.map { "\($0.name) \($0.hue)" } == ["Build terracotta", "Learn olive", "Milestone gold", "Sky sky"])

    model.find()
    model.reading.find(kind: "olive")
    #expect(board(model) == ["upNext: Tie a bowline", "locked: Sail a triangle"])
    model.reading.find(kind: "sky")
    model.reading.find(kind: "sky")
    #expect(board(model) == ["upNext: Read the wind, Tie a bowline", "locked: Sail a triangle", "done: Name the boat parts"])
    #expect("\(open.board.overall.done) of \(open.board.overall.total)" == "3 of 8")
    model.reading.finding = "tri"
    #expect(board(model) == ["locked: Sail a triangle"])

    model.reading.finds = false
    #expect(model.reading.kinds.isEmpty)
    #expect(board(model) == ["upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                             "done: Rig the boat, Name the boat parts, Choose a sailing course"])
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_search") } == [
      "roadmap_board_search what=kind", "roadmap_board_search what=kind", "roadmap_board_search what=words",
    ])
  }

  // 02.5 and 02.6: Find keeps the steps whose name or description holds the words, in any case and without the blanks
  // around them, in their groups; words no step holds leave the Board with nothing, which offers a step of that name.
  // A search is told once, by no word of it, and closing Find looks for nothing.
  @Test func findKeepsMatchesInTheirGroupsAndTellsASearchOnce() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }

    model.reading.finds = true
    model.reading.finding = "SAIL "
    #expect(board(model) == ["locked: Sail a triangle, Sail solo", "done: Choose a sailing course"])
    #expect(model.reading.shown(in: try #require(model.shown)).finding)
    model.reading.finding = "telltales"
    #expect(board(model) == ["upNext: Read the wind"])
    model.reading.searched()
    model.reading.searched()
    model.reading.finding = "reef"
    #expect(board(model) == [])
    #expect(model.reading.needle == "reef")
    model.reading.searched()
    model.reading.finds = false
    #expect(model.reading.finding.isEmpty && board(model).count == 3)
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_search") } == ["roadmap_board_search what=words", "roadmap_board_search what=words"])
  }

  // F.23: at rest the Board lists Locked's five nearest steps, and after them a step just made that stands beyond them.
  // The step is brought into view and washed once the phone's copy holds it.
  @Test func theBoardListsLockedsNearestFiveAndTheStepJustMade() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let labels = ["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight"]
    let steps = ImportedSteps(steps: labels.map { ImportedStep(key: $0, RoadmapStep.Changes(label: $0)) },
                              links: zip(labels, labels.dropFirst()).map { (from: $0, to: $1) })
    guard case .committed(let planted, _) = try runner.runAct(CreateRoadmap(title: "Count", steps: steps)) else {
      Issue.record("Count was not created")
      return
    }
    engine.sync()
    let model = room(engine, runner, memory)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
    let listed = { () throws -> [String] in
      let locked = try #require(model.shown?.groups.first { $0.id == .locked })
      return model.reading.nearest(of: locked).map(\.step.label)
    }
    #expect(try listed() == ["Two", "Three", "Four", "Five", "Six"])

    model.newStep(from: .foot, named: "Nine", after: try #require(planted.steps.last).id.description)
    try #require(model.creating).confirm()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 9 }
    #expect(try listed() == ["Two", "Three", "Four", "Five", "Six", "Nine"])
    let nine = try step("Nine", in: model)
    #expect(model.reading.brought?.step == nine && model.reading.settling.washed == [nine])
  }

  // The query lasts the visit, as the web's room keeps it: another roadmap opening asks nothing of it.
  @Test func anotherRoadmapOpeningStartsTheQueryOver() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    guard case .committed(let rust, _) = try runner.runAct(CreateRoadmap(title: "Learn Rust", steps: ImportedSteps(steps: [
      ImportedStep(key: "first", RoadmapStep.Changes(label: "Basics")),
    ]))) else {
      Issue.record("Learn Rust was not created")
      return
    }
    engine.sync()
    engine.advance(ms: 60_000)
    _ = try learnToSail(on: engine, runner)
    engine.sync()
    let model = room(engine, runner, memory)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.listed.title == "Learn to sail" }
    model.reading.pick(.newest)
    model.reading.finds = true
    model.reading.find(kind: "olive")
    model.reading.finding = "tie"

    model.open(rust.tree.description, from: .menu)
    await reads(model, on: engine) { $0.shown?.listed.title == "Learn Rust" }
    #expect(model.reading.sort == .roadmap && model.reading.kinds.isEmpty)
    #expect(!model.reading.finds && model.reading.finding.isEmpty && board(model) == ["upNext: Basics"])
  }

  // Find is the Board's: the switch to the Graph and Open in Graph each end it, and words it looked for that were not
  // told are told once as it closes. A step's page pushed from the Board and popped leaves it up.
  @Test func leavingTheBoardEndsFindAndTellsItsSearchOnce() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
    model.reading.finds = true
    model.reading.finding = "wind"
    model.path = [.step(try step("Read the wind", in: model), by: .card)]
    model.path = []
    #expect(model.reading.finds && model.reading.finding == "wind")

    model.show(.graph)
    #expect(model.lens == .graph && !model.reading.finds && model.reading.finding.isEmpty)
    model.show(.board)
    #expect(!model.reading.finds)
    model.reading.finds = true
    model.reading.finding = "bowline"
    model.openInGraph(try step("Tie a bowline", in: model), from: .menu)
    #expect(model.lens == .graph && !model.reading.finds && model.reading.finding.isEmpty)
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_search") } == ["roadmap_board_search what=words", "roadmap_board_search what=words"])
  }

  // 02.5: Find closed on words it looked for and never searched tells the search as it closes, once, though the
  // system's close empties the field first; words the search key told already are not told again as it closes.
  @Test func findClosedOnWordsNotYetToldTellsTheSearchOnce() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }

    model.reading.finds = true
    model.reading.finding = "telltales"
    model.reading.finding = ""
    model.reading.finds = false
    model.reading.searched()
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_search") } == ["roadmap_board_search what=words"])
    model.reading.finds = true
    model.reading.finding = "dock"
    model.reading.searched()
    model.reading.finds = false
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_search") } == ["roadmap_board_search what=words", "roadmap_board_search what=words"])
  }

  // F.22: a step the form made while Find is up is shown once the phone's copy holds it. Find keeps the words it matches and
  // lets go of a kind that hides it; a step the words do not match either is shown on the Board at rest.
  @Test func aStepMadeFromFindIsShownUnderItsWordsOrOnTheBoardAtRest() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    engine.sync()
    let model = room(engine, runner, memory)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
    model.find()
    model.reading.find(kind: "olive")
    model.reading.finding = "reef the main"
    #expect(board(model) == [])

    model.newStep(from: .find, named: model.reading.needle)
    try #require(model.creating).confirm()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 9 }
    #expect(model.reading.finds && model.reading.finding == "reef the main" && model.reading.kinds.isEmpty)
    #expect(board(model) == ["upNext: reef the main"])

    model.reading.finding = "heave to"
    model.newStep(from: .find, named: model.reading.needle)
    let editor = try #require(model.creating)
    editor.name = "Stop the boat"
    editor.confirm()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 10 }
    #expect(!model.reading.finds && model.reading.finding.isEmpty)
    #expect(board(model) == ["upNext: Read the wind, reef the main, Tie a bowline, Stop the boat", "locked: Leave the dock, Sail a triangle, Sail solo",
                             "done: Rig the boat, Name the boat parts, Choose a sailing course"])
  }
}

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

@Suite(.serialized) @MainActor struct BoardSelectionTests {
  // A phone's engine in step mode on the model server, the runner roadmap's actions take, and what the phone remembers.
  func phone() -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "acct-1",
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "board-selection-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  // The room's model over the engine's views; a band's time never ends unless a test ends it.
  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry()) -> RoadmapModel {
    RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                 telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
  }

  // *Learn to sail* as it opens on the Board, three steps done a minute apart.
  func learnToSail(_ model: RoadmapModel, on engine: SteppedEngine, _ runner: ActionRunner) async throws {
    let planted = try RoadmapFixture.plantLearnToSail(runner, done: [])
    for step in ["choose", "parts", "rig"] {
      engine.advance(ms: 60_000)
      try RoadmapFixture.complete(step, of: planted, by: runner)
      engine.sync()
    }
    engine.advance(ms: 60_000)
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
  }

  func reads(_ model: RoadmapModel, on engine: SteppedEngine, until holds: (RoadmapModel) -> Bool) async {
    for _ in 0..<100 where !holds(model) {
      await engine.settleViews()
      model.observe()
    }
    #expect(holds(model))
  }

  func step(_ label: String, in model: RoadmapModel) throws -> String {
    try #require(model.shown?.tree.index.nodes.first { $0.label == label }?.id)
  }

  // Each step's name with the hue it wears, in the roadmap's order.
  func hues(_ model: RoadmapModel) -> [String] {
    model.shown?.tree.index.nodes.map { "\($0.label) \($0.color)" } ?? []
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock { $0.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" } }
  }

  // Roadmap · iOS F.31, F.32: Select in a row's menu starts with that row chosen, and Recolor says the kinds chosen wear. It
  // moves every step chosen to the kind picked in one gesture, and the selection ends. A pick every step chosen wears
  // already writes nothing and keeps the selection.
  @Test func recolorMovesEveryStepChosenInOneGesture() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    try await learnToSail(model, on: engine, runner)
    let tie = try step("Tie a bowline", in: model), triangle = try step("Sail a triangle", in: model)

    model.startSelecting(tie, from: .menu)
    let selection = try #require(model.selection)
    selection.steps.insert(triangle)
    #expect(selection.kinds == ["Learn"])
    selection.recolor("olive")
    #expect(model.selection === selection)

    selection.recolor("sky")
    #expect(model.selection == nil && model.band == nil)
    await reads(model, on: engine) { $0.shown?.step(tie)?.step.color == "sky" }
    #expect(hues(model).filter { $0.hasPrefix("Tie") || $0.hasPrefix("Sail a") }.sorted() == ["Sail a triangle sky", "Tie a bowline sky"])
    #expect(told(telemetry).filter { $0.contains("select") || $0.contains("bulk") } == [
      "roadmap_board_select door=menu step=start", "roadmap_board_bulk count=2-5 step=recolor", "roadmap_board_select step=end via=act",
    ])
  }

  // F.31: Delete N Steps asks once. Closed unanswered, nothing goes and the selection stays; answered, the steps go in one
  // gesture the engine holds nothing of, and the selection ends.
  @Test func deleteNStepsAsksOnceAndDeletesThemAtOnce() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    try await learnToSail(model, on: engine, runner)
    let tie = try step("Tie a bowline", in: model), triangle = try step("Sail a triangle", in: model)
    model.startSelecting(nil, from: .title)
    let selection = try #require(model.selection)
    selection.steps = [triangle, tie]

    selection.askDelete()
    guard case .steps(let rows)? = model.question else {
      Issue.record("Delete N Steps asked nothing")
      return
    }
    #expect(rows.map(\.step.label).sorted() == ["Sail a triangle", "Tie a bowline"])
    model.answer(delete: false)
    #expect(model.question == nil && model.selection === selection && model.shown?.board.overall.total == 8)

    selection.askDelete()
    model.answer(delete: true)
    #expect(model.selection == nil && model.band == nil && engine.undoOffers().isEmpty)
    await reads(model, on: engine) { $0.shown?.board.overall.total == 6 }
    #expect(model.shown?.groups.map { "\($0.id.rawValue): " + $0.rows.map(\.step.label).joined(separator: ", ") } == [
      "upNext: Read the wind", "locked: Leave the dock, Sail solo", "done: Rig the boat, Name the boat parts, Choose a sailing course",
    ])
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_delete") || $0.hasPrefix("roadmap_board_bulk") } == [
      "roadmap_board_delete step=cancel view=board", "roadmap_board_delete step=confirm view=board",
      "roadmap_board_delete door=bulk step=delete view=board", "roadmap_board_bulk count=2-5 step=delete",
    ])
  }

  // F.29: a choice that holds the roadmap's one starting step cannot be deleted, which Delete says over itself as it is
  // tapped, and asks nothing; Recolor still works.
  @Test func aChoiceHoldingTheStartingStepSaysOverDeleteWhyItStays() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    try await learnToSail(model, on: engine, runner)
    let choose = try step("Choose a sailing course", in: model)
    model.startSelecting(choose, from: .menu)
    let selection = try #require(model.selection)
    #expect(model.refusing == nil)

    selection.askDelete()
    #expect(model.refusing == .deletedSteps && model.question == nil && model.band == nil)
    #expect(RoadmapModel.Refusing.deletedSteps.limit.words == "A roadmap keeps one starting step")
    selection.recolor("plum")
    await reads(model, on: engine) { $0.shown?.step(choose)?.step.color == "plum" }
    #expect(hues(model).filter { $0.hasSuffix(" plum") } == ["Choose a sailing course plum"])
    #expect(told(telemetry).filter { $0.contains("delete_refused") } == ["roadmap_board_bulk reason=last_root step=delete_refused"])
  }

  // F.29: a roadmap whose other starting step another device deletes while the question stands keeps the last one, and Delete
  // then says so over itself, as when it is tapped. The steps stay chosen.
  @Test func aChoiceASyncLeftHoldingTheLastStartingStepSaysWhyItStaysAsItsQuestionIsAnswered() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    try await learnToSail(model, on: engine, runner)
    let tree = try #require(model.shown?.id)
    guard case .committed = try runner.runAct(CreateStep(tree: tree, step: RoadmapStep.Changes(label: "Watch the tide"))) else {
      Issue.record("Watch the tide was not created")
      return
    }
    await reads(model, on: engine) { $0.shown?.board.overall.total == 9 }
    let choose = try step("Choose a sailing course", in: model), tide = try step("Watch the tide", in: model)
    model.startSelecting(choose, from: .menu)
    let selection = try #require(model.selection)
    selection.askDelete()
    #expect(model.question != nil && model.refusing == nil)

    let other = engine.device()
    engine.sync()
    let elsewhere = ActionRunner(replica: other.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    guard case .committed = try elsewhere.runAct(DeleteStep(tree: tree, step: ID(RecordID(tide)))) else {
      Issue.record("Watch the tide was not deleted")
      return
    }
    engine.sync()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
    model.answer(delete: true)
    #expect(model.refusing == .deletedSteps && model.selection === selection && selection.steps == [choose])
    await engine.settleViews()
    model.observe()
    #expect(model.shown?.board.overall.total == 8)
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_delete") || $0.hasPrefix("roadmap_board_bulk") } == [
      "roadmap_board_delete step=confirm view=board", "roadmap_board_bulk reason=last_root step=delete_refused",
    ])
  }

  // F.31: Select All takes every step of the roadmap, Done too; while Find is up it takes the matches alone. Deselect All
  // chooses none.
  @Test func selectAllTakesEveryStepTheBoardStandsFor() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = room(engine, runner, memory)
    try await learnToSail(model, on: engine, runner)
    let labels = { (steps: Set<String>) -> [String] in
      (model.shown?.tree.index.nodes ?? []).filter { steps.contains($0.id) }.map { $0.label }.sorted()
    }
    model.startSelecting(nil, from: .title)
    let selection = try #require(model.selection)

    selection.selectAll()
    #expect(labels(selection.steps) == ["Choose a sailing course", "Leave the dock", "Name the boat parts", "Read the wind", "Rig the boat",
                                        "Sail a triangle", "Sail solo", "Tie a bowline"])
    #expect(selection.holdsEveryKept)
    selection.selectAll()
    #expect(selection.steps.isEmpty)
    model.find()
    model.reading.find(kind: "olive")
    selection.selectAll()
    #expect(labels(selection.steps) == ["Sail a triangle", "Tie a bowline"])
  }

  // The steps chosen are what the Board shows: a step it stops showing is chosen no longer, and the selection ends once
  // another roadmap opens.
  @Test func aStepTheBoardStopsShowingLeavesTheSelection() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = room(engine, runner, memory)
    try await learnToSail(model, on: engine, runner)
    let (tie, wind) = (try step("Tie a bowline", in: model), try step("Read the wind", in: model))
    model.startSelecting(tie, from: .menu)
    let selection = try #require(model.selection)
    selection.steps.insert(wind)
    model.find()
    model.reading.find(kind: "olive")
    let open = try #require(model.shown)
    selection.keep(Set(model.reading.shown(in: open).groups.flatMap { $0.rows.map(\.id) }))
    #expect(selection.steps == [tie])

    guard case .committed(let other, _) = try runner.runAct(CreateRoadmap(title: "Learn Rust")) else {
      Issue.record("Learn Rust was not created")
      return
    }
    await reads(model, on: engine) { $0.roadmaps.count == 2 }
    model.open(other.tree.description, from: .menu)
    await reads(model, on: engine) { $0.shown?.listed.title == "Learn Rust" }
    #expect(model.selection == nil)
  }
}

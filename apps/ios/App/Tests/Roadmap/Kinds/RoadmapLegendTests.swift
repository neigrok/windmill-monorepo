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

@Suite(.serialized) @MainActor struct RoadmapLegendTests {
  // A phone never signed in: its engine in step mode, the runner roadmap's actions take, and what the phone remembers.
  func phone(account: String? = nil) -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: account,
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "roadmap-legend-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  // The room's model over the engine's views, with *Learn to sail* open; a band's time never ends unless a test ends it.
  func learnToSail(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry()) async throws -> RoadmapModel {
    try RoadmapFixture.plantLearnToSail(runner)
    let model = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                             telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.board.overall.total == 8 }
    return model
  }

  func reads(_ model: RoadmapModel, on engine: SteppedEngine, until holds: (RoadmapModel) -> Bool) async {
    for _ in 0..<100 where !holds(model) {
      await engine.settleViews()
      model.observe()
    }
    #expect(holds(model))
  }

  // The legend as the Kinds sheet lists it: each entry's name, hue, description and how many steps wear it.
  func entries(_ model: RoadmapModel) -> [String] {
    model.shown?.legend.entries.map { "\($0.name) \($0.hue) \($0.steps)\($0.description.isEmpty ? "" : " · " + $0.description)" } ?? []
  }

  func entry(_ name: String, in model: RoadmapModel) throws -> RoadmapLegend.Entry {
    try #require(model.shown?.legend.entries.first { $0.name == name })
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock { $0.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" } }
  }

  // Roadmap · iOS 06.1, 05.2 and 02.7: the legend is read once with the roadmap: the kinds that own their hues in the
  // roadmap's order, then the hue steps wear that no kind names, each with how many steps wear it. The step form's six
  // kinds, Recolor's and Find's kinds in use are that one value, and the Kind row of a step's Details reads it.
  @Test func theLegendIsTheKindsThenTheHuesStepsWearUnnamedWithTheirSteps() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = try await learnToSail(engine, runner, memory)
    let legend = try #require(model.shown?.legend)
    #expect(entries(model) == ["Build terracotta 3 · Things you make", "Learn olive 2 · Things you figure out", "Milestone gold 1 · Moments that matter",
                               "Sky sky 2"])
    #expect(legend.entries.map(\.id) == [.kind("build"), .kind("learn"), .kind("milestone"), .hue("sky")])
    #expect(legend.choices.map(\.name) == ["Build", "Learn", "Milestone", "Brick", "Sky", "Plum"])
    #expect(legend.inUse.map(\.name) == ["Build", "Learn", "Milestone", "Sky"] && legend.freeHue == "brick")
    #expect(legend.entries.map(\.removable) == [false, false, false, false])

    model.newStep(from: .foot)
    #expect(try #require(model.creating).kinds.map(\.name) == legend.choices.map(\.name))
  }

  // 06.3, 06.4 and 10.6b: Add Kind makes a kind at once on the next free hue, called by its hue until it is named; a name
  // and a description are written as their field leaves them, as far as the domain takes them; once every hue is had
  // there is no free hue, and a hue another entry has cannot be taken.
  @Test func addKindTakesTheNextFreeHueUntilEveryHueIsHad() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await learnToSail(engine, runner, memory, telemetry: telemetry)
    let kinds = KindsSheet(from: .details, over: try #require(model.shown?.id), in: model)

    let practice = try #require(kinds.addKind())
    await reads(model, on: engine) { $0.shown?.legend.entries.count == 5 }
    #expect(entries(model) == ["Build terracotta 3 · Things you make", "Learn olive 2 · Things you figure out", "Milestone gold 1 · Moments that matter",
                               "Brick brick 0", "Sky sky 2"])
    let named = kinds.name(practice, "Practice on the water every day")
    await reads(model, on: engine) { $0.shown?.legend.entry(named)?.name != "Brick" }
    #expect(named == practice)
    _ = kinds.describe(practice, "Hours on the water")
    _ = kinds.describe(practice, "Hours on the water")
    await reads(model, on: engine) { $0.shown?.legend.entry(practice)?.description == "Hours on the water" }
    #expect(entries(model)[3] == "Practice on the water ev brick 0 · Hours on the water")

    let safety = try #require(kinds.addKind())
    await reads(model, on: engine) { $0.shown?.legend.entries.count == 6 }
    #expect(model.shown?.legend.entry(safety)?.hue == "plum" && model.shown?.legend.freeHue == nil)
    #expect(kinds.addKind() == nil)
    #expect(kinds.recolour(.kind("learn"), to: "brick") == .kind("learn"))
    await engine.settleViews()
    model.observe()
    #expect(try entry("Learn", in: model).hue == "olive")
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_board_edit") } == [
      "roadmap_board_edit legend=add step=saved", "roadmap_board_edit legend=rename step=saved", "roadmap_board_edit legend=describe step=saved",
      "roadmap_board_edit legend=add step=saved",
    ])
  }

  // 06.2 and 06.6: a free hue chosen for a kind recolors the kind and every step that wore it; a hue no
  // kind names moves its steps to the new hue; and a name given to such a hue makes it a kind wearing that hue.
  @Test func aFreeHueRecolorsTheKindAndEveryStepThatWearsIt() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = try await learnToSail(engine, runner, memory)
    let kinds = KindsSheet(from: .details, over: try #require(model.shown?.id), in: model)
    let steps = { () -> [String] in model.shown?.tree.index.nodes.map { "\($0.label) \($0.color)" } ?? [] }

    #expect(kinds.recolour(.kind("learn"), to: "plum") == .kind("learn"))
    await reads(model, on: engine) { $0.shown?.legend.entry(.kind("learn"))?.hue == "plum" }
    #expect(steps().filter { $0.hasSuffix("plum") }.sorted() == ["Sail a triangle plum", "Tie a bowline plum"])
    #expect(model.shown?.step(model.shown?.tree.index.nodes.first { $0.label == "Tie a bowline" }?.id ?? "")?.colour == "Learn")

    #expect(kinds.recolour(.hue("sky"), to: "olive") == .hue("olive"))
    await reads(model, on: engine) { $0.shown?.legend.entry(.hue("olive")) != nil }
    #expect(steps().filter { $0.hasSuffix("olive") }.sorted() == ["Name the boat parts olive", "Read the wind olive"])
    let weather = kinds.name(.hue("olive"), "Weather")
    await reads(model, on: engine) { $0.shown?.legend.entry(weather)?.name == "Weather" }
    #expect(entries(model) == ["Build terracotta 3 · Things you make", "Learn plum 2 · Things you figure out", "Milestone gold 1 · Moments that matter",
                               "Weather olive 2"])
  }

  // 06.5: only a kind no step wears is removed, once its question is answered. Closed unanswered, it stays.
  @Test func aKindNoStepWearsIsRemovedOnceItsQuestionIsAnswered() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await learnToSail(engine, runner, memory, telemetry: telemetry)
    let kinds = KindsSheet(from: .details, over: try #require(model.shown?.id), in: model)
    let atRest = entries(model)
    _ = try #require(kinds.addKind())
    await reads(model, on: engine) { $0.shown?.legend.entries.count == 5 }
    let added = entries(model)

    kinds.askDelete(try entry("Brick", in: model))
    guard case .kind(let asked, _)? = model.question else {
      Issue.record("Delete asked nothing")
      return
    }
    #expect(asked.name == "Brick")
    model.answer(delete: false)
    await engine.settleViews()
    model.observe()
    #expect(model.question == nil && entries(model) == added)

    kinds.askDelete(try entry("Brick", in: model))
    model.answer(delete: true)
    await reads(model, on: engine) { $0.shown?.legend.entries.count == 4 }
    #expect(entries(model) == atRest && model.question == nil && model.band == nil)
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_kinds") || $0.contains("legend=remove") } == [
      "roadmap_kinds step=cancel", "roadmap_kinds step=confirm", "roadmap_board_edit legend=remove step=saved",
    ])
  }

  // 06.5 against a screen drawn a moment before: a kind a step has come to wear is not removed, as the web's legend reads
  // its live steps against a stale click.
  @Test func aRemoveOfAKindAStepHasComeToWearIsRefused() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await learnToSail(engine, runner, memory, telemetry: telemetry)
    let kinds = KindsSheet(from: .details, over: try #require(model.shown?.id), in: model)
    let brick = try #require(kinds.addKind())
    await reads(model, on: engine) { $0.shown?.legend.entry(brick)?.removable == true }
    let open = try #require(model.shown)
    let tie = try #require(open.tree.index.nodes.first { $0.label == "Tie a bowline" })
    guard case .committed = try runner.runAct(ChangeStep(tree: open.id, step: ID(RecordID(tie.id)), changes: RoadmapStep.Changes(color: "brick"))) else {
      Issue.record("Tie a bowline was not recolored")
      return
    }
    await reads(model, on: engine) { $0.shown?.legend.entry(brick)?.steps == 1 }

    kinds.remove(brick)
    await engine.settleViews()
    model.observe()
    #expect(entries(model).contains("Brick brick 1"))
    #expect(told(telemetry).filter { $0.contains("legend=remove") }.isEmpty)
  }

  // 06.2 and 06.6: a name or a colour given to a hue no kind names moves its page to an entry the legend holds only once
  // the phone's copy is read again; until then the page draws the entry it read last, so its form and the keyboard stay.
  @Test func aKindsPageDrawsTheEntryItReadUntilTheLegendHoldsTheOneItMovedTo() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = try await learnToSail(engine, runner, memory)
    let kinds = KindsSheet(from: .details, over: try #require(model.shown?.id), in: model)
    let page = RoadmapKindPage.LastRead()
    var subject = RoadmapLegend.Subject.hue("sky")
    #expect(page.read(model.shown?.legend.entry(subject))?.name == "Sky")

    subject = kinds.name(subject, "Weather")
    #expect(model.shown?.legend.entry(subject) == nil)
    #expect(page.read(model.shown?.legend.entry(subject)).map { "\($0.id) \($0.name)" } == "hue(\"sky\") Sky")
    await reads(model, on: engine) { $0.shown?.legend.entry(subject) != nil }
    #expect(page.read(model.shown?.legend.entry(subject)).map { "\($0.id) \($0.name)" } == "\(subject) Weather")

    subject = kinds.recolour(subject, to: "plum")
    #expect(page.read(model.shown?.legend.entry(subject))?.hue == "sky")
    await reads(model, on: engine) { $0.shown?.legend.entry(subject)?.hue == "plum" }
    #expect(page.read(model.shown?.legend.entry(subject))?.hue == "plum")
  }

  // F.20 and 05.2: Kinds is a page of Roadmap Details, or the sheet Edit Kinds raises over the form, each told, and the
  // sheet closes once.
  @Test func kindsOpensInDetailsOrOverTheFormAndIsToldEachWay() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await learnToSail(engine, runner, memory, telemetry: telemetry)
    model.openDetails()
    model.details?.path = [.kinds]
    model.details?.kinds.kindOpened()
    model.details?.close()
    #expect(model.details == nil && model.kinds == nil)

    model.editKinds()
    #expect(model.kinds?.door == .form && model.kinds?.tree == model.shown?.id)
    model.closeKinds()
    model.closeKinds()
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_kinds") } == [
      "roadmap_kinds door=details step=open", "roadmap_kinds step=kind", "roadmap_kinds door=form step=open", "roadmap_kinds step=close",
    ])
  }

  // The account's other phone deletes the roadmap Roadmap Details stands over while a kind's page holds words not yet
  // written: the room opens the next roadmap and Details goes, and the page's words, written as it leaves, reach no
  // roadmap, though the next one has a kind of the same id.
  @Test func aKindsPageLeftByADeleteElsewhereWritesToNoOtherRoadmap() async throws {
    let (engine, runner, memory, suite) = phone(account: "acct-1")
    defer { memory.removePersistentDomain(forName: suite) }
    let harbour = try RoadmapFixture.plantLearnToSail(runner, titled: "Harbour days")
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    let other = engine.device()
    memory.set(sail.tree.description, forKey: RoadmapModel.lastOpen)
    engine.sync()
    let model = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                             telemetry: NoopTelemetry(), wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
    model.roomOpened()
    await reads(model, on: engine) { $0.shown?.id == sail.tree }
    model.openDetails()
    let kinds = try #require(model.details?.kinds)

    let elsewhere = ActionRunner(replica: other.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    guard case .committed = try elsewhere.runAct(DeleteRoadmap(tree: sail.tree)) else {
      Issue.record("the other phone did not delete Learn to sail")
      return
    }
    engine.sync()
    await reads(model, on: engine) { $0.shown?.id == harbour.tree }
    #expect(model.details == nil)
    let harbourKinds = entries(model)
    #expect(harbourKinds == ["Build terracotta 3 · Things you make", "Learn olive 2 · Things you figure out",
                             "Milestone gold 1 · Moments that matter", "Sky sky 2"])

    #expect(kinds.name(.kind("learn"), "Study") == .kind("learn"))
    #expect(kinds.describe(.kind("learn"), "Hours on the water") == .kind("learn"))
    #expect(kinds.recolour(.hue("sky"), to: "plum") == .hue("sky"))
    await engine.settleViews()
    model.observe()
    #expect(model.shown?.id == harbour.tree && entries(model) == harbourKinds)
  }
}

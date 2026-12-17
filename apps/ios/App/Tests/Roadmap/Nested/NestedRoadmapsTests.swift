import Foundation
import Observation
import Testing
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
import SyncModelServer
import SyncSchema
import SyncTesting
import Synchronization
@testable import Windmill

// A step that opens a roadmap (Roadmap on iOS §6; Roadmap · iOS 04.6, 07.1 to 07.11b): what the room shows of it on the
// Board, the step's page and the Graph, the odd ends, going in and back on the room's one stack, attaching, changing and
// detaching with Undo, and the step form's Roadmap row, over a phone's engine in step mode on the model server.
@Suite(.serialized) @MainActor struct NestedRoadmapsTests {
  func phone() -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "acct-1",
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "roadmap-nested-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0)),
            UserDefaults(suiteName: suite)!, suite)
  }

  // *Learn to sail* with three steps done, and *Become a day skipper*, whose first step is done and whose second, *Learn to
  // sail*, opens it; the room opens on *Become a day skipper*.
  func skipper(on engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults,
               telemetry: any Telemetry = NoopTelemetry()) async throws -> (model: RoadmapModel, sail: CreateRoadmap.Result, skipper: ID<RoadmapEntry>) {
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    let skipper = try RoadmapFixture.plant(RoadmapFixture.others[1], opening: sail.tree, by: runner).tree
    engine.sync()
    memory.set(skipper.description, forKey: RoadmapModel.lastOpen)
    let model = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner,
                             phone: memory, telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
    model.roomOpened()
    await settle(model, on: engine) { $0.shown?.listed.title == "Become a day skipper" }
    return (model, sail, skipper)
  }

  // The test bundle's copy of the engine notifies no observer in the app's, so each read is asked for, until `done` holds.
  func settle(_ model: RoadmapModel, on engine: SteppedEngine, until done: (RoadmapModel) -> Bool) async {
    for _ in 0..<100 where !done(model) {
      await engine.settleViews()
      model.observe()
    }
    #expect(done(model))
  }

  // The app's engine is the test bundle's copy as well, and syncs on its own, so each read is asked for a moment apart,
  // until `done` holds.
  func settle(_ model: RoadmapModel, until done: (RoadmapModel) -> Bool) async throws {
    for _ in 0..<800 where !done(model) {
      try await Task.sleep(for: .milliseconds(10))
      model.observe()
    }
    #expect(done(model))
  }

  func row(_ label: String, in model: RoadmapModel) throws -> RoadmapModel.Row { try #require(find(label, in: model)) }

  // A step's row while a read is awaited, which may not hold it yet.
  func find(_ label: String, in model: RoadmapModel) -> RoadmapModel.Row? { model.shown?.rows.values.first { $0.step.label == label } }

  // A row as the room shows it: its group, its pill, what its page's status row and Roadmap footer say, and its foot.
  func shown(_ label: String, in model: RoadmapModel) throws -> String {
    let row = try row(label, in: model)
    let open = try #require(model.shown)
    let page = try #require(open.page(of: row.id))
    let opening = try #require(row.opening)
    let footer = [opening.rule(of: row, in: open, detaches: model.owns), open.setAside(of: row).map { RoadmapModel.Opened.markAside(relocks: $0.count) }]
    return [row.card.column.rawValue, opening.face.rawValue, opening.pill ?? "-", opening.progress ?? "-", RoadmapStepPage.detail(of: page, in: open),
            footer.compactMap { $0 }.joined(separator: " "), row.completes ? "completes" : opening.primary].joined(separator: " | ")
  }

  func told(_ telemetry: TelemetryRecorder, _ names: Set<String>) -> [String] {
    telemetry.entries.withLock {
      $0.filter { names.contains($0.name) }.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" }
    }
  }

  @Test func aStepThatOpensARoadmapShowsWhatItComesToOnTheBoardItsPageAndTheGraph() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let (model, sail, _) = try await skipper(on: engine, runner, memory)
    let learn = try row("Learn to sail", in: model)
    let opening = try #require(learn.opening)
    #expect([opening.tree, String(opening.owned), opening.face.rawValue, opening.title ?? "", "\(opening.done) of \(opening.total)"]
      == [sail.tree.description, "false", "open", "Learn to sail", "3 of 8"])
    #expect(!learn.completes && !learn.resets && model.shown?.setAside(of: learn) == nil)
    #expect(try shown("Learn to sail", in: model) == [
      "upNext", "open", "Learn to sail · 3 of 8", "3 of 8 done", "Build · 5 to go in Learn to sail",
      "Done when every step in Learn to sail is done.", "Open Roadmap",
    ].joined(separator: " | "))
    #expect(learn.opening?.gauge == 3.0 / 8 && learn.opening?.line == "3 of 8")
    #expect(model.shown?.graphLines == [learn.id: "3 of 8"])
    #expect(try row("Crew a weekend", in: model).opening == nil)

    // Every step inside done, the step is Done by its roadmap: no Reset, and the footer says why.
    for step in ["read", "tie", "leave", "tri", "solo"] { try RoadmapFixture.complete(step, of: sail, by: runner) }
    engine.sync()
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.card.column == .done }
    #expect(try shown("Learn to sail", in: model) == [
      "done", "complete", "Learn to sail · 8 of 8", "8 of 8 done", "Build", "Done because every step in Learn to sail is done.", "Open Roadmap",
    ].joined(separator: " | "))
  }

  @Test func theOddEndsReadAsTheBoardsDrawThem() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let (model, sail, skipper) = try await skipper(on: engine, runner, memory)
    guard case .committed(let night, _) = try runner.runAct(CreateRoadmap(title: "Night sailing")) else {
      Issue.record("Night sailing was not planted")
      return
    }
    let steps = try #require(model.shown?.tree.nodes)
    let (crew, day) = (try #require(steps.first { $0.label == "Crew a weekend" }?.id), try #require(steps.first { $0.label == "Skipper a day sail" }?.id))
    let solo = try #require(sail.steps.first { $0.key == "solo" }?.id)
    let writes: [AnyActAction<RoadmapRefusal>] = [
      AnyActAction(PointStep.set(tree: skipper, step: ID(RecordID(crew)), opens: night.tree)),
      AnyActAction(PointStep.set(tree: skipper, step: ID(RecordID(day)), opens: ID(RecordID("t_00000000000000ff")))),
      AnyActAction(PointStep.set(tree: sail.tree, step: solo, opens: skipper)),
    ]
    guard case .committed = try runner.runComposed(writes) else {
      Issue.record("the pointers were not set")
      return
    }
    engine.sync()
    await settle(model, on: engine) { self.find("Skipper a day sail", in: $0)?.opening != nil }

    // A roadmap with no step (07.5a), and the step's Done mark set aside while it opens one.
    #expect(try shown("Crew a weekend", in: model) == [
      "upNext", "empty", "Night sailing · No steps", "No steps", "Build · Can’t complete yet",
      "A roadmap with no steps isn’t done. Add its first. Your Done mark is set aside while it opens a roadmap, so 1 step locks again.", "Open Roadmap",
    ].joined(separator: " | "))
    // A loop (07.5b): Learn to sail's last step opens Become a day skipper back.
    #expect(try shown("Learn to sail", in: model) == [
      "locked", "loop", "Loops back", "3 of 8 done · Loops back", "Build · Needs Crew a weekend · 1 to go",
      "A loop with Become a day skipper: this never completes. Detach one side.", "Open Roadmap",
    ].joined(separator: " | "))
    // A roadmap the phone holds no copy of, and one that is not the person's (07.5c).
    #expect(try shown("Skipper a day sail", in: model) == [
      "locked", "missing", "Not found", "-", "Build · Needs Learn to sail · 2 to go",
      "This roadmap can’t be found. Choose another, or detach it.", "Choose Roadmap",
    ].joined(separator: " | "))
    #expect(try row("Skipper a day sail", in: model).opening?.leads == false)
    #expect(model.name(of: "t_00000000000000ff") == nil && model.name(of: night.tree.description) == "Night sailing")

    // Round the loop once: inside Learn to sail, the step that opens Become a day skipper, which the stack stands in
    // already, goes no deeper.
    model.goIn(try row("Learn to sail", in: model), by: .foot)
    let inside = try #require(model.inside)
    let back = try row("Sail solo", in: inside)
    #expect(back.opening?.face == .loop && back.opening.map(inside.goesIn) == false)
    inside.goIn(back, by: .foot)
    #expect(inside.inside == nil && inside.path.isEmpty)
  }

  @Test func aSubtreeIsNamedByItsStepAndOffersNoChange() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let (model, _, skipper) = try await skipper(on: engine, runner, memory)
    let day = try row("Skipper a day sail", in: model).id
    guard case .committed(let made, _) = try runner.runAct(CreateSubtree(tree: skipper, step: ID(RecordID(day)))) else {
      Issue.record("the subtree was not made")
      return
    }
    engine.sync()
    await settle(model, on: engine) { self.find("Skipper a day sail", in: $0)?.opening != nil }
    #expect(try row("Skipper a day sail", in: model).opening?.tree == made.subtree.description)
    #expect(try shown("Skipper a day sail", in: model) == [
      "locked", "empty", "Skipper a day sail · No steps", "No steps yet", "Build · Needs Learn to sail · 1 to go",
      "A roadmap with no steps isn’t done. Add its first.", "Open Subtree",
    ].joined(separator: " | "))
    let draft = StepDraft(editing: try #require(model.shown?.page(of: day)), of: skipper, by: .page, in: model)
    #expect(draft.subtree?.name == "Skipper a day sail" && draft.roadmap == nil)

    // A link to the subtree names one of the person's own, as a link to its root does; one the phone does not hold, none.
    #expect([made.subtree.description, skipper.description, "t_00000000000000ff"].map { model.ownRoot(of: $0) }
      == [skipper.description, skipper.description, nil])
  }

  @Test func goingInPushesTheRoadmapsRoomOnTheOneStackAndBackLetsItGo() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let (model, sail, _) = try await skipper(on: engine, runner, memory, telemetry: telemetry)
    let learn = try row("Learn to sail", in: model)
    model.path = [.step(learn.id, by: .card)]
    model.goIn(learn, by: .foot)
    let inside = try #require(model.inside)
    #expect(model.path == [.step(learn.id, by: .card), .roadmap(sail.tree.description, through: learn.id, by: .foot)])
    #expect(inside.depth == 1 && inside.owns && inside.outside === model && inside.links == nil)
    #expect(inside.shown?.listed.title == "Learn to sail" && inside.shown?.board.overall.done == 3)

    // A step's page inside the roadmap gone into stands after the visit that went in, a room deeper.
    let wind = try row("Read the wind", in: inside).id
    inside.path = [.step(wind, by: .card)]
    #expect(model.stack == [RoadmapModel.Stacked(depth: 0, visit: .step(learn.id, by: .card)),
                            RoadmapModel.Stacked(depth: 0, visit: .roadmap(sail.tree.description, through: learn.id, by: .foot)),
                            RoadmapModel.Stacked(depth: 1, visit: .step(wind, by: .card))])
    #expect(model.room(at: 1) === inside && model.room(at: 2) == nil)

    // What is done inside is the copy's, and the step that opens the roadmap reads it at once.
    inside.complete(try row("Read the wind", in: inside), by: .page)
    engine.sync()
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening?.done == 4 }
    #expect(inside.shown?.board.overall.done == 4 && inside.band?.says == .completed(step: "Read the wind", upNext: ["Leave the dock"], inPlace: true))

    // The system's Back pops the step's page, then the roadmap: its room goes, and the band stands on with its Undo.
    model.stack = Array(model.stack.prefix(2))
    #expect(inside.path == [] && model.inside === inside)
    model.stack = Array(model.stack.prefix(1))
    #expect(model.inside == nil && model.path == [.step(learn.id, by: .card)])
    #expect(model.band?.says == .completed(step: "Read the wind", upNext: ["Leave the dock"], inPlace: true))
    #expect(told(telemetry, ["roadmap_tree_open", "roadmap_tree_back"]) == ["roadmap_tree_open door=foot view=board", "roadmap_tree_back "])
    model.undo()
    engine.sync()
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening?.done == 3 }

    // Going in by the swipe, and the roadmap's room leaving with the roadmap switched.
    model.goIn(learn, by: .swipe)
    #expect(model.inside != nil)
    model.path = []
    #expect(model.inside == nil)
  }

  // *Spanish B1* beside them, which *Learn to sail*'s *Read the wind* opens, so a roadmap stands two rooms deep.
  func spanish(under sail: CreateRoadmap.Result, by runner: ActionRunner) throws -> CreateRoadmap.Result {
    let spanish = try RoadmapFixture.plant(RoadmapFixture.others[0], opening: sail.tree, by: runner)
    let wind = try #require(sail.steps.first { $0.key == "read" }?.id)
    guard case .committed = try runner.runAct(PointStep.set(tree: sail.tree, step: wind, opens: spanish.tree)) else {
      throw AppFailure(message: "Read the wind opens no roadmap.")
    }
    return spanish
  }

  // Into *Learn to sail* from its step, and on into *Spanish B1* from *Read the wind*'s page, where *Order at a café*'s note
  // stands open: the room two deep. A room gone into reads its roadmap from the room it was gone into from, at once.
  func twoDeep(_ model: RoadmapModel) throws -> (inside: RoadmapModel, deepest: RoadmapModel) {
    let learn = try row("Learn to sail", in: model)
    model.path = [.step(learn.id, by: .card)]
    model.goIn(learn, by: .foot)
    let inside = try #require(model.inside)
    let wind = try row("Read the wind", in: inside)
    inside.path = [.step(wind.id, by: .card)]
    inside.goIn(wind, by: .foot)
    let deepest = try #require(inside.inside)
    let order = try row("Order at a café", in: deepest).id
    deepest.path = [.step(order, by: .card), .note(of: order)]
    return (inside, deepest)
  }

  @Test func backAcrossTwoRoomsLetsEachGoTheDeepestFirstWithItsNoteSavedAndTheBandStanding() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let (model, sail, _) = try await skipper(on: engine, runner, memory, telemetry: telemetry)
    let spanish = try spanish(under: sail, by: runner)
    engine.sync()
    await settle(model, on: engine) { $0.roadmaps.count == 3 && self.find("Learn to sail", in: $0)?.opening != nil }
    let (inside, deepest) = try twoDeep(model)
    #expect(deepest.depth == 2 && model.deepest === deepest && inside.deepest === deepest && deepest.root === model)

    // An act two rooms deep shows its band on the stack's one band, and the note's words wait in its draft.
    deepest.complete(try row("Talk about last weekend", in: deepest), by: .page)
    #expect(model.band?.says == .completed(step: "Talk about last weekend", upNext: ["Tell a story"], inPlace: true))
    try #require(deepest.note).text = "Practise at the market"

    // The system's Back to the root's step page, past both rooms at once.
    model.stack = Array(model.stack.prefix(1))
    #expect(model.inside == nil && inside.inside == nil && inside.path.isEmpty && deepest.path.isEmpty && deepest.note == nil)
    #expect(try runner.read(spanish.tree.overlay) { try $0.repository(StepNote.self).all(in: .drawn) }.map(\.text) == ["Practise at the market"])
    #expect(told(telemetry, ["roadmap_tree_open", "roadmap_tree_back", "roadmap_board_workspace"]) == [
      "roadmap_tree_open door=foot view=board", "roadmap_tree_open door=foot view=board",
      "roadmap_board_workspace action=noteSave", "roadmap_tree_back ", "roadmap_tree_back ",
    ])

    // The band stood through Back, and its Undo still takes the act back.
    #expect(model.band?.says == .completed(step: "Talk about last weekend", upNext: ["Tell a story"], inPlace: true))
    model.undo()
    engine.sync()
    await settle(model, on: engine) { $0.roadmaps.first { $0.title == "Spanish B1" }?.counts?.done == 2 }
  }

  // The app leaving the front, and an account change, save a note open two rooms deep as the root's room saves its own.
  @Test func aNoteTwoRoomsDeepIsSavedAsTheAppLeavesTheFrontAndAsTheAccountChanges() async throws {
    let server = JournalModelTransport()
    let app = try LineageFlowTests().fixture(server)
    defer { app.gym.stop() }
    try await app.signIn(server.identity(email: "roadmap-nested@example.com"))
    let model = try #require(app.roadmap)
    let runner = try #require(app.runtime).roadmapRunner
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    let skipper = try RoadmapFixture.plant(RoadmapFixture.others[1], opening: sail.tree, by: runner).tree
    let spanish = try spanish(under: sail, by: runner)
    app.preferences.set(skipper.description, forKey: RoadmapModel.lastOpen)
    await app.runtime?.roadmapEngine.start()
    model.roomOpened()
    // A read made while a pull lands may hold a roadmap half pulled, which reads as not read yet: the room is read again
    // until it holds every roadmap whole.
    try await settle(model) { room in room.roadmaps.count == 3 && room.roadmaps.allSatisfy { room.account.graph($0.id) != nil } }
    let deepest = try twoDeep(model).deepest
    let note = try #require(deepest.note)
    let saved = { () throws -> [String] in try runner.read(spanish.tree.overlay) { try $0.repository(StepNote.self).all(in: .drawn) }.map(\.text) }

    note.text = "Practise at the market"
    app.background()
    #expect(try saved() == ["Practise at the market"])
    note.text = "Practise at the market, twice"
    app.beforeAccountChange()
    #expect(try saved() == ["Practise at the market, twice"])
  }

  // The model server, answering each pull for the scopes `passes` lets through, so a test lands a roadmap's tree scope
  // before its overlay.
  nonisolated final class GatedPulls: SyncTransport {
    enum Passes: Sendable {
      case all, products, trees

      func lets(_ scope: ScopeRef) -> Bool {
        switch (self, scope.kind) {
        case (.all, _), (_, .product), (_, .device), (.trees, .tree): true
        case (.products, _), (.trees, _): false
        }
      }
    }

    let base: JournalModelTransport
    let passes = Mutex(Passes.all)

    init(_ base: JournalModelTransport) { self.base = base }

    func hello(token: SessionToken?) async -> Reply<HelloResponse> { await base.hello(token: token) }
    func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> { await base.push(request, token: token) }
    func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
      let passes = passes.withLock { $0 }
      return await base.pull(PullRequest(scopes: request.scopes.filter { passes.lets($0.scope) }), token: token)
    }
    func openLive(token: SessionToken) async -> Reply<any LiveConnection> { await base.openLive(token: token) }
  }

  // Roadmaps made on this phone read as read before the account pulls them. Their tree scopes then land with the server's
  // receipt while their overlays have yet to: each still reads as read, and the room two deep keeps every screen. Once
  // the overlays land, each is read whole.
  @Test func aRoadmapMadeHereStaysReadTwoDeepWhileItsTreeScopeLandsBeforeItsOverlay() async throws {
    let server = JournalModelTransport()
    let gate = GatedPulls(server)
    let app = try LineageFlowTests().fixture(server, syncTransport: gate)
    defer { app.gym.stop() }
    try await app.signIn(server.identity(email: "roadmap-nested@example.com"))
    gate.passes.withLock { $0 = .products }
    let model = try #require(app.roadmap)
    let runner = try #require(app.runtime).roadmapRunner
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    let skipper = try RoadmapFixture.plant(RoadmapFixture.others[1], opening: sail.tree, by: runner)
    let spanish = try spanish(under: sail, by: runner)
    app.preferences.set(skipper.tree.description, forKey: RoadmapModel.lastOpen)
    await app.runtime?.roadmapEngine.start()
    model.roomOpened()
    try await settle(model) { room in room.roadmaps.count == 3 && room.roadmaps.allSatisfy { room.account.graph($0.id) != nil } }
    let (inside, deepest) = try twoDeep(model)
    let learn = try row("Learn to sail", in: model).id, wind = try row("Read the wind", in: inside).id
    let order = try row("Order at a café", in: deepest).id
    let stack = [RoadmapModel.Stacked(depth: 0, visit: .step(learn, by: .card)),
                 RoadmapModel.Stacked(depth: 0, visit: .roadmap(sail.tree.description, through: learn, by: .foot)),
                 RoadmapModel.Stacked(depth: 1, visit: .step(wind, by: .card)),
                 RoadmapModel.Stacked(depth: 1, visit: .roadmap(spanish.tree.description, through: wind, by: .foot)),
                 RoadmapModel.Stacked(depth: 2, visit: .step(order, by: .card)),
                 RoadmapModel.Stacked(depth: 2, visit: .note(of: order))]
    let stands = { (room: RoadmapModel) -> Bool in
      room.stack == stack && room.inside === inside && inside.inside === deepest && deepest.inside == nil
        && [room, inside, deepest].map { $0.shown?.listed.title } == ["Become a day skipper", "Learn to sail", "Spanish B1"]
    }
    #expect(stands(model))

    let pulled = { (room: RoadmapModel, kind: (ScopeRef) -> Bool) -> Bool in
      let views = room.views.filter { kind($0.key.scope) }.values.map(\.state)
      return views.count == 3 * (kind(sail.tree.tree) ? RoadmapModel.treeTypes.count : RoadmapModel.overlayTypes.count)
        && views.allSatisfy { if case .loaded(let held) = $0 { held.firstPullComplete && held.records.allSatisfy { $0.ru != nil } } else { false } }
    }
    let trees = { (scope: ScopeRef) -> Bool in if case .tree = scope.kind { true } else { false } }
    let overlays = { (scope: ScopeRef) -> Bool in if case .overlay = scope.kind { true } else { false } }
    gate.passes.withLock { $0 = .trees }
    app.runtime?.roadmapEngine.foreground()
    try await settle(model) { pulled($0, trees) }
    #expect(!pulled(model, overlays))
    #expect(stands(model))

    gate.passes.withLock { $0 = .all }
    app.runtime?.roadmapEngine.foreground()
    try await settle(model) { pulled($0, overlays) }
    #expect(stands(model))
  }

  // A roadmap made on this phone and synced whole, then the account signed out with Keep and signed in again: the
  // sign-out took the phone's row saying it made the roadmap, so while a pull lands its tree scope before its overlay the
  // domain reads the phone's copy of it as not read yet, where it read it before as made here.
  @Test func aRoadmapMadeHereReadAgainAfterAKeptSignOutWaitsForItsOverlay() async throws {
    let server = JournalModelTransport()
    let gate = GatedPulls(server)
    let app = try LineageFlowTests().fixture(server, syncTransport: gate)
    defer { app.gym.stop() }
    let email = "roadmap-made-again@example.com"
    try await app.signIn(server.identity(email: email))
    let model = try #require(app.roadmap)
    let runner = try #require(app.runtime).roadmapRunner
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    await app.runtime?.roadmapEngine.start()
    model.roomOpened()
    app.runtime?.roadmapEngine.foreground()
    try await settle(model) { room in room.roadmaps.first?.counts?.done == 3 }
    let made = { (runner: ActionRunner) in try runner.read(RoadmapEntry.scope) { try $0.devices(prefix: "made:").members.count } }
    #expect(try made(runner) == 1)

    await app.beginSignOut()
    await app.finishSignOut(.keep)
    gate.passes.withLock { $0 = .trees }
    try await app.signIn(server.identity(email: email))
    let again = try #require(app.runtime).roadmapRunner
    app.runtime?.roadmapEngine.foreground()
    let booted = { (scope: ScopeRef) in (try? again.read(scope) { try $0.firstPullComplete() }) == true }
    try await settle(model) { _ in booted(sail.tree.tree) }
    let read = { (made: Bool) throws -> RoadmapTree.Read in
      let listed = try #require(try again.read(RoadmapEntry.scope) { try $0.records(in: .drawn) }.first { $0.id == sail.tree.record })
      let tree = try again.read(sail.tree.tree) { try $0.records(in: .drawn) }
      let overlay = try again.read(sail.tree.overlay) { try $0.records(in: .drawn) }
      return try RoadmapTree(id: sail.tree, listed: listed, tree: tree, overlay: overlay, read: false, made: made).read
    }
    #expect(!booted(sail.tree.overlay))
    #expect(try made(again) == 0)
    #expect(try [read(try made(again) > 0), read(true)] == [.unread, .loaded])
  }

  // The room follows the replica the engine has active: through a sign-out with Keep and a sign-in back as the same
  // account, its tree scopes landing before their overlays, every view the room reads holds at each step what a read of
  // the engine finds, and the room lists the roadmaps the engine holds.
  @Test func theRoomReadsWhatTheEngineHoldsThroughAKeptSignOutAndASignInBack() async throws {
    let server = JournalModelTransport()
    let gate = GatedPulls(server)
    let telemetry = TelemetryRecorder()
    let app = try LineageFlowTests().fixture(server, syncTransport: gate, telemetry: telemetry)
    defer { app.gym.stop() }
    let email = "roadmap-follows@example.com"
    try await app.signIn(server.identity(email: email))
    let model = try #require(app.roadmap)
    let runner = try #require(app.runtime).roadmapRunner
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    await app.runtime?.roadmapEngine.start()
    model.roomOpened()
    app.runtime?.roadmapEngine.foreground()
    let holds = { (room: RoadmapModel) -> Bool in
      !room.views.isEmpty && room.views.allSatisfy { key, view in
        let held = try? runner.read(key.scope) { scope in
          RecordsView.Snapshot(records: try scope.records(in: .drawn).filter { $0.type == key.type }, firstPullComplete: try scope.firstPullComplete())
        }
        return held.map { view.state == .loaded($0) } ?? false
      }
    }
    let marks = { (room: RoadmapModel) -> Int? in
      guard case .loaded(let held)? = room.views[RoadmapModel.ViewKey(scope: sail.tree.overlay, type: StepMark.type)]?.state else { return nil }
      return held.records.count
    }
    try await settle(model) { $0.roadmaps.first?.counts?.done == 3 && holds($0) }
    #expect(marks(model) == 3)

    // Until it reads again the room still shows the account's roadmap: Complete there was planned under the account's
    // seat, so it writes nothing in the phone's own copy, the engine tells its refused commit, and the room shows and tells
    // nothing of it: no refusal of the domain's, no failure.
    let next = try #require(model.shown?.rows.values.first { $0.completes })
    await app.beginSignOut()
    await app.finishSignOut(.keep)
    #expect(model.shown?.listed.title == "Learn to sail")
    try await overtaken(telemetry) { model.complete(next, by: .page) }
    #expect(model.band == nil)
    #expect(try runner.read(sail.tree.overlay) { try $0.records(in: .drawn) }.isEmpty)
    try await settle(model) { $0.roadmaps.isEmpty && holds($0) }
    #expect(marks(model) == nil)

    // Signed in again, before the room reads the account's copy: New Roadmap on the signed-out screen it still shows was
    // planned under the signed-out seat, so it writes nothing in the account's copy and the sheet stays.
    gate.passes.withLock { $0 = .trees }
    try await app.signIn(server.identity(email: email))
    #expect(model.roadmaps.isEmpty)
    model.nameRoadmap(from: .empty)
    let late = try #require(model.newRoadmap)
    late.name = "Learn to cook"
    try await overtaken(telemetry) { late.create() }
    #expect(model.newRoadmap === late && model.band == nil)
    #expect(try runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn) }.allSatisfy { $0.id == sail.tree })
    late.cancel()
    app.runtime?.roadmapEngine.foreground()
    try await settle(model) { room in (try? runner.read(sail.tree.tree) { try $0.firstPullComplete() }) == true && marks(room) != nil && holds(room) }
    #expect(marks(model) == 0)

    gate.passes.withLock { $0 = .all }
    app.runtime?.roadmapEngine.foreground()
    try await settle(model) { $0.roadmaps.first?.counts?.done == 3 && holds($0) }
    #expect(marks(model) == 3)
  }

  // A write a sign-in or a sign-out overtook: nothing of the room's tells it, no refusal and no failure, and the engine's
  // refused commit arrives through its telemetry's queue.
  func overtaken(_ telemetry: TelemetryRecorder, _ write: () -> Void) async throws {
    let before = telemetry.entries.withLock(\.count)
    let since = { telemetry.entries.withLock { Array($0.dropFirst(before)) } }
    write()
    for _ in 0..<500 where !since().contains(where: { $0.name == "sync_commit" }) { try await Task.sleep(for: .milliseconds(10)) }
    #expect(since().filter { $0.name == "sync_commit" }.map(\.properties) == [["outcome": "refused", "code": "not-writable"]])
    #expect(since().map(\.name).filter { $0.hasPrefix("roadmap_") || $0 == "client_error" } == [])
  }

  @Test func attachingChangingAndDetachingEachTakeUndoAndADoneMarkIsSetAsideNotLost() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let (model, sail, _) = try await skipper(on: engine, runner, memory, telemetry: telemetry)
    guard case .committed(let spanish, _) = try runner.runAct(CreateRoadmap(title: "Spanish B1",
                                                                            steps: ImportedSteps(steps: [ImportedStep(key: "a", RoadmapStep.Changes(label: "Order at a café"))]))) else {
      Issue.record("Spanish B1 was not planted")
      return
    }
    engine.sync()
    await settle(model, on: engine) { $0.roadmaps.count == 3 }

    // Crew a weekend is Done by hand: attaching sets the mark aside, and Learn to sail locks again.
    #expect(model.attach(sail.tree.description, to: try row("Crew a weekend", in: model)).committed != nil)
    #expect(model.band?.says == .attached && model.band?.undo?.act == .step("attach") && model.band?.lasts == .seconds(6))
    await settle(model, on: engine) { self.find("Crew a weekend", in: $0)?.opening != nil }
    #expect(try shown("Crew a weekend", in: model) == [
      "upNext", "open", "Learn to sail · 3 of 8", "3 of 8 done", "Build · 5 to go in Learn to sail",
      "Done when every step in Learn to sail is done. Your Done mark is set aside while it opens a roadmap, so 1 step locks again.", "Open Roadmap",
    ].joined(separator: " | "))
    #expect(try row("Learn to sail", in: model).card.column == .locked)
    model.undo()
    await settle(model, on: engine) { self.find("Crew a weekend", in: $0)?.opening == nil }
    #expect(try row("Crew a weekend", in: model).card.column == .done)

    // Change: Learn to sail's step opens Spanish B1, and Undo returns it to Learn to sail.
    #expect(model.attach(spanish.tree.description, to: try row("Learn to sail", in: model)).committed != nil)
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening?.tree == spanish.tree.description }
    model.undo()
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening?.tree == sail.tree.description }

    // Detach asks nothing; the step is ordinary again, and Undo attaches it back.
    model.detach(try row("Learn to sail", in: model))
    #expect(model.band?.says == .detached(markBack: false))
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening == nil }
    #expect(try row("Learn to sail", in: model).completes)
    model.undo()
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening != nil }
    #expect(told(telemetry, ["roadmap_tree_attach", "roadmap_board_undo"]) == [
      "roadmap_tree_attach mark=kept step=attach target=root", "roadmap_board_undo act=attach outcome=ok",
      "roadmap_tree_attach mark=none step=change target=root", "roadmap_board_undo act=change outcome=ok",
      "roadmap_tree_attach mark=none step=detach", "roadmap_board_undo act=detach outcome=ok",
    ])
  }

  // A roadmap detached and attached again in one push reads as that roadmap at every read, never as one not found.
  @Test func aRoadmapDetachedAndAttachedAgainIsReadAsItselfThroughout() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let (model, sail, _) = try await skipper(on: engine, runner, memory)
    model.detach(try row("Learn to sail", in: model))
    await settle(model, on: engine) { self.find("Learn to sail", in: $0)?.opening == nil }
    #expect(model.attach(sail.tree.description, to: try row("Learn to sail", in: model)).committed != nil)
    var faces: [String] = []
    let overlay = try #require(model.shown?.id).overlay
    let pointers = { () throws -> [String] in
      try engine.drawn(overlay, StepPointer.type).map { "\($0.id) life=\(String(describing: $0.life)) values=\($0.values) pending=\($0.isPending)" }
    }
    var before: [String] = []
    for _ in 0..<20 {
      faces.append(find("Learn to sail", in: model)?.opening?.face.rawValue ?? "none")
      await engine.settleViews()
      model.observe()
      if faces.count == 10 {
        before = try pointers()
        engine.sync()
      }
    }
    let after = try pointers()
    #expect(Set(faces.dropFirst()) == ["open"], "\(faces) before \(before) after \(after)")
  }

  @Test func theFormsRoadmapRowIsWrittenWithTheStepInOneSave() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let (model, sail, skipper) = try await skipper(on: engine, runner, memory, telemetry: telemetry)

    // A new step that opens Learn to sail, made and attached in one save with one Undo.
    model.newStep(from: .foot)
    let made = try #require(model.draft)
    made.name = "Sail at night"
    made.roadmap = sail.tree.description
    #expect(made.isChanged && made.commits)
    made.save()
    #expect(model.draft == nil && model.band?.says == .created(step: "Sail at night", in: .upNext))
    await settle(model, on: engine) { self.find("Sail at night", in: $0)?.opening?.tree == sail.tree.description }

    // Edited to None, the step is ordinary again.
    let night = try row("Sail at night", in: model)
    let edit = StepDraft(editing: try #require(model.shown?.page(of: night.id)), of: skipper, by: .page, in: model)
    #expect(edit.roadmap == sail.tree.description && !edit.isChanged)
    edit.roadmap = nil
    #expect(edit.isChanged)
    edit.save()
    await settle(model, on: engine) { self.find("Sail at night", in: $0)?.opening == nil }
    model.undo()
    await settle(model, on: engine) { self.find("Sail at night", in: $0)?.opening != nil }
    #expect(told(telemetry, ["roadmap_tree_attach"]) == ["roadmap_tree_attach door=form step=attach target=root", "roadmap_tree_attach door=form step=detach"])
  }

  // Roadmap · iOS 07.7: a pasted link whose roadmap the phone's copy cannot read, as a store damaged on the phone leaves
  // it, waits as it does while the copy loads, and says nothing of the address; once a retry of the engine's reads the
  // copy, the row names the roadmap.
  @Test func aPastedLinkWhoseCopyCannotBeReadWaitsForTheEnginesRetry() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let sources = RoadmapCover.Sources(follow: { _ in .subscribed }, letGo: { _ in }, online: { true }, pulls: { true }, pulled: { _ in true }, signedIn: { true },
                                       credential: { SessionToken("session-1") }, requests: RoadmapCoverTests.Sharing(),
                                       site: URL(string: "https://windmill.works"))
    let model = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner,
                             phone: memory, telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) },
                             role: .owner(RoadmapLinks(sources: sources)))
    engine.failReads(true)
    let pasted = PastedRoadmap(sail.tree.description, room: model)
    for _ in 0..<100 where pasted.view?.state != .failed {
      await engine.settleViews()
      pasted.read()
    }
    #expect(pasted.view?.state == .failed)
    #expect(pasted.state == .reading && pasted.refusal == nil)

    engine.failReads(false)
    engine.advance(ms: 3_200)
    for _ in 0..<100 where pasted.state == .reading {
      await engine.settleViews()
      pasted.read()
    }
    #expect(pasted.state == .readable("Learn to sail") && pasted.refusal == nil)
    #expect(told(telemetry, ["roadmap_tree_attach", "client_error"]) == [
      "client_error failure_kind=storage operation=roadmap_read", "roadmap_tree_attach outcome=readable step=paste",
    ])
  }

  // Section 14's board (`RoadmapFixture.plantManyPlaces`) on this phone, each planting sent a minute after the one before,
  // and the room opened on the roadmap it names.
  func manyPlaces(on engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, board: String = "roadmap-nested-many",
                  telemetry: any Telemetry = NoopTelemetry()) async throws -> RoadmapModel {
    let opened = try await RoadmapFixture.plantManyPlaces(as: board, by: runner) {
      engine.sync()
      engine.advance(ms: 60_000)
    }
    memory.set(opened.description, forKey: RoadmapModel.lastOpen)
    let model = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner,
                             phone: memory, telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
    model.roomOpened()
    await settle(model, on: engine) { room in
      room.shown?.id.description == opened.description && room.roadmaps.count == 4 && room.shown?.rows.values.contains { $0.opening?.face == .open } == true
    }
    return model
  }

  // A roadmap of the person's by its name.
  func roadmap(_ title: String, in model: RoadmapModel) throws -> String {
    try #require(model.account.openable(from: "").first { $0.title == title }?.id)
  }

  // Attach a Roadmap's choices as the list shows them, each indented under the roadmap that holds it.
  func outline(_ choices: [AttachRoadmap.Choices.Choice], depth: Int = 0) -> [String] {
    choices.flatMap { choice in
      [String(repeating: "  ", count: depth) + [choice.name, choice.progress, choice.loop?.words].compactMap { $0 }.joined(separator: " · ")]
        + outline(choice.under, depth: depth + 1)
    }
  }

  // Roadmap · iOS 14.1 to 14.4: Attach a Roadmap lists every roadmap of the person's under the roadmap that holds it, finds
  // a name at every depth under the roadmaps above it, opens on the roadmap the step opens, and dims each roadmap a step
  // here would close a loop with, saying why: from a roadmap of the list, and from a subtree gone into.
  @Test func attachARoadmapListsEveryRoadmapUnderItsParentsWithItsLoopsDimmed() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = try await manyPlaces(on: engine, runner, memory)
    let (year, sail) = (try roadmap("My year", in: model), try roadmap("Learn to sail", in: model))
    let rig = try roadmap("Rig the boat", in: model)
    let charter = try row("Charter a boat", in: model)
    let fromHolidays = AttachRoadmap(roadmap: model, step: charter.id).choices
    #expect(outline(fromHolidays.found("")) == [
      "My year · 2 of 6 done", "  Plan a coast trip · No steps yet", "  Learn to sail · 3 of 8 done", "    Rig the boat · 5 of 5 done",
      "Holidays · 1 of 3 done · This roadmap", "Work · 1 of 5 done", "  Sail training budget · 1 of 3 done", "Reading list · 3 of 3 done",
    ])
    #expect(outline(fromHolidays.found("sail")) == [
      "My year · 2 of 6 done", "  Learn to sail · 3 of 8 done", "Work · 1 of 5 done", "  Sail training budget · 1 of 3 done",
    ])
    #expect([fromHolidays.above(sail), fromHolidays.above(rig), fromHolidays.above(year)] == [[year], [year, sail], []])
    // Change Roadmap stands with the roadmaps above the one the step opens disclosed, so its check shows; a step that opens
    // none stands with every row closed.
    #expect(AttachRoadmap(roadmap: model, step: charter.id).opened == [Array(year.utf8)])
    #expect(AttachRoadmap(roadmap: model, step: try row("Book the ferry", in: model).id).opened == [])

    model.path = [.step(charter.id, by: .card)]
    model.goIn(charter, by: .foot)
    let inside = try #require(model.inside)
    await settle(model, on: engine) { $0.inside?.shown != nil }
    let insideLearnToSail = AttachRoadmap(roadmap: inside, step: try row("Sail solo", in: inside).id)
    #expect(insideLearnToSail.from == sail)
    #expect(outline(insideLearnToSail.choices.found("")) == [
      "My year · 2 of 6 done · Holds this roadmap", "  Plan a coast trip · No steps yet", "  Learn to sail · 3 of 8 done · This roadmap",
      "    Rig the boat · 5 of 5 done", "Holidays · 1 of 3 done · Opens this roadmap", "Work · 1 of 5 done · Opens this roadmap",
      "  Sail training budget · 1 of 3 done", "Reading list · 3 of 3 done",
    ])
  }

  // Roadmap · iOS 14.5 to 14.7 and 14.10: a step that opens a subtree shows its name on the Board and its home on its page,
  // and both on the Board once another roadmap carries its name; gone into, its room goes back to the step gone through,
  // told as a roadmap gone into; every step of the subtree done, the step is done by it and the step after it opens; and a
  // subtree attached is told as one.
  @Test func aStepThatOpensASubtreeNamesItsHomeAndGoesBackToTheStepGoneThrough() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await manyPlaces(on: engine, runner, memory, telemetry: telemetry)
    let (year, sail) = (try roadmap("My year", in: model), try roadmap("Learn to sail", in: model))
    let charter = try row("Charter a boat", in: model)
    let opening = try #require(charter.opening)
    let open = try #require(model.shown)
    let page = try #require(open.page(of: charter.id))
    #expect([charter.card.column.rawValue, opening.face.rawValue, opening.pill ?? "-", opening.progress ?? "-", RoadmapStepPage.detail(of: page, in: open),
             opening.rule(of: charter, in: open, detaches: model.owns), opening.primary] == [
      "upNext", "open", "Learn to sail · 3 of 8", "In My year · 3 of 8 done", "Build · 5 to go in Learn to sail",
      "Done when every step in Learn to sail is done.", "Open Roadmap",
    ])

    model.path = [.step(charter.id, by: .card)]
    model.goIn(charter, by: .foot)
    #expect(model.path == [.step(charter.id, by: .card), .roadmap(sail, through: charter.id, by: .foot)])
    #expect(model.inside?.standing == sail)
    model.path = [.step(charter.id, by: .card)]
    #expect(model.inside == nil)

    let inside = try #require(model.account.trees.first { $0.id == sail }?.nodes)
    for label in ["Read the wind", "Tie a bowline", "Leave the dock", "Sail a triangle", "Sail solo"] {
      let step = try #require(inside.first { $0.label == label }?.id)
      guard case .committed = try runner.runAct(MarkStep.complete(tree: ID(RecordID(sail)), step: ID(RecordID(step)))) else {
        Issue.record("\(label) was not marked done")
        return
      }
    }
    engine.sync()
    await settle(model, on: engine) { self.find("Sail to the islands", in: $0)?.card.column == .upNext }
    let done = try row("Charter a boat", in: model)
    #expect([done.card.column.rawValue, done.opening?.face.rawValue, done.opening?.pill, done.opening?.progress]
      == ["done", "complete", "Learn to sail · 8 of 8", "In My year · 8 of 8 done"])

    #expect(model.attach(sail, to: try row("Sail to the islands", in: model)).committed != nil)
    #expect(model.attach(year, to: try row("Book the ferry", in: model)).committed != nil)
    guard case .committed = try runner.runAct(CreateRoadmap(title: "Learn to sail")) else {
      Issue.record("a second Learn to sail was not made")
      return
    }
    engine.sync()
    await settle(model, on: engine) { self.find("Charter a boat", in: $0)?.opening?.pill == "My year › Learn to sail · 8 of 8" }
    #expect(try row("Charter a boat", in: model).opening?.progress == "In My year · 8 of 8 done")
    #expect(told(telemetry, ["roadmap_tree_open", "roadmap_tree_back", "roadmap_subtree_open", "roadmap_subtree_back", "roadmap_tree_attach"]) == [
      "roadmap_tree_open door=foot view=board", "roadmap_tree_back ",
      "roadmap_tree_attach mark=none step=attach target=subtree", "roadmap_tree_attach mark=kept step=attach target=root",
    ])
  }

  // Roadmap · iOS 14.7 and §10: in a roadmap where one step owns a subtree and another's pointer opens it, going in is told
  // by the step gone through, and a proposal's review brings the subtree up through the step that owns it.
  @Test func aSubtreeOwnedAndOpenedInOneRoadmapIsGoneIntoByTheStepGoneThrough() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await manyPlaces(on: engine, runner, memory, board: "roadmap-nested-many-year", telemetry: telemetry)
    let year = try #require(model.shown?.id)
    let learn = try row("Learn to sail", in: model)
    let sail = try #require(learn.opening?.tree)
    guard case .committed = try runner.runAct(PointStep.set(tree: year, step: ID(RecordID(try row("Save for a boat", in: model).id)),
                                                            opens: ID(RecordID(sail)))) else {
      Issue.record("Save for a boat does not open Learn to sail")
      return
    }
    engine.sync()
    await settle(model, on: engine) { self.find("Save for a boat", in: $0)?.opening != nil }
    let save = try row("Save for a boat", in: model)

    model.path = [.step(save.id, by: .card)]
    model.goIn(save, by: .foot)
    model.path = []
    model.path = [.step(learn.id, by: .card)]
    model.goIn(learn, by: .foot)
    model.path = []
    model.bringUp(sail)
    #expect(model.path == [.roadmap(sail, through: learn.id, by: .card)])
    #expect(told(telemetry, ["roadmap_tree_open", "roadmap_tree_back", "roadmap_subtree_open", "roadmap_subtree_back"]) == [
      "roadmap_tree_open door=foot view=board", "roadmap_tree_back ",
      "roadmap_subtree_open door=foot role=owner view=board", "roadmap_subtree_back role=owner",
      "roadmap_subtree_open door=card role=owner view=board",
    ])
  }

  // Roadmap · iOS 14.11 and 14.12: deleting a roadmap counts every step elsewhere that opens it or a subtree under it, the
  // roadmaps that hold them named in the list's order and a hidden one counted last by no name; deleting the step that
  // owns a subtree says so every time, and which steps elsewhere will show Not found. Nothing is counted until the phone
  // has read every roadmap of the person's.
  @Test func aDeleteCountsTheStepsElsewhereThatOpenWhatGoes() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await manyPlaces(on: engine, runner, memory, board: "roadmap-nested-many-year", telemetry: telemetry)
    let listed = try #require(model.shown?.listed)
    let learn = try row("Learn to sail", in: model)
    let sail = try #require(learn.opening?.tree)
    model.askDelete(listed, from: .menu)
    #expect(DeleteRoadmapQuestion(roadmap: model, row: nil).asked?.openers == RoadmapModel.Openers(steps: 3, roadmaps: ["Holidays", "Work"], subtrees: true))
    model.answer(delete: false)

    model.askDelete(learn, by: .swipe)
    #expect(DeleteQuestion(roadmap: model, step: learn.id, by: [.swipe]).asked?.cost
      == "Removes this step and its subtree · 1 branch resplices. 3 steps that open it, in Holidays and Work, will show Not found.")
    model.answer(delete: false)

    // A step of a subtree whose own step is deleted still opens Learn to sail, hidden: counted, never named.
    let work = try roadmap("Work", in: model), training = try roadmap("Sail training budget", in: model)
    let budget = try #require(model.account.trees.first { $0.id == training }?.parent?.step)
    let course = try #require(model.account.trees.first { $0.id == training }?.nodes.first { $0.label == "Book the course" }?.id)
    guard case .committed = try runner.runAct(PointStep.set(tree: ID(RecordID(training)), step: ID(RecordID(course)), opens: ID(RecordID(sail)))),
          case .committed = try runner.runAct(DeleteStep(tree: ID(RecordID(work)), step: ID(RecordID(budget)))) else {
      Issue.record("Sail training budget was not hidden with a step that opens Learn to sail")
      return
    }
    engine.sync()
    await settle(model, on: engine) { $0.openers(of: sail)?.steps == 4 }
    #expect(model.openers(of: sail) == RoadmapModel.Openers(steps: 4, roadmaps: ["Holidays", "Work", nil], subtrees: false))
    #expect(DeleteQuestion.cost(followers: 0, subtree: true, openers: model.openers(of: sail))
      == "Removes this step and its subtree. 4 steps that open it, in Holidays, Work and 1 more roadmap, will show Not found.")

    // A roadmap of the person's the phone has yet to read may hold a step that opens it: no count is stated.
    model.account = RoadmapAccount(model.account.trees + [RoadmapTree(id: "t_00000000000000fe", read: .unread, own: true, meta: nil)])
    #expect(model.openers(of: sail) == nil)
    model.askDelete(listed, from: .menu)
    model.answer(delete: true)
    #expect(told(telemetry, ["roadmap_deletion"]).filter { $0.contains("held") } == ["roadmap_deletion door=menu openers=unknown step=held"])
  }

  // A delete question asked while the phone still reads a roadmap of the person's states no count, and states it once the
  // reads land: the screen that shows it draws again with the steps elsewhere it takes, and Delete Roadmap tells them.
  @Test func aDeleteAskedBeforeEveryRoadmapIsReadCountsOnceTheReadsLand() async throws {
    final class Seen: Sendable {
      let changed = Mutex(false)
    }
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let telemetry = TelemetryRecorder()
    let model = try await manyPlaces(on: engine, runner, memory, board: "roadmap-nested-many-year", telemetry: telemetry)
    let listed = try #require(model.shown?.listed)
    let learn = try row("Learn to sail", in: model)
    let stillReading = { model.account = RoadmapAccount(model.account.trees + [RoadmapTree(id: "t_00000000000000fe", read: .unread, own: true, meta: nil)]) }

    stillReading()
    model.askDelete(learn, by: .swipe)
    #expect(DeleteQuestion(roadmap: model, step: learn.id, by: [.swipe]).asked?.cost == "Removes this step and its subtree · 1 branch resplices")
    model.observe()
    #expect(DeleteQuestion(roadmap: model, step: learn.id, by: [.swipe]).asked?.cost
      == "Removes this step and its subtree · 1 branch resplices. 3 steps that open it, in Holidays and Work, will show Not found.")
    model.answer(delete: false)

    stillReading()
    model.askDelete(listed, from: .menu)
    #expect(DeleteRoadmapQuestion(roadmap: model, row: nil).asked.map { "\($0.name) \(String(describing: $0.openers))" } == "My year nil")
    let seen = Seen()
    withObservationTracking { _ = DeleteRoadmapQuestion(roadmap: model, row: nil).asked } onChange: { seen.changed.withLock { $0 = true } }
    model.observe()
    #expect(seen.changed.withLock { $0 })
    #expect(DeleteRoadmapQuestion(roadmap: model, row: nil).asked?.openers == RoadmapModel.Openers(steps: 3, roadmaps: ["Holidays", "Work"], subtrees: true))
    model.answer(delete: true)
    #expect(told(telemetry, ["roadmap_deletion"]) == [
      "roadmap_deletion door=menu step=ask", "roadmap_deletion step=confirm", "roadmap_deletion door=menu openers=some step=held",
    ])
  }

  // A step that opens a subtree under a roadmap the phone has yet to read leads into it unread, as one that opens a roadmap
  // the phone has yet to read does: Open Roadmap, never Not found.
  @Test func aPointerAtASubtreeUnderARoadmapYetToBeReadReadsUnread() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = try await manyPlaces(on: engine, runner, memory)
    let year = try roadmap("My year", in: model)
    let listed = try #require(model.shown?.listed)
    let account = RoadmapAccount(model.account.trees.map { held in
      guard held.id == year else { return held }
      return RoadmapTree(id: held.id, present: held.present, read: .unread, own: held.own, updatedAt: held.updatedAt, stampedAt: held.stampedAt,
                         parent: held.parent, meta: held.meta, nodes: held.nodes, edges: held.edges, kinds: held.kinds, marks: held.marks,
                         pointers: held.pointers)
    })
    let open = try #require(RoadmapModel.OpenRoadmap(listed, in: account))
    let charter = try #require(open.rows.values.first { $0.step.label == "Charter a boat" }?.opening)
    #expect([listed.name, charter.face.rawValue, charter.pill ?? "-", charter.primary, "\(charter.leads)"] == ["Holidays", "unread", "-", "Open Roadmap", "true"])
  }
}

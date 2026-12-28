import Foundation
import Testing
import Synchronization
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct RoadmapModelTests {
  // A phone's engine in step mode on the model server, the runner roadmap's actions take, and what the phone remembers;
  // every id it mints follows `seed`.
  func phone(account: String? = "acct-1", seed: UInt64 = 1) -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: Roadmap.registry, startMs: 1_790_424_000_000, seed: seed, account: account,
                               rules: RoadmapServerRules())
    let suite = "roadmap-model-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  // The room's model over the engine's views of every record and its runner, as the app gives them; a band's time never
  // ends unless a test ends it.
  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry(),
            wait: @escaping RoadmapModel.Wait = { _ in try await Task.sleep(for: .seconds(3_600)) }) -> RoadmapModel {
    RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                 telemetry: telemetry, wait: wait)
  }

  // *Learn to sail* with the named steps completed a minute apart, each received before the next is made, so Done,
  // newest first, has an order; the phone's next act comes a minute after the last.
  func learnToSail(on engine: SteppedEngine, _ runner: ActionRunner, done: [String] = ["choose", "parts", "rig"]) throws -> CreateRoadmap.Result {
    let planted = try RoadmapFixture.plantLearnToSail(runner, done: [])
    for step in done {
      engine.advance(ms: 60_000)
      try RoadmapFixture.complete(step, of: planted, by: runner)
      engine.sync()
    }
    engine.advance(ms: 60_000)
    return planted
  }

  func name(_ phase: RoadmapModel.Phase) -> String {
    switch phase {
    case .unread: "unread"
    case .empty: "empty"
    case .open(let open): "open \(open.listed.title ?? "")"
    case .failed: "failed"
    }
  }

  // The test bundle's copy of the engine notifies no observer in the app's, so each read is asked for; AppRuntimeTests observes.
  func shows(_ model: RoadmapModel, _ expected: String, on engine: SteppedEngine) async {
    for _ in 0..<100 where name(model.phase) != expected {
      await engine.settleViews()
      model.observe()
    }
    #expect(name(model.phase) == expected)
  }

  // The open roadmap's Board as its rows tell it: its progress, then each group with its steps' labels in order.
  func board(_ model: RoadmapModel) -> [String] {
    guard case .open(let open) = model.phase else { return [name(model.phase)] }
    return ["\(open.board.overall.done) of \(open.board.overall.total)"] + open.groups.map { (group: RoadmapModel.Group) -> String in
      "\(group.id.rawValue): " + group.rows.map(\.step.label).joined(separator: ", ")
    }
  }

  // The model reads again once the views hold every change committed so far, until its Board is the one expected.
  func shows(_ model: RoadmapModel, board expected: [String], on engine: SteppedEngine) async {
    for _ in 0..<100 {
      await engine.settleViews()
      model.observe()
      if board(model) == expected { break }
    }
    #expect(board(model) == expected)
  }

  // The model reads again until its list holds the roadmaps expected, by their titles in its order.
  func shows(_ model: RoadmapModel, roadmaps expected: [String], on engine: SteppedEngine) async {
    for _ in 0..<100 where model.roadmaps.map({ $0.title ?? "" }) != expected {
      await engine.settleViews()
      model.observe()
    }
    #expect(model.roadmaps.map { $0.title ?? "" } == expected)
  }

  func row(_ label: String, in model: RoadmapModel) throws -> RoadmapModel.Row {
    guard case .open(let open) = model.phase else { throw AppFailure(message: "no roadmap is open") }
    return try #require(open.groups.flatMap(\.rows).first { $0.step.label == label })
  }

  // A step's page as its parts tell it: its row with what the room offers on it, the steps it requires and the steps it
  // opens with the group each stands in and what a Locked one owes, and how many steps Reset would lock again.
  func page(_ label: String, in model: RoadmapModel) throws -> [String] {
    guard case .open(let open) = model.phase else { throw AppFailure(message: "no roadmap is open") }
    let step = try row(label, in: model).id
    let page = try #require(open.page(of: step))
    let told = { (row: RoadmapModel.Row) -> String in
      "\(row.step.label) \(row.card.column.rawValue)\(row.card.needs.map { " \($0.toGo) to go" } ?? "")"
    }
    let offers = "\(page.row.completes ? " completes" : "")\(page.row.resets ? " resets" : "")\(page.row.deletes ? " deletes" : "")"
    return ["\(told(page.row)) [\(page.row.kind?.label ?? page.row.step.color)]\(offers)",
            "requires: " + page.requires.map(told).joined(separator: ", "), "opens: " + page.opens.map(told).joined(separator: ", "),
            page.offers.resetRelocks.map { "Reset relocks \($0)" } ?? "no Reset"]
  }

  // The delete question the model holds, as its parts tell it.
  func asked(_ model: RoadmapModel) -> String {
    switch model.question {
    case nil: return "nothing"
    case .step(let row, let door): return "step \(row.step.label) by \(door.rawValue)"
    case .steps(let rows): return "steps \(rows.map(\.step.label).joined(separator: ", "))"
    case .kind(let entry, _): return "kind \(entry.name)"
    case .roadmap(let roadmap, let place):
      let also = model.openers(of: roadmap.id).map { $0.steps == 0 ? "" : ", with \($0.steps) steps in \($0.roadmaps.map { $0 ?? "a hidden roadmap" }.joined(separator: " and "))\($0.subtrees ? " or its subtrees" : "")" } ?? ", openers unknown"
      return "roadmap \(roadmap.title ?? "") from \(place.rawValue)\(also)"
    case .folder(let folder, let place): return "folder \(folder.name) from \(place.rawValue)"
    }
  }

  // The room's waits, which end when the test ends them, so a completed step stays as long as the test needs.
  final class Waits: Sendable {
    let held = Mutex<[(time: Duration, waiting: CheckedContinuation<Void, Never>)]>([])

    func wait(_ time: Duration) async {
      await withCheckedContinuation { waiting in held.withLock { $0.append((time, waiting)) } }
    }

    // Every wait of `time` ends, one begun a moment before too.
    func end(_ time: Duration) async {
      for _ in 0..<100 { await Task.yield() }
      for _ in 0..<1_000 where held.withLock({ $0.allSatisfy { $0.time != time } }) { await Task.yield() }
      let ended = held.withLock { held in
        defer { held.removeAll { $0.time == time } }
        return held.filter { $0.time == time }
      }
      for each in ended { each.waiting.resume() }
      for _ in 0..<100 { await Task.yield() }
    }
  }

  // The Board's rows as they stand on screen, completed ones in their places while they settle.
  func standing(_ model: RoadmapModel) throws -> [String] {
    model.reading.shown(in: try #require(model.shown)).groups.map { (group: RoadmapModel.Group) -> String in
      "\(group.id.rawValue): " + group.rows.map(\.step.label).joined(separator: ", ")
    }
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock { $0.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" } }
  }

  @Test func theRoomListsThePersonsRoadmapsNewestFirstAndOpensTheNewestOrTheOneLastOpen() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let basics = ImportedSteps(steps: [ImportedStep(key: "first", RoadmapStep.Changes(label: "Basics"))])
    guard case .committed(let older, _) = try runner.runAct(CreateRoadmap(title: "Learn Rust", steps: basics)) else {
      Issue.record("Learn Rust was not created")
      return
    }
    engine.sync()
    engine.advance(ms: 60_000)
    let newer = try RoadmapFixture.plantLearnToSail(runner).tree
    engine.sync()

    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    let listed = model.roadmaps.map { (roadmap: ListedRoadmap) -> String in
      "\(roadmap.id) \(roadmap.title ?? "") \(roadmap.counts.map { "\($0.done) of \($0.total)" } ?? "")"
    }
    #expect(listed == ["\(newer) Learn to sail 3 of 8", "\(older.tree) Learn Rust 0 of 1"])
    #expect(memory.string(forKey: RoadmapModel.lastOpen) == newer.description)

    memory.set(older.tree.description, forKey: RoadmapModel.lastOpen)
    let reopened = room(engine, runner, memory)
    reopened.roomOpened()
    await shows(reopened, "open Learn Rust", on: engine)
    #expect(reopened.roadmaps.map(\.id) == [newer.description, older.tree.description])
  }

  // The room counts the person's roadmaps as the store does: none, two and a subtree while the room has yet to read what any
  // holds, and one under a delete that can still be undone.
  @Test func theRoomCountsThePersonsRoadmapsAsTheStoreDoes() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let model = room(engine, runner, memory)
    let counts = { () async throws -> [Int] in
      await engine.settleViews()
      model.observe()
      let stored = try runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn).count { $0.parent == nil } }
      return [model.rootCount, stored, model.roadmaps.count]
    }
    model.roomOpened()
    #expect(try await counts() == [0, 0, 0])

    let sail = try learnToSail(on: engine, runner)
    let solo = try #require(sail.steps.first { $0.key == "solo" }?.id)
    let basics = ImportedSteps(steps: [ImportedStep(key: "first", RoadmapStep.Changes(label: "Basics"))])
    guard case .committed = try runner.runAct(CreateSubtree(tree: sail.tree, step: solo)),
          case .committed(let rust, _) = try runner.runAct(CreateRoadmap(title: "Learn Rust", steps: basics)) else {
      Issue.record("no subtree or no roadmap")
      return
    }
    var read = try await counts()
    #expect(read == [2, 2, 0])
    for _ in 0..<100 where read != [2, 2, 2] { read = try await counts() }
    #expect(read == [2, 2, 2])

    let holding = ActionRunner(replica: engine.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: true)
    guard case .committed = try holding.runAct(DeleteRoadmap(tree: rust.tree)) else {
      Issue.record("Learn Rust was not deleted")
      return
    }
    #expect(try await counts() == [1, 1, 1])
  }

  // The roadmaps made on this phone are asked for once their views have landed, and not at each landing before.
  @Test func aFirstOpeningReadsTheMadeRowsOnce() async throws {
    let (engine, planting, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, planting)
    let counted = ReadCountingReplica(engine.replica)
    let model = room(engine, ActionRunner(replica: counted, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    model.roomOpened()
    await engine.settleViews()

    counted.forget()
    for _ in 0..<5 { model.observe() }
    let landing = counted.asked
    counted.forget()
    await shows(model, "open Learn to sail", on: engine)
    let opening = counted.asked

    #expect(landing == .init(), "\(landing)")
    #expect(opening == .init(reads: 3, loads: 3, clockReads: 3), "the made rows, the landing note and the kept drafts, each once: \(opening)")
  }

  // Read as the app starts, the room opens on what it holds with nothing more read. Until then it tells nothing, and keeps no
  // roadmap as the one last open: the first pull may bring a later one yet.
  @Test func aRoomReadAsTheAppStartsOpensOnWhatItHoldsAndTellsNothingBefore() async throws {
    let (engine, planting, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let planted = try learnToSail(on: engine, planting)
    memory.set([planted.tree.description: RoadmapModel.Lens.graph.rawValue], forKey: RoadmapModel.lastLens)
    let counted = ReadCountingReplica(engine.replica), telemetry = TelemetryRecorder()
    let model = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) },
                             runner: ActionRunner(replica: counted, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
                             phone: memory, telemetry: telemetry)
    model.start()
    await shows(model, "open Learn to sail", on: engine)
    let ahead = (told: telemetry.entries.withLock { $0.map(\.name) }, kept: memory.string(forKey: RoadmapModel.lastOpen))

    counted.forget()
    model.start()
    model.roomOpened()

    #expect(ahead.told == [] && ahead.kept == nil)
    #expect(counted.asked == .init(), "\(counted.asked)")
    #expect(telemetry.entries.withLock { $0.map(\.name) } == ["roadmap_room_opened", "roadmap_view_switch"])
    #expect(memory.string(forKey: RoadmapModel.lastOpen) == planted.tree.description)
  }

  // Signed out, no server has received any of the phone's roadmaps, so the title menu lists them by the newest stamp the
  // phone holds of each: the roadmap made last comes first. The phone's seed mints the second a larger id than the first,
  // so their ids stand the other way round.
  @Test func aPhoneNeverSignedInListsTheRoadmapMadeLastFirst() async throws {
    let (engine, runner, memory, suite) = phone(account: nil, seed: 2)
    defer { memory.removePersistentDomain(forName: suite) }
    let basics = ImportedSteps(steps: [ImportedStep(key: "first", RoadmapStep.Changes(label: "Basics"))])
    for (made, title) in ["Learn Rust", "Learn to sail"].enumerated() {
      if made > 0 { engine.advance(ms: 60_000) }
      guard case .committed = try runner.runAct(CreateRoadmap(title: title, steps: basics)) else {
        Issue.record("\(title) was not created")
        return
      }
    }

    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, roadmaps: ["Learn to sail", "Learn Rust"], on: engine)
    #expect(model.roadmaps.map { $0.updatedAt == nil } == [true, true])
    #expect(model.roadmaps.map(\.id) == model.roadmaps.map(\.id).sorted { $1.utf8.lexicographicallyPrecedes($0.utf8) })
  }

  // The Board is the domain's read of the open roadmap: its groups, what a Locked step needs and what an Up next step
  // unlocks, each row with the kind that names its colour and what the room offers on it.
  @Test func theOpenRoadmapsBoardIsTheDomainsReadOfLearnToSail() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let tree = try learnToSail(on: engine, runner).tree
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    guard case .open(let open) = model.phase else { return }
    #expect(open.listed.id == tree.description)
    #expect("\(open.board.overall.done) of \(open.board.overall.total)" == "3 of 8")

    let label = { (step: String) -> String in open.tree.step(step)?.label ?? "" }
    let rows = open.groups.flatMap { (group: RoadmapModel.Group) -> [String] in
      group.rows.map { (row: RoadmapModel.Row) -> String in
        let needs = row.card.needs.map { " needs \(label($0.first)) and \($0.extra) more with \($0.toGo) to go" } ?? ""
        let unlocks = row.card.unlocks.map { " unlocks \(label($0.first)) and \($0.extra) more" } ?? ""
        let offers = "\(row.completes ? " completes" : "")\(row.resets ? " resets" : "")\(row.deletes ? " deletes" : "")"
        return "\(group.id.rawValue): \(row.step.label) [\(row.kind?.label ?? row.step.color)]\(needs)\(unlocks)\(offers)"
      }
    }
    #expect(rows == [
      "upNext: Read the wind [sky] unlocks Leave the dock and 0 more completes deletes",
      "upNext: Tie a bowline [Learn] completes deletes",
      "locked: Leave the dock [Build] needs Read the wind and 0 more with 1 to go deletes",
      "locked: Sail a triangle [Learn] needs Leave the dock and 0 more with 2 to go deletes",
      "locked: Sail solo [Milestone] needs Sail a triangle and 1 more with 4 to go deletes",
      "done: Rig the boat [Build] resets deletes",
      "done: Name the boat parts [sky] resets deletes",
      "done: Choose a sailing course [Build] resets",
    ])
    #expect(open.effects(of: [String]()).kept == open.tree.nodes.first { $0.label == "Choose a sailing course" }?.id)
    let followers = ["Name the boat parts", "Read the wind", "Sail solo"].map { (step: String) -> Int in
      open.effects(of: [open.tree.nodes.first { $0.label == step }?.id ?? ""]).follow.count
    }
    #expect(followers == [3, 1, 0])
  }

  @Test func aPhoneWithNoRoadmapSaysSoOnlyOnceItsListIsWhole() async throws {
    let (signedOut, localRunner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let local = room(signedOut, localRunner, memory)
    local.roomOpened()
    await shows(local, "empty", on: signedOut)
    #expect(local.roadmaps.isEmpty)

    let (signedIn, accountRunner, _, _) = phone()
    let account = room(signedIn, accountRunner, memory)
    account.roomOpened()
    await signedIn.settleViews()
    account.observe()
    #expect(name(account.phase) == "unread" && account.views.values.allSatisfy { $0.state != .loading })
    signedIn.sync()
    await shows(account, "empty", on: signedIn)
  }

  @Test func aReadTheRoomCannotMakeStopsItReportsOnceAndTryAgainReadsAnew() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    struct Unreadable: Error {}
    let telemetry = TelemetryRecorder()
    let unreadable = Mutex(true)
    let model = RoadmapModel(records: { scope, type in
      if unreadable.withLock({ $0 }) { throw Unreadable() }
      return try engine.records(scope, type, .drawn, visibleOnly: false)
    }, runner: runner, phone: memory, telemetry: telemetry)
    model.roomOpened()
    #expect(name(model.phase) == "failed")
    model.retry()
    #expect(name(model.phase) == "failed")
    #expect(told(telemetry) == ["roadmap_room_opened ", "client_error failure_kind=unexpected operation=roadmap_read"])

    unreadable.withLock { $0 = false }
    model.retry()
    await shows(model, "empty", on: engine)
  }

  // A view the engine cannot read from the phone's copy, as a store damaged on the phone leaves it: the room says it could
  // not load the roadmap, Try Again says so again, and the room reports once as storage; once a retry of the engine's reads
  // the copy, the room shows the roadmap by itself.
  @Test func aViewTheEngineCannotReadStopsTheRoomUntilTheEngineReadsItAgain() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    engine.failReads(true)
    model.roomOpened()
    await shows(model, "failed", on: engine)
    model.retry()
    #expect(name(model.phase) == "failed")
    #expect(told(telemetry) == ["roadmap_room_opened ", "client_error failure_kind=storage operation=roadmap_read"])

    engine.failReads(false)
    engine.advance(ms: 3_200)
    await shows(model, "open Learn to sail", on: engine)
  }

  // Roadmap · iOS F.5 and F.6: a step completed on the Board keeps its place while its two seconds run, the roadmap already
  // counting it. Taken back there it is not done, on the account's other phone too; left, it goes to Done and the step it
  // unlocked climbs onto the card, washed.
  @Test func aStepCompletedOnTheBoardStaysUntilItsTimeEndsOrASecondTapTakesTheMarkBack() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let waits = Waits()
    let model = room(engine, runner, memory, telemetry: telemetry, wait: waits.wait)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)

    model.complete(try row("Read the wind", in: model), by: .ring)
    let completed = ["4 of 8", "upNext: Leave the dock, Tie a bowline", "locked: Sail a triangle, Sail solo",
                     "done: Read the wind, Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: completed, on: engine)
    #expect(try standing(model) == Array(atRest.dropFirst()))
    #expect(model.band == nil && model.felt?.touch == .success)

    let other = engine.device()
    let elsewhere = room(other, ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    engine.sync()
    elsewhere.roomOpened()
    await shows(elsewhere, board: completed, on: other)

    model.takeBack(try row("Read the wind", in: model))
    await shows(model, board: completed, on: engine)
    await waits.end(BoardSettling.ignoresTap)
    model.takeBack(try row("Read the wind", in: model))
    // The copy still reads the step Done, and the Board holds its row until it no longer does.
    #expect(board(model) == completed && model.reading.settling.completed.isEmpty)
    #expect(try standing(model) == Array(atRest.dropFirst()))
    await shows(model, board: atRest, on: engine)
    #expect(model.reading.settling.stood == nil && model.felt?.touch == .impact)
    engine.sync()
    await shows(elsewhere, board: atRest, on: other)

    model.complete(try row("Read the wind", in: model), by: .menu)
    await shows(model, board: completed, on: engine)
    await waits.end(BoardSettling.stays)
    #expect(try standing(model) == Array(completed.dropFirst()))
    #expect(model.reading.settling.washed == [try row("Leave the dock", in: model).id])
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_complete door=ring", "roadmap_board_step_action action=reset surface=board",
      "roadmap_board_complete door=menu",
    ])
  }

  // Roadmap · iOS F.6: signed out the phone alone holds the marks, and a second tap takes a completion back there too.
  @Test func aCompletionMadeSignedOutIsTakenBackOnThePhone() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let waits = Waits()
    let model = room(engine, runner, memory, wait: waits.wait)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)

    model.complete(try row("Tie a bowline", in: model), by: .menu)
    await shows(model, board: ["4 of 8", "upNext: Read the wind", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Tie a bowline, Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    await waits.end(BoardSettling.ignoresTap)
    model.takeBack(try row("Tie a bowline", in: model))
    await shows(model, board: atRest, on: engine)
    #expect(model.reading.settling.stood == nil)
  }

  // Roadmap · iOS F.5 and 01.12: the last step completed, the Board stands as it was drawn, and says every step is done only
  // once the row has left.
  @Test func theLastStepCompletedMovesNothingOnTheBoardUntilItsTimeEnds() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner, done: ["choose", "parts", "rig", "read", "tie", "leave", "tri"])
    let waits = Waits()
    let model = room(engine, runner, memory, wait: waits.wait)
    model.roomOpened()
    let done = "Sail a triangle, Leave the dock, Tie a bowline, Read the wind, Rig the boat, Name the boat parts, Choose a sailing course"
    await shows(model, board: ["7 of 8", "upNext: Sail solo", "done: " + done], on: engine)

    model.complete(try row("Sail solo", in: model), by: .ring)
    await shows(model, board: ["8 of 8", "done: Sail solo, " + done], on: engine)
    #expect(try standing(model) == ["upNext: Sail solo", "done: " + done])
    #expect(try !model.reading.shown(in: #require(model.shown)).everyStepDone)

    await waits.end(BoardSettling.stays)
    #expect(try standing(model) == ["done: Sail solo, " + done])
    #expect(try model.reading.shown(in: #require(model.shown)).everyStepDone)
  }

  // Roadmap · iOS F.5: a completion is said, with the way to take it back, and its row stays in its place as long as
  // VoiceOver stands on it and two seconds more.
  @Test func aCompletedRowVoiceOverStandsOnStaysUntilItMovesOn() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let waits = Waits()
    let model = room(engine, runner, memory, wait: waits.wait)
    model.roomOpened()
    let atRest = ["upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: ["3 of 8"] + atRest, on: engine)
    let completed = ["upNext: Leave the dock, Tie a bowline", "locked: Sail a triangle, Sail solo",
                     "done: Read the wind, Rig the boat, Name the boat parts, Choose a sailing course"]

    model.reading.settling.heard = try row("Read the wind", in: model).id
    model.complete(try row("Read the wind", in: model), by: .menu)
    #expect(model.said?.words == "Done. Use the Reset action to take it back.")
    await shows(model, board: ["4 of 8"] + completed, on: engine)
    await waits.end(BoardSettling.stays)
    #expect(try standing(model) == atRest)

    model.reading.settling.heard = nil
    #expect(try standing(model) == atRest)
    await waits.end(BoardSettling.stays)
    #expect(try standing(model) == completed)
  }

  // Roadmap · iOS F.27, 03.8 and 03.9: the question, closed unanswered, writes nothing; answered, the step alone goes, and
  // nothing of the delete is held: the account hears of it at once, and the engine keeps nothing to take it back with.
  @Test func aStepsDeleteAsksOnceAndIsReleasedAsItIsWritten() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)

    model.askDelete(try row("Read the wind", in: model).id, by: .swipe)
    #expect(asked(model) == "step Read the wind by swipe")
    model.answer(delete: false)
    #expect(model.question == nil && engine.undoOffers().isEmpty)

    model.askDelete(try row("Read the wind", in: model).id, by: .menu)
    model.answer(delete: true)
    #expect(model.band == nil && engine.undoOffers().isEmpty)
    let deleted = ["3 of 7", "upNext: Leave the dock, Tie a bowline", "locked: Sail a triangle, Sail solo",
                   "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: deleted, on: engine)

    let other = engine.device()
    let elsewhere = room(other, ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    engine.sync()
    elsewhere.roomOpened()
    await shows(elsewhere, board: deleted, on: other)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_delete step=cancel view=board", "roadmap_board_delete step=confirm view=board",
      "roadmap_board_delete door=menu step=delete view=board",
    ])
  }

  // Roadmap · iOS 02.12's rule at the room's door: the one step that follows nothing is kept, and the band says why.
  @Test func aRoadmapKeepsItsOneStartingStep() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    try RoadmapFixture.plantLearnToSail(runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    let atRest = board(model)

    model.delete(try row("Choose a sailing course", in: model), by: .menu)
    #expect(model.band == .refused(.keepsStartingStep))
    #expect(engine.undoOffers().isEmpty)
    await shows(model, board: atRest, on: engine)
    #expect(told(telemetry) == ["roadmap_room_opened ", "roadmap_write_refused refusal=startingStep write=DeleteNode"])
  }

  // What the domain refuses is told with its kind and shows nothing; a commit that fails is reported and shows nothing.
  @Test func aWriteTheDomainRefusesOrTheStoreFailsLeavesTheBoardAsItWas() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    guard case .committed(let harbour, _) = try runner.runAct(CreateRoadmap(title: "Harbour days", steps: ImportedSteps(steps: [ImportedStep(key: "berth", RoadmapStep.Changes(label: "Find a berth"))]))),
          let tie = sail.steps.first(where: { $0.key == "tie" })?.id,
          case .committed = try runner.runAct(PointStep.set(tree: sail.tree, step: tie, opens: harbour.tree)) else {
      Issue.record("the roadmaps were not planted")
      return
    }
    memory.set(sail.tree.description, forKey: RoadmapModel.lastOpen)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    let atRest = board(model)

    let opens = try row("Tie a bowline", in: model)
    #expect(!opens.completes && !opens.resets && opens.deletes)
    model.complete(opens, by: .menu)
    #expect(model.band == nil)

    let read = try row("Read the wind", in: model)
    engine.failNextCommit()
    model.complete(read, by: .swipe)
    #expect(model.band == nil)

    memory.set(harbour.tree.description, forKey: RoadmapModel.lastOpen)
    await shows(model, "open Harbour days", on: engine)
    model.complete(read, by: .swipe)
    #expect(model.band == nil)

    memory.set(sail.tree.description, forKey: RoadmapModel.lastOpen)
    await shows(model, "open Learn to sail", on: engine)
    await shows(model, board: atRest, on: engine)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_write_refused refusal=invalid write=mark", "client_error failure_kind=storage operation=roadmap_write",
      "roadmap_write_refused refusal=gone write=mark",
    ])
  }

  // Roadmap · iOS 03.1, 03.5 and 03.6: a step's page is the row its Board group shows, found by the step's id, with the
  // steps it requires and the steps it opens in the roadmap's order, and what Reset would return to Locked.
  @Test func aStepsPageIsItsBoardRowWithTheStepsItRequiresAndOpens() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    guard case .open(let open) = model.phase else { return }

    #expect(try page("Read the wind", in: model) == [
      "Read the wind upNext [sky] completes deletes", "requires: Name the boat parts done", "opens: Leave the dock locked 1 to go", "no Reset",
    ])
    #expect(try page("Sail solo", in: model) == [
      "Sail solo locked 4 to go [Milestone] deletes", "requires: Sail a triangle locked 2 to go, Tie a bowline upNext", "opens: ", "no Reset",
    ])
    #expect(try page("Name the boat parts", in: model) == [
      "Name the boat parts done [sky] resets deletes", "requires: Choose a sailing course done",
      "opens: Rig the boat done, Read the wind upNext, Tie a bowline upNext", "Reset relocks 2",
    ])
    #expect(try page("Choose a sailing course", in: model) == [
      "Choose a sailing course done [Build] resets", "requires: ", "opens: Name the boat parts done", "Reset relocks 0",
    ])
    let listed = open.groups.flatMap(\.rows)
    #expect(listed.map { (row: RoadmapModel.Row) -> String in open.step(row.id)?.step.label ?? "" } == listed.map(\.step.label))
    #expect(open.step("s_missing") == nil && open.page(of: "s_missing") == nil)
  }

  // A page pushed on the room's stack is told once, by the row that opened it and the group its step stands in, and
  // going back tells nothing. A step another phone deletes while its page is open takes the stack back to the Board.
  @Test func aPagePushedIsToldOnceAndAStepThatGoesTakesTheStackBackToTheBoard() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let planted = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    let read = RoadmapModel.Visit.step(try row("Read the wind", in: model).id, by: .card)
    let leave = RoadmapModel.Visit.step(try row("Leave the dock", in: model).id, by: .step)

    model.path.append(read)
    model.path.append(leave)
    model.path.removeLast()
    #expect(model.path == [read])
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_step_open column=upNext door=card surface=document",
      "roadmap_board_step_open column=locked door=step surface=document",
    ])

    // A change that leaves every open page's step standing leaves the stack as it is.
    model.complete(try row("Tie a bowline", in: model), by: .swipe)
    await shows(model, board: ["4 of 8", "upNext: Read the wind", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Tie a bowline, Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(model.path == [read])

    model.path.append(leave)
    let other = engine.device()
    engine.sync()
    let elsewhere = ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    guard let wind = planted.steps.first(where: { $0.key == "read" })?.id,
          case .committed = try elsewhere.runAct(DeleteStep(tree: planted.tree, step: wind)) else {
      Issue.record("the other phone did not delete Read the wind")
      return
    }
    engine.sync()
    await shows(model, board: ["4 of 7", "upNext: Leave the dock", "locked: Sail a triangle, Sail solo",
                               "done: Tie a bowline, Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(model.path.isEmpty)
  }

  // Roadmap · iOS S.1, S.4 and S.5: Complete on a step's page keeps the page, which then reads Done and offers Reset for the
  // moment the Board under it keeps the row. Reset asks nothing: the step is Up next again and what it had opened is Locked, on the
  // account's other phone too, while a step already done stays Done.
  @Test func completeAndResetOnAStepsPageKeepThePage() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)
    let read = RoadmapModel.Visit.step(try row("Read the wind", in: model).id, by: .card)
    model.path = [read]

    model.complete(try row("Read the wind", in: model), by: .page)
    await shows(model, board: ["4 of 8", "upNext: Leave the dock, Tie a bowline", "locked: Sail a triangle, Sail solo",
                               "done: Read the wind, Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(try page("Read the wind", in: model) == [
      "Read the wind done [sky] resets deletes", "requires: Name the boat parts done", "opens: Leave the dock upNext", "Reset relocks 1",
    ])
    #expect(model.path == [read] && model.band == nil && model.reading.settling.completed.count == 1)

    model.reset(try row("Read the wind", in: model).id, by: .page)
    await shows(model, board: atRest, on: engine)
    #expect(try page("Read the wind", in: model) == [
      "Read the wind upNext [sky] completes deletes", "requires: Name the boat parts done", "opens: Leave the dock locked 1 to go", "no Reset",
    ])
    #expect(model.path == [read])

    let named = RoadmapModel.Visit.step(try row("Name the boat parts", in: model).id, by: .card)
    model.path = []
    model.path = [named]
    model.reset(try row("Name the boat parts", in: model).id, by: .page)
    let reset = ["2 of 8", "upNext: Name the boat parts", "locked: Read the wind, Tie a bowline, Leave the dock, Sail a triangle, Sail solo",
                 "done: Rig the boat, Choose a sailing course"]
    await shows(model, board: reset, on: engine)
    #expect(try page("Name the boat parts", in: model) == [
      "Name the boat parts upNext [sky] completes deletes", "requires: Choose a sailing course done",
      "opens: Rig the boat done, Read the wind locked 1 to go, Tie a bowline locked 1 to go", "no Reset",
    ])
    #expect(model.path == [named])

    let other = engine.device()
    let elsewhere = room(other, ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    engine.sync()
    elsewhere.roomOpened()
    await shows(elsewhere, board: reset, on: other)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_step_open column=upNext door=card surface=document",
      "roadmap_board_step_action action=complete surface=document", "roadmap_board_step_action action=reset surface=document",
      "roadmap_board_step_open column=done door=card surface=document", "roadmap_board_step_action action=reset surface=document",
    ])
  }

  // S.4, S.11: a step's … menu reads nothing of the phone's copy, so one that stands open is not drawn anew under a finger
  // as the copy is read again with another step changed; what it offers is another value once the menu says more.
  @Test func aReadingThatChangesAnotherStepLeavesAStepsMenuAsItWasDrawn() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let other = engine.device()
    let elsewhere = ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    let (parts, tie) = (try row("Name the boat parts", in: model).id, try row("Tie a bowline", in: model).id)
    let drawn = try #require(model.shown?.page(of: parts)).offers
    #expect(drawn == RoadmapModel.OpenStep.Offers(step: parts, resetRelocks: 2, isPublic: false, deletes: true))

    let isDrawnAnew = Mutex(false)
    withObservationTracking { _ = StepMenu(roadmap: model, offers: drawn).body } onChange: { isDrawnAnew.withLock { $0 = true } }
    engine.sync()
    guard case .committed = try elsewhere.runAct(ChangeStep(tree: sail.tree, step: ID(RecordID(tie)), changes: .init(label: "Tie a bowline twice"))) else {
      Issue.record("the other phone did not rename Tie a bowline")
      return
    }
    engine.sync()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline twice", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(!isDrawnAnew.withLock { $0 } && model.shown?.page(of: parts)?.offers == drawn)

    guard case .committed = try elsewhere.runAct(SetVisibility(tree: sail.tree, visibility: "public")) else {
      Issue.record("the other phone did not make the roadmap public")
      return
    }
    engine.sync()
    for _ in 0..<100 where !model.isPublic {
      await engine.settleViews()
      model.observe()
    }
    #expect(model.shown?.page(of: parts)?.offers == RoadmapModel.OpenStep.Offers(step: parts, resetRelocks: 2, isPublic: true, deletes: true))
  }

  // A … menu left open says what its step was as it opened, and an act takes the step as it is by then. Reset on a step
  // reset elsewhere has nothing to write and says nothing; on one that now opens a roadmap the domain refuses it, and the
  // refusal is told. Delete Step asks of what is now the one starting step, and the band says why its answer is refused. On
  // a step that is gone Reset, Delete Step and Edit Details do nothing.
  @Test func anActOfAMenuLeftOpenTakesItsStepAsItIsByThen() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner, done: ["choose", "parts", "rig", "read"])
    let step = { (key: String) throws -> ID<RoadmapStep> in try #require(sail.steps.first { $0.key == key }).id }
    let (choose, parts, rig, read) = (try step("choose"), try step("parts"), try step("rig"), try step("read"))
    let berth = ImportedSteps(steps: [ImportedStep(key: "berth", RoadmapStep.Changes(label: "Find a berth"))])
    guard case .committed = try runner.runAct(ChangePrerequisites(tree: sail.tree, step: rig, remove: [parts])),
          case .committed(let harbour, _) = try runner.runAct(CreateRoadmap(title: "Harbour days", steps: berth)) else {
      Issue.record("the roadmaps were not planted")
      return
    }
    memory.set(sail.tree.description, forKey: RoadmapModel.lastOpen)
    let other = engine.device()
    let elsewhere = ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)
    let menus = try [choose, parts, rig, read].map { step in try #require(model.shown?.page(of: step.description)).offers }
    #expect(menus.map { "\($0.resetRelocks != nil) \($0.deletes)" } == ["true true", "true true", "true true", "true true"])

    guard case .committed = try elsewhere.runAct(MarkStep.reset(tree: sail.tree, step: read)),
          case .committed = try elsewhere.runAct(PointStep.set(tree: sail.tree, step: parts, opens: harbour.tree)),
          case .committed = try elsewhere.runAct(DeleteStep(tree: sail.tree, step: rig)) else {
      Issue.record("the other phone did not change the three steps")
      return
    }
    engine.sync()
    for _ in 0..<100 where model.shown?.step(rig.description) != nil {
      await engine.settleViews()
      model.observe()
    }
    let changed = board(model)
    #expect(try row("Read the wind", in: model).resets == false && row("Name the boat parts", in: model).opening != nil)

    model.reset(read.description, by: .page)
    model.reset(rig.description, by: .page)
    model.askDelete(rig.description, by: .page)
    model.edit(rig.description, from: .page)
    #expect(model.question == nil && model.stepDetails == nil && told(telemetry) == ["roadmap_room_opened "])

    model.reset(parts.description, by: .page)
    #expect(model.band == nil)
    model.askDelete(choose.description, by: .page)
    #expect(asked(model) == "step Choose a sailing course by page")
    model.answer(delete: true)
    #expect(model.band == .refused(.keepsStartingStep))
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_write_refused refusal=invalid write=mark", "roadmap_board_step_action action=delete surface=document",
      "roadmap_board_delete step=confirm view=board", "roadmap_write_refused refusal=startingStep write=DeleteNode",
    ])
    await engine.settleViews()
    model.observe()
    #expect(board(model) == changed)
  }

  // Roadmap · iOS 03.7 to 03.9: Delete Step on a step's page asks there; answered, the step goes and the room stands on the
  // Board; and the roadmap's one starting step offers no Delete.
  @Test func deletingAStepFromItsPageAsksThereAndReturnsToTheBoard() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)
    #expect(try row("Choose a sailing course", in: model).deletes == false)
    let read = try row("Read the wind", in: model)
    let visit = RoadmapModel.Visit.step(read.id, by: .card)
    model.path = [visit]

    model.askDelete(read.id, by: .page)
    #expect(asked(model) == "step Read the wind by page")
    model.answer(delete: false)
    #expect(model.question == nil && model.path == [visit])

    model.askDelete(read.id, by: .page)
    model.answer(delete: true)
    #expect(model.path.isEmpty && model.band == nil && engine.undoOffers().isEmpty)
    await shows(model, board: ["3 of 7", "upNext: Leave the dock, Tie a bowline", "locked: Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_step_open column=upNext door=card surface=document",
      "roadmap_board_step_action action=delete surface=document", "roadmap_board_delete step=cancel view=board",
      "roadmap_board_step_action action=delete surface=document", "roadmap_board_delete step=confirm view=board",
      "roadmap_board_delete door=page step=delete view=board",
    ])
  }

  // Roadmap · iOS 02.15 and 01.12: a roadmap with no step has no group, and one whose every step is done is Done alone.
  @Test func theBoardAtItsEndsHasNoGroupOrDoneAlone() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    guard case .committed = try runner.runAct(CreateRoadmap(title: "Night sailing")) else {
      Issue.record("Night sailing was not planted")
      return
    }
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["0 of 0"], on: engine)
    guard case .open(let empty) = model.phase else { return }
    #expect(!empty.everyStepDone && empty.effects(of: [String]()).kept == nil)

    engine.advance(ms: 60_000)
    _ = try learnToSail(on: engine, runner, done: ["choose", "parts", "rig", "read", "tie", "leave", "tri"])
    memory.removeObject(forKey: RoadmapModel.lastOpen)
    let done = "Sail a triangle, Leave the dock, Tie a bowline, Read the wind, Rig the boat, Name the boat parts, Choose a sailing course"
    await shows(model, board: ["7 of 8", "upNext: Sail solo", "done: \(done)"], on: engine)
    #expect(model.shown?.everyStepDone == false)

    model.complete(try row("Sail solo", in: model), by: .swipe)
    await shows(model, board: ["8 of 8", "done: Sail solo, \(done)"], on: engine)
    #expect(model.shown?.everyStepDone == true)
  }

  // One band: a newer one replaces the one showing and has its own six seconds, after which it leaves.
  @Test func aNewerBandReplacesTheOneShowingAndLeavesWhenItsTimeIsOver() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    try RoadmapFixture.plantLearnToSail(runner)
    let time = Mutex<[CheckedContinuation<Void, Never>]>([])
    let model = room(engine, runner, memory) { _ in await withCheckedContinuation { waiting in time.withLock { $0.append(waiting) } } }
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)

    model.show(.noText)
    for _ in 0..<1_000 where time.withLock({ $0.count }) < 1 { await Task.yield() }
    model.show(.refused(.full))
    for _ in 0..<1_000 where time.withLock({ $0.count }) < 2 { await Task.yield() }

    time.withLock { $0.removeFirst() }.resume()
    for _ in 0..<100 { await Task.yield() }
    #expect(model.band == .refused(.full))
    time.withLock { $0.removeFirst() }.resume()
    for _ in 0..<1_000 where model.band != nil { await Task.yield() }
    #expect(model.band == nil)
  }

  // Roadmap · iOS 01.3 and 01.4: a roadmap chosen in the title menu or in All Roadmaps is the open one, on its Board at
  // rest, and the one a relaunch opens; choosing the open one only returns to its Board, and All Roadmaps is told as
  // it is pushed.
  @Test func aRoadmapChosenIsTheOpenOneOnItsBoardAtRestAndTheOneARelaunchOpens() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let basics = ImportedSteps(steps: [ImportedStep(key: "first", RoadmapStep.Changes(label: "Basics"))])
    guard case .committed(let rust, _) = try runner.runAct(CreateRoadmap(title: "Learn Rust", steps: basics)) else {
      Issue.record("Learn Rust was not created")
      return
    }
    engine.sync()
    engine.advance(ms: 60_000)
    let sail = try learnToSail(on: engine, runner).tree
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)

    model.path = [.step(try row("Read the wind", in: model).id, by: .card)]
    model.open(rust.tree.description, from: .menu)
    #expect(name(model.phase) == "open Learn Rust" && model.path.isEmpty)
    #expect(memory.string(forKey: RoadmapModel.lastOpen) == rust.tree.description)

    model.path = [.roadmaps]
    model.open(rust.tree.description, from: .list)
    #expect(name(model.phase) == "open Learn Rust" && model.path.isEmpty)
    model.path = [.roadmaps]
    model.open(sail.description, from: .list)
    #expect(name(model.phase) == "open Learn to sail" && model.path.isEmpty)
    model.open("t_missing", from: .menu)
    #expect(name(model.phase) == "open Learn to sail" && memory.string(forKey: RoadmapModel.lastOpen) == sail.description)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_step_open column=upNext door=card surface=document", "roadmap_sheet door=menu step=switch",
      "roadmap_sheet step=open", "roadmap_sheet step=open", "roadmap_sheet door=list step=switch",
    ])

    let relaunched = room(engine, runner, memory)
    relaunched.roomOpened()
    await shows(relaunched, "open Learn to sail", on: engine)
  }

  // Roadmap · iOS F.20: a name typed in Roadmap Details is written as its field is left, without the blanks around it,
  // and the account's other phone reads it. The same name writes nothing, an emptied field takes the old name back, and
  // the field holds as much of a long name as the domain takes. The sheet closed on a name still being typed writes it
  // too.
  @Test func aNameTypedInRoadmapDetailsIsWrittenAndAnEmptiedFieldTakesTheOldOneBack() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)

    model.openDetails()
    let details = try #require(model.details)
    details.name = " Learn to sail well "
    details.commitName()
    #expect(details.name == "Learn to sail well")
    await shows(model, "open Learn to sail well", on: engine)
    details.commitName()
    details.name = "  "
    details.commitName()
    #expect(details.name == "Learn to sail well")
    details.name = String(repeating: "a", count: 201)
    #expect(details.name == String(repeating: "a", count: 200))
    details.name = "Learn to sail well"
    let other = engine.device()
    let elsewhere = room(other, ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    engine.sync()
    elsewhere.roomOpened()
    await shows(elsewhere, "open Learn to sail well", on: other)
    #expect(board(elsewhere).first == "3 of 8")

    details.name = "Learn to sail alone"
    details.close()
    #expect(model.details == nil)
    await shows(model, "open Learn to sail alone", on: engine)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_sheet step=details", "roadmap_sheet step=rename", "roadmap_sheet step=rename",
    ])
  }

  // Roadmap · iOS 01.4 and 01.10, on a row of All Roadmaps: the question names the step of another roadmap that opens
  // this one and, closed unanswered, writes nothing; answered, the roadmap goes at once and the list stays, the open
  // roadmap as it was, and on the account's other phone the step that opened it goes with it.
  @Test func deletingARoadmapFromTheListTakesTheStepThatOpenedIt() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let berth = ImportedSteps(steps: [ImportedStep(key: "berth", RoadmapStep.Changes(label: "Find a berth"))])
    guard case .committed(let harbour, _) = try runner.runAct(CreateRoadmap(title: "Harbour days", steps: berth)) else {
      Issue.record("Harbour days was not created")
      return
    }
    engine.sync()
    engine.advance(ms: 60_000)
    let sail = try learnToSail(on: engine, runner)
    guard let tie = sail.steps.first(where: { $0.key == "tie" })?.id,
          case .committed = try runner.runAct(PointStep.set(tree: sail.tree, step: tie, opens: harbour.tree)) else {
      Issue.record("Tie a bowline does not open Harbour days")
      return
    }
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, roadmaps: ["Learn to sail", "Harbour days"], on: engine)
    let listed = try #require(model.roadmaps.last)
    #expect(model.openers(of: sail.tree.description) == RoadmapModel.Openers(steps: 0, roadmaps: [], subtrees: false))
    model.path = [.roadmaps]

    model.askDelete(listed, from: .list)
    #expect(asked(model) == "roadmap Harbour days from list, with 1 steps in Learn to sail")
    model.answer(delete: false)
    #expect(model.question == nil && model.roadmaps.count == 2)

    model.askDelete(listed, from: .list)
    model.answer(delete: true)
    #expect(model.band == nil && engine.undoOffers().isEmpty)
    await shows(model, roadmaps: ["Learn to sail"], on: engine)
    #expect(name(model.phase) == "open Learn to sail" && model.path == [.roadmaps])

    let other = engine.device()
    let elsewhere = room(other, ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    engine.sync()
    elsewhere.roomOpened()
    let without = ["3 of 7", "upNext: Read the wind", "locked: Leave the dock, Sail a triangle, Sail solo",
                   "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(elsewhere, board: without, on: other)
    await shows(elsewhere, roadmaps: ["Learn to sail"], on: other)
    await shows(model, board: without, on: engine)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_sheet step=open", "roadmap_deletion door=list step=ask", "roadmap_deletion step=cancel",
      "roadmap_deletion door=list step=ask", "roadmap_deletion step=confirm", "roadmap_deletion door=list openers=some step=delete",
    ])
  }

  // Roadmap · iOS 01.10, 01.11 and F.20: Delete Roadmap in Roadmap Details takes the open roadmap, Details closes, and the
  // room moves to the most recent other one. The last roadmap gone leaves the room with none, All Roadmaps closed.
  @Test func deletingTheOpenRoadmapMovesTheRoomToTheNext() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let basics = ImportedSteps(steps: [ImportedStep(key: "first", RoadmapStep.Changes(label: "Basics"))])
    guard case .committed(let rust, _) = try runner.runAct(CreateRoadmap(title: "Learn Rust", steps: basics)) else {
      Issue.record("Learn Rust was not created")
      return
    }
    engine.sync()
    engine.advance(ms: 60_000)
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "open Learn to sail", on: engine)

    model.openDetails()
    model.askDelete(try #require(model.shown).listed, from: .details)
    #expect(asked(model) == "roadmap Learn to sail from details")
    model.answer(delete: true)
    #expect(model.details == nil && model.band == nil)
    await shows(model, "open Learn Rust", on: engine)
    #expect(model.roadmaps.map { $0.title ?? "" } == ["Learn Rust"] && memory.string(forKey: RoadmapModel.lastOpen) == rust.tree.description)

    model.path = [.roadmaps]
    model.delete(try #require(model.shown).listed, from: .list)
    await shows(model, "empty", on: engine)
    #expect(model.path.isEmpty)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_sheet step=details", "roadmap_deletion door=details step=ask", "roadmap_deletion step=confirm",
      "roadmap_deletion door=details openers=none step=delete", "roadmap_sheet step=open", "roadmap_deletion door=list openers=none step=delete",
    ])
  }
}

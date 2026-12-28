import Foundation
import Testing
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct RoomFoldersTests {
  // A phone's engine in step mode on the model server, the runner roadmap's actions take, and what the phone remembers.
  func phone() -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: Roadmap.registry, startMs: 1_790_424_000_000, account: "acct-1", rules: RoadmapServerRules())
    let suite = "room-folders-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry()) -> RoadmapModel {
    RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                 telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
  }

  func folder(_ name: String, guide: String = "", _ runner: ActionRunner) throws -> ID<RoadmapFolder> {
    guard case .committed(let made, _) = try runner.runAct(CreateFolder(name: name, guide: guide)) else { throw AppFailure(message: "\(name) was not made.") }
    return made.folder
  }

  // A roadmap of two steps, the first done, received before the next is made, so the list has an order.
  @discardableResult
  func roadmap(_ title: String, in folder: ID<RoadmapFolder>? = nil, on engine: SteppedEngine, _ runner: ActionRunner) throws -> CreateRoadmap.Result {
    let steps = ImportedSteps(steps: ["one", "two"].map { ImportedStep(key: $0, RoadmapStep.Changes(label: "Step \($0)")) })
    guard case .committed(let made, _) = try runner.runAct(CreateRoadmap(title: title, steps: steps, folder: folder)),
          case .committed = try runner.runAct(MarkStep.complete(tree: made.tree, step: made.steps[0].id)) else {
      throw AppFailure(message: "\(title) was not made.")
    }
    engine.sync()
    engine.advance(ms: 60_000)
    return made
  }

  // What All Roadmaps draws, a row a line: each folder with its count, then each roadmap with its second line.
  func list(_ model: RoadmapModel, finding query: String = "") -> String {
    let listing = RoadmapListing(model.roadmaps, in: model.account.folders, finding: query)
    return (listing.folders.map { "[\($0.folder.name)] \($0.count)" } + listing.rows.map { "\($0.listed.name) | \($0.detail ?? "")" }).joined(separator: "\n")
  }

  // The model reads again once the views hold every change committed so far, until its list is the one expected.
  func shows(_ model: RoadmapModel, _ expected: String, on engine: SteppedEngine) async {
    for _ in 0..<100 where list(model) != expected {
      await engine.settleViews()
      model.observe()
    }
    #expect(list(model) == expected)
  }

  // The alert that comes back does once this one has let go.
  func alertReturns(_ model: RoadmapModel) async {
    for _ in 0..<100 where model.folders.naming == nil { await Task.yield() }
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock {
      $0.filter { $0.name == "roadmap_folder" }.map { $0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " ") }
    }
  }

  // Roadmap · iOS FI.1 and FI.11: folders by name with their counts, then the roadmaps in none; with eight roadmaps nothing
  // is found, and with nine words find through every folder, which each row then names.
  @Test func allRoadmapsShowsFoldersFirstAndFindsThroughThem() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let windmill = try folder("Windmill", runner)
    let health = try folder("Health", runner)
    for title in ["Sail", "Paint", "Cook"] { try roadmap(title, on: engine, runner) }
    for title in ["Run", "Sleep"] { try roadmap(title, in: health, on: engine, runner) }
    for title in ["Windmill web", "Windmill app", "Launch"] { try roadmap(title, in: windmill, on: engine, runner) }

    let model = room(engine, runner, memory)
    model.roomOpened()
    let rest = "[Health] 2\n[Windmill] 3\nCook | 1 of 2 done\nPaint | 1 of 2 done\nSail | 1 of 2 done"
    await shows(model, rest, on: engine)
    #expect(list(model, finding: "wind") == rest)

    try roadmap("Windsurf", on: engine, runner)
    await shows(model, "[Health] 2\n[Windmill] 3\nWindsurf | 1 of 2 done\nCook | 1 of 2 done\nPaint | 1 of 2 done\nSail | 1 of 2 done", on: engine)
    #expect(list(model, finding: " WIND ") == "Windsurf | 1 of 2 done\nWindmill app | Windmill · 1 of 2 done\nWindmill web | Windmill · 1 of 2 done")
  }

  // FI.7 and FI.8: a folder made from the Move sheet takes its roadmap in the same write. A name another folder holds, in any
  // case, brings the alert back with the words typed and why, and a blank one makes nothing.
  @Test func aTakenNameBringsTheAlertBackAndAFreeOneFilesTheRoadmap() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try folder("Windmill", runner)
    try roadmap("Sail", on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "[Windmill] 0\nSail | 1 of 2 done", on: engine)

    let sail = try #require(model.roadmaps.first)
    model.folders.move(sail)
    model.folders.nameNew(filing: sail, from: .move)
    model.folders.naming?.name = "  "
    #expect(model.folders.naming?.names == false)
    model.folders.naming?.name = "windmill "
    model.folders.commitName()
    await alertReturns(model)
    #expect(model.folders.naming?.name == "windmill " && model.folders.naming?.refusal?.words == "You already have a folder named Windmill.")
    #expect(model.folders.moving?.id == sail.id && model.band == nil)

    model.folders.naming?.name = "Water"
    model.folders.commitName()
    #expect(model.folders.naming == nil && model.folders.moving == nil)
    await shows(model, "[Water] 1\n[Windmill] 0", on: engine)
    #expect(told(telemetry) == ["door=move step=new", "door=move step=taken", "door=move step=create"])
  }

  // FI.9: the delete question's words, for one roadmap and for several, with the steps elsewhere that lead into them, and for
  // a folder with its guide alone; one that holds neither goes unasked. Delete Folder Only leaves the roadmaps in none, and
  // the other answer takes them, the open one among them, and the folder's page with them.
  @Test func deletingAFolderKeepsItsRoadmapsOrTakesThem() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let windmill = try folder("Windmill", guide: "Small steps.", runner)
    let health = try folder("Health", guide: "Sleep first.", runner)
    _ = try folder("Garden", runner)
    let app = try roadmap("App", in: windmill, on: engine, runner)
    let web = try roadmap("Web", in: windmill, on: engine, runner)
    let sail = try roadmap("Sail", on: engine, runner)
    try roadmap("Run", in: health, on: engine, runner)
    guard case .committed = try runner.runAct(PointStep.set(tree: sail.tree, step: sail.steps[1].id, opens: app.tree)),
          case .committed = try runner.runAct(PointStep.set(tree: web.tree, step: web.steps[1].id, opens: app.tree)) else {
      Issue.record("No step opens App")
      return
    }
    engine.sync()
    memory.set(app.tree.description, forKey: RoadmapModel.lastOpen)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "[Garden] 0\n[Health] 1\n[Windmill] 2\nSail | 1 of 2 done", on: engine)
    let question = { (name: String) throws -> String? in
      let id = try #require(model.account.folders.named(name)).id
      return DeleteFolderQuestion(roadmap: model, folder: id, from: .folder).asked.map { "\($0.name), \($0.roadmaps): \($0.message)" }
    }

    model.path = [.roadmaps]
    model.folders.askDelete(try #require(model.account.folders.named("Garden")), from: .list)
    #expect(model.question == nil)
    await shows(model, "[Health] 1\n[Windmill] 2\nSail | 1 of 2 done", on: engine)

    model.path = [.roadmaps, .folder(health.description)]
    model.folders.askDelete(try #require(model.account.folders.named("Health")), from: .folder)
    #expect(try question("Health") == "Health, 1: Keep its 1 roadmap, or delete it too. You can’t undo this.")
    model.answerUngroup()
    #expect(model.path == [.roadmaps])
    await shows(model, "[Windmill] 2\nSail | 1 of 2 done\nRun | 1 of 2 done", on: engine)

    #expect(model.shown?.listed.name == "App")
    model.path = [.roadmaps, .folder(windmill.description)]
    model.folders.askDelete(try #require(model.account.folders.named("Windmill")), from: .folder)
    #expect(try question("Windmill") == "Windmill, 2: Keep its 2 roadmaps, or delete them too. That also removes 1 step elsewhere that leads there. You can’t undo this.")
    model.answer(delete: false)
    #expect(model.question == nil && model.path == [.roadmaps, .folder(windmill.description)])
    model.folders.askDelete(try #require(model.account.folders.named("Windmill")), from: .folder)
    model.answer(delete: true)
    #expect(model.path == [.roadmaps])
    engine.sync()
    await shows(model, "Sail | 1 of 1 done\nRun | 1 of 2 done", on: engine)
    #expect(model.shown?.listed.name == "Sail" && model.path == [.roadmaps])

    #expect(DeleteFolderQuestion.message(roadmaps: 0, openers: 0, words: false) == "Its guide goes with it. You can’t undo this.")
    #expect(told(telemetry) == [
      "count=0 door=list step=ask", "count=0 door=list openers=none step=delete",
      "count=1 step=open", "count=1 door=folder step=ask", "count=1 door=folder step=ungroup",
      "count=2-5 step=open", "count=2-5 door=folder step=ask", "door=folder step=cancel", "count=2-5 door=folder step=ask", "count=2-5 door=folder openers=some step=delete",
    ])
  }

  // FI.4: a folder's guide is written on the roadmap's guide page, blank words as none, and stands first among the guides from
  // above in a roadmap of the folder.
  @Test func aFoldersGuideIsWrittenOnceAndReadFirstInItsRoadmaps() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let windmill = try folder("Windmill", runner)
    try roadmap("App", in: windmill, on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "[Windmill] 1", on: engine)
    let write = { (words: String) throws in
      model.folders.openGuide(of: try #require(model.folders.listed.first), from: .folder)
      let sheet = try #require(model.folders.guide)
      sheet.edit(via: .edit)
      sheet.type(words)
      sheet.save()
      model.folders.closeGuide()
    }
    let above = { model.shown?.guidesAbove.map { "\($0.title): \($0.text)" } }
    #expect(above() == [])

    try write("Small steps.")
    for _ in 0..<100 where above() == [] {
      await engine.settleViews()
      model.observe()
    }
    #expect(above() == ["Windmill: Small steps."] && model.folders.guide == nil)

    try write("  \n ")
    for _ in 0..<100 where above() != [] {
      await engine.settleViews()
      model.observe()
    }
    #expect(above() == [] && model.account.folders.listed.map(\.guide) == [""])
    let guided = telemetry.entries.withLock { $0.filter { $0.name == "roadmap_guide" }.map { "\($0.properties["step"] ?? "") \($0.properties["target"] ?? "")" } }
    #expect(guided == ["open folder", "edit folder", "save folder", "open folder", "edit folder", "save folder"])
  }

  // Two phones each make a folder of one name before either saw the other's. This one's page is open as the elder arrives: it
  // stands on the elder, which takes the roadmap once the younger is let go, silently. A folder ungrouped elsewhere takes its
  // page alone, and All Roadmaps stays.
  @Test func twinsSettleSilentlyAndAFolderGoneElsewhereTakesItsPage() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let other = engine.device()
    let elsewhere = ActionRunner(replica: other.replica, registry: Roadmap.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let elder = try folder("Windmill", elsewhere)
    engine.advance(ms: 60_000)
    let younger = try folder("windmill", runner)
    let steps = ImportedSteps(steps: [ImportedStep(key: "one", RoadmapStep.Changes(label: "Step one"))])
    guard case .committed = try runner.runAct(CreateRoadmap(title: "Sail", steps: steps, folder: younger)) else {
      Issue.record("Sail was not made")
      return
    }

    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "[windmill] 1", on: engine)
    model.path = [.roadmaps, .folder(younger.description)]
    engine.sync()
    await shows(model, "[Windmill] 1", on: engine)
    for _ in 0..<100 where !model.account.folders.twins.isEmpty {
      await engine.settleViews()
      model.observe()
    }
    #expect(model.account.folders.twins.isEmpty && model.roadmaps.first?.folder == elder.description && model.band == nil)
    #expect(model.path == [.roadmaps, .folder(elder.description)] && list(model) == "[Windmill] 1")

    engine.sync()
    guard case .committed = try elsewhere.runAct(UngroupFolder(folder: elder)) else {
      Issue.record("Windmill was not ungrouped elsewhere")
      return
    }
    engine.sync()
    await shows(model, "Sail | 0 of 1 done", on: engine)
    #expect(model.path == [.roadmaps])
  }
}

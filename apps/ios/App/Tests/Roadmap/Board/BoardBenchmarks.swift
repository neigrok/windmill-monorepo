import Foundation
import Testing
import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
@testable import Windmill

// The Board's budget (Roadmap on iOS §5: from the tap that opens a roadmap of 5,000 steps to the Board's first frame is
// under a second) on the 5,000-step handbook, planted through the domain as the simulator's board plants it: the
// room's read of the open roadmap, which is the Board's work before it draws, and the Board read again under each
// query a person asks of it. Each measure prints one `bench` line beside its budget with the share of the budget it
// used, and fails when it passes it. A query's read, which Find takes at every key, is held to a frame at 60 a second,
// the frame the keystroke's redraw stands in. The domain's reading after a change, which the room takes on the main
// actor, is held to a frame after a change of marks alone and to the web's 50 ms after a change of the roadmap's
// records. The budgets are held here on the Mac that runs the simulator: the share says how wide the margin is for a
// phone, which is slower. The screen's own benchmark, `RoadmapBoardBenchmarks`, measures the first frame and a scroll.
// Recolor and Delete N Steps, and a paste of a thousand steps, are measured as the acts they write, against the App Hang
// report's two seconds; a roadmap planted at its cap is reported beside them. The suite runs only under
// WM_BOARD_BENCH=1, which `Tools/board_bench.sh` sets on a Release-configuration build.
@Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["WM_BOARD_BENCH"] == "1", "the Board's benchmarks run under WM_BOARD_BENCH=1"))
@MainActor struct BoardBenchmarks {
  // A roadmap's records as the room's views hold them: its entry in the person's list, and every record of its tree scope
  // and of their overlay of it.
  struct Held {
    let listed: Record?
    let tree: [Record]
    let overlay: [Record]

    // The tree scope's records as its views hand them over, the same records while the views keep them.
    var views: [RecordsView.Snapshot] { [RecordsView.Snapshot(records: tree, firstPullComplete: true)] }
  }

  // The handbook planted on a phone in memory, as the simulator's board plants it.
  func plantedHandbook() throws -> (phone: Harness, planted: CreateRoadmap.Result) {
    let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    return (phone, try RoadmapFixture.plantHandbook(phone.runner))
  }

  func records(of id: ID<RoadmapEntry>, on phone: Harness) throws -> Held {
    Held(listed: try phone.runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).record(id, in: .drawn) },
         tree: try phone.runner.read(id.tree) { try $0.records(in: .drawn) },
         overlay: try phone.runner.read(id.overlay) { try $0.records(in: .drawn) })
  }

  // The domain's reading of a roadmap from its records, as the room's model takes it at every change: the roadmap's
  // records over the tree scope `scopes` holds while its records stand, the account, the graph, the Board, the legend,
  // the effects, the openings and the guides.
  func domainReading(of id: ID<RoadmapEntry>, _ held: Held, over scopes: inout RoadmapModel.TreeScopes) throws -> BoardRead {
    let tree = try RoadmapTree(id: id, listed: held.listed, scope: scopes.scope(of: id, in: held.views), overlay: held.overlay)
    let account = RoadmapAccount([tree])
    let graph = try #require(account.graph(id.description))
    _ = (LegendRead(tree), EffectsRead(graph, ids: [String]()).kept, account.openings(of: id.description), account.guides(id.description))
    return BoardRead(graph)
  }

  func ms(_ duration: Duration) -> Double {
    Double(duration.components.seconds) * 1_000 + Double(duration.components.attoseconds) / 1e15
  }

  // One measure's line: its samples' spread, whether the median holds the budget and how much of it the median used.
  func report(_ measure: String, _ samples: [Double], budgetMs: Double) -> Bool {
    let sorted = samples.sorted()
    let median = sorted[sorted.count / 2]
    print(String(format: "bench [simulator] board · %@: n=%d min=%.2fms p50=%.2fms max=%.2fms | budget p50 ≤ %.1fms → %@, %.0f%% of it",
                 measure, sorted.count, sorted[0], median, sorted[sorted.count - 1], budgetMs, median > budgetMs ? "OVER" : "under",
                 median / budgetMs * 100))
    return median <= budgetMs
  }

  // §5: the room's read of the open roadmap, as the model takes it at every change of the phone's copy: the domain's
  // records of it from its views' records, the account's read, the domain's Board and legend, every step's row, the
  // groups and what follows each step.
  @Test func theRoomsReadOfFiveThousandStepsIsTakenWithinTheFirstFramesSecond() throws {
    let (phone, planted) = try plantedHandbook()
    let held = try records(of: planted.tree, on: phone)
    var reading: [Double] = []
    for _ in 0..<5 {
      let began = ContinuousClock.now
      let account = RoadmapAccount([try RoadmapTree(id: planted.tree, listed: held.listed, tree: held.tree, overlay: held.overlay)])
      let open = try #require(account.list().first.flatMap { RoadmapModel.OpenRoadmap($0, in: account) })
      reading.append(ms(ContinuousClock.now - began))
      #expect(open.board.overall.total == 5_000 && open.board.overall.done == 120 && open.rows.count == 5_000)
    }
    #expect(report("the room's read of the open roadmap", reading, budgetMs: 1_000))
  }

  // A change of the open roadmap, read again by the domain as the room's model reads it after each: a change of marks
  // alone (Complete, Reset, a mark that arrives), whose tree scope's views keep the records they hold, within a frame at
  // 60 a second; and a change of the roadmap's records (a step, a link, a kind) within the web's 50 ms.
  @Test func aChangeOfFiveThousandStepsIsReadWithinItsBudget() throws {
    let (phone, planted) = try plantedHandbook()
    let id = planted.tree
    var held = try records(of: id, on: phone)
    var scopes = RoadmapModel.TreeScopes()
    let upNext = try #require(try domainReading(of: id, held, over: &scopes).columns.first { $0.name == .upNext }?.ids)
    var marking: [Double] = []
    var renaming: [Double] = []
    for (place, step) in upNext.prefix(10).enumerated() {
      let step = ID<RoadmapStep>(RecordID(step))
      guard case .committed = try phone.runner.runAct(MarkStep.complete(tree: id, step: step)) else { throw AppFailure(message: "No mark was written.") }
      held = Held(listed: held.listed, tree: held.tree, overlay: try records(of: id, on: phone).overlay)
      var began = ContinuousClock.now
      let marked = try domainReading(of: id, held, over: &scopes)
      marking.append(ms(ContinuousClock.now - began))
      #expect(marked.overall.done == 121 + place)
      let changes = RoadmapStep.Changes(label: "Renamed step \(place)")
      guard case .committed = try phone.runner.runAct(ChangeStep(tree: id, step: step, changes: changes)) else { throw AppFailure(message: "No step was renamed.") }
      // The step's view reads again the one record the change touched, and hands over every other as it held it.
      let read = try #require(try records(of: id, on: phone).tree.first { $0.type == RoadmapStep.type && $0.id == step.record })
      held = Held(listed: held.listed, tree: held.tree.map { $0.type == read.type && $0.id == read.id ? read : $0 }, overlay: held.overlay)
      began = ContinuousClock.now
      let renamed = try domainReading(of: id, held, over: &scopes)
      renaming.append(ms(ContinuousClock.now - began))
      #expect(renamed.overall.done == 121 + place)
    }
    let holds = [report("the domain's reading after a change of marks", marking, budgetMs: 1_000.0 / 60),
                report("the domain's reading after a change of a step", renaming, budgetMs: 50)]
    #expect(holds == [true, true])
  }

  // A tap on a step the handbook planted, on a phone never signed in, so the entry of 500 records that planted it is
  // still unsent: the domain's read of that one step, one transaction of its own, within a frame at 60 a second. Twenty
  // steps a fifth of the roadmap apart, so the reads fall in different planting entries.
  @Test func aTapOnAPlantedStepIsReadWithinAFrame() throws {
    let (phone, planted) = try plantedHandbook()
    var reading: [Double] = []
    for step in stride(from: 0, to: planted.steps.count, by: planted.steps.count / 20).map({ planted.steps[$0].id }) {
      let began = ContinuousClock.now
      let read = try phone.runner.read(planted.tree.tree) { try $0.repository(RoadmapStep.self).record(step, in: .drawn) }
      reading.append(ms(ContinuousClock.now - began))
      #expect(read?.id == step.record)
    }
    #expect(report("the read of a planted step", reading, budgetMs: 1_000.0 / 60))
  }

  // Each query the Board asks of the domain's read: another order, a kind shown, Find's words a key at a time, and a
  // branch, each read over the whole roadmap as the Board's list draws it.
  @Test func eachQueryOfFiveThousandStepsIsReadWithinAFrame() throws {
    let (phone, planted) = try plantedHandbook()
    let records = try records(of: planted.tree, on: phone)
    let account = RoadmapAccount([try RoadmapTree(id: planted.tree, listed: records.listed, tree: records.tree, overlay: records.overlay)])
    let open = try #require(account.list().first.flatMap { RoadmapModel.OpenRoadmap($0, in: account) })
    let middle = open.tree.index.nodes[2_500].id
    let asked: [(measure: String, ask: (BoardReading) -> Void)] = [
      ("Newest First", { $0.pick(.newest) }),
      ("one kind shown", { $0.toggle(open.tree.index.nodes[0].color) }),
      ("Find, a word's first key", { $0.finding = "c" }),
      ("Find, a word", { $0.finding = "anchor" }),
      ("a branch", { $0.view(branch: middle) }),
    ]
    var held: [Bool] = []
    for (measure, ask) in asked {
      let reading = BoardReading(telemetry: NoopTelemetry())
      reading.finds = true
      ask(reading)
      var taking: [Double] = []
      for _ in 0..<10 {
        let began = ContinuousClock.now
        let shown = reading.shown(in: open)
        taking.append(ms(ContinuousClock.now - began))
        #expect(!shown.groups.isEmpty)
      }
      held.append(report("the Board read under \(measure)", taking, budgetMs: 1_000.0 / 60))
    }
    #expect(held == [true, true, true, true, true])
  }

  // Recolor and Delete N Steps on the handbook (02.11, 02.10c): each one act of N parts, a `ChangeStep` or a `DeleteStep`
  // a step, composed through the kit's runner as the selection writes it, on a phone never signed in that holds the
  // handbook it planted, a hundred steps and a thousand. The room writes on the main actor, so each is held to the two
  // seconds past which the App Hang report names the app frozen.
  @Test func anActOnSeveralOfFiveThousandStepsIsWrittenBeforeTheAppHangs() throws {
    let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let planted = try RoadmapFixture.plantHandbook(phone.runner)
    let steps = planted.steps.map(\.id)
    let write = { (acts: [AnyActAction<RoadmapRefusal>]) throws -> Double in
      let began = ContinuousClock.now
      guard case .committed = try phone.runner.runComposed(acts) else { throw AppFailure(message: "The act on several steps wrote nothing.") }
      return self.ms(ContinuousClock.now - began)
    }
    // One act a measure: on a phone never signed in, an act of a thousand parts takes minutes in a Debug build.
    var held: [Bool] = []
    for parts in [100, 1_000] {
      let recoloring = try write(steps.prefix(parts).map { (step: ID<RoadmapStep>) -> AnyActAction<RoadmapRefusal> in
        AnyActAction(ChangeStep(tree: planted.tree, step: step, changes: RoadmapStep.Changes(color: "plum")))
      })
      held.append(report("Recolor of \(parts) steps", [recoloring], budgetMs: 2_000))
    }
    // Each delete takes steps the delete before it left: a hundred from the thousandth step on, a thousand from the
    // two-thousandth.
    for (parts, from) in [(100, 1_000), (1_000, 2_000)] {
      let deleting = try write(steps[from..<(from + parts)].map { (step: ID<RoadmapStep>) -> AnyActAction<RoadmapRefusal> in
        AnyActAction(DeleteStep(tree: planted.tree, step: step))
      })
      held.append(report("Delete of \(parts) steps", [deleting], budgetMs: 2_000))
    }
    #expect(held == [true, true, true, true])
  }

  // Paste Steps (02.17) of a thousand steps under a heading the roadmap has no kind for, read over the roadmap's legend
  // under its starting step as the room reads it, and written as the room writes it, one act of a `CreateKind` and an
  // `ImportSteps`, on a phone never signed in that planted a roadmap of a thousand, three thousand or five thousand
  // steps, each following the one before. The room writes on the main actor, so each is held to the App Hang report's
  // two seconds, however large the roadmap the paste lands in.
  @Test func aPasteOfAThousandStepsIsWrittenBeforeTheAppHangs() throws {
    let text = "## Harbour log\n" + (1...1_000).map { "- Log harbour \($0)" }.joined(separator: "\n")
    var holds: [Bool] = []
    for size in [1_000, 3_000, 5_000] {
      let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
      let steps = (0..<size).map { ImportedStep(key: "s\($0)", RoadmapStep.Changes(label: "Sail leg \($0 + 1)", color: "sky")) }
      let roadmap = CreateRoadmap(title: "Round the coast", steps: ImportedSteps(steps: steps, links: (1..<size).map { (from: "s\($0 - 1)", to: "s\($0)") }))
      guard case .committed(let planted, _) = try phone.runner.runAct(roadmap) else { throw AppFailure(message: "The roadmap was not planted.") }
      let held = try records(of: planted.tree, on: phone)
      let account = RoadmapAccount([try RoadmapTree(id: planted.tree, listed: held.listed, tree: held.tree, overlay: held.overlay)])
      let open = try #require(account.list().first.flatMap { RoadmapModel.OpenRoadmap($0, in: account) })
      let kinds = open.legend.entries.map { (entry: RoadmapLegend.Entry) -> RoadmapPlan.Kind in
        RoadmapPlan.Kind(id: entry.kind?.id ?? "hue:\(entry.hue)", hue: entry.hue, label: entry.kind?.label ?? "", description: entry.kind?.description ?? "")
      }
      let plan = RoadmapPlan(reading: text, over: kinds, into: true)
      let graft = try #require(plan.graft(under: open.effects(of: []).under, held: open.tree.nodes.map(\.id), liveKinds: kinds))
      let began = ContinuousClock.now
      let pasted = try phone.runner.runComposed(graft.acts(in: planted.tree))
      guard case .committed = pasted else { throw AppFailure(message: "The paste wrote nothing: \(pasted).") }
      holds.append(report("Paste of 1,000 steps into \(size.formatted()) steps", [ms(ContinuousClock.now - began)], budgetMs: 2_000))
    }
    #expect(holds == [true, true, true])
  }

  // A roadmap planted at the steps the registry lets it hold (10.6a's), in one `CreateRoadmap`, as a plan or a quest of
  // that size plants it. It is reported beside the App Hang report's two seconds, and held to none.
  @Test func aRoadmapAtItsCapIsPlanted() throws {
    let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let began = ContinuousClock.now
    let planted = try RoadmapFixture.plantFull(phone.runner)
    _ = report("Plant of \(planted.steps.count.formatted()) steps (reported, held to no budget)", [ms(ContinuousClock.now - began)], budgetMs: 2_000)
  }
}

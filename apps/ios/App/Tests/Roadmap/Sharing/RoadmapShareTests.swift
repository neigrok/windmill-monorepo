import Foundation
import Testing
import UIKit
import DomainKit
import RoadmapDomain
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

// Share (Roadmap on iOS §7.4; Roadmap · iOS 09.1a to 09.2b, 09.1d to 09.1g) over a phone's engine in step mode, with the
// server's rules, so the switch's write reaches the server once the phone syncs, and the server writes the roadmap's reach:
// the switch on a root alone, what it needs, the sentence true now, before and after the change reaches Windmill, the
// address it hands out and what each step tells.
@Suite(.serialized) @MainActor struct RoadmapShareTests {
  // Whether the phone is signed in and has a connection, as a test sets them.
  final class Phone {
    var online = true
    var credential: SessionToken? = SessionToken("session-1")
  }

  final class Sharing: RoadmapSharing {
    func progress(of tree: String) async throws(SharingFailure) -> OwnersProgress { throw .failed }
    func fork(_ tree: String, request: String, from mode: RoadmapFork.Mode) async throws(SharingFailure) -> String { throw .failed }
  }

  func phone() -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "acct-1",
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "roadmap-share-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, phone: Phone, telemetry: TelemetryRecorder) -> RoadmapModel {
    let sources = RoadmapCover.Sources(follow: { _ in .subscribed }, letGo: { _ in }, online: { phone.online }, pulls: { phone.online }, pulled: { _ in true }, signedIn: { phone.credential != nil },
                                       credential: { phone.credential }, requests: Sharing(), site: URL(string: "https://windmill.works"))
    return RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                        telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) }, role: .owner(RoadmapLinks(sources: sources)))
  }

  func settle(_ engine: SteppedEngine, _ model: RoadmapModel, until done: () -> Bool) async {
    for _ in 0..<200 where !done() {
      await engine.settleViews()
      model.observe()
      await Task.yield()
    }
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock {
      $0.filter { $0.name == "roadmap_verb" }.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" }
    }
  }

  @Test func theSwitchMakesARootPublicAndPrivateAndWhilePublicTheSheetHandsOutItsAddress() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    engine.sync()
    let (phone, telemetry) = (Phone(), TelemetryRecorder())
    let model = room(engine, runner, memory, phone: phone, telemetry: telemetry)
    model.roomOpened()
    await settle(engine, model) { model.shown != nil }

    model.openShare()
    let share = try #require(model.share)
    #expect(share.tree == sail.tree && !share.isPublic && share.address == nil && !share.subtrees)
    #expect(share.footer == "Only you can view this roadmap.")
    share.copy()

    // The switch shows the choice at once, and turned again before the copy is read again it writes and tells nothing.
    share.turn(public: true)
    #expect(share.isPublic)
    share.turn(public: true)
    await settle(engine, model) { share.held }
    #expect(share.turned == nil)
    let address = "https://windmill.works/t/\(sail.tree)"
    // Until the change reaches Windmill the link opens for no one, and the sentence says so first (09.1d); the address is
    // handed out all the same.
    #expect(share.isPublic && share.unsent && share.address?.absoluteString == address)
    #expect(share.footer == "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.")
    #expect(model.band == nil)
    share.copy()
    engine.sync()
    await settle(engine, model) { !share.unsent }
    #expect(share.footer == "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.")
    #expect(try engine.drawn(sail.tree.tree, RoadmapMeta.type).first.map { (try RoadmapMeta(Fields($0))).reach } == "public")
    share.shared()
    share.copy()
    #expect(UIPasteboard.general.url?.absoluteString == address)
    // Turned to where it stands, nothing is written.
    share.turn(public: true)

    // Turned private, the old link keeps opening until that change reaches Windmill too (09.1f).
    share.turn(public: false)
    await settle(engine, model) { !share.held }
    #expect(!share.isPublic && share.address == nil)
    #expect(share.footer == "The link keeps opening until the change reaches Windmill.")
    engine.sync()
    await settle(engine, model) { !share.unsent }
    #expect(share.footer == "Only you can view this roadmap.")
    #expect(told(telemetry) == [
      "roadmap_verb step=open verb=share",
      "roadmap_verb outcome=ok step=publish verb=share",
      "roadmap_verb sent=later step=copy verb=share",
      "roadmap_verb sent=now step=link verb=share",
      "roadmap_verb sent=now step=copy verb=share",
      "roadmap_verb outcome=ok step=private verb=share",
    ])
  }

  // 09.1c: a step that owns a subtree is named in the sentence, which goes public with the roadmap, before the change
  // reaches Windmill as after.
  @Test func aRootWhoseStepOwnsASubtreeSaysSoUnderTheSwitch() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    let wind = try #require(sail.steps.first { $0.key == "read" }?.id)
    engine.sync()
    guard case .committed = try runner.runAct(CreateSubtree(tree: sail.tree, step: wind)),
          case .committed = try runner.runAct(SetVisibility(tree: sail.tree, visibility: "public")) else {
      Issue.record("the subtree was not made public")
      return
    }
    let (phone, telemetry) = (Phone(), TelemetryRecorder())
    let model = room(engine, runner, memory, phone: phone, telemetry: telemetry)
    model.roomOpened()
    await settle(engine, model) { model.shown?.rows.values.contains { $0.opening?.owned == true } == true }
    model.openShare()
    let share = try #require(model.share)
    #expect(share.subtrees && share.isPublic && share.unsent)
    #expect(share.footer == "This link opens once the change reaches Windmill. Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
    phone.online = false
    #expect(share.footer == "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
    phone.online = true
    engine.sync()
    await settle(engine, model) { !share.unsent }
    #expect(share.footer == "Anyone with this link can view and fork this roadmap, subtrees included, and it can appear in the public gallery.")
  }

  // 09.1e, 09.1f with no connection: a change the phone holds and Windmill does not says it waits for a connection, the
  // switch waits with it and a public roadmap keeps its address; once back online and sent, the sentence is the one true
  // now.
  @Test func offlineAChangeNotYetSentSaysItWaitsForAConnection() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    try RoadmapFixture.plantLearnToSail(runner)
    engine.sync()
    let (phone, telemetry) = (Phone(), TelemetryRecorder())
    let model = room(engine, runner, memory, phone: phone, telemetry: telemetry)
    model.roomOpened()
    await settle(engine, model) { model.shown != nil }
    model.openShare()
    let share = try #require(model.share)

    share.turn(public: true)
    await settle(engine, model) { share.held }
    phone.online = false
    #expect(share.isPublic && share.address != nil)
    #expect(share.footer == "This link opens once the change reaches Windmill, when you’re online again. Then anyone with it can view and fork this roadmap, and it can appear in the public gallery.")
    share.turn(public: false)
    #expect(share.isPublic)
    phone.online = true
    engine.sync()
    await settle(engine, model) { !share.unsent }
    #expect(share.footer == "Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.")

    share.turn(public: false)
    await settle(engine, model) { !share.held }
    phone.online = false
    #expect(share.footer == "The link keeps opening until the change reaches Windmill, when you’re online again.")
    phone.online = true
    engine.sync()
    await settle(engine, model) { !share.unsent }
    #expect(share.footer == "Only you can view this roadmap.")
  }

  // 09.2a, 09.2b: signed out, or with no connection, the switch waits and the sentence says why; a public roadmap keeps its
  // address offline. Sign In tells it was opened from the sheet.
  @Test func signedOutOrOfflineTheSwitchWaitsAndAPublicRoadmapKeepsItsAddress() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    guard case .committed = try runner.runAct(SetVisibility(tree: sail.tree, visibility: "public")) else {
      Issue.record("the roadmap was not made public")
      return
    }
    engine.sync()
    let (phone, telemetry) = (Phone(), TelemetryRecorder())
    let model = room(engine, runner, memory, phone: phone, telemetry: telemetry)
    model.roomOpened()
    await settle(engine, model) { model.shown != nil }
    model.openShare()
    let share = try #require(model.share)

    phone.online = false
    #expect(share.footer == "Sharing needs a connection." && share.address != nil)
    share.turn(public: false)
    await settle(engine, model) { !share.isPublic }
    #expect(share.isPublic)

    phone.credential = nil
    #expect(share.footer == "Sign in to share a roadmap.")
    share.signIn()
    #expect(told(telemetry) == ["roadmap_verb step=open verb=share", "roadmap_verb step=sign_in verb=share"])
  }

  // A roadmap made on the phone that Windmill has never heard of is private there too: the visibility it was made with is
  // no change still to reach Windmill (09.1a).
  @Test func aRoadmapWindmillHasNeverHeardOfIsOnlyThePersons() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    try RoadmapFixture.plantLearnToSail(runner)
    let (phone, telemetry) = (Phone(), TelemetryRecorder())
    let model = room(engine, runner, memory, phone: phone, telemetry: telemetry)
    model.roomOpened()
    await settle(engine, model) { model.shown != nil }
    model.openShare()
    let share = try #require(model.share)
    #expect(share.windmill?.isPublic == false && share.windmill?.current == true && !share.unsent)
    #expect(share.footer == "Only you can view this roadmap.")
  }

  // The sheet stands while the phone's copy is read again and goes once another roadmap is open; and a roadmap gone into
  // that is one of the person's list is shared as itself (F.38), by the stack's one sheet.
  @Test func theSheetGoesWithItsRoadmapAndARoadmapGoneIntoIsSharedAsItself() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try RoadmapFixture.plantLearnToSail(runner)
    let other = try RoadmapFixture.plant(RoadmapFixture.others[0], opening: sail.tree, by: runner)
    engine.sync()
    let (phone, telemetry) = (Phone(), TelemetryRecorder())
    let model = room(engine, runner, memory, phone: phone, telemetry: telemetry)
    memory.set(sail.tree.description, forKey: RoadmapModel.lastOpen)
    model.roomOpened()
    await settle(engine, model) { model.shown != nil }
    model.openShare()
    #expect(model.share != nil)
    model.retry()
    #expect(model.share != nil)
    await settle(engine, model) { model.shown != nil }
    model.open(other.tree.description, from: .menu)
    await settle(engine, model) { model.shown?.id == other.tree }
    #expect(model.share == nil)

    let inside = RoadmapModel(records: model.records, runner: runner, phone: memory, role: .inside(sail.tree.description, subtree: false))
    inside.outside = model
    inside.observe()
    inside.openShare()
    #expect(inside.share == nil && model.share?.tree == sail.tree && model.shown?.id == other.tree)
  }
}

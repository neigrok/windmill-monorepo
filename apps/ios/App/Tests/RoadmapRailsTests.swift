import Foundation
import Testing
import DomainKit
import RoadmapDomain
import SyncCore
import SyncEngine
import SyncIOS
@testable import Windmill

// engine.md §2.4 Product rails on the iPhone: the build's switch names where roadmap syncs, each position keeps the
// replicas it says, each product served by one, and a rails replica's reports name its rails.
@Suite(.serialized) @MainActor struct RoadmapRailsTests {
  // The switch reads `shared` or `own`; a bundle the build did not prepare reads `shared`, and any other value refuses the
  // launch before a store opens, with the value it was given.
  @Test func theBuildsSettingNamesWhereRoadmapSyncs() throws {
    #expect(try RoadmapRails(setting: nil) == .shared)
    #expect(try RoadmapRails(setting: "shared") == .shared)
    #expect(try RoadmapRails(setting: "own") == .own)
    #expect(throws: RoadmapRailsError(setting: "bogus")) { try RoadmapRails(setting: "bogus") }
    #expect(throws: RoadmapRailsError(setting: "")) { try RoadmapRails(setting: "") }
    #expect(RoadmapRailsError(setting: "bogus").localizedDescription
      == #"WMRoadmapRails is "bogus", where roadmap syncs on the "shared" composition or on its "own" rails"#)

    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    #expect(throws: RoadmapRailsError(setting: "Own")) {
      try AppRuntime(settings: AppSettings(arguments: ["app", "-roadmap-rails", "Own"]), directory: directory,
                     service: "works.windmill.rails-tests.\(UUID())")
    }
    #expect(!FileManager.default.fileExists(atPath: directory.path))
  }

  // `shared` keeps today's one replica, serving all three products; `own` keeps the shared one first, serving gym and
  // journal under the same whole registry, and roadmap's beside it, on roadmap's composition, at the roadmap service's
  // `/roadmap`: the platform's base when no service base is set. Roadmap's own requests follow roadmap's server.
  @Test func eachPositionKeepsItsReplicasWithEveryProductServedOnce() throws {
    let platform = URL(string: "https://api.example.com")!
    let service = URL(string: "http://127.0.0.1:18106")!
    let described = { (recipes: [ReplicaRecipe]) in
      recipes.map { "\($0.name) \($0.registry.name) \($0.registry.version) \($0.products.sorted()) \($0.server.absoluteString)" }
    }

    #expect(try described(RoadmapRails.shared.replicas(platform: platform, roadmapService: service)) == [
      #"shared windmill 16 ["gym", "journal", "roadmap"] https://api.example.com"#,
    ])
    #expect(try described(RoadmapRails.own.replicas(platform: platform, roadmapService: service)) == [
      #"shared windmill 16 ["gym", "journal"] https://api.example.com"#,
      #"roadmap roadmap 17 ["roadmap"] http://127.0.0.1:18106/roadmap"#,
    ])
    #expect(try described(RoadmapRails.own.replicas(platform: platform, roadmapService: nil)).last
      == #"roadmap roadmap 17 ["roadmap"] https://api.example.com/roadmap"#)

    #expect(RoadmapRails.shared.roadmapRequests(platform: platform, roadmapService: service) == platform)
    #expect(RoadmapRails.own.roadmapRequests(platform: platform, roadmapService: service) == service)
    #expect(RoadmapRails.own.roadmapRequests(platform: platform, roadmapService: nil) == platform)
  }

  // The runtime at each position: at `shared` one store serves every room, as before the switch; at `own` roadmap's room
  // runs on its own store, beside the shared one's directory and Keychain service, and a roadmap made there is not in the
  // shared store, which still composes roadmap's types.
  @Test func theRuntimeAtEachPositionGivesRoadmapItsReplica() throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let service = "works.windmill.rails-tests.\(UUID())"

    let shared = try AppRuntime(settings: AppSettings(arguments: ["app", "-roadmap-rails", "shared"]),
                                directory: directory.appending(path: "shared"), service: service)
    #expect(shared.replicas.engines.map(\.servedProducts) == [["gym", "journal", "roadmap"]])
    #expect(shared.roadmapEngine === shared.gymEngine)

    let own = try AppRuntime(settings: AppSettings(arguments: ["app", "-roadmap-rails", "own", "-server", "http://127.0.0.1:1",
                                                               "-roadmap-server", "http://127.0.0.1:2"]),
                             directory: directory.appending(path: "own"), service: service)
    #expect(own.replicas.engines.map(\.registry.name) == ["windmill", "roadmap"])
    #expect(own.replicas.engines.map(\.servedProducts) == [["gym", "journal"], ["roadmap"]])
    #expect(own.replicas.primary === own.gymEngine && own.journalEngine === own.gymEngine)
    #expect(own.roadmapEngine === own.replicas.engines[1])
    #expect((own.roadmapEngine.tokens as? KeychainTokenStore)?.service == "\(service).rails.roadmap")
    #expect((own.gymEngine.tokens as? KeychainTokenStore)?.service == service)
    #expect(FileManager.default.fileExists(atPath: directory.appending(path: "own.rails.roadmap/sync.sqlite").path))
    #expect(own.roadmapRequestsBase == URL(string: "http://127.0.0.1:2"))

    let made = try RoadmapFixture.plantLearnToSail(own.roadmapRunner).tree
    let roadmaps = { (runner: ActionRunner) in
      try runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn).map(\.id.description) }
    }
    #expect(try roadmaps(own.roadmapRunner) == [made.description])
    #expect(try roadmaps(own.runner) == [])
  }

  // A rails replica's every report names its rails, and the app keeps that label; the shared replica's go out as before.
  @Test func aRailsReplicasReportsNameItsRails() throws {
    let recorder = TelemetryRecorder()

    StoreName.shared.telemetry(recorder).event("sync_hello", properties: ["outcome": "ok"], durationMs: nil)
    try StoreName(rails: "roadmap").telemetry(recorder).event("sync_hello", properties: ["outcome": "ok"], durationMs: nil)
    try StoreName(rails: "roadmap").telemetry(recorder).failure("storage_read", kind: "decode", properties: [:], durationMs: nil)

    #expect(recorder.entries.withLock { $0.map(\.properties) } == [
      ["outcome": "ok"], ["outcome": "ok", "rails": "roadmap"], ["operation": "storage_read", "failure_kind": "decode"],
    ])
    #expect(recorder.failures.withLock { $0.map(\.properties) } == [["rails": "roadmap", "failure_kind": "decode"]])
    #expect(TelemetryPrivacy.properties(["rails": "roadmap"]) == ["rails": .label("roadmap")])
    #expect(TelemetryPrivacy.properties(["rails": "journal"]).isEmpty)
  }
}

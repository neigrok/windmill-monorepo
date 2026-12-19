import Foundation
import RoadmapSchema
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema

// engine.md §2.4 Product rails on the iPhone: where roadmap syncs, as the build says (`WM_ROADMAP_RAILS`, which the build
// writes to the app's `WMRoadmapRails`). `shared`: in the shared composition with gym and journal, through the platform's
// server, as every build before the cut-over (roadmap-service.md §11). `own`: on roadmap's own rails, composition
// `roadmap`, through the roadmap service under `/roadmap`, while gym and journal stay on the shared composition.
nonisolated enum RoadmapRails: String, Sendable {
  case shared
  case own

  // A bundle the build did not prepare names no position, and syncs as every build before the switch did.
  init(setting: String?) throws(RoadmapRailsError) {
    guard let setting else {
      self = .shared
      return
    }
    guard let rails = RoadmapRails(rawValue: setting) else { throw RoadmapRailsError(setting: setting) }

    self = rails
  }

  // The phone's replicas, the shared one first, the one the shell reads its account and status from. Both decode the
  // whole of their composition; the shared one serves only what this position leaves it (engine.md §2.4 Moving a
  // product). `platform` is the C++ server's base, `roadmapService` the roadmap service's, the platform's when unset.
  func replicas(platform: URL, roadmapService: URL?) throws -> [ReplicaRecipe] {
    switch self {
    case .shared:
      return [ReplicaRecipe(name: .shared, registry: SyncSchema.registry, products: ["gym", "journal", "roadmap"], server: platform)]
    case .own:
      let rails = try StoreName(rails: RoadmapSchema.registry.name)
      return [
        ReplicaRecipe(name: .shared, registry: SyncSchema.registry, products: ["gym", "journal"], server: platform),
        ReplicaRecipe(name: rails, registry: RoadmapSchema.registry, products: ["roadmap"], server: rails.doorBase(roadmapService ?? platform)),
      ]
    }
  }

  // The base roadmap's own requests go to (a roadmap's progress, a fork): the server that syncs roadmap.
  func roadmapRequests(platform: URL?, roadmapService: URL?) -> URL? {
    switch self {
    case .shared: platform
    case .own: roadmapService ?? platform
    }
  }
}

nonisolated struct RoadmapRailsError: Error, Equatable, LocalizedError {
  let setting: String

  var errorDescription: String? {
    "WMRoadmapRails is \"\(setting)\", where roadmap syncs on the \"shared\" composition or on its \"own\" rails"
  }
}

// One replica of the phone: the store it keeps, the registry it decodes, the products it serves of that registry, and
// the base its sync doors (`v1/sync/…`) sit under.
nonisolated struct ReplicaRecipe {
  let name: StoreName
  let registry: Registry
  let products: Set<String>
  let server: URL

  func config(appVersion: String) -> EngineConfig {
    EngineConfig(appVersion: appVersion, surface: .ios, carried: products)
  }
}

// A rails replica's telemetry: every event and failure its engine, transport, storage and tokens report carries the
// rails' name, so its store's reports stand apart from the shared store's, which go out as they always have.
nonisolated struct RailsTelemetry: Telemetry {
  let sink: any Telemetry
  let rails: String

  func event(_ name: String, properties: [String: String], durationMs: Int64?) {
    sink.event(name, properties: properties.merging(["rails": rails]) { reported, _ in reported }, durationMs: durationMs)
  }

  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    sink.failure(operation, kind: kind, properties: properties.merging(["rails": rails]) { reported, _ in reported }, durationMs: durationMs)
  }
}

extension StoreName {
  // The telemetry this store's replica reports through: the shared store's the app's own, a rails store's naming its rails.
  nonisolated func telemetry(_ sink: any Telemetry) -> any Telemetry {
    guard self != .shared else { return sink }
    return RailsTelemetry(sink: sink, rails: description)
  }
}

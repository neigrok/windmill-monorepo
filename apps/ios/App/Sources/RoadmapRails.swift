import Foundation
import SyncCore
import SyncEngine
import SyncIOS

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
    guard let rails = RoadmapRails(rawValue: setting) else { throw .unknown(setting: setting) }

    self = rails
  }

  // The phone's replicas, the shared one first, the seat the shell reads its account and status from. Both decode the
  // whole of their composition; what each serves follows from the registries (engine.md §2.4 Moving a product): at
  // `shared` the shared one serves every product of `shared`, at `own` all but those `rails` composes, which roadmap's
  // own replica serves. `platform` is the C++ server's base, `roadmapService` the roadmap service's, the platform's when
  // unset.
  func replicas(shared: Registry, rails: Registry, platform: URL, roadmapService: URL?) throws -> [ReplicaRecipe] {
    let composed = Set(shared.products.map(\.name))
    switch self {
    case .shared:
      return [ReplicaRecipe(name: .shared, registry: shared, products: composed, server: platform)]
    case .own:
      let moved = Set(rails.products.map(\.name))
      let railsName = try StoreName(rails: rails.name)
      return [
        ReplicaRecipe(name: .shared, registry: shared, products: composed.subtracting(moved), server: platform),
        ReplicaRecipe(name: railsName, registry: rails, products: moved, server: railsName.doorBase(roadmapService ?? platform)),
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

// What a launch refuses before any store opens: a position the build does not name, and roadmap's own rails beside the
// in-app model server, which plays the shared composition alone.
nonisolated enum RoadmapRailsError: Error, Equatable, LocalizedError {
  case unknown(setting: String)
  case modelServer

  var errorDescription: String? {
    switch self {
    case .unknown(let setting):
      "WMRoadmapRails is \"\(setting)\", where roadmap syncs on the \"shared\" composition or on its \"own\" rails"
    case .modelServer:
      "The model server plays the shared composition alone, so a model-server launch syncs roadmap on the \"shared\" composition, not on its \"own\" rails"
    }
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

  // The product bindings of the products this replica serves, in the order given.
  func bindings(_ all: [any ProductBinding]) -> [any ProductBinding] {
    all.filter { products.contains($0.product) }
  }
}

// The transport each replica syncs through, made for its recipe and reporting through the telemetry its replica reports
// through.
nonisolated protocol ReplicaTransports {
  func transport(for recipe: ReplicaRecipe, telemetry: any Telemetry) -> any SyncTransport
}

// §9 over HTTP: each replica to its recipe's server, under its registry's version.
nonisolated struct HTTPReplicaTransports: ReplicaTransports {
  var configuration: URLSessionConfiguration = .ephemeral

  func transport(for recipe: ReplicaRecipe, telemetry: any Telemetry) -> any SyncTransport {
    HTTPTransport(baseURL: recipe.server, schema: recipe.registry.version, configuration: configuration, telemetry: telemetry)
  }
}

// Transports handed in, as the in-app model server and tests hand them: the shared replica's, and a rails replica's by
// its composition's name; a rails replica none is handed for speaks HTTP to its recipe's server.
nonisolated struct GivenTransports: ReplicaTransports {
  let shared: any SyncTransport
  let rails: [String: any SyncTransport]

  init(shared: any SyncTransport, rails: [String: any SyncTransport] = [:]) {
    self.shared = shared
    self.rails = rails
  }

  func transport(for recipe: ReplicaRecipe, telemetry: any Telemetry) -> any SyncTransport {
    guard recipe.name != .shared else { return shared }
    return rails[recipe.registry.name] ?? HTTPReplicaTransports().transport(for: recipe, telemetry: telemetry)
  }
}

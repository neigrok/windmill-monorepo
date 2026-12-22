import Foundation
import SyncCore
import SyncEngine
import SyncIOS

// The phone's replica wiring (engine.md §2.4 Product rails): what each replica is made from, and the transport each syncs
// through. Where roadmap syncs (`RoadmapRails`) says which recipes a launch makes.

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

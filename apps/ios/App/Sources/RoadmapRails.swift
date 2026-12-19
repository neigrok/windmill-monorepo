import Foundation
import SyncCore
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
  // own replica serves. `rails` is called at `own` alone, so a `shared` launch decodes no registry it does not sync.
  // `platform` is the C++ server's base, `roadmapService` the roadmap service's, the platform's when unset.
  func replicas(shared: Registry, rails: () -> Registry, platform: URL, roadmapService: URL?) throws -> [ReplicaRecipe] {
    let composed = Set(shared.products.map(\.name))
    switch self {
    case .shared:
      return [ReplicaRecipe(name: .shared, registry: shared, products: composed, server: platform)]
    case .own:
      let rails = rails()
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
// in-app model server, which plays the shared composition alone. A board plays the model server too, so a Debug build at
// `own` launches no board but at `-roadmap-rails shared`.
nonisolated enum RoadmapRailsError: Error, Equatable, LocalizedError {
  case unknown(setting: String)
  // `-model-server` asked for the model server.
  case modelServer
  // A board, which plays the model server, asked for it.
  case board(String)

  var errorDescription: String? {
    switch self {
    case .unknown(let setting):
      "WMRoadmapRails is \"\(setting)\", where roadmap syncs on the \"shared\" composition or on its \"own\" rails"
    case .board(let board):
      "The board \"\(board)\" plays the model server, which serves the \"shared\" composition alone, so it does not launch with roadmap on its \"own\" rails; launch it with -roadmap-rails shared"
    case .modelServer:
      "-model-server plays the model server, which serves the \"shared\" composition alone, so it does not launch with roadmap on its \"own\" rails; launch it with -roadmap-rails shared"
    }
  }
}

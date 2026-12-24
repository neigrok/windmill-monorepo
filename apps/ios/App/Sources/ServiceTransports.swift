import Foundation
import SyncCore
import SyncEngine
import SyncIOS

// How each product's store reaches the service it syncs with (engine.md §2.4 One registry a product): the transport made
// for its registry, reporting through the telemetry the store reports through.
nonisolated protocol ServiceTransports {
  func transport(for registry: Registry, telemetry: any Telemetry) throws -> any SyncTransport
}

// §9 over HTTP: one server, each product's doors under its own name (`/gym/v1/sync/…`), under its registry's version.
nonisolated struct HTTPServiceTransports: ServiceTransports {
  let server: URL
  var configuration: URLSessionConfiguration = .ephemeral

  func transport(for registry: Registry, telemetry: any Telemetry) throws -> any SyncTransport {
    let service = try StoreName(registry.name).doorBase(server)
    return HTTPTransport(baseURL: service, schema: registry.version, configuration: configuration, telemetry: telemetry)
  }
}

import Foundation

// Where a product's replica lives on this phone (§2.4 One registry a product): its store's directory, inside the phone's
// one, and the base of the doors it syncs through, each named by the store's registry. The session credential is the
// phone's own, one for every store.
public struct StoreName: Sendable, Hashable, CustomStringConvertible {
  public let description: String

  // A registry's name, as its product's file gives it: a lowercase letter, then lowercase letters, digits and dashes.
  public init(_ registry: String) throws(StoreNameError) {
    guard let first = registry.unicodeScalars.first, ("a"..."z").contains(first),
          registry.unicodeScalars.allSatisfy({ ("a"..."z").contains($0) || ("0"..."9").contains($0) || $0 == "-" }) else {
      throw StoreNameError(name: registry)
    }

    description = registry
  }

  public func directory(in stores: URL) -> URL {
    stores.appending(path: description, directoryHint: .isDirectory)
  }

  public func doorBase(_ server: URL) -> URL {
    server.appending(path: description, directoryHint: .notDirectory)
  }
}

public struct StoreNameError: Error, Equatable, CustomStringConvertible {
  public let name: String

  public var description: String {
    "\"\(name)\" names no store: it starts with a lowercase letter, then has only lowercase letters, digits and dashes"
  }
}

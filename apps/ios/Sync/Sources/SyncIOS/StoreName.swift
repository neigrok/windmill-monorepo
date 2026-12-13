import Foundation

// Where a composition's replica lives on this phone (§2.4 Product rails): its store's directory, the Keychain service its
// session tokens are kept under, and the base of the doors it syncs through. The shared composition keeps every name
// the app has always used, so a phone that updates finds its store, fork guard and token where they were. A rails
// composition's replica takes names of its own, from its composition's name: a directory beside the shared store's,
// never inside it, a service beside the shared one's, and the rails' door base under the server's.
public struct StoreName: Sendable, Hashable, CustomStringConvertible {
  let rails: String?

  public static let shared = StoreName(validated: nil)

  init(validated rails: String?) {
    self.rails = rails
  }

  // A rails composition's name, as its manifest gives it: a lowercase letter, then lowercase letters, digits and dashes.
  public init(rails name: String) throws(StoreNameError) {
    guard let first = name.unicodeScalars.first, ("a"..."z").contains(first),
          name.unicodeScalars.allSatisfy({ ("a"..."z").contains($0) || ("0"..."9").contains($0) || $0 == "-" }) else {
      throw StoreNameError(name: name)
    }

    self.init(validated: name)
  }

  // `shared` is the shared store's directory; a rails store's is its sibling, `<shared>.rails.<name>`.
  public func directory(beside shared: URL) -> URL {
    guard let rails else { return shared }
    return shared.deletingLastPathComponent().appending(path: "\(shared.lastPathComponent).rails.\(rails)", directoryHint: .isDirectory)
  }

  public func keychainService(base: String) -> String {
    guard let rails else { return base }
    return "\(base).rails.\(rails)"
  }

  public func doorBase(_ server: URL) -> URL {
    guard let rails else { return server }
    return server.appending(path: rails, directoryHint: .notDirectory)
  }

  public var description: String { rails ?? "shared" }
}

public struct StoreNameError: Error, Equatable, CustomStringConvertible {
  public let name: String

  public var description: String {
    "\"\(name)\" is no rails name: it starts with a lowercase letter, then has only lowercase letters, digits and dashes"
  }
}

import SyncAPI
import SyncCore
import SyncReplica

// §7.10 on one phone: a store for each product, each with its own engine, and one account change over all of them. Each
// store changes as §7.10 says, in a transaction of its own; what this adds is one credential, one question, one order
// (`AccountChange.swift`), and what an account change cut short between two stores leaves.
//
// The seat, the first store, tells how far an account change got: it binds last at a sign-in and leaves first at a
// sign-out and a Cancel, and it alone records a sign-in still pending. So a store beside it is bound to the account the seat holds,
// bound or signing in, or a sign-out was cut short, which is finished with Keep.
public final class SyncReplicas: Sendable {
  public let primary: SyncEngine
  public let engines: [SyncEngine]
  // One account change at a time: a Cancel, an answer and a resume never interleave.
  let turns = Turns()

  // What was cut short is finished before any product reads a store: a store beside the seat bound to an account the seat
  // does not hold is set aside with Keep (`SyncEngine.setAside`), and every credential but the held account's goes. The
  // engines share one `TokenStore`, which only this list writes.
  public init(_ engines: [SyncEngine]) throws {
    guard let primary = engines.first else { throw ReplicasError.empty }

    var served: Set<String> = []
    for product in engines.flatMap(\.servedProducts) {
      guard served.insert(product).inserted else { throw ReplicasError.servedTwice(product: product) }
    }

    self.primary = primary
    self.engines = engines

    let held = try primary.heldAccount()?.account
    for engine in engines.dropFirst() {
      guard let bound = try engine.signedInAccount(), !Self.same(bound, held) else { continue }
      try engine.setAside()
    }
    for account in tokens.accounts() where !Self.same(account, held) { forgetCredential(of: account) }
  }

  public func serving(_ product: String) throws(ReplicasError) -> SyncEngine {
    guard let engine = engines.first(where: { $0.servedProducts.contains { $0.utf8.elementsEqual(product.utf8) } }) else {
      throw .unserved(product: product)
    }
    return engine
  }

  // The phone's one store of session credentials (§7.10 Credentials).
  public var tokens: any TokenStore { primary.tokens }

  // The credential of an account that leaves. The token store reports one it cannot delete, and the list tries again as it
  // next opens.
  func forgetCredential(of account: String) {
    try? tokens.delete(for: account)
  }

  // MARK: The app's lifecycle

  // Engine start's network half on every store, side by side. A sign-in cut short goes on with `resumeSignIn()`.
  public func start() async {
    await withTaskGroup(of: Void.self) { group in
      for engine in engines { group.addTask { await engine.start() } }
    }
  }

  // Leaving the app on every store. A store that cannot release now leaves its holds for engine start; the rest leave all
  // the same.
  public func leave() {
    for engine in engines { try? engine.leave() }
  }

  public func flushOnLeave() async {
    await withTaskGroup(of: Void.self) { group in
      for engine in engines { group.addTask { await engine.flushOnLeave() } }
    }
  }

  public func foreground() {
    for engine in engines { engine.foreground() }
  }

  // Every store's events, as each publishes them.
  public func events() -> AsyncStream<EngineEvent> {
    let (stream, continuation) = AsyncStream<EngineEvent>.makeStream()
    let feeds = engines.map { $0.events() }
    let forwarding = Task {
      await withTaskGroup(of: Void.self) { group in
        for feed in feeds { group.addTask { for await event in feed { continuation.yield(event) } } }
      }
      continuation.finish()
    }
    continuation.onTermination = { _ in forwarding.cancel() }
    return stream
  }

  // Whether `other` names `account`: the one way the stores compare accounts (§9.1).
  static func same(_ account: String, _ other: String?) -> Bool {
    other?.utf8.elementsEqual(account.utf8) == true
  }
}

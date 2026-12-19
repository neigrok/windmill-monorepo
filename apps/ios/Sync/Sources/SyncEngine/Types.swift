import SyncCore
import SyncReplica

// The engine-only public types. The values products share live in SyncAPI.

public struct EngineConfig: Sendable {
  public var appVersion: String
  public var surface: Surface
  // The products this replica serves, of those its surface lists; nil serves them all. A product on rails of its own
  // (engine.md §2.4) is served by its rails' replica alone, while the shared registry still composes it.
  public var carried: Set<String>?
  public var drivesLoops: Bool
  // How a pull page's chunks, its settling slices and a push answer's result batches are sized (§2.5).
  public var slicing: WriterSlicing

  // `drivesLoops` false builds the loops without starting them, for step-mode tests and the simulator.
  public init(appVersion: String, surface: Surface, carried: Set<String>? = nil, drivesLoops: Bool = true, slicing: WriterSlicing = .measured) {
    self.appVersion = appVersion
    self.surface = surface
    self.carried = carried
    self.drivesLoops = drivesLoops
    self.slicing = slicing
  }

  // §7.9 the products a bound replica serves: it subscribes them, judges a sign-in by them, and tallies their holdings;
  // those whose registry `surfaces` include `surface`, of those it carries.
  public func products(of registry: Registry) -> [String] {
    registry.products.filter { $0.surfaces.contains(surface) && (carried?.contains($0.name) ?? true) }.map(\.name)
  }
}

public enum EngineError: Error, Equatable, CustomStringConvertible {
  // Sign-out or re-authentication with no account signed in.
  case notSignedIn
  // A sign-in while another account is signed in: that account signs out first (§7.10 account change).
  case signedIn(account: String)
  // The server refused the sign-in's token, or a pending sign-in has none left: the app signs in again.
  case unauthenticated
  // The hello a sign-in needs got no answer: the sign-in stays pending, and resumes when it does.
  case unreachable
  // The server requires a newer app (§9.2 `minSchema`, a 426).
  case upgradeRequired
  // The server serves another composition, or names none (§2.4 Product rails): the sign-in stays pending, and resumes once
  // a hello names this store's.
  case compositionStopped(HelloStop)
  // A due signed-out decision has no answer.
  case decisionMissing(product: String)
  // What the decisions counted changed since the person was asked: ask again from `resumeSignIn()`.
  case signInChanged
  // The sign-in was cancelled, completed, or replaced by another.
  case signInEnded
  // The unsent entries or pending device values differ from those a Discard counted: ask again from `signOut()`.
  case signOutChanged(ready: Int, sent: Int, pending: Int = 0)
  // The sign-out finished, was cancelled, or another sign-out replaced it.
  case signOutEnded
  // A replica of `composition` was signed in as the account after the sign-out began, so the sign-out does not reach it:
  // nothing changes, ask again from `signOut()`.
  case signOutMissed(composition: String)

  public var description: String {
    switch self {
    case .notSignedIn: "no account is signed in on this device"
    case .signedIn(let account): "\(account) is signed in on this device; sign it out first"
    case .unauthenticated: "the server did not accept the sign-in"
    case .unreachable: "the server could not be reached"
    case .upgradeRequired: "the server requires a newer app"
    case .compositionStopped(let stop): "sync stopped: \(stop)"
    case .decisionMissing(let product): "the signed-out decision for \(product) has no answer"
    case .signInChanged: "the work made signed out changed since the question was asked"
    case .signInEnded: "the sign-in was cancelled, completed or replaced"
    case .signOutChanged(let ready, let sent, let pending): "\(ready + sent + pending) changes are unsent now, not the ones the confirmation counted"
    case .signOutEnded: "the sign-out finished, was cancelled or was replaced"
    case .signOutMissed(let composition): "\(composition) signed in after the sign-out began; sign out again"
    }
  }

  // Accounts and products are the same only byte for byte (§9.1).
  public static func == (lhs: EngineError, rhs: EngineError) -> Bool {
    switch (lhs, rhs) {
    case (.signedIn(let a), .signedIn(let b)), (.decisionMissing(let a), .decisionMissing(let b)),
         (.signOutMissed(let a), .signOutMissed(let b)):
      a.utf8.elementsEqual(b.utf8)
    case (.signOutChanged(let a, let b, let c), .signOutChanged(let d, let e, let f)): (a, b, c) == (d, e, f)
    case (.compositionStopped(let a), .compositionStopped(let b)): a == b
    case (.notSignedIn, .notSignedIn), (.unauthenticated, .unauthenticated), (.unreachable, .unreachable),
         (.upgradeRequired, .upgradeRequired), (.signInChanged, .signInChanged), (.signInEnded, .signInEnded),
         (.signOutEnded, .signOutEnded):
      true
    default: false
    }
  }
}

// Why the app's replicas cannot stand as given (`SyncReplicas`).
// The account a replica holds, read in one transaction (`SyncEngine.heldAccount()`): the one its active replica is bound
// to, else the one a sign-in waits to bind (§7.10). A bind landing beside the read finds it one or the other, never
// neither, so the replica list decides from it alone.
enum HeldAccount {
  case bound(String)
  case signingIn(String)

  var account: String {
    switch self {
    case .bound(let account), .signingIn(let account): account
    }
  }
}

public enum ReplicasError: Error, Equatable, CustomStringConvertible {
  case empty
  case servedTwice(product: String, first: String, second: String)
  case unserved(product: String)
  case servedApart(product: String, by: String, other: String, otherBy: String)
  // The list opened over a replica of `composition` holding an account the seat does not, after its engine started.
  case setAsideAfterStart(composition: String)
  // A replica of `composition` handed the seat's token holds no account to take it for, bound or signing in.
  case holdsNoAccount(composition: String)

  public var description: String {
    switch self {
    case .empty: "the app syncs no replica"
    case .servedTwice(let product, let first, let second): "\(product) is served by both \(first) and \(second)"
    case .unserved(let product): "no replica serves \(product)"
    case .servedApart(let product, let by, let other, let otherBy):
      "\(product) syncs through \(by) and \(other) through \(otherBy), but the two share one replica"
    case .setAsideAfterStart(let composition):
      "\(composition) holds an account the seat does not and has started, so it cannot be set aside at its store; open the replica list before engine start"
    case .holdsNoAccount(let composition):
      "\(composition) holds no account, bound or signing in, so it has none to take the seat's token for"
    }
  }
}

// A replica an account left on this device at sign-out with Keep (§7.10): its unsent entries, which go on the account's
// next sign-in here, and durable pending device work. A sent entry may already have landed.
public struct DormantReplica: Sendable, Hashable {
  public let account: String
  public let ready: Int
  public let sent: Int
  public let pending: Int

  public init(account: String, ready: Int, sent: Int, pending: Int = 0) {
    self.account = account
    self.ready = ready
    self.sent = sent
    self.pending = pending
  }

  public var unsent: Int { ready + sent + pending }

  public static func == (lhs: DormantReplica, rhs: DormantReplica) -> Bool {
    lhs.account.utf8.elementsEqual(rhs.account.utf8) && lhs.ready == rhs.ready && lhs.sent == rhs.sent && lhs.pending == rhs.pending
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(Array(account.utf8))
    hasher.combine(ready)
    hasher.combine(sent)
    hasher.combine(pending)
  }
}

// An error a commit's body threw of its own, carried out of the transaction to its caller unchanged.
struct BodyError: Error {
  let error: any Error
}

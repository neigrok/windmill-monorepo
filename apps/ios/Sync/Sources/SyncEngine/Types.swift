import SyncCore
import SyncReplica

// The engine-only public types. The values products share live in SyncAPI.

public struct EngineConfig: Sendable {
  public var appVersion: String
  public var surface: Surface
  public var drivesLoops: Bool
  // How a pull page's chunks, its settling slices and a push answer's result batches are sized (§2.5).
  public var slicing: WriterSlicing

  // `drivesLoops` false builds the loops without starting them, for step-mode tests and the simulator.
  public init(appVersion: String, surface: Surface, drivesLoops: Bool = true, slicing: WriterSlicing = .measured) {
    self.appVersion = appVersion
    self.surface = surface
    self.drivesLoops = drivesLoops
    self.slicing = slicing
  }

  // §7.9 the products a bound replica serves: it subscribes them, judges a sign-in by them, and tallies their holdings;
  // those whose registry `surfaces` include `surface`.
  public func products(of registry: Registry) -> [String] {
    registry.products.filter { $0.surfaces.contains(surface) }.map(\.name)
  }
}

public enum EngineError: Error, Equatable, CustomStringConvertible {
  // Sign-out or re-authentication with no account signed in.
  case notSignedIn
  // A sign-in while another account is signed in: that account signs out first (§7.10 account change).
  case signedIn(account: String)
  // The server refused the sign-in's token, or a pending sign-in has none left: the app signs in again.
  case unauthenticated
  // The hello a sign-in needs got no answer: the sign-in stays pending, with nothing bound, until it is resumed.
  case unreachable
  // The server requires a newer app (§9.2 `minSchema`, a 426).
  case upgradeRequired
  // The server serves another registry, or names none (§2.4 One registry a product).
  case registryStopped(HelloStop)
  // A due signed-out decision has no answer.
  case decisionMissing(product: String)
  // What the decisions counted changed since the person was asked: ask again from `resumeSignIn()`.
  case signInChanged
  // The sign-in was cancelled, completed, or replaced by another.
  case signInEnded
  // The sign-in's question holds no answer of the store of `registry`: nothing is bound, ask again from `resumeSignIn()`.
  case signInMissed(registry: String)
  // The unsent entries, pending device values or refused saves differ from those a Discard counted: ask again from
  // `signOut()`.
  case signOutChanged(ready: Int, sent: Int, pending: Int = 0, refused: Int = 0)
  // The sign-out finished, was cancelled, or another sign-out replaced it.
  case signOutEnded
  // The store of `registry` was signed in as the account after the sign-out began, so the sign-out does not reach it:
  // nothing changes, ask again from `signOut()`.
  case signOutMissed(registry: String)
  // A product did not end in time what cannot outlive its seat, so the account change did not run.
  case productNotReady(product: String)

  public var description: String {
    switch self {
    case .notSignedIn: "no account is signed in on this device"
    case .signedIn(let account): "\(account) is signed in on this device; sign it out first"
    case .unauthenticated: "the server did not accept the sign-in"
    case .unreachable: "the server could not be reached"
    case .upgradeRequired: "the server requires a newer app"
    case .registryStopped(let stop): "sync stopped: \(stop)"
    case .decisionMissing(let product): "the signed-out decision for \(product) has no answer"
    case .signInChanged: "the work made signed out changed since the question was asked"
    case .signInEnded: "the sign-in was cancelled, completed or replaced"
    case .signInMissed(let registry): "\(registry) was left out of the sign-in's question; ask again"
    case .signOutChanged(let ready, let sent, let pending, let refused):
      "\(ready + sent + pending + refused) changes are unsent now, not the ones the confirmation counted"
    case .signOutEnded: "the sign-out finished, was cancelled or was replaced"
    case .signOutMissed(let registry): "\(registry) signed in after the sign-out began; sign out again"
    case .productNotReady(let product): "\(product) did not get ready for the account change in time"
    }
  }

  static func signOutChanged(_ counted: SignOut) -> EngineError {
    .signOutChanged(ready: counted.ready, sent: counted.sent, pending: counted.pending, refused: counted.refused)
  }

  // The service gave a sign-in no hello it could go on with, which holds back only a store with signed-out work (§7.10).
  var isServiceOutOfReach: Bool {
    switch self {
    case .unreachable, .registryStopped: true
    case .notSignedIn, .signedIn, .unauthenticated, .upgradeRequired, .decisionMissing, .signInChanged, .signInEnded,
         .signInMissed, .signOutChanged, .signOutEnded, .signOutMissed, .productNotReady: false
    }
  }

  // Accounts and products are the same only byte for byte (§9.1).
  public static func == (lhs: EngineError, rhs: EngineError) -> Bool {
    switch (lhs, rhs) {
    case (.signedIn(let a), .signedIn(let b)), (.decisionMissing(let a), .decisionMissing(let b)),
         (.signInMissed(let a), .signInMissed(let b)), (.signOutMissed(let a), .signOutMissed(let b)),
         (.productNotReady(let a), .productNotReady(let b)):
      a.utf8.elementsEqual(b.utf8)
    case (.signOutChanged(let a, let b, let c, let d), .signOutChanged(let e, let f, let g, let h)): (a, b, c, d) == (e, f, g, h)
    case (.registryStopped(let a), .registryStopped(let b)): a == b
    case (.notSignedIn, .notSignedIn), (.unauthenticated, .unauthenticated), (.unreachable, .unreachable),
         (.upgradeRequired, .upgradeRequired), (.signInChanged, .signInChanged), (.signInEnded, .signInEnded),
         (.signOutEnded, .signOutEnded):
      true
    default: false
    }
  }
}

// The account a replica holds, read in one transaction (`SyncEngine.heldAccount()`): the one its active replica is bound
// to, else the one a sign-in waits to bind (§7.10). A bind landing beside the read finds it one or the other, never
// neither, so whatever decides a replica's part in an account change decides from this one read.
enum HeldAccount {
  case bound(String)
  case signingIn(String)

  var account: String {
    switch self {
    case .bound(let account), .signingIn(let account): account
    }
  }
}

// Why the phone's stores cannot stand as given (`SyncReplicas`).
public enum ReplicasError: Error, Equatable, CustomStringConvertible {
  case empty
  case servedTwice(product: String)
  case unserved(product: String)
  // The list opened over the store of `registry` holding an account the seat does not, after its engine started.
  case setAsideAfterStart(registry: String)

  public var description: String {
    switch self {
    case .empty: "the app syncs no store"
    case .servedTwice(let product): "\(product) is served by two stores"
    case .unserved(let product): "no store serves \(product)"
    case .setAsideAfterStart(let registry):
      "\(registry) holds an account the seat does not and has started, so it cannot be set aside at its store; open the replica list before engine start"
    }
  }
}

// A replica an account left on this device at sign-out with Keep (§7.10): its unsent entries, which go on the account's
// next sign-in here, durable pending device work, and refused saves the person has not dismissed. A sent entry may already
// have landed.
public struct DormantReplica: Sendable, Hashable {
  public let account: String
  public let ready: Int
  public let sent: Int
  public let pending: Int
  public let refused: Int

  public init(account: String, ready: Int, sent: Int, pending: Int = 0, refused: Int = 0) {
    self.account = account
    self.ready = ready
    self.sent = sent
    self.pending = pending
    self.refused = refused
  }

  public var unsent: Int { ready + sent + pending + refused }

  public static func == (lhs: DormantReplica, rhs: DormantReplica) -> Bool {
    lhs.account.utf8.elementsEqual(rhs.account.utf8)
      && (lhs.ready, lhs.sent, lhs.pending, lhs.refused) == (rhs.ready, rhs.sent, rhs.pending, rhs.refused)
  }

  public func hash(into hasher: inout Hasher) {
    hasher.combine(Array(account.utf8))
    hasher.combine(ready)
    hasher.combine(sent)
    hasher.combine(pending)
    hasher.combine(refused)
  }
}

// An error a commit's body threw of its own, carried out of the transaction to its caller unchanged.
struct BodyError: Error {
  let error: any Error
}

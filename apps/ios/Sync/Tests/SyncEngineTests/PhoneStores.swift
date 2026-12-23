import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
import Synchronization

// The phone's three stores, roadmap's the seat, each over a scripted service of its own, with one credential and one list
// over them. `after` runs at every point of a store's transactions, so a test can end a run, or write, between two of them.
final class PhoneStores {
  enum Service: Sendable {
    // Serves the account the hello names, which holds records of the product, or none.
    case holding(Bool)
    case down
    // Answers for another registry.
    case misnamed
  }

  // One write a person makes in each product.
  enum Work {
    static func roadmap(_ index: Int) -> (ScopeRef, Gesture) {
      let id = String(index, radix: 16)
      let folder = Change.create("folder", id: .given(RecordID("f_" + String(repeating: "0", count: 16 - id.count) + id)), ["name": "Folder"])
      return (Roadmap.scope, Gesture(changes: [folder]))
    }

    static func gym(_ index: Int) -> (ScopeRef, Gesture) {
      (Gym.scope, Gesture(changes: [.put("weighin", day(index), present: true, ["kg": 80, "recordedAt": JSON(Rig.startMs)])]))
    }

    static func journal(_ index: Int) -> (ScopeRef, Gesture) {
      (Journal.scope, Gesture(changes: [.write("page", day(index), [:], texts: ["body": TextEdit(text: "Page \(index)")])]))
    }

    static func day(_ index: Int) -> RecordID {
      let (month, day) = (1 + index / 28, 1 + index % 28)
      return RecordID("2022-\(month < 10 ? "0" : "")\(month)-\(day < 10 ? "0" : "")\(day)")
    }
  }

  typealias Hook = @Sendable (String, CrashPoint) throws -> Void

  final class Points: Sendable {
    let hook = Mutex<Hook?>(nil)

    func crashPoints(of store: String) -> CrashPoints {
      CrashPoints { [self] point in
        let hook = hook.withLock { $0 }
        try hook?(store, point)
      }
    }
  }

  final class Services: Sendable {
    let standing = Mutex<[String: Service]>([:])

    func reply(_ registry: Registry, _ token: SessionToken?) -> Reply<HelloResponse> {
      let account = token.map { String($0.value.prefix(1)) }
      switch standing.withLock({ $0[registry.name] }) ?? .holding(false) {
      case .down: return .unreachable
      case .misnamed: return Reply(status: 200, body: PhoneStores.hello(registry, named: "probe", as: account, holds: false))
      case .holding(let holds):
        return Reply(status: 200, body: PhoneStores.hello(registry, named: registry.name, as: account, holds: holds))
      }
    }
  }

  let roadmap: Rig
  let gym: Rig
  let journal: Rig
  let tokens: InMemoryTokenStore
  let services = Services()
  let points = Points()
  var replicas: SyncReplicas

  // `bound`: the account each store named holds before the first launch, under the token "<account>1".
  init(bound: [String: String] = [:], bindings: [String: [any ProductBinding]] = [:]) throws {
    let tokens = InMemoryTokenStore()
    let (services, points) = (services, points)
    func store(_ registry: Registry) throws -> Rig {
      let account = bound[registry.name]
      let rig = try Rig(account: account, token: account.map { SessionToken("\($0)1") }, registry: registry,
                        bindings: bindings[registry.name] ?? [], crashPoints: points.crashPoints(of: registry.name), tokens: tokens)
      rig.transport.otherwiseHello { services.reply(registry, $0) }
      return rig
    }

    self.tokens = tokens
    roadmap = try store(Roadmap.registry)
    gym = try store(Gym.registry)
    journal = try store(Journal.registry)
    // Each rig opened a list of its own, which keeps no credential but its own store's.
    for account in bound.values { tokens.save(SessionToken("\(account)1"), for: account) }
    replicas = try SyncReplicas([roadmap.engine, gym.engine, journal.engine])
  }

  var rigs: [Rig] { [roadmap, gym, journal] }

  func serve(_ services: [String: Service]) {
    self.services.standing.withLock { standing in standing.merge(services) { _, new in new } }
  }

  // Another process over the same stores.
  func relaunch() throws {
    points.hook.withLock { $0 = nil }
    replicas = try SyncReplicas(rigs.map { try $0.relaunch() })
  }

  func write(_ work: (ScopeRef, Gesture)) throws {
    try Self.write(work, over: replicas)
  }

  static func write(_ work: (scope: ScopeRef, gesture: Gesture), over replicas: SyncReplicas) throws {
    guard case .product(let product) = work.scope.kind,
          case .committed = try replicas.serving(product).commit(work.scope, work.gesture) else { throw RigError("the commit was refused") }
  }

  // Each store in one line: whom its active replica holds, "-" for none and "A?" for a sign-in pending as A, with its
  // entries; then the entries each account left there.
  func standing() throws -> [String] {
    try rigs.map { rig in
      let device = try rig.store.read { try $0.device() }
      let active = device.activeReplica
      let pending = device.meta.pendingSignIn.map { "\($0)?" }
      let kept = device.replicas.filter { $0.meta.state == .dormant && !$0.outbox.isEmpty }.map { " kept \($0.meta.account ?? "") \($0.outbox.count)" }
      return "\(rig.store.registry.name) \(active.meta.account ?? pending ?? "-") \(active.outbox.count)" + kept.sorted().joined()
    }
  }

  // How many hellos each service has heard under a session.
  var hellos: [Int] {
    rigs.map { rig in
      rig.transport.calls.count { call in
        guard case .hello(let token) = call else { return false }
        return token != nil
      }
    }
  }

  static func hello(_ registry: Registry, named name: String, as account: String?, holds: Bool) -> JSON {
    var body: JSON.Object = [
      "serverTime": JSON(Rig.startMs), "epoch": "ep-1", "as": account.map(JSON.string) ?? .null, "schema": JSON(registry.version),
      "minSchema": JSON(registry.minVersion), "registry": .string(name),
    ]
    let holdsRecords = JSON.Object(uniqueKeysWithValues: registry.products.map { ($0.name, JSON.bool(holds)) })
    if account != nil { body["holdsRecords"] = .object(holdsRecords) }
    return .object(body)
  }
}

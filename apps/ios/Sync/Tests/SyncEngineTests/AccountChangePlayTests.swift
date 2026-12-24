import Foundation
import SyncAPI
import SyncCore
@testable import SyncEngine
import struct SyncModelServer.GymServerRules
import struct SyncModelServer.JournalServerRules
import struct SyncModelServer.ModelServer
import struct SyncModelServer.RoadmapServerRules
import protocol SyncModelServer.ServerRules
import struct SyncModelServer.ServerState
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
import Synchronization
import Testing

// The promise of §7.10 over a phone's three stores, played at random against three services that keep what they admit:
// sign-ins as two accounts with services out of reach or answering for another product, answers, Cancels, one beside
// another run, sign-outs, writes at any point between, relaunches, and deaths at any side of any commit. A piece of work is
// always somewhere, unless an answer that named it discarded it; and it is never with two accounts, nor with one the
// person did not sign in as. In every other game both accounts already hold work, so a sign-in asks. The games together reach
// every `PlayReach`. SYNC_SEED and ACCOUNT_GAMES play other games.
struct AccountChangePlayTests {
  @Test(.timeLimit(.minutes(20))) func noWorkIsLostAndNoneReachesAnotherAccount() async throws {
    let environment = ProcessInfo.processInfo.environment
    let games = environment["ACCOUNT_GAMES"].flatMap(Int.init) ?? 60
    let seed = environment["SYNC_SEED"].flatMap(UInt64.init) ?? 1

    let worked = try await PlayedPhone.servicesWithWork()
    var failures: [String] = []
    var reached: [PlayReach: Int] = [:]
    for game in 0..<games {
      var random = SeededRandom(seed: seed &* 1_000_003 &+ UInt64(game))
      var acts: [PlayAct] = []
      for _ in 0..<24 { acts.append(PlayAct.draw(after: acts.last, &random)) }
      let states = game.isMultiple(of: 2) ? worked : PlayedPhone.newServices
      let phone = try PlayedPhone(states)
      let wrong = try await phone.play(acts)
      reached.merge(phone.reached.withLock { $0 }, uniquingKeysWith: +)
      guard let wrong else { continue }

      let short = try await Self.shrunk(acts, over: states)
      let why = try await PlayedPhone(states).play(short) ?? "\(wrong), though not every time"
      failures.append("game \(game): \(short.map(\.description).joined(separator: " · ")) => \(why)")
      guard failures.count < 5 else { break }
    }

    #expect(failures.joined(separator: "\n") == "")
    #expect(PlayReach.allCases.filter { reached[$0] == nil } == [], "\(reached)")
  }

  // The acts of a failing game without every one it fails without.
  static func shrunk(_ acts: [PlayAct], over states: [ServerState]) async throws -> [PlayAct] {
    var acts = acts
    for index in acts.indices.reversed() {
      var fewer = acts
      fewer.remove(at: index)
      if try await PlayedPhone(states).play(fewer) != nil { acts = fewer }
    }
    return acts
  }
}

// Where an account change can stand that a promise could break from.
enum PlayReach: String, CaseIterable, Sendable {
  case added, discarded, kept, unsentDiscarded
  // The process died between two stores of a sign-in, or of a sign-out.
  case signInCut, signOutCut
  // A sign-in given up by another account's.
  case replaced
}

enum ServiceMode: String, CaseIterable, Sendable {
  case up, down, misnamed
}

enum PlayAct: Sendable, CustomStringConvertible {
  // `draft`: a device row its product counts as pending work, roadmap's alone.
  case write(Int, draft: Bool)
  case signIn(String, [ServiceMode])
  case resume([ServiceMode])
  case answer([Bool])
  // Of the sign-in pending, or of one as this account whatever is.
  case cancel(String?)
  case signOut
  case finish(discards: Bool)
  case sync
  case relaunch
  // `beside`: the acts run together, the second begun after that many turns of the scheduler.
  indirect case beside(PlayAct, PlayAct, after: Int)
  // The process dies at that point of the act's transactions, counted over every store, or as the act ends.
  indirect case killed(Int, PlayAct)

  static func draw(after last: PlayAct?, _ random: inout SeededRandom) -> PlayAct {
    let act = Int.random(in: 0..<3, using: &random) > 0 ? last?.sequel(&random) ?? simple(&random) : simple(&random)
    // An account change has some eight points; two acts at once, and a sync, many more.
    let point = Int.random(in: 0..<(Bool.random(using: &random) ? 8 : 24), using: &random)
    switch Int.random(in: 0..<10, using: &random) {
    case 0, 1, 2: return .killed(point, act)
    case 3, 4: return .beside(act, simple(&random), after: Int.random(in: 0..<40, using: &random))
    case 5: return .killed(point, .beside(act, simple(&random), after: Int.random(in: 0..<40, using: &random)))
    default: return act
    }
  }

  // What a person does next: works signed out, signs in, answers or gives up, and takes up what a death cut short.
  func sequel(_ random: inout SeededRandom) -> PlayAct? {
    let givesUp = Int.random(in: 0..<3, using: &random) == 0
    let account = Bool.random(using: &random) ? "A" : "B"
    switch self {
    case .finish, .cancel:
      return .write(Int.random(in: 0..<3, using: &random), draft: false)
    case .write:
      return .signIn(account, [.up, .up, .up])
    case .signIn(let account, _):
      return givesUp ? .cancel(account) : .answer((0..<3).map { _ in Bool.random(using: &random) })
    case .resume:
      return .answer((0..<3).map { _ in Bool.random(using: &random) })
    case .killed:
      return Bool.random(using: &random) ? .cancel(nil) : .resume([.up, .up, .up])
    case .answer:
      return .finish(discards: givesUp)
    case .signOut, .sync, .relaunch, .beside:
      return nil
    }
  }

  static func simple(_ random: inout SeededRandom) -> PlayAct {
    let isAllUp = Bool.random(using: &random)
    let modes = (0..<3).map { _ in isAllUp ? .up : [ServiceMode.up, .up, .down, .misnamed][Int.random(in: 0..<4, using: &random)] }
    let account = Bool.random(using: &random) ? "A" : "B"
    switch Int.random(in: 0..<20, using: &random) {
    case 0, 1, 2, 3: return .write(Int.random(in: 0..<3, using: &random), draft: Int.random(in: 0..<4, using: &random) == 0)
    case 4, 5, 6, 7: return .signIn(account, modes)
    case 8: return .resume(modes)
    case 9: return .answer((0..<3).map { _ in Bool.random(using: &random) })
    case 10, 11: return .cancel(account)
    case 12: return .signOut
    case 13, 14, 15, 16, 17, 18: return .finish(discards: Int.random(in: 0..<3, using: &random) == 0)
    default: return Bool.random(using: &random) ? .sync : .relaunch
    }
  }

  var description: String {
    switch self {
    case .write(let store, let draft): "\(draft ? "draft" : "write") \(store)"
    case .signIn(let account, let modes): "signIn \(account) \(modes.map(\.rawValue).joined(separator: ","))"
    case .resume(let modes): "resume \(modes.map(\.rawValue).joined(separator: ","))"
    case .answer(let adds): "answer \(adds.map { $0 ? "add" : "discard" }.joined(separator: ","))"
    case .cancel(let account): "cancel \(account ?? "pending")"
    case .signOut: "signOut"
    case .finish(let discards): "finish \(discards ? "discard" : "keep")"
    case .sync: "sync"
    case .relaunch: "relaunch"
    case .beside(let first, let second, let after): "(\(first) | \(after) \(second))"
    case .killed(let point, let act): "killed@\(point) (\(act))"
    }
  }
}

// The one process that dies: from the point on, no store commits, no credential changes and no service hears it.
final class Mortality: Sendable {
  struct Dead: Error {}

  let state = Mutex<(left: Int?, dead: Bool)>((nil, false))

  var isDead: Bool { state.withLock(\.dead) }

  func arm(_ points: Int?) { state.withLock { $0 = (points, false) } }
  func die() { state.withLock { $0 = (nil, true) } }

  var crashPoints: CrashPoints {
    CrashPoints { [self] point in
      guard point.isCommit else { return }
      let dead = state.withLock { state -> Bool in
        guard !state.dead, let left = state.left else { return state.dead }
        state = left == 0 ? (nil, true) : (left - 1, false)
        return state.dead
      }
      if dead { throw Dead() }
    }
  }
}

final class MortalTokens: TokenStore {
  let kept = InMemoryTokenStore()
  let mortality: Mortality

  init(_ mortality: Mortality) {
    self.mortality = mortality
  }

  func token(for account: String) -> SessionToken? { kept.token(for: account) }
  func accounts() -> [String] { kept.accounts() }

  func save(_ token: SessionToken, for account: String) throws {
    guard !mortality.isDead else { throw Mortality.Dead() }
    kept.save(token, for: account)
  }

  func delete(for account: String) throws {
    guard !mortality.isDead else { throw Mortality.Dead() }
    kept.delete(for: account)
  }
}

// One product's service as the phone reaches it now.
final class PlayedService: SyncTransport {
  let network: SimNetwork
  let mortality: Mortality
  let mode = Mutex(ServiceMode.up)

  init(_ network: SimNetwork, _ mortality: Mortality) {
    self.network = network
    self.mortality = mortality
  }

  var isOutOfReach: Bool { mortality.isDead || mode.withLock { $0 == .down } }

  // The phone's one credential, whose first letter is its account, as this service's own session.
  func session(_ token: SessionToken) -> SessionToken { network.server.token(for: String(token.value.prefix(1))) }

  func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    guard !isOutOfReach else { return .unreachable }
    guard mode.withLock({ $0 == .misnamed }) else { return await network.hello(token: token.map(session)) }

    let account = token.map { String($0.value.prefix(1)) }
    return Reply(status: 200, body: LifecycleTests.hello(holds: nil, as: account))
  }

  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    isOutOfReach ? .unreachable : await network.push(request, token: session(token))
  }

  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    isOutOfReach ? .unreachable : await network.pull(request, token: token.map(session))
  }

  func openLive(token: SessionToken) async -> Reply<any LiveConnection> { .unreachable }
}

final class PlayedPhone: Sendable {
  // A piece of work the person made, under a key of its own, and whose it became.
  struct Item {
    enum Place {
      case record(RecordKey)
      // A device row its product counts as pending work.
      case row(String)
    }

    let store: Int
    let place: Place
    var owner: String?
    // An answer that named it said Discard.
    var isDiscarded = false

    var name: String {
      switch place {
      case .record(let key): "\(PlayedPhone.registries[store].name) \(key)"
      case .row(let row): "\(PlayedPhone.registries[store].name) \(row)"
      }
    }
  }

  // The process the person has open: its list, and what each confirmation on screen named.
  struct Process {
    var replicas: SyncReplicas
    var question: JoinedSignIn?
    var asked: Set<Int> = []
    var leaving: JoinedSignOut?
    var counted: Set<Int> = []
  }

  static let registries = [Roadmap.registry, Gym.registry, Journal.registry]
  static let scopes = [Roadmap.scope, Gym.scope, Journal.scope]

  let clock = SimClock(wallMs: Rig.startMs)
  let mortality = Mortality()
  let tokens: MortalTokens
  let services: [PlayedService]
  let stores: [Store]
  let forkGuards = PlayedPhone.registries.map { _ in InMemoryForkGuardStore() }
  let launches: Mutex<UInt64>
  let written = Mutex(0)
  let process: Mutex<Process>
  let items = Mutex<[Item]>([])
  let reached = Mutex<[PlayReach: Int]>([:])

  static let newServices = registries.map { _ in ServerState(epoch: "ep-1") }

  // `launch`: the first of its launches, which its replicas are named after.
  init(_ states: [ServerState], launch: UInt64 = 0) throws {
    let (mortality, clock) = (mortality, clock)
    let rules: [any ServerRules] = [RoadmapServerRules(), GymServerRules(), JournalServerRules()]
    let hooks = DeviceHooks(pendingWork: { _, rows in rows.members.map(\.key).filter { $0.hasPrefix("stepDrafts:") } })
    tokens = MortalTokens(mortality)
    services = states.indices.map { index in
      let server = ModelServer(registry: Self.registries[index], rules: rules[index], state: states[index])
      return PlayedService(SimNetwork(server: server, clock: clock), mortality)
    }
    launches = Mutex(launch)
    stores = try Self.registries.map { try Store.inMemory(registry: $0, crashPoints: mortality.crashPoints, deviceHooks: hooks) }
    process = try Mutex(Process(replicas: Self.launched(stores, services, tokens, forkGuards, clock, launch: launch)))
  }

  // The services once each account has worked in every product, on another phone.
  static func servicesWithWork() async throws -> [ServerState] {
    let phone = try PlayedPhone(newServices, launch: 1_000)
    phone.written.withLock { $0 = 300 }
    for account in ["A", "B"] {
      try await phone.join(account)
      for store in phone.stores.indices { phone.write(in: store, draft: false) }
      await LifecycleTests.settle(phone.replicas.engines)
    }
    return phone.services.map(\.network.server.state)
  }

  static func launched(_ stores: [Store], _ services: [PlayedService], _ tokens: MortalTokens, _ forkGuards: [InMemoryForkGuardStore],
                       _ clock: SimClock, launch: UInt64) throws -> SyncReplicas {
    try SyncReplicas(stores.indices.map { index in
      try SyncEngine(
        config: EngineConfig(appVersion: "1.0", surface: .ios, drivesLoops: false), store: stores[index], transport: services[index],
        tokens: tokens, forkGuard: forkGuards[index], clock: clock.engineClock,
        random: SeededRandomSource(seed: 1 + launch * 100 + UInt64(index)), connectivity: SwitchedConnectivity())
    })
  }

  var replicas: SyncReplicas { process.withLock(\.replicas) }

  // What is wrong after the first act that breaks the promise, or at the end, when every account has signed in again and
  // every service holds what it should; nil when nothing is.
  func play(_ acts: [PlayAct]) async throws -> String? {
    for act in acts {
      try await run(act)
      if let wrong = try broken() { return "after \(act): \(wrong)" }
    }
    return try await end()
  }

  func reach(_ place: PlayReach) { reached.withLock { $0[place, default: 0] += 1 } }

  func run(_ act: PlayAct) async throws {
    clock.advance(ms: 10)
    switch act {
    case .relaunch:
      try relaunch()
    case .killed(let point, let act):
      mortality.arm(point)
      try await run(act)
      mortality.die()
      try relaunch()
    case .beside(let first, let second, let turns):
      async let one: Void = step(first)
      for _ in 0..<turns { await Task.yield() }
      await step(second)
      await one
    case .write, .signIn, .resume, .answer, .cancel, .signOut, .finish, .sync:
      await step(act)
    }
  }

  func relaunch() throws {
    mortality.arm(nil)
    let isJoinedBeside = try replicas.engines.dropFirst().contains { try $0.signedInAccount() != nil }
    switch try replicas.primary.heldAccount() {
    case .signingIn? where isJoinedBeside: reach(.signInCut)
    case nil where isJoinedBeside: reach(.signOutCut)
    case .signingIn?, .bound?, nil: break
    }

    let launch = launches.withLock { launches in
      launches += 1
      return launches
    }
    let replicas = try Self.launched(stores, services, tokens, forkGuards, clock, launch: launch)
    process.withLock { $0 = Process(replicas: replicas) }
  }

  // One act over the stores as they stand. What it throws, the person sees and acts again; what it breaks, the check finds.
  func step(_ act: PlayAct) async {
    let open = process.withLock { $0 }
    switch act {
    case .write(let store, let draft):
      write(in: store, draft: draft && store == 0)
    case .signIn(let account, let modes):
      serve(modes)
      if case .signingIn(let pending)? = try? open.replicas.primary.heldAccount(), pending != account { reach(.replaced) }
      await ask { try await open.replicas.signIn(account: account, token: self.token(account)) }
    case .resume(let modes):
      serve(modes)
      await ask { try await open.replicas.resumeSignIn() }
    case .answer(let adds):
      guard let question = open.question, !question.isComplete else { return }
      let stores = question.decisions.map { decision in Self.registries.firstIndex { $0.name == decision.product }! }
      let answers = Dictionary(uniqueKeysWithValues: stores.map { (Self.registries[$0].name, adds[$0] ? LineageAnswer.add : .discard) })
      await discarding(open.asked.filter { index in items.withLock { !adds[$0[index].store] } }) {
        try await question.complete(answers)
        for index in stores { reach(adds[index] ? .added : .discarded) }
      }
    case .cancel(let named):
      guard let account = named ?? (try? open.replicas.primary.heldAccount()?.account) else { return }
      _ = try? await open.replicas.cancelSignIn(account: account)
    case .signOut:
      await askToLeave(open.replicas)
    case .finish(let discards):
      if open.leaving == nil { await askToLeave(open.replicas) }
      let (leaving, counted) = process.withLock { ($0.leaving, $0.counted) }
      guard let leaving else { return }
      await discarding(discards ? counted : []) {
        try await leaving.finish(discards ? .discard : .keep)
        if !counted.isEmpty { reach(discards ? .unsentDiscarded : .kept) }
      }
      process.withLock { $0.leaving = nil }
    case .sync:
      await LifecycleTests.settle(open.replicas.engines)
    case .relaunch, .beside, .killed:
      return
    }
  }

  // Every sign-in brings a credential of its own.
  func token(_ account: String) -> SessionToken { SessionToken("\(account)\(clock.nowMs())") }

  func serve(_ modes: [ServiceMode]) {
    for (service, mode) in zip(services, modes) { service.mode.withLock { $0 = mode } }
  }

  // A sign-in's question names the signed-out work of its products as it stands.
  func ask(_ signIn: () async throws -> JoinedSignIn?) async {
    guard let session = try? await signIn(), !session.isComplete else { return }
    let products = session.decisions.map(\.product)
    let signedOut = ((try? work(of: nil)) ?? []).filter { index in items.withLock { products.contains(Self.registries[$0[index].store].name) } }
    process.withLock { ($0.question, $0.asked) = (session, signedOut) }
  }

  // A sign-out's confirmation counts the account's work no service holds yet.
  func askToLeave(_ replicas: SyncReplicas) async {
    guard let leaving = try? await replicas.signOut() else { return }
    let counted = ((try? work(of: leaving.account)) ?? []).filter { index in accountsServing(items.withLock { $0[index] }).isEmpty }
    process.withLock { ($0.leaving, $0.counted) = (leaving, counted) }
  }

  // An answer that may discard `named`; one refused because the work changed or the confirmation ended discards nothing.
  func discarding(_ named: Set<Int>, _ answer: () async throws -> Void) async {
    let newly = items.withLock { items in named.filter { !items[$0].isDiscarded } }
    mark(newly, isDiscarded: true)
    do {
      try await answer()
    } catch EngineError.signInChanged, EngineError.signInEnded, EngineError.signOutChanged, EngineError.signOutEnded, EngineError.signOutMissed {
      mark(newly, isDiscarded: false)
    } catch {}
  }

  func mark(_ marked: Set<Int>, isDiscarded: Bool) {
    items.withLock { items in for index in marked { items[index].isDiscarded = isDiscarded } }
  }

  // A new piece of work under a key no other has. One whose write is cut off after its commit stands all the same.
  func write(in store: Int, draft: Bool) {
    let number = written.withLock { written in
      written += 1
      return written
    }
    items.withLock { items in
      let id = String(number, radix: 16)
      let hex = String(repeating: "0", count: 16 - id.count) + id
      let (place, gesture): (Item.Place, Gesture) = switch (store, draft) {
      case (0, true):
        (.row("stepDrafts:t_" + hex), Gesture(changes: [], local: [DeviceWrite(key: "stepDrafts:t_" + hex, value: ["label": "Unsaved"])]))
      case (0, false): (.record(RecordKey("folder", RecordID("f_" + hex))), PhoneStores.Work.roadmap(number).1)
      case (1, _): (.record(RecordKey("weighin", PhoneStores.Work.day(number))), PhoneStores.Work.gym(number).1)
      default: (.record(RecordKey("page", PhoneStores.Work.day(number))), PhoneStores.Work.journal(number).1)
      }
      let item = Item(store: store, place: place)
      _ = try? process.withLock(\.replicas).engines[store].commit(Self.scopes[store], gesture)
      if let holders = try? holders(of: item), !holders.isEmpty { items.append(item) }
    }
  }

  // MARK: What stands

  // Whom a piece of work is with now, nil for the signed-out replica: every replica of its store and every account's rows
  // at its service.
  func holders(of item: Item) throws -> Set<String?> {
    let device = try stores[item.store].read { try $0.device(rows: true) }
    let scope = Self.scopes[item.store]
    let onPhone = device.replicas.filter { replica in
      switch item.place {
      case .row(let row): replica.deviceRows.values.contains { $0[row] != nil }
      case .record(let key):
        replica.outbox.contains { entry in entry.intent.deltas.contains { $0.key == key } }
          || replica.confirmed[scope]?.all.contains { $0.key == key } == true
      }
    }
    return Set(onPhone.map(\.meta.account)).union(accountsServing(item).map(Optional.some))
  }

  func accountsServing(_ item: Item) -> [String] {
    guard case .record(let key) = item.place else { return [] }
    let server = services[item.store].network.server
    return ["A", "B"].filter { server.rows(Self.scopes[item.store], of: $0).contains { $0.key == key } }
  }

  func work(of account: String?) throws -> Set<Int> {
    let items = items.withLock { $0 }
    return try Set(items.indices.filter { try holders(of: items[$0]).contains(account) })
  }

  func broken() throws -> String? {
    let held = try replicas.primary.heldAccount()?.account
    var items = items.withLock { $0 }
    for (index, item) in items.enumerated() {
      let holders = try holders(of: item)
      if holders.isEmpty, !item.isDiscarded { return "\(item.name) is lost" }
      if holders.count > 1 { return "\(item.name) is with \(holders.map { $0 ?? "no one" }.sorted())" }
      guard let holder = holders.first else { continue }
      if let owner = item.owner, holder != owner { return "\(item.name) of \(owner) is with \(holder ?? "no one")" }
      items[index].owner = holder
    }
    self.items.withLock { $0 = items }

    for engine in replicas.engines {
      guard let bound = try engine.signedInAccount(), bound != held else { continue }
      return "\(engine.registry.name) is bound to \(bound) while the seat holds \(held ?? "no one")"
    }
    let credentials = tokens.accounts().filter { $0 != held }
    return credentials.isEmpty ? nil : "credentials of \(credentials) with \(held ?? "no one") held"
  }

  // Every service in reach again: what is under way ends, then each account signs in in turn, adds what waits and syncs.
  func end() async throws -> String? {
    serve([.up, .up, .up])
    try relaunch()
    for account in ["A", "B", "A", "B"] {
      try await join(account)
      await LifecycleTests.settle(replicas.engines)

      if let wrong = try broken() { return "after the last sign-in as \(account): \(wrong)" }
      guard try replicas.engines.allSatisfy({ try $0.signedInAccount() == account }) else { return "a store never joined \(account)" }
    }

    for item in items.withLock({ $0 }) where !item.isDiscarded {
      guard case .record = item.place else { continue }
      let served = accountsServing(item)
      if served != [item.owner] { return "\(item.name) of \(item.owner ?? "no one") reached \(served)" }
    }
    return nil
  }

  // The person leaves whatever account the phone holds, keeping its work, and signs in as this one with everything added.
  func join(_ account: String) async throws {
    switch try replicas.primary.heldAccount() {
    case .bound(let current)? where current != account: try await replicas.signOut().finish(.keep)
    case .signingIn(let pending)?: try await replicas.cancelSignIn(account: pending)
    case .bound?, nil: break
    }

    let signIn = try await replicas.signIn(account: account, token: token(account))
    try await signIn.complete(Dictionary(uniqueKeysWithValues: signIn.decisions.map { ($0.product, .add) }))
    if let rest = try await replicas.resumeSignIn() {
      try await rest.complete(Dictionary(uniqueKeysWithValues: rest.decisions.map { ($0.product, .add) }))
    }
  }
}

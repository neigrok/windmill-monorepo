import Synchronization
import SyncAPI
import SyncCore
import SyncReplica
import SyncStore

// §9.2 the hello, which every part of the engine says the same way: what one answer settled, the hold §2.4's Product
// rails put on a store until a hello names its composition, and the prober that says the hello alone while the server is
// unreachable or the store is held.

// What a hello settled, one answer for every caller. `stopped`: a `200` that named another composition, or none, which the
// engine took nothing of. `upgrade`: a `426`, or a `200` whose `minSchema` is above the registry's version. `named`: a
// `200` the store took, which names the composition (a store below `Registry.helloCompositionSchema` reads none, so every
// `200` it takes is named). `unnamed`: any other answer, which leaves a hold as it stood, or none (`.unreachable`).
package enum HelloAnswer: Sendable {
  case stopped(HelloStop)
  case upgrade
  case named(HelloResponse)
  case unnamed(Reply<HelloResponse>)
}

// §2.4 Product rails: from an engine start, a store whose registry names its composition in hello sends no pull, push or
// live upgrade until a `200` hello names it; a hello that names another, or none, stops the store until one does. Both are
// kept in memory, so the next engine start holds again.
struct CompositionHold: Sendable {
  private(set) var awaitsHello: Bool
  private(set) var stop: HelloStop?

  init(registry: Registry) {
    awaitsHello = registry.helloNamesComposition
  }

  var holds: Bool { awaitsHello || stop != nil }

  // True when the stop begins: the store was not stopped before.
  mutating func hold(_ stop: HelloStop) -> Bool {
    let began = self.stop == nil
    self.stop = stop
    return began
  }

  // What a hello that names the composition ends: nothing, the wait from engine start, or a stop.
  enum Release {
    case nothing, wait, stop
  }

  mutating func release() -> Release {
    defer {
      awaitsHello = false
      stop = nil
    }

    if stop != nil { return .stop }
    if awaitsHello { return .wait }
    return .nothing
  }
}

extension EngineCore {
  // §9.2 under `token`, or none, the one handling of every hello. An answer the replica it went for no longer stands
  // for, or the account's token no longer is, settles nothing. A stop holds the store before anything is written, and
  // takes nothing of the hello. Otherwise the store takes its offset sample (§10.4) and the server's schema, and a store
  // that cannot throws its failure; an answer handled as a 401 (§9.1) pauses the replica while `token` is still the
  // account's; a `200` releases the hold; and a `minSchema` above the registry's version, or a 426, requires an upgrade.
  func hello(transport: any SyncTransport, token: SessionToken?) async throws -> HelloAnswer {
    guard connectivity.isOnline, !Task.isCancelled else { return .unnamed(.unreachable) }
    let before = try? seat()
    let send = clock.wall.reading()
    let reply = await answered(operation: "sync_hello", method: "GET", abandonOnCancellation: true) { [transport] in
      await transport.hello(token: token)
    }.reply
    guard !Task.isCancelled else { return .unnamed(.unreachable) }

    let current = try? seat()
    guard before?.replica == current?.replica, before?.account == current?.account, before?.state == current?.state else {
      return .unnamed(.unreachable)
    }
    if let account = before?.account, tokens.token(for: account) != token { return .unnamed(.unreachable) }
    guard case .answered(let answer) = reply else { return .unnamed(reply) }

    if let stop = HelloStop(answer, registry: registry) {
      stopComposition(stop)
      return .stopped(stop)
    }

    let timing = Timing(send: send, recv: clock.wall.reading())
    switch try write({ store, _ in try store.hear(answer, timing: timing) }) {
    case .stopped(let stop): preconditionFailure("the store heard a hello that stops it: \(stop)")
    case .unauthenticated:
      if let replica = current?.replica { _ = try? pauseAuth(replica, sentUnder: token) }
    case .heard:
      break
    }

    switch answer {
    case .ok(let hello):
      releaseComposition()
      guard hello.minSchema <= registry.version else {
        requireUpgrade()
        return .upgrade
      }
      return .named(hello)
    case .failed(let failure):
      guard !failure.requiresUpgrade else {
        requireUpgrade()
        return .upgrade
      }
      return .unnamed(reply)
    }
  }

  // Whether the store sends nothing but hello (§2.4 Product rails).
  var holdsRequests: Bool { composition.withLock(\.holds) }

  var compositionStop: HelloStop? { composition.withLock(\.stop) }

  // The whole store stops: the stop is filed once, as it begins, with the composition the server named; the status says
  // why, the live socket closes, and the prober asks again on its ladder.
  func stopComposition(_ stop: HelloStop) {
    let began = composition.withLock { $0.hold(stop) }
    if began { telemetry.failure("sync_composition", kind: stop.reason, properties: stop.served.map { ["served": $0] } ?? [:]) }
    publish(\.status)
    wakes.live.kick()
    wakes.prober.kick()
  }

  // A hello named the composition: a hold ends, a stop's end is announced (`compositionCleared`), and every loop sends
  // what waited.
  func releaseComposition() {
    var change = StoreChange()
    change.status = true
    switch composition.withLock({ $0.release() }) {
    case .nothing: return
    case .wait: publisher.publish(change, [])
    case .stop: publisher.publish(change, [.compositionCleared])
    }
    wakes.kickAll()
  }
}

// MARK: - The prober

package enum ProberStep: Sendable, Hashable {
  // Look again now: a hello has just been answered, or has not.
  case again
  // The server answers and the store is not held, or nothing may ask it now (offline, in the background, an upgrade
  // required, a sign-in pending): wait for a kick.
  case idle
  // The server cannot be reached, or the store is held: ask it again in `ms`, or at a kick.
  case wait(ms: Int64)
}

// While the server is marked unreachable (`EngineCore.heard`), or the store is held for its composition (§2.4 Product
// rails), a hello alone asks it again on the backoff ladder, so the status turns back even on a phone whose loops have
// nothing to send or pull, and a held store learns when its rails serve it. A network change asks at once, on a fresh
// ladder, and so does a return to the foreground while the store is held. The ladder starts afresh too once the server
// has been heard `settledMs` on end with the store not held, so a server that answers hellos and fails the rest is asked
// ever more slowly, and the status turns no faster than the ladder. A pending sign-in sends nothing but its own hello,
// which its owner asks again, so the prober stands aside until it completes or is given up; but not while the store is
// held, since a sign-in waits for the stop to clear and only the prober asks again.
package actor Prober {
  static let settledMs: Int64 = 30_000

  let core: EngineCore
  let transport: any SyncTransport
  var backoff = Backoff()
  var due: Int64?
  var network: Int
  var lifecycle: Int
  // When the server was first seen heard, the store not held, in this stretch of it being so.
  var heardSince: Int64?

  init(core: EngineCore, transport: any SyncTransport) {
    self.core = core
    self.transport = transport
    network = core.connectivityGeneration.withLock { $0 }
    lifecycle = core.lifecycleGeneration.withLock { $0 }
  }

  package nonisolated var wake: Wake { core.wakes.prober }

  func run() async {
    while !Task.isCancelled {
      let seen = wake.kicks
      switch await step() {
      case .again: continue
      case .idle: await wake.wait(past: seen)
      case .wait(let ms): await wake.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
      }
    }
  }

  // Asks the server under the seat's token once the next hello is due, or answers how long until it is.
  package func step() async -> ProberStep {
    let mono = core.clock.wall.reading().mono
    let network = core.connectivityGeneration.withLock { $0 }
    let lifecycle = core.lifecycleGeneration.withLock { $0 }
    let foregrounded = lifecycle != self.lifecycle
    if network != self.network || (foregrounded && core.holdsRequests) {
      backoff.reset()
      due = mono
    }
    self.network = network
    self.lifecycle = lifecycle

    guard core.unreachable.load(ordering: .relaxed) || core.holdsRequests else {
      heardSince = heardSince ?? mono
      due = nil
      return .idle
    }
    if let heardSince, mono - heardSince >= Self.settledMs { backoff.reset() }
    heardSince = nil

    guard core.isForeground, core.connectivity.isOnline, !core.upgradeRequired else { return .idle }
    if !core.holdsRequests, (try? core.storageRead { try $0.deviceMeta()?.meta.pendingSignIn }) != nil { return .idle }
    let due = self.due ?? mono + backoff.next(ceilingMs: core.backoffCeilingMs(), floorMs: 0, random: core.random)
    guard due <= mono else {
      self.due = due
      return .wait(ms: due - mono)
    }

    self.due = nil
    _ = try? await core.hello(transport: transport, token: core.seatToken())
    return .again
  }
}

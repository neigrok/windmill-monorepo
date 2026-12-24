import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import Synchronization

// The faults a person turns on (design §10 "Faults"), in front of the network, connectivity and the device clock.

// MARK: - The network

// In front of the real transport. Offline answers no call and tells the engine's connectivity; a refusal queued answers
// the next call with its status (a forced 401 or 503) and sends nothing.
nonisolated final class FaultInjectingTransport: SyncTransport {
  struct Switches {
    var offline = false
    var refusals: [Int] = []
  }

  let inner: any SyncTransport
  let connectivity = FaultConnectivity()
  let switches = Mutex(Switches())

  init(_ inner: any SyncTransport) {
    self.inner = inner
  }

  var isOffline: Bool { switches.withLock(\.offline) }

  func setOffline(_ offline: Bool) {
    switches.withLock { $0.offline = offline }
    connectivity.force(offline: offline)
  }

  // The next call is answered `status` without reaching the server.
  func refuseNext(_ status: Int) {
    switches.withLock { $0.refusals.append(status) }
  }

  // The answer of the fault the next call meets, or none where the call goes to the server.
  func takeFault<Body: Sendable>() -> Reply<Body>? {
    switches.withLock { switches in
      if switches.offline { return .unreachable }
      return switches.refusals.isEmpty ? nil : .answered(.failed(HTTPFailure(status: switches.refusals.removeFirst())))
    }
  }

  func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    if let fault: Reply<HelloResponse> = takeFault() { return fault }
    return await inner.hello(token: token)
  }

  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    if let fault: Reply<PushResponse> = takeFault() { return fault }
    return await inner.push(request, token: token)
  }

  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    if let fault: Reply<PullResponse> = takeFault() { return fault }
    return await inner.pull(request, token: token)
  }

  func openLive(token: SessionToken) async -> Reply<any LiveConnection> {
    if let fault: Reply<any LiveConnection> = takeFault() { return fault }
    return await inner.openLive(token: token)
  }
}

// The device's network path, which the offline fault overrides.
nonisolated final class FaultConnectivity: Connectivity {
  let path = PathConnectivity()
  let forcedOffline = Atomic(false)
  let handlers = Mutex<[@Sendable (Bool) -> Void]>([])

  init() {
    path.onChange { [weak self] _ in self?.changed() }
  }

  var isOnline: Bool { path.isOnline && !forcedOffline.load(ordering: .relaxed) }

  func onChange(_ handler: @escaping @Sendable (Bool) -> Void) {
    handlers.withLock { $0.append(handler) }
  }

  func force(offline: Bool) {
    forcedOffline.store(offline, ordering: .relaxed)
    changed()
  }

  func changed() {
    let online = isOnline
    for handler in handlers.withLock({ $0 }) { handler(online) }
  }
}

// MARK: - The device clock

// The system clock with a skew added to its wall time, as a phone whose clock is set wrong: the monotonic clock and the
// boot are the system's, so a skew changed while the app runs, or between two launches, is a jump the engine can see.
nonisolated final class FaultClock: WallClock {
  let system = SystemClock()
  let skew: Atomic<Int64>

  init(skewMs: Int64) {
    skew = Atomic(skewMs)
  }

  var skewMs: Int64 { skew.load(ordering: .relaxed) }

  func setSkew(ms: Int64) {
    skew.store(ms, ordering: .relaxed)
  }

  func nowMs() -> Int64 {
    system.nowMs() + skewMs
  }

  func reading() -> ClockReading {
    let reading = system.reading()
    return ClockReading(wall: reading.wall + skewMs, mono: reading.mono, boot: reading.boot)
  }
}

import SyncAPI
import SyncCore
import SyncReplica
import SyncStore

// §7.4 the sender: one per device, for the active replica while it is bound, not paused and online. Each round numbers
// ready entries into a push, sends it with the account's token, and records the answer as its ordered transactions
// (design §6.3), each revalidating the entries it names by replica and `n`; the round's outcome says what comes next.
// Rounds are single-flight whoever runs them (the loop, the leave flush, the simulator). No round pushes before the time
// the server last asked it to wait, and none but a leave's first pushes inside the backoff after a clock-skew recovery.

package enum SenderStep: Sendable, Hashable {
  // Push again now.
  case again
  // Nothing to send, offline, no bound replica, a sign-out holds it, the store held for its registry (§2.4 One registry
  // a product), or the caller was cancelled before its turn: wait for a kick.
  case idle
  // An answer handled as a 401 (§9.1), or no token for the account: wait for re-authentication's kick.
  case paused
  // 426: nothing more is sent by this process.
  case stopped
  // A failure: wait for a kick or `ms`, whichever comes first.
  case backoff(ms: Int64)
  // A pause no kick cuts short, which the server asked for (a `retry` answer, a 503) or which follows a clock-skew
  // recovery: a round before it ends pushes nothing.
  case wait(ms: Int64)
}

package actor Sender {
  let core: EngineCore
  let transport: any SyncTransport
  let answers: PushPlanner
  package nonisolated let turns = Turns()
  var wait = SenderWait()
  var batchLimit: Int?
  var kicksSeen: UInt64 = 0
  var conflicts = 0
  var helloRetryAt: Int64?
  // §7.10 sign-out step 1: the sign-out that holds its account's replica, from the end of the bounded flush until it
  // finishes, is cancelled, or another sign-out takes the hold. Nothing more of the account is numbered, so the count the
  // confirmation states stays true; a push already in flight is abandoned, and whatever answer it gets is still recorded.
  var signingOut: (hold: Int, account: String)?
  var holdsTaken = 0

  init(core: EngineCore, transport: any SyncTransport) {
    self.core = core
    self.transport = transport
    answers = PushPlanner(registry: core.registry)
  }

  package nonisolated var wake: Wake { core.wakes.sender }

  // The production driver: a kick ends any sleep early, and a round inside a pause answers the rest of it.
  func run() async {
    while !Task.isCancelled {
      let seen = wake.kicks
      switch await step() {
      case .again: continue
      case .idle, .paused, .stopped: await wake.wait(past: seen)
      case .backoff(let ms), .wait(let ms): await wake.wait(past: seen, atMost: .milliseconds(ms), clock: core.clock.sleeper)
      }
    }
  }

  // The leave flush (§7.3): rounds until nothing is left to send or the first that does not push again, with no
  // sleeping. The first pushes through any backoff but a wait the server asked for, and leaves k and the backoff as they
  // were. Cancelling it (the background time running out) ends it at its next turn, or its push with the network.
  func flushOnce() async {
    var leaving = true
    while !Task.isCancelled, await step(leaving: leaving) == .again { leaving = false }
  }

  // The hold of a new sign-out of `account`, which ends any earlier one's.
  package func hold(signingOut account: String) -> Int {
    holdsTaken += 1
    signingOut = (holdsTaken, account)
    return holdsTaken
  }

  package func isHolding(_ hold: Int) -> Bool {
    signingOut?.hold == hold
  }

  // Sending resumes, unless a later sign-out has taken the hold since.
  package func endHold(_ hold: Int) {
    if isHolding(hold) { signingOut = nil }
  }

  // One round, once the round in flight has ended.
  package func step(leaving: Bool = false) async -> SenderStep {
    guard await turns.take() else { return .idle }
    defer { turns.pass() }
    return await round(leaving: leaving)
  }

  // MARK: One round

  func round(leaving: Bool) async -> SenderStep {
    let mono = core.clock.wall.reading().mono
    if wake.kicks != kicksSeen {
      kicksSeen = wake.kicks
      wait.kick(at: mono)
    }
    guard !core.upgradeRequired else { return .stopped }
    guard !core.holdsRequests else { return .idle }
    if let retryAt = helloRetryAt, mono < retryAt { return .wait(ms: retryAt - mono) }
    if let left = wait.pauseLeft(at: mono, leaving: leaving) { return .wait(ms: left) }
    let before = wait
    defer { if leaving { wait.restoreBackoff(from: before) } }
    guard core.connectivity.isOnline else { return .idle }
    var requestStart: Int64?
    var pushing: PushRequest?
    do {
      guard let seat = try core.seat(), seat.state == .bound, !seat.authPaused, let account = seat.account else { return .idle }
      guard signingOut?.account.utf8.elementsEqual(account.utf8) != true else { return .idle }
      guard let token = core.tokens.token(for: account) else { return try core.pauseAuth(seat.replica, sentUnder: nil) ? .paused : .again }
      let queued = try core.storageRead { tx in
        guard try tx.meta(of: seat.replica) != nil else { return false }
        let tally = try tx.outboxTally(of: seat.replica)
        return tally.ready + tally.sent > 0
      }
      guard queued else { return .idle }
      let network = core.connectivityGeneration.withLock { $0 }
      let lifecycle = core.lifecycleGeneration.withLock { $0 }
      let answer = try await core.hello(transport: transport, token: token)
      guard !Task.isCancelled, core.connectivity.isOnline, let current = try core.seat(), current.replica == seat.replica,
            current.account == account, current.state == .bound,
            core.tokens.token(for: account) == token, signingOut?.account != account,
            core.connectivityGeneration.withLock({ $0 }) == network else { return .idle }
      if current.serverEpoch != seat.serverEpoch { return .again }
      if core.lifecycleGeneration.withLock({ $0 }) != lifecycle { return .again }
      if current.authPaused { return .paused }
      // A hello that required an upgrade or stopped the store left that on the engine, as did any hello since.
      guard !core.upgradeRequired else { return .stopped }
      guard !core.holdsRequests else { return .idle }

      guard case .named(let ready) = answer, ready.isServed(to: account), ready.schema >= core.registry.minVersion else {
        let delay = nextBackoff(floorMs: Constants.backoffBaseMs)
        helloRetryAt = core.clock.wall.reading().mono + delay
        return .wait(ms: delay)
      }
      helloRetryAt = nil
      guard let request = try core.write({ store, instance in
        guard core.connectivity.isOnline, core.tokens.token(for: account) == token,
              core.connectivityGeneration.withLock({ $0 }) == network,
              core.lifecycleGeneration.withLock({ $0 }) == lifecycle else {
          throw CancellationError()
        }
        return try store.number(limit: batchLimit, at: instance.deviceNow, replica: seat.replica, account: account, epoch: seat.serverEpoch)
      }) else {
        if let current = try core.seat(), current.replica == seat.replica, current.serverEpoch != seat.serverEpoch { return .again }
        return .idle
      }
      guard request.replica.utf8.elementsEqual(seat.replica.utf8) else { return .again }
      pushing = request
      let send = core.clock.wall.reading()
      requestStart = send.mono
      let exchange = await core.answered(operation: "sync_push") { [transport] in await transport.push(request, token: token) }
      var reply = exchange.reply
      var failureKind = exchange.failureKind
      if case .answered(let answer) = reply, case .failed(let failure) = answer,
         failure.status == 409, !answer.isUnauthenticated(for: account), !failure.isRecoveryConflict {
        reply = .unreadable
        failureKind = "decode"
        core.telemetry.failure("sync_push", kind: "decode")
      }
      let next: SenderStep
      do {
        next = try record(reply, to: request, under: token, timing: Timing(send: send, recv: core.clock.wall.reading()))
      } catch is JSONError {
        // §7.4: an answer whose scoped receipts do not decode changed nothing, its sample included; it fails as an
        // undecodable answer does.
        core.telemetry.failure("sync_push", kind: "decode")
        core.recordPushFailure(request, .answered)
        core.outcome("sync_push_outcome", reply: Reply<PushResponse>.unreadable, since: send.mono, failureKind: "decode")
        return .backoff(ms: nextBackoff(floorMs: 0))
      }
      // A 400 or 413 was halved or refused, so the next push differs, and a conflict re-identifies; every other failure
      // holds the entries it named back.
      switch reply {
      case .answered(.ok): core.recordPushFailure(request, nil)
      case .answered(.failed(let failure)): core.recordPushFailure(request, [400, 409, 413].contains(failure.status) ? nil : .answered)
      default:
        guard !Task.isCancelled else { break }
        if case .answered = exchange.reply { core.recordPushFailure(request, .answered) } else { core.recordPushFailure(request, .unanswered) }
      }
      core.outcome("sync_push_outcome", reply: reply, since: send.mono, failureKind: failureKind)
      return next
    } catch {
      if let pushing, !Task.isCancelled { core.recordPushFailure(pushing, .answered) }
      if let requestStart { core.failedOutcome("sync_push_outcome", error: error, since: requestStart) }
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
  }

  // The answer's transactions in order: the offset sample first, then epoch recovery or results in batches, the last moving
  // ackThrough (§7.4), or the failure's own move. An answer handled as a 401 (§9.1: a 401, an `account-mismatch`, or
  // a 200 or 409 served as anyone but the account the push named) applies nothing past its sample: it pauses while
  // `token` is still the account's, and otherwise the push goes again under the new one, no retry consumed. A replica
  // gone since the request (re-identified, signed out) drops the rest of the answer, which then says nothing about the
  // replica now active: the next round looks again.
  func record(_ reply: Reply<PushResponse>, to request: PushRequest, under token: SessionToken, timing: Timing) throws -> SenderStep {
    guard case .answered(let answer) = reply else {
      conflicts = 0
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
    var replica: String? = request.replica
    var steps = answers.steps(for: answer, to: request)
    while let id = replica, let step = steps.next(sizes: core.slices.withLock { $0 }) {
      if case .halve(let limit, _) = step { batchLimit = limit }
      if step == .pauseAuth {
        conflicts = 0
        return try core.pauseAuth(id, sentUnder: token) ? .paused : .again
      }
      let (next, held) = try core.timedWrite { store, instance in
        try store.apply(step, replica: id, instance: &instance, timing: timing, identities: core.identities)
      }
      if case .results(let batch) = step {
        let took = next?.utf8.elementsEqual(id.utf8) == true ? batch.results.count : 0
        core.slices.withLock { $0.record(.results, took: took, held: held) }
        if let next, !next.utf8.elementsEqual(id.utf8) {
          conflicts = 0
          batchLimit = nil
          return .again
        }
      }
      replica = next
    }
    guard replica != nil else { return .again }
    switch answer {
    case .ok(let response):
      return next(after: response, to: request)
    case .failed(let failure):
      return next(after: failure)
    }
  }

  // A 200 that answers an intent of the request resets the halved batch, and resets `k` unless a result is
  // `clock-skew`. After a clock-skew recovery the sender pauses for a backoff, longer each time in a row, which no kick
  // cuts short, and a `retry` beside it waits no less than it asks. A `retry` alone waits as asked. An answer that
  // answers nothing and asks nothing would bring the same request straight back, so it backs off too.
  func next(after response: PushResponse, to request: PushRequest) -> SenderStep {
    conflicts = 0
    let answered = response.results.filter { result in request.intents.contains { $0.n == result.n } }
    if answered.contains(where: { $0.verdict == .refused(.internal) }) || answered.isEmpty && response.retry == nil {
      core.telemetry.failure("sync_admission", kind: "unexpected_admission")
    }
    let skewed = answered.contains { $0.verdict == .refused(.clockSkew) }
    if !answered.isEmpty {
      batchLimit = nil
      if !skewed { wait.reset() }
    }
    let mono = core.clock.wall.reading().mono
    let asked = response.retry?.retryAfterMs
    if let asked { wait.serverAsks(until: mono + asked) }
    if skewed {
      let backoff = nextBackoff(floorMs: 0)
      wait.backsOffAfterSkew(until: mono + backoff)
      return .wait(ms: max(backoff, asked ?? 0))
    }
    if let asked { return .wait(ms: asked) }
    return answered.isEmpty ? .backoff(ms: nextBackoff(floorMs: 0)) : .again
  }

  // Design §6.3's rows for the other failures: a 400 or 413 was halved or refused, so the next push differs; a conflict
  // re-identified, and a second one in a row backs off; the server's 426 stops; a 503 sleeps the longer of its
  // `retryAfterMs`, a pause no kick cuts short, and a backoff.
  func next(after failure: HTTPFailure) -> SenderStep {
    if failure.status == 409 && !failure.isRecoveryConflict {
      conflicts = 0
      return .backoff(ms: nextBackoff(floorMs: 0))
    }
    conflicts = failure.status == 409 ? conflicts + 1 : 0
    if failure.requiresUpgrade {
      core.requireUpgrade()
      return .stopped
    }
    switch failure.status {
    case 400, 413: return .again
    case 409: return conflicts == 1 ? .again : .backoff(ms: nextBackoff(floorMs: 0))
    case 503:
      let asked = failure.retryAfterMs ?? 0
      wait.serverAsks(until: core.clock.wall.reading().mono + asked)
      let ms = nextBackoff(floorMs: asked)
      return ms > asked ? .backoff(ms: ms) : .wait(ms: asked)
    default: return .backoff(ms: nextBackoff(floorMs: 0))
    }
  }

  func nextBackoff(floorMs: Int64) -> Int64 {
    wait.backoff.next(ceilingMs: core.backoffCeilingMs(), floorMs: floorMs, random: core.random)
  }
}

// §7.4 the sender's wait between pushes: its backoff, and two waits that hold every push until they end on the monotonic
// clock: the time the server asked for (a `retry`, a 503), and the backoff after a clock-skew recovery, which only a
// leave's push goes through. A kick resets k, except during the backoff after a clock-skew recovery, which it neither
// cuts short nor resets.
package struct SenderWait: Sendable {
  package var backoff = Backoff()
  var serverAskEnd: Int64?
  var skewBackoffEnd: Int64?

  package init() {}

  package mutating func reset() {
    backoff.reset()
  }

  package mutating func serverAsks(until end: Int64) {
    serverAskEnd = end
  }

  package mutating func backsOffAfterSkew(until end: Int64) {
    skewBackoffEnd = end
  }

  // A leave's push (§7.3) leaves k and the backoff after a clock-skew recovery as they were; a pause the server asked
  // for stays.
  package mutating func restoreBackoff(from earlier: SenderWait) {
    backoff = earlier.backoff
    skewBackoffEnd = earlier.skewBackoffEnd
  }

  package mutating func kick(at mono: Int64) {
    if let skewBackoffEnd, mono < skewBackoffEnd { return }
    backoff.reset()
  }

  // The ms left before a round may push at `mono`, nil when it may push now.
  package func pauseLeft(at mono: Int64, leaving: Bool) -> Int64? {
    let ends = [serverAskEnd, leaving ? nil : skewBackoffEnd].compactMap { $0 }.filter { $0 > mono }
    return ends.max().map { $0 - mono }
  }
}

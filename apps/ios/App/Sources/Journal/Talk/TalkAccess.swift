import Foundation
import Agent
import DomainKit
import JournalDomain
import SyncCore
import SyncEngine
import SyncSchema
import Synchronization
import WindmillPlatform

// Why Talk cannot start (journal-talk.md §4): one case for each row of its table, said in the room's band in one sentence
// (R-12).
nonisolated enum TalkRefusal: Equatable, Sendable {
  case signedOut, offline, updateRequired, noWindmillOne, notFunded
  // The allowance is spent until `returnsAt`, when the budget it names returns (AI service §6.3 `budgetResetsAt`); none when
  // the allowance gives no date.
  case allowanceUsed(returnsAt: Instant?)
  case microphone, anotherRequest, busy, off, defect
  // Talk is not turned on (ai-consent.md): every check passed, and the ask to turn it on opens instead of the microphone.
  case notTurnedOn

  // Whether a refusal came at the press, or from the live door once a take had opened.
  enum Phase: String, CaseIterable, Sendable {
    case before, during
  }

  // The codes a refusal's event and report name: the AI service's, the pass door's and the AI client's own.
  static let codes: Set<String> = [
    "busy", "rate_limited", "paused", "funding_required", "subject_exhausted", "concurrency_exhausted", "accounting_unavailable",
    "provider_unavailable", "provider_failed", "invalid_request", "conflict", "too_large", "idle", "went_away", "session_limit",
    "restarting", "pass_missing", "pass_signature", "pass_audience", "pass_malformed", "pass_expired", "client-update-required",
    "unauthenticated", "invalid_installation", "device_bound", "unavailable", "anonymous_ai_unavailable", "not-found",
    "invalid-answer", "offline",
  ]

  // A code as telemetry names it: one of `codes`, or `other` for a code the client does not know, never itself.
  static func label(_ code: String) -> String { codes.contains(code) ? code : "other" }

  // A take refused after it opened: the live door's first message `failed` (§5.1), or its code ending a session (§5.4), as
  // §4's table reads it.
  init(firstFailure code: String?, allowance: JSON?) {
    switch code {
    case "funding_required": self = .notFunded
    case "subject_exhausted": self = .allowanceUsed(returnsAt: allowance.map(TalkAccess.Allowance.init)?.returnsAt)
    case "concurrency_exhausted": self = .anotherRequest
    case "busy", "rate_limited", "accounting_unavailable": self = .busy
    case "provider_unavailable", "paused", "restarting": self = .off
    default: self = .defect
    }
  }

  // A refusal of the pass door as §4's rows read it: this build retired, a session refused, or no AI for Talk; none for a
  // code its rows read another way. The check and a take the door refused read it alike.
  init?(passDoor code: String) {
    switch code {
    case "client-update-required": self = .updateRequired
    case "unauthenticated", "invalid_installation": self = .signedOut
    case "not-found", "unavailable": self = .off
    default: return nil
    }
  }

  // The row, as `journal_talk_refused` names it.
  var reason: String {
    switch self {
    case .signedOut: "signedOut"
    case .offline: "offline"
    case .updateRequired: "updateRequired"
    case .noWindmillOne: "noWindmillOne"
    case .notFunded: "notFunded"
    case .allowanceUsed: "allowanceUsed"
    case .microphone: "microphone"
    case .anotherRequest: "anotherRequest"
    case .busy: "busy"
    case .off: "off"
    case .defect: "defect"
    case .notTurnedOn: "notTurnedOn"
    }
  }
}

// Talk's telemetry, through the app's: the AI client's reports adapted onto it as Coach's are, named for the journal; the
// refusals Talk tells; and how many reports have been filed under each operation, so a defect its read has already
// reported is not reported again.
nonisolated final class TalkTelemetry: EventTelemetry, AiDiagnostics {
  let telemetry: any EventTelemetry
  let filings = Mutex<[String: Int]>([:])

  init(_ telemetry: any EventTelemetry) { self.telemetry = telemetry }

  var filed: [String: Int] { filings.withLock { $0 } }

  func event(_ name: String, properties: [String: String], durationMs: Int64?) {
    telemetry.event(name, properties: properties, durationMs: durationMs)
  }

  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    filings.withLock { $0[operation, default: 0] += 1 }
    telemetry.failure(operation, kind: kind, properties: properties, durationMs: durationMs)
  }

  func failure(operation: String, kind: String) { failure(operation, kind: kind, properties: ["room": "journal"]) }

  // One `journal_talk_refused`: the row, when it came, the code that made it hold, bounded, and whether the press opened
  // quick, its microphone open from the touch, or slow (D-7).
  func refused(_ refusal: TalkRefusal, phase: TalkRefusal.Phase, code: String?, quick: Bool) {
    var properties = ["reason": refusal.reason, "phase": phase.rawValue, "open": quick ? "quick" : "slow"]
    properties["code"] = code.map(TalkRefusal.label)
    event("journal_talk_refused", properties: properties)
  }
}

// Where the phone keeps the last check's standing (D-7), one account's at a time: the app's, so nothing of Talk names a
// store (INV-1), and the app forgets it with the account.
@MainActor protocol TalkStandings {
  func load() -> TalkAccess.Standing?
  func keep(_ standing: TalkAccess.Standing)
}

// The check a press of Talk runs (§4): who is signed in, the connection, the journal's scope pulled whole since the app
// started (§5.1 step 1), Windmill One from the backend's `GET /v1/subscription` and the allowance from the AI service's
// `GET /v1/allowance`, read together, then the microphone's permission, asked only once every other row has passed
// (R-10). It answers nil when a take may open, or the first row that holds. Presses made while a check runs share it.
// What its reads found is kept on the phone, and decides whether the next press opens quick (D-7).
@MainActor final class TalkAccess {
  // Who is signed in as the shell knows it, and whether the server has refused that session (the app's paused state).
  nonisolated struct Session: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    let account: String
    let paused: Bool

    init(account: String, paused: Bool) { self.account = account; self.paused = paused }

    // Nil while no account is signed in, or while the phone cannot read which one is, a failure its storage reports.
    @MainActor init?(_ runtime: AppRuntime) {
      guard let account = try? runtime.account() else { return nil }
      self.init(account: account, paused: runtime.journalEngine.status.authPaused)
    }

    var description: String { "TalkAccess.Session(paused:\(paused))" }
    var debugDescription: String { description }
    var customMirror: Mirror { Mirror(self, children: ["paused": paused], displayStyle: .struct) }
  }

  // What Talk reads of an allowance the AI client has checked (AI service §6.3): whether its tier has transcription, the
  // refusal a call would meet now, and when the budget that refusal names returns.
  nonisolated struct Allowance: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    let transcription: Bool
    let code: String
    let returnsAt: Instant?

    init(_ value: JSON) {
      transcription = (try? value.member("capabilities").member("transcription").asBool()) ?? false
      code = (try? value.member("code").asString()) ?? ""
      returnsAt = (try? value.member("budgetResetsAt").asInteger()).map(Instant.init(ms:))
    }

    var description: String { "TalkAccess.Allowance(transcription:\(transcription),returns:\(returnsAt != nil))" }
    var debugDescription: String { description }
    var customMirror: Mirror { Mirror(self, children: ["transcription": transcription, "returns": returnsAt != nil], displayStyle: .struct) }
  }

  // What one read came to: its answer, its failure, or nothing that is this account's, the account or the seat having
  // changed while it was in flight.
  nonisolated enum Read<Answer: Sendable, Failure: Sendable>: Sendable {
    case answered(Answer)
    case failed(Failure)
    case stale

    var answer: Answer? { if case .answered(let answer) = self { answer } else { nil } }
    var failure: Failure? { if case .failed(let failure) = self { failure } else { nil } }
  }

  // The row that held and the code its event names, and what Talk files for it unless the read it came from has already
  // filed in this press.
  nonisolated struct Held: Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    // A report's kind and properties, and the operations its read files under.
    struct Report: Sendable {
      let kind: String
      let properties: [String: String]
      let filedUnder: Set<String>
    }

    // The operations the AI client files a read's failures under.
    static let ai: Set<String> = ["ai-pass", "ai-call"]

    let refusal: TalkRefusal
    var code: String?
    var report: Report?

    init(_ refusal: TalkRefusal, code: String? = nil) { self.refusal = refusal; self.code = code }

    // An AI read that failed, as Busy, Talk is off and A defect read it: a door too busy, one the client could not read
    // while the backend answered, or the pass door failing behind a proxy, which the client reported, is busy; the pass
    // door with no AI, off; anything else, a defect.
    init(failed failure: AiFailure) {
      let route = failure.source == .pass ? "/v1/ai" : "/v1/allowance"
      switch failure.code {
      case "busy", "rate_limited", "accounting_unavailable": self.init(.busy, code: failure.code)
      case "answer-timeout", "proxy-5xx": self.init(.busy)
      case nil:
        self.init(.busy)
        report = Report(kind: "transport", properties: ["route": "/v1/ai"], filedUnder: Self.ai)
      case let code? where failure.source == .pass && TalkRefusal(passDoor: code) == .off: self.init(.off, code: code)
      case let code?:
        self.init(.defect, code: code)
        report = Report(kind: "refusal", properties: ["route": route, "code": TalkRefusal.label(code)], filedUnder: Self.ai)
      }
    }

    // A subscription the backend did not answer as one, beside no allowance read with transcription true (Standing
    // unknown): its 429 or 5xx is busy, and anything else a defect.
    init(unread failure: SubscriptionFailure) {
      if case .refused(let status) = failure, status == 429 || (500...599).contains(status) {
        self.init(.busy)
        return
      }
      self.init(.defect)
      var properties = ["route": "/v1/subscription"]
      if case .refused(let status) = failure { properties["status"] = String(status) }
      report = Report(kind: failure == .unreadable ? "decode" : "http", properties: properties, filedUnder: ["subscription_read"])
    }

    // An allowance read whole whose code no row names (A defect).
    init(unnamed code: String) {
      self.init(.defect, code: code)
      report = Report(kind: "refusal", properties: ["route": "/v1/allowance", "code": TalkRefusal.label(code)], filedUnder: Self.ai)
    }

    var description: String { "TalkAccess.Held(\(refusal.reason),code:\(code == nil ? "none" : "set"),report:\(report != nil))" }
    var debugDescription: String { description }
    var customMirror: Mirror { Mirror(self, children: ["refusal": refusal.reason, "report": report != nil], displayStyle: .struct) }
  }

  // The last read of §4 this phone made, for the account it was made for (D-7): whether it found Windmill One,
  // `capabilities.transcription` true and the allowance not used. One account's at a time, so another account's press
  // opens slow until its own read.
  nonisolated struct Standing: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    let account: String
    let opensQuick: Bool

    init(account: String, opensQuick: Bool) { self.account = account; self.opensQuick = opensQuick }

    init(account: String, _ subscription: Subscription?, _ allowance: Allowance?) {
      let funded = allowance.map { $0.transcription && $0.code != "subject_exhausted" } ?? false
      self.init(account: account, opensQuick: subscription?.windmillOne == true && funded)
    }

    var description: String { "TalkAccess.Standing(quick:\(opensQuick))" }
    var debugDescription: String { description }
    var customMirror: Mirror { Mirror(self, children: ["quick": opensQuick], displayStyle: .struct) }
  }

  static let use = AiUse(name: "journal.talk", version: 1, label: "talk")
  // How often a press waiting for the journal's pull looks again, in milliseconds.
  static let pullLook: Int64 = 100

  let session: @MainActor () -> Session?
  // Whether a pull since the app started has brought the journal's scope to its head.
  let pulled: @MainActor () -> Bool
  let subscription: any SubscriptionReading
  let client: ServiceAiClient
  let microphone: any Microphone
  let telemetry: TalkTelemetry
  // Where the last read's standing is kept on the phone.
  let standings: any TalkStandings
  // Whether Talk may use its AI service: no take opens, and no microphone, while it is not turned on.
  let services: AiServicesModel
  // The monotonic clock a press waits for the journal's pull on.
  let clock: any AiClock
  // The longest the allowance's read may take, its pass included; the subscription's read keeps a deadline of its own.
  let wait: Duration
  // The account the last check began under, none while signed out: a check under another tells the client its seat changed,
  // so no pass of the last account is used.
  var seen: String?
  // The check in flight, which every press made while it runs shares, and how many presses still wait on it; and how many
  // checks have begun, which names each.
  var running: (check: Int, task: Task<TalkRefusal?, any Error>, presses: Int)?
  var checks = 0
  // Whether the system's question on the microphone is on screen, which takes the finger from a hold (D-6).
  private(set) var asksForMicrophone = false
  // Whether the check in flight waits for the journal's pull (§5.1 step 1): a quick open's wait for `started` that runs out
  // meanwhile is offline.
  private(set) var waitsForPull = false

  init(session: @escaping @MainActor () -> Session?, pulled: @escaping @MainActor () -> Bool, subscription: any SubscriptionReading,
       client: ServiceAiClient, microphone: any Microphone, telemetry: TalkTelemetry, standings: any TalkStandings, services: AiServicesModel,
       clock: any AiClock, wait: Duration = .seconds(10)) {
    self.session = session; self.pulled = pulled; self.subscription = subscription; self.client = client; self.microphone = microphone
    self.telemetry = telemetry; self.standings = standings; self.services = services; self.clock = clock; self.wait = wait
    seen = session()?.account
  }

  // Whether a press now opens quick (D-7): Talk turned on, signed in with a session the server takes, the microphone allowed
  // already, the last read of §4 this phone made for this account found Windmill One with Talk funded and the allowance not
  // used, and a connection. Any other press opens slow.
  func opensQuick() -> Bool {
    guard services.answers.talk.isOn, microphone.permission == .granted, client.connected, let standing = standings.load(), standing.opensQuick,
          let session = session(), !session.paused else { return false }
    return standing.account == session.account
  }

  // A press of Talk, quick or slow: nil when a take may open, else the one reason it may not. A press made while another's
  // check runs waits for that check's answer: one set of reads, one prompt, one event, which names how the first press
  // opened. Throws only when the press is cancelled, and then tells nothing; the check stops once no press waits on it.
  func check(quick: Bool) async throws -> TalkRefusal? {
    try Task.checkCancellation()
    let check: Int, task: Task<TalkRefusal?, any Error>
    if let running {
      (check, task) = (running.check, running.task)
      self.running?.presses += 1
    } else {
      checks += 1
      check = checks
      task = Task {
        defer { if running?.check == check { running = nil } }
        return try await decide(quick: quick)
      }
      running = (check, task, 1)
    }
    return try await withTaskCancellationHandler {
      let answer = try await task.value
      try Task.checkCancellation()
      return answer
    } onCancel: {
      Task { @MainActor in leave(check, cancelling: task) }
    }
  }

  // A cancelled press stops waiting on its check, which the last press to leave cancels. A press leaving a check that has
  // already ended changes nothing: the one running now is another's.
  func leave(_ check: Int, cancelling task: Task<TalkRefusal?, any Error>) {
    guard running?.check == check else { return }
    running?.presses -= 1
    guard running?.presses == 0 else { return }
    running = nil
    task.cancel()
  }

  // The check itself: answers that the account or the seat made stale start it over once; a second time it is busy. Reads
  // that both answered for the account are kept as its standing. They begin only once the journal's scope is pulled whole,
  // which the check waits for until `OPEN_WAIT` from its press, however often it starts over.
  func decide(quick: Bool) async throws -> TalkRefusal? {
    let openBy = clock.nowMs + Take.openWait
    for _ in 0..<2 {
      try Task.checkCancellation()
      let session = session()
      if session?.account != seen {
        seen = session?.account
        client.seatWillChange()
      }
      // A pass kept from an earlier press states the plan the account held then, as before a purchase: each press reads
      // its allowance under a new one.
      client.forgetPass()
      guard let session, !session.paused else { return refuse(Held(.signedOut), quick: quick) }
      guard client.connected else { return refuse(Held(.offline), quick: quick) }
      if let held = try await waitForPull(until: openBy) { return refuse(held, quick: quick) }
      let filed = telemetry.filed
      let seat = Agent.Seat(kind: .bound, key: session.account)
      async let subscription = readSubscription()
      async let allowance = readAllowance(seat)
      let (subscriptionRead, allowanceRead) = await (subscription, allowance)
      try Task.checkCancellation()
      if case .stale = subscriptionRead { continue }
      if case .stale = allowanceRead { continue }
      guard self.session() == session else { continue }
      standings.keep(Standing(account: session.account, subscriptionRead.answer, allowanceRead.answer))
      // A read of the account's answers in flight may still change Talk's: its row waits for it.
      if services.readInFlight { await services.settle() }
      if let held = held(subscriptionRead, allowanceRead) {
        if let report = held.report, report.filedUnder.allSatisfy({ telemetry.filed[$0] == filed[$0] }) {
          telemetry.failure("journal-talk-access", kind: report.kind, properties: report.properties)
        }
        return refuse(held, quick: quick)
      }
      guard microphone.permission == .undetermined else { return nil }
      asksForMicrophone = true
      let answer = await microphone.requestPermission()
      asksForMicrophone = false
      try Task.checkCancellation()
      guard self.session() == session else { continue }
      return answer == .granted ? nil : refuse(Held(.microphone), quick: quick)
    }
    return refuse(Held(.busy), quick: quick)
  }

  // §5.1 step 1: the press waits until a pull since the app started has brought the journal's scope to its head, so a page
  // another device wrote is the take's head. Nil once it has; else the row the wait ends on, looked for at each look as
  // §4's rows hold it: signed out once the session goes or is refused, offline once the connection goes or at `deadline`.
  func waitForPull(until deadline: Int64) async throws -> Held? {
    waitsForPull = true
    defer { waitsForPull = false }
    while !pulled() {
      guard let session = session(), !session.paused else { return Held(.signedOut) }
      guard client.connected, clock.nowMs < deadline else { return Held(.offline) }
      try await clock.waitUntil(min(clock.nowMs + Self.pullLook, deadline))
    }
    return nil
  }

  // §4's rows over what both reads answered, in order, with the connection, Talk's answer and the microphone's permission as
  // they stand: the first that holds, or nil when none does. Talk not turned on holds after every row the reads decide and
  // before the microphone's, so its ask opens in the place of the system's prompt (ai-consent.md).
  func held(_ subscription: Read<Subscription, SubscriptionFailure>, _ allowance: Read<Allowance, AiFailure>) -> Held? {
    let windmillOne = subscription.answer?.windmillOne, read = allowance.answer, failure = allowance.failure
    let passRow = failure?.source == .pass ? failure?.code.flatMap(TalkRefusal.init(passDoor:)) : nil
    if subscription.failure == .offline || subscription.failure == .timedOut || !client.connected { return Held(.offline) }
    if let failure, passRow == .updateRequired { return Held(.updateRequired, code: failure.code) }
    if subscription.failure == .signedOut { return Held(.signedOut) }
    if let failure, passRow == .signedOut { return Held(.signedOut, code: failure.code) }
    if windmillOne == false { return Held(.noWindmillOne) }
    if windmillOne == true, read?.transcription == false { return Held(.notFunded) }
    // Windmill One unknown and no funded allowance read: no row below may promise a date or point to Settings.
    if let unread = subscription.failure, read?.transcription != true { return failure.map { Held(failed: $0) } ?? Held(unread: unread) }
    if let read, read.code == "subject_exhausted" { return Held(.allowanceUsed(returnsAt: read.returnsAt), code: read.code) }
    if let read, read.code == "concurrency_exhausted" { return Held(.anotherRequest, code: read.code) }
    if let failure { return Held(failed: failure) }
    if let read, read.code != "ok" { return Held(unnamed: read.code) }
    if services.ask(at: .pressTalk) != nil { return Held(.notTurnedOn) }
    if microphone.permission == .refused { return Held(.microphone) }
    return nil
  }

  func readSubscription() async -> Read<Subscription, SubscriptionFailure> {
    do { return .answered(try await subscription.read()) }
    catch SubscriptionFailure.stale { return .stale }
    catch let failure as SubscriptionFailure { return .failed(failure) }
    // Cancelled with the check, which then throws.
    catch { return .stale }
  }

  // The allowance under Talk's use, its pass fetched first, given up once `wait` has passed.
  func readAllowance(_ seat: Agent.Seat) async -> Read<Allowance, AiFailure> {
    let read: @Sendable () async throws -> JSON = { @MainActor [client] in try await client.allowance(for: TalkAccess.use, seat: seat) }
    do {
      return .answered(Allowance(try await withThrowingTaskGroup(of: JSON.self) { group in
        group.addTask(operation: read)
        group.addTask { [wait] in
          try await Task.sleep(for: wait)
          throw AiFailure(source: .transport, code: "answer-timeout")
        }
        defer { group.cancelAll() }
        return try await group.next()!
      }))
    } catch let failure as AiFailure {
      return .failed(failure)
    } catch {
      // The seat changed under the read, or the check was cancelled, which then throws.
      return .stale
    }
  }

  func refuse(_ held: Held, quick: Bool) -> TalkRefusal {
    telemetry.refused(held.refusal, phase: .before, code: held.code, quick: quick)
    return held.refusal
  }
}

extension TalkAccess {
  // Talk's check as the app composes it, for the journal room to call: the AI client on the server's origin, plain HTTP
  // only where the AI transport accepts it, on this Mac's own loopback address, or on `transport` where a played service
  // is given; its pass fetched with the session of the account signed in and no installation credential; Windmill One
  // read from the backend; and the journal's pull as the runtime's engine tells it, waited for on `clock`.
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, standings: any TalkStandings, services: AiServicesModel,
                   microphone: any Microphone = SystemMicrophone(), transport: (any AiTransport)? = nil,
                   clock: any AiClock = AiSystemClock()) throws -> TalkAccess {
    let talk = TalkTelemetry(telemetry)
    let transport = try transport ?? AiURLSessionTransport(origin: runtime.settings.baseURL ?? URL(string: "https://windmill.works")!, allowLoopbackHTTP: true)
    let engine = runtime.journalEngine
    let client = ServiceAiClient(transport: transport, clock: clock, diagnostics: talk,
                                 credentials: { seat in AiCredentials(session: runtime.journalEngine.tokens.token(for: seat.key)?.value) },
                                 connection: { engine.status.online })
    return TalkAccess(session: { Session(runtime) }, pulled: { engine.pulledSinceStart(Journal.scope) },
                      subscription: SubscriptionREST(runtime: runtime, telemetry: talk), client: client, microphone: microphone,
                      telemetry: talk, standings: standings, services: services, clock: clock)
  }
}

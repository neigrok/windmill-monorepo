import Foundation
import Agent
import DomainKit
import SyncCore
import SyncEngine
import Synchronization
import WindmillPlatform

// Why Talk cannot start (journal-talk.md §4): one case for each row of its table, said in the room's band in one sentence
// (R-12).
nonisolated enum TalkRefusal: Equatable, Sendable {
  case signedOut, offline, updateRequired, noWindmillOne, notFunded
  // The allowance is spent until `returnsAt`, when the budget it names returns (AI service §6.3 `budgetResetsAt`); none for
  // a budget that never returns.
  case allowanceUsed(returnsAt: Instant?)
  case microphone, anotherRequest, busy, off, defect

  // Whether a refusal came at the press, or from the live door once a take had opened.
  enum Phase: String, CaseIterable, Sendable {
    case before, during
  }

  // The wire codes a refusal's event names; any other code is told as `other`, never as itself.
  static let codes: Set<String> = [
    "busy", "rate_limited", "paused", "funding_required", "subject_exhausted", "concurrency_exhausted", "accounting_unavailable",
    "provider_unavailable", "provider_failed", "invalid_request", "conflict", "idle", "went_away", "session_limit", "restarting",
    "client-update-required", "not-found", "invalid-answer",
  ]

  // A take refused after it opened: the live door's first message `failed` (§5.1), its code as §4's table reads it.
  init(firstFailure code: String?, allowance: JSON?) {
    switch code {
    case "funding_required": self = .notFunded
    case "subject_exhausted": self = .allowanceUsed(returnsAt: allowance.map(TalkAccess.Allowance.init)?.returnsAt)
    case "concurrency_exhausted": self = .anotherRequest
    case "busy", "rate_limited", "accounting_unavailable": self = .busy
    case "provider_unavailable", "paused": self = .off
    default: self = .defect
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
    }
  }
}

// Talk's telemetry, through the app's: the AI client's reports adapted onto it, as Coach's are, the refusals Talk tells,
// and a count of the reports filed through it, so a defect its reads have already reported is not reported again.
nonisolated final class TalkTelemetry: EventTelemetry, AiDiagnostics {
  let telemetry: any EventTelemetry
  let filings = Atomic<Int>(0)

  init(_ telemetry: any EventTelemetry) { self.telemetry = telemetry }

  var filed: Int { filings.load(ordering: .relaxed) }

  func event(_ name: String, properties: [String: String], durationMs: Int64?) {
    telemetry.event(name, properties: properties, durationMs: durationMs)
  }

  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    filings.add(1, ordering: .relaxed)
    telemetry.failure(operation, kind: kind, properties: properties, durationMs: durationMs)
  }

  func failure(operation: String, kind: String) { failure(operation, kind: kind) }

  // One `journal_talk_refused`: the row, when it came, and the wire code that made it hold, bounded.
  func refused(_ refusal: TalkRefusal, phase: TalkRefusal.Phase, code: String?) {
    var properties = ["reason": refusal.reason, "phase": phase.rawValue]
    properties["code"] = code.map { TalkRefusal.codes.contains($0) ? $0 : "other" }
    event("journal_talk_refused", properties: properties)
  }
}

// The check a press of Talk runs before the microphone opens (§4): who is signed in, the connection, Windmill One from the
// backend's `GET /v1/subscription` and the allowance from the AI service's `GET /v1/allowance`, read together, then the
// microphone's permission, asked only once every other row has passed (R-10). It answers nil when a take may open, or
// the first row that holds.
@MainActor final class TalkAccess {
  // Who is signed in as the shell knows it, and whether the server has refused that session (the app's paused state).
  nonisolated struct Session: Equatable, Sendable {
    let account: String
    let paused: Bool

    init(account: String, paused: Bool) { self.account = account; self.paused = paused }

    // Nil while no account is signed in, or while the phone cannot read which one is, a failure its storage reports.
    @MainActor init?(_ runtime: AppRuntime) {
      guard let account = try? runtime.account() else { return nil }
      self.init(account: account, paused: runtime.engine.status.authPaused)
    }
  }

  // What Talk reads of an allowance the AI client has checked (AI service §6.3): whether its tier has transcription, the
  // refusal a call would meet now, and when the budget that refusal names returns.
  nonisolated struct Allowance: Equatable, Sendable {
    let transcription: Bool
    let code: String
    let returnsAt: Instant?

    init(_ value: JSON) {
      transcription = (try? value.member("capabilities").member("transcription").asBool()) ?? false
      code = (try? value.member("code").asString()) ?? ""
      returnsAt = (try? value.member("budgetResetsAt").asInteger()).map(Instant.init(ms:))
    }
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

  // The row that held and the wire code its event names; for a defect, the kind of its report and what it names of the
  // read the defect came from.
  nonisolated struct Held: Sendable {
    let refusal: TalkRefusal
    var code: String?
    var kind = "refusal"
    var report: [String: String] = [:]

    init(_ refusal: TalkRefusal, code: String? = nil) { self.refusal = refusal; self.code = code }

    init(_ refusal: TalkRefusal, _ failure: AiFailure) {
      self.init(refusal, code: failure.code)
      report = ["route": failure.source == .pass ? "/v1/ai" : "/v1/allowance"]
      report["code"] = failure.code.map { TalkRefusal.codes.contains($0) ? $0 : "other" }
    }

    init(_ refusal: TalkRefusal, _ failure: SubscriptionFailure) {
      self.init(refusal)
      kind = "http"
      report = ["route": "/v1/subscription"]
      if case .refused(let status) = failure { report["status"] = String(status) }
    }
  }

  static let use = AiUse(name: "journal.talk", version: 1, label: "talk")

  let session: @MainActor () -> Session?
  let subscription: any SubscriptionReading
  let client: ServiceAiClient
  let microphone: any Microphone
  let telemetry: TalkTelemetry
  // The longest the allowance's read may take, its pass included; the subscription's read keeps a deadline of its own.
  let wait: Duration

  init(session: @escaping @MainActor () -> Session?, subscription: any SubscriptionReading, client: ServiceAiClient,
       microphone: any Microphone, telemetry: TalkTelemetry, wait: Duration = .seconds(10)) {
    self.session = session; self.subscription = subscription; self.client = client; self.microphone = microphone
    self.telemetry = telemetry; self.wait = wait
  }

  // A press of Talk: nil when a take may open, else the one reason it may not, told as one event. Answers that the account
  // or the seat made stale start the check over once; a second time it is busy. Throws only when the press is cancelled.
  func check() async throws -> TalkRefusal? {
    for _ in 0..<2 {
      guard let session = session(), !session.paused else { return refuse(Held(.signedOut)) }
      guard client.connected else { return refuse(Held(.offline)) }
      let filed = telemetry.filed
      async let subscription = readSubscription()
      async let allowance = readAllowance(Agent.Seat(kind: .bound, key: session.account))
      let (subscriptionRead, allowanceRead) = await (subscription, allowance)
      try Task.checkCancellation()
      if case .stale = subscriptionRead { continue }
      if case .stale = allowanceRead { continue }
      guard self.session() == session else { continue }
      if let held = held(subscriptionRead, allowanceRead) {
        if held.refusal == .defect, telemetry.filed == filed { telemetry.failure("journal-talk-access", kind: held.kind, properties: held.report) }
        return refuse(held)
      }
      guard microphone.permission == .undetermined else { return nil }
      let answer = await microphone.requestPermission()
      try Task.checkCancellation()
      return answer == .granted ? nil : refuse(Held(.microphone))
    }
    return refuse(Held(.busy))
  }

  // §4's rows over what both reads answered, in order, with the microphone's permission as it stands: the first that
  // holds, or nil when none does.
  func held(_ subscription: Read<Subscription, SubscriptionFailure>, _ allowance: Read<Allowance, AiFailure>) -> Held? {
    let windmillOne = subscription.answer?.windmillOne, read = allowance.answer, failure = allowance.failure
    let passCode = failure?.source == .pass ? failure?.code : nil
    let subscriptionDown = if case .refused(let status)? = subscription.failure { status == 429 || (500...599).contains(status) } else { false }
    if subscription.failure == .offline || subscription.failure == .timedOut { return Held(.offline) }
    if let failure, failure.source == .transport, [nil, "offline", "answer-timeout"].contains(failure.code) { return Held(.offline) }
    if let failure, passCode == "client-update-required" { return Held(.updateRequired, failure) }
    if subscription.failure == .signedOut { return Held(.signedOut) }
    if let failure, ["unauthenticated", "invalid_installation"].contains(passCode) { return Held(.signedOut, failure) }
    if windmillOne == false { return Held(.noWindmillOne) }
    if windmillOne == true, read?.transcription == false { return Held(.notFunded) }
    if let read, read.code == "subject_exhausted" { return Held(.allowanceUsed(returnsAt: read.returnsAt), code: read.code) }
    if microphone.permission == .refused { return Held(.microphone) }
    if let read, read.code == "concurrency_exhausted" { return Held(.anotherRequest, code: read.code) }
    if let failure, ["busy", "rate_limited", "accounting_unavailable"].contains(failure.code) { return Held(.busy, failure) }
    // A funded allowance proves a paid period, and the live door enforces it: one route down turns no paying person away.
    if subscriptionDown, read?.transcription != true { return Held(.busy) }
    if let failure, ["not-found", "unavailable"].contains(passCode) { return Held(.off, failure) }
    if let failure { return Held(.defect, failure) }
    if let failure = subscription.failure, !subscriptionDown { return Held(.defect, failure) }
    return nil
  }

  func readSubscription() async -> Read<Subscription, SubscriptionFailure> {
    do { return .answered(try await subscription.read()) }
    catch SubscriptionFailure.stale { return .stale }
    catch let failure as SubscriptionFailure { return .failed(failure) }
    // Cancelled with the press, whose check then throws.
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
      // The seat changed under the read, or the press was cancelled, whose check then throws.
      return .stale
    }
  }

  func refuse(_ held: Held) -> TalkRefusal {
    telemetry.refused(held.refusal, phase: .before, code: held.code)
    return held.refusal
  }
}

extension TalkAccess {
  // Talk's check as the app composes it, for the journal room to call: the AI client on the server's origin, plain HTTP on
  // this Mac's own address alone as a local stack serves it, its pass fetched with the session of the account signed in
  // and no installation credential, and Windmill One read from the backend.
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, microphone: any Microphone = SystemMicrophone()) throws -> TalkAccess {
    let talk = TalkTelemetry(telemetry)
    let origin = runtime.settings.baseURL ?? URL(string: "https://windmill.works")!
    let transport = try AiURLSessionTransport(origin: origin, allowLoopbackHTTP: ["127.0.0.1", "localhost"].contains(origin.host ?? ""))
    let engine = runtime.engine
    let client = ServiceAiClient(transport: transport, clock: AiSystemClock(), diagnostics: talk,
                                 credentials: { seat in AiCredentials(session: runtime.tokens.token(for: seat.key)?.value) },
                                 connection: { engine.status.online })
    return TalkAccess(session: { Session(runtime) }, subscription: SubscriptionREST(runtime: runtime, telemetry: talk), client: client,
                      microphone: microphone, telemetry: talk)
  }
}

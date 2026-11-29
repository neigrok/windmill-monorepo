import Foundation
import Testing
import Synchronization
import Agent
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncCore
import SyncEngine
import SyncSchema
import SyncStore
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The pass door and the AI service as a test plays them: each request kept, and each route answered as the test sets it,
// from the contract's own bodies. A held answer waits until its request is cancelled, at most a minute.
@MainActor final class PlayedAiDoor: AiTransport {
  enum Answer { case json(JSON, status: Int), offline, held }
  var pass = Answer.json(["pass": "played-pass", "expiresIn": 600_000], status: 200)
  var allowance: Answer
  var requests: [AiRequest] = []
  // Runs as each request arrives, before it is answered.
  var arrived: (@MainActor (AiRequest) async throws -> Void)?

  init(allowance: Answer) { self.allowance = allowance }

  var paths: [String] { requests.map { $0.method + " " + $0.path } }

  func send(_ request: AiRequest) async throws -> AiResponse {
    requests.append(request)
    try await arrived?(request)
    switch request.path == "/v1/ai/passes" ? pass : allowance {
    case .json(let value, let status):
      return AiResponse(status: status, contentType: "application/json", bytes: AsyncThrowingStream { $0.yield(value.jcs); $0.finish() })
    case .offline: throw AiTransportFailure.offline
    case .held:
      try await Task.sleep(for: .seconds(60))
      throw AiTransportFailure.transport
    }
  }

  // A refusal of the pass door, in the body the backend's doors answer (coach-engine.md §4.1).
  static func passRefused(_ code: String, status: Int) -> Answer {
    .json(["error": "AI access could not be started.", "code": .string(code)], status: status)
  }
}

extension Contract {
  static func wire() throws -> JSON { try json("ai/wire/fixtures.json") }

  static func allowance(_ name: String) throws -> PlayedAiDoor.Answer { .json(try wire().member("allowances").member(name), status: 200) }

  // The allowance a live door's first failure carries: the contract's funded allowance spent, or held by another call.
  static func carried(_ code: String) throws -> PlayedAiDoor.Answer {
    .json(try wire().member("liveFirstFailures").member(code).member("allowance"), status: 200)
  }

  static func refused(_ code: String) throws -> PlayedAiDoor.Answer {
    let refusal = try #require(try wire().member("refusals").asArray().first { try $0.member("body").member("code").asString() == code })
    return .json(try refusal.member("body"), status: Int(try refusal.member("status").asInteger()))
  }
}

@Suite(.timeLimit(.minutes(1))) @MainActor struct TalkAccessTests {
  struct Rig {
    let access: TalkAccess
    let runtime: AppRuntime
    let server: JournalModelTransport
    let network: SwitchedConnectivity
    let door: PlayedAiDoor
    let microphone: PlayedMicrophone
    let telemetry: TelemetryLog
    let host: String
  }

  // What a press came to: its answer, the subscription's reads, the AI requests, the microphone's asks and the telemetry.
  struct Outcome: Equatable {
    var answer: TalkRefusal?
    var reads = 1
    var ai = ["POST /v1/ai/passes", "GET /v1/allowance"]
    var asked = 0
    var telemetry: [TelemetryLog.Entry] = []
  }

  func rig(_ subscription: PlayedSubscriptionRoute.Reply, _ allowance: PlayedAiDoor.Answer, pass: PlayedAiDoor.Answer? = nil,
           permission: MicrophonePermission = .granted, signedIn: Bool = true, deadline: TimeInterval = 10,
           wait: Duration = .seconds(10)) async throws -> Rig {
    let host = UUID().uuidString.lowercased() + ".invalid"
    let server = JournalModelTransport(), tokens = InMemoryTokenStore(), network = SwitchedConnectivity()
    let store = try Store.inMemory(registry: SyncSchema.registry, commandResultWrites: JournalWriting.resultWrites,
                                   pendingDeviceWork: JournalWriting.pendingWork)
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store,
                                transport: server, tokens: tokens, forkGuard: InMemoryForkGuardStore(), clock: .system,
                                random: SeededRandomSource(seed: 17), connectivity: network)
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-server", "https://" + host]), store: store, engine: engine,
                             auth: NativeAuth(baseURL: nil, fake: server), runner: runner, tokens: tokens, revocations: InMemoryTokenStore())
    if signedIn {
      let identity = server.identity(email: "talk-access@example.com")
      _ = try await engine.signIn(account: identity.account, token: identity.token)
    }
    PlayedSubscriptionRoute.play(subscription, on: host)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [PlayedSubscriptionRoute.self]
    let telemetry = TelemetryLog(), talk = TalkTelemetry(telemetry)
    let door = PlayedAiDoor(allowance: allowance)
    if let pass { door.pass = pass }
    let client = ServiceAiClient(transport: door, clock: AiSystemClock(), diagnostics: talk,
                                 credentials: { seat in AiCredentials(session: tokens.token(for: seat.key)?.value) },
                                 connection: { engine.status.online })
    let microphone = PlayedMicrophone()
    microphone.permission = permission
    let reader = SubscriptionREST(runtime: runtime, telemetry: talk, session: URLSession(configuration: configuration), deadline: deadline)
    let access = TalkAccess(session: { TalkAccess.Session(runtime) }, subscription: reader, client: client, microphone: microphone,
                            telemetry: talk, wait: wait)
    return Rig(access: access, runtime: runtime, server: server, network: network, door: door, microphone: microphone,
               telemetry: telemetry, host: host)
  }

  // A press, and what it came to; whatever it told passes the app's privacy filter whole.
  func press(_ rig: Rig) async throws -> Outcome {
    let answer = try await rig.access.check()
    let outcome = Outcome(answer: answer, reads: PlayedSubscriptionRoute.requests(on: rig.host).count, ai: rig.door.paths,
                          asked: rig.microphone.asked, telemetry: rig.telemetry.all)
    #expect(TelemetryLog.admitted(outcome.telemetry))
    return outcome
  }

  func refused(_ reason: String, code: String? = nil) -> TelemetryLog.Entry {
    var properties = ["reason": reason, "phase": "before"]
    properties["code"] = code
    return .event("journal_talk_refused", properties)
  }

  func subscriptionFailed(_ kind: String, status: Int? = nil) -> TelemetryLog.Entry {
    var properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": kind]
    properties["status"] = status.map(String.init)
    return .event("api_request_failed", properties)
  }

  func subscriptionReported(_ kind: String, status: Int? = nil) -> TelemetryLog.Entry {
    var properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": kind]
    properties["status"] = status.map(String.init)
    return .failure("subscription_read", kind: kind, properties)
  }

  func active() throws -> PlayedSubscriptionRoute.Reply { .http(200, try Contract.subscription("active")) }
  func none() throws -> PlayedSubscriptionRoute.Reply { .http(200, try Contract.subscription("never_subscribed_line_closed")) }

  func pause(_ rig: Rig) async throws {
    let account = try #require(try rig.runtime.account())
    try rig.server.revoke(try #require(rig.runtime.tokens.token(for: account)))
    await rig.runtime.engine.start()
    for _ in 0..<200 where !rig.runtime.engine.status.authPaused { try await Task.sleep(for: .milliseconds(5)) }
    #expect(rig.runtime.engine.status.authPaused)
  }

  func goOffline(_ rig: Rig) async throws {
    rig.network.set(online: false)
    for _ in 0..<200 where rig.runtime.engine.status.online { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!rig.runtime.engine.status.online)
  }

  // MARK: - Steps 1 and 2: no read is made

  @Test func signedOutIsToldSoWithNoRead() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), signedIn: false)
    #expect(try await press(rig) == Outcome(answer: .signedOut, reads: 0, ai: [], telemetry: [refused("signedOut")]))
  }

  @Test func aSessionTheServerRefusedIsSignedOutWithNoRead() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"))
    try await pause(rig)
    #expect(try await press(rig) == Outcome(answer: .signedOut, reads: 0, ai: [], telemetry: [refused("signedOut")]))
  }

  @Test func withNoConnectionItIsOfflineWithNoRead() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"))
    try await goOffline(rig)
    #expect(try await press(rig) == Outcome(answer: .offline, reads: 0, ai: [], telemetry: [refused("offline")]))
  }

  @Test func signedOutComesBeforeOffline() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), signedIn: false)
    try await goOffline(rig)
    #expect(try await press(rig) == Outcome(answer: .signedOut, reads: 0, ai: [], telemetry: [refused("signedOut")]))
  }

  // MARK: - Step 3: both reads at once

  @Test func bothReadsAreInFlightTogether() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"))
    let pressed = Task { try await rig.access.check() }
    let held = try await PlayedSubscriptionRoute.holding(on: rig.host)
    for _ in 0..<400 where rig.door.requests.count < 2 { try await Task.sleep(for: .milliseconds(5)) }
    #expect(rig.door.paths == ["POST /v1/ai/passes", "GET /v1/allowance"])
    held.answer(200, try Contract.subscription("active"))
    #expect(try await pressed.value == nil)
    let pass = try #require(rig.door.requests.first)
    let account = try #require(try rig.runtime.account())
    let token = try #require(rig.runtime.tokens.token(for: account))
    let session = pass.headers["Authorization"] == "Bearer \(token.value)"
    #expect(session && pass.headers["X-Windmill-Installation"] == nil)
    #expect(pass.body.map { String(decoding: $0, as: UTF8.self) } == #"{"client":"ios","use":"journal.talk","version":1}"#)
    #expect(rig.telemetry.all.isEmpty)
  }

  // MARK: - Step 4: the rows over both answers, in order

  @Test(arguments: ["subscription", "pass", "allowance", "subscription-deadline", "allowance-deadline"])
  func aReadThatMeetsNoConnectionOrRunsOutOfTimeIsOffline(read: String) async throws {
    let subscription: PlayedSubscriptionRoute.Reply = switch read {
    case "subscription": .failure(.notConnectedToInternet)
    case "subscription-deadline": .held
    default: try active()
    }
    let rig = try await rig(subscription, read == "allowance" ? .offline : read == "allowance-deadline" ? .held : try Contract.allowance("one_subscription"),
                            pass: read == "pass" ? .offline : nil, deadline: 0.2, wait: .milliseconds(200))
    let outcome = try await press(rig)
    let told: [TelemetryLog.Entry] = switch read {
    case "subscription": [subscriptionFailed("offline"), refused("offline")]
    case "subscription-deadline": [subscriptionFailed("timeout"), subscriptionReported("timeout"), refused("offline")]
    default: [refused("offline")]
    }
    #expect(outcome == Outcome(answer: .offline, ai: read == "pass" ? ["POST /v1/ai/passes"] : Outcome().ai, telemetry: told))
  }

  @Test func aRetiredBuildIsAskedForAnUpdate() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), pass: PlayedAiDoor.passRefused("client-update-required", status: 426))
    #expect(try await press(rig) == Outcome(answer: .updateRequired, ai: ["POST /v1/ai/passes"],
                                            telemetry: [refused("updateRequired", code: "client-update-required")]))
  }

  @Test func offlineComesBeforeARetiredBuild() async throws {
    let rig = try await rig(.failure(.notConnectedToInternet), try Contract.allowance("one_subscription"),
                            pass: PlayedAiDoor.passRefused("client-update-required", status: 426))
    #expect(try await press(rig) == Outcome(answer: .offline, ai: ["POST /v1/ai/passes"], telemetry: [subscriptionFailed("offline"), refused("offline")]))
  }

  @Test func aRetiredBuildComesBeforeARefusedSessionAndNoWindmillOne() async throws {
    let refusal = PlayedAiDoor.passRefused("client-update-required", status: 426)
    let refusedSession = try await rig(.http(401, #"{"error":"sign in first"}"#), try Contract.allowance("free"), pass: refusal)
    #expect(try await press(refusedSession) == Outcome(answer: .updateRequired, ai: ["POST /v1/ai/passes"],
                                                       telemetry: [subscriptionFailed("http", status: 401), refused("updateRequired", code: "client-update-required")]))
    let noWindmillOne = try await rig(try none(), try Contract.allowance("free"), pass: refusal)
    #expect(try await press(noWindmillOne) == Outcome(answer: .updateRequired, ai: ["POST /v1/ai/passes"],
                                                      telemetry: [refused("updateRequired", code: "client-update-required")]))
  }

  @Test func aSessionTheSubscriptionRouteRefusesIsSignedOut() async throws {
    let rig = try await rig(.http(401, #"{"error":"sign in first"}"#), try Contract.allowance("one_subscription"))
    #expect(try await press(rig) == Outcome(answer: .signedOut, telemetry: [subscriptionFailed("http", status: 401), refused("signedOut")]))
  }

  @Test func aSessionThePassDoorRefusesIsSignedOutBeforeNoWindmillOne() async throws {
    let rig = try await rig(try none(), try Contract.allowance("free"), pass: PlayedAiDoor.passRefused("unauthenticated", status: 401))
    #expect(try await press(rig) == Outcome(answer: .signedOut, ai: ["POST /v1/ai/passes"], telemetry: [refused("signedOut", code: "other")]))
  }

  @Test func withoutWindmillOneTheStoreDoorOpensAndTheMicrophoneIsNotAsked() async throws {
    let free = try await rig(try none(), try Contract.allowance("free"), permission: .undetermined)
    #expect(try await press(free) == Outcome(answer: .noWindmillOne, telemetry: [refused("noWindmillOne")]))
    let refusedMicrophone = try await rig(try none(), try Contract.allowance("one_subscription"), permission: .refused)
    #expect(try await press(refusedMicrophone) == Outcome(answer: .noWindmillOne, telemetry: [refused("noWindmillOne")]))
  }

  @Test func windmillOneWithNoFundedPeriodWaitsForThePeriodBeforeAnAllowanceUsed() async throws {
    let unfunded = try await rig(try active(), try Contract.allowance("one_without_grant"))
    #expect(try await press(unfunded) == Outcome(answer: .notFunded, telemetry: [refused("notFunded")]))
    let spentFree = try await rig(try active(), try Contract.allowance("subject_exhausted"))
    #expect(try await press(spentFree) == Outcome(answer: .notFunded, telemetry: [refused("notFunded")]))
  }

  @Test func aSpentAllowanceSaysWhenItReturnsBeforeARefusedMicrophone() async throws {
    let returns = TalkRefusal.allowanceUsed(returnsAt: Instant(ms: 1_801_440_000_000))
    let spent = try await rig(try active(), try Contract.carried("subject_exhausted"))
    #expect(try await press(spent) == Outcome(answer: returns, telemetry: [refused("allowanceUsed", code: "subject_exhausted")]))
    let refusedMicrophone = try await rig(try active(), try Contract.carried("subject_exhausted"), permission: .refused)
    #expect(try await press(refusedMicrophone) == Outcome(answer: returns, telemetry: [refused("allowanceUsed", code: "subject_exhausted")]))
  }

  @Test func aRefusedMicrophonePointsToSettingsWithoutAskingBeforeAnotherRequest() async throws {
    let funded = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .refused)
    #expect(try await press(funded) == Outcome(answer: .microphone, telemetry: [refused("microphone")]))
    let held = try await rig(try active(), try Contract.carried("concurrency_exhausted"), permission: .refused)
    #expect(try await press(held) == Outcome(answer: .microphone, telemetry: [refused("microphone")]))
  }

  @Test func anotherRequestRunningIsSaidAndTheMicrophoneIsNotAsked() async throws {
    let rig = try await rig(try active(), try Contract.carried("concurrency_exhausted"), permission: .undetermined)
    #expect(try await press(rig) == Outcome(answer: .anotherRequest, telemetry: [refused("anotherRequest", code: "concurrency_exhausted")]))
  }

  @Test func anotherRequestRunningComesBeforeASubscriptionRouteDown() async throws {
    let rig = try await rig(.http(503, "{}"), try Contract.allowance("concurrency_exhausted"))
    #expect(try await press(rig) == Outcome(answer: .anotherRequest, telemetry: [
      subscriptionFailed("http", status: 503), subscriptionReported("http", status: 503), refused("anotherRequest", code: "concurrency_exhausted"),
    ]))
  }

  @Test(arguments: ["busy", "rate_limited", "accounting_unavailable", "pass-rate_limited"])
  func aServiceOrPassDoorTooBusyIsBusy(code: String) async throws {
    let fromPass = code.hasPrefix("pass-")
    let rig = try await rig(try active(), fromPass ? try Contract.allowance("one_subscription") : try Contract.refused(code),
                            pass: fromPass ? PlayedAiDoor.passRefused("rate_limited", status: 429) : nil)
    #expect(try await press(rig) == Outcome(answer: .busy, ai: fromPass ? ["POST /v1/ai/passes"] : Outcome().ai,
                                            telemetry: [refused("busy", code: fromPass ? "rate_limited" : code)]))
  }

  @Test(arguments: [429, 503])
  func aSubscriptionRouteDownWithAnUnfundedAllowanceIsBusy(status: Int) async throws {
    let rig = try await rig(.http(status, "{}"), try Contract.allowance("one_without_grant"))
    let told = status == 429 ? [subscriptionFailed("http", status: 429)] : [subscriptionFailed("http", status: 503), subscriptionReported("http", status: 503)]
    #expect(try await press(rig) == Outcome(answer: .busy, telemetry: told + [refused("busy")]))
  }

  @Test(arguments: [429, 503])
  func aSubscriptionRouteDownWithAFundedAllowanceTurnsNoPayingPersonAway(status: Int) async throws {
    let rig = try await rig(.http(status, "{}"), try Contract.allowance("one_subscription"))
    let told = status == 429 ? [subscriptionFailed("http", status: 429)] : [subscriptionFailed("http", status: 503), subscriptionReported("http", status: 503)]
    #expect(try await press(rig) == Outcome(answer: nil, telemetry: told))
  }

  @Test func busyComesBeforeTalkSwitchedOff() async throws {
    let rig = try await rig(.http(503, "{}"), try Contract.allowance("one_subscription"), pass: .json([:], status: 404))
    #expect(try await press(rig) == Outcome(answer: .busy, ai: ["POST /v1/ai/passes"], telemetry: [
      subscriptionFailed("http", status: 503), subscriptionReported("http", status: 503), refused("busy"),
    ]))
  }

  @Test(arguments: [404, 503])
  func aPassDoorWithNoAiOrThatCannotIssueIsOff(status: Int) async throws {
    let pass = status == 404 ? PlayedAiDoor.Answer.json([:], status: 404) : PlayedAiDoor.passRefused("unavailable", status: 503)
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), pass: pass)
    #expect(try await press(rig) == Outcome(answer: .off, ai: ["POST /v1/ai/passes"],
                                            telemetry: [refused("off", code: status == 404 ? "not-found" : "other")]))
  }

  @Test func offComesBeforeADefect() async throws {
    let rig = try await rig(.http(404, "{}"), try Contract.allowance("one_subscription"), pass: .json([:], status: 404))
    #expect(try await press(rig) == Outcome(answer: .off, ai: ["POST /v1/ai/passes"],
                                            telemetry: [subscriptionFailed("http", status: 404), refused("off", code: "not-found")]))
  }

  @Test func aDefectTheAiClientReportedIsNotReportedAgain() async throws {
    let unreadable = try await rig(try active(), .json(["tier": "one"], status: 200))
    #expect(try await press(unreadable) == Outcome(answer: .defect, telemetry: [
      .failure("ai-call", kind: "wire", [:]), refused("defect", code: "invalid-answer"),
    ]))
    let invalid = try await rig(try active(), try Contract.allowance("one_subscription"), pass: PlayedAiDoor.passRefused("invalid_request", status: 400))
    #expect(try await press(invalid) == Outcome(answer: .defect, ai: ["POST /v1/ai/passes"], telemetry: [
      .failure("ai-pass", kind: "refusal", [:]), refused("defect", code: "invalid_request"),
    ]))
    let signature = try await rig(try active(), try Contract.refused("pass_signature"))
    #expect(try await press(signature) == Outcome(answer: .defect, telemetry: [
      .failure("ai-call", kind: "wire", [:]), refused("defect", code: "other"),
    ]))
  }

  @Test func aRefusalTalkHasNoRowForIsReportedOnceByTalk() async throws {
    let paused = try await rig(try active(), try Contract.refused("paused"))
    #expect(try await press(paused) == Outcome(answer: .defect, telemetry: [
      .failure("journal-talk-access", kind: "refusal", ["route": "/v1/allowance", "code": "paused"]), refused("defect", code: "paused"),
    ]))
    let bound = try await rig(try active(), try Contract.allowance("one_subscription"), pass: PlayedAiDoor.passRefused("device_bound", status: 409))
    #expect(try await press(bound) == Outcome(answer: .defect, ai: ["POST /v1/ai/passes"], telemetry: [
      .failure("journal-talk-access", kind: "refusal", ["route": "/v1/ai", "code": "other"]), refused("defect", code: "other"),
    ]))
  }

  @Test func aSubscriptionAnswerTalkCannotReadIsADefectReportedOnce() async throws {
    let missing = try await rig(.http(404, "{}"), try Contract.allowance("one_subscription"))
    #expect(try await press(missing) == Outcome(answer: .defect, telemetry: [
      subscriptionFailed("http", status: 404), .failure("journal-talk-access", kind: "http", ["route": "/v1/subscription", "status": "404"]),
      refused("defect"),
    ]))
    let unreadable = try await rig(.http(200, "private-marker"), try Contract.allowance("one_subscription"))
    #expect(try await press(unreadable) == Outcome(answer: .defect, telemetry: [
      subscriptionFailed("decode", status: 200), subscriptionReported("decode", status: 200), refused("defect"),
    ]))
  }

  // MARK: - Steps 5 and 6: the microphone, asked only now

  @Test(arguments: [MicrophonePermission.granted, .refused])
  func anUndeterminedMicrophoneIsAskedOnceEveryRowHasPassed(answer: MicrophonePermission) async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined)
    rig.microphone.answer = answer
    #expect(try await press(rig) == Outcome(answer: answer == .granted ? nil : .microphone, asked: 1,
                                            telemetry: answer == .granted ? [] : [refused("microphone")]))
  }

  @Test func withEveryRowPassedATakeMayOpenAndNothingIsTold() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_owner"))
    #expect(try await press(rig) == Outcome(answer: nil))
  }

  // MARK: - Answers made stale

  // The first subscription read is held while the account changes under it, and answered after; the second is answered.
  @Test func anAccountChangedDuringTheReadsStartsTheCheckOverOnceAndAsksTheMicrophoneOnce() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"), permission: .undetermined)
    PlayedSubscriptionRoute.play(.held, try active(), on: rig.host)
    var changes = 0
    rig.door.arrived = { [runtime = rig.runtime, server = rig.server, host = rig.host] request in
      guard request.path == "/v1/allowance", changes == 0 else { return }
      changes += 1
      let held = try await PlayedSubscriptionRoute.holding(on: host)
      let signOut = try await runtime.engine.signOut()
      _ = try await signOut.finish(.keep)
      let identity = server.identity(email: "other-talk-access@example.com")
      _ = try await runtime.engine.signIn(account: identity.account, token: identity.token)
      held.answer(200, try Contract.subscription("active"))
    }
    #expect(try await press(rig) == Outcome(answer: nil, reads: 2, ai: Outcome().ai + Outcome().ai, asked: 1))
  }

  // The subscription's read has ended, its 404 told, before the account changes under the allowance's read: only the check
  // can tell the answers are another account's.
  @Test func anAccountChangedAfterTheSubscriptionAnsweredStillStartsTheCheckOver() async throws {
    let rig = try await rig(.http(404, "{}"), try Contract.allowance("one_subscription"))
    PlayedSubscriptionRoute.play(.http(404, "{}"), try active(), on: rig.host)
    var changes = 0
    rig.door.arrived = { [runtime = rig.runtime, server = rig.server, telemetry = rig.telemetry] request in
      guard request.path == "/v1/allowance", changes == 0 else { return }
      changes += 1
      for _ in 0..<400 where telemetry.all.isEmpty { try await Task.sleep(for: .milliseconds(5)) }
      let signOut = try await runtime.engine.signOut()
      _ = try await signOut.finish(.keep)
      let identity = server.identity(email: "other-talk-access@example.com")
      _ = try await runtime.engine.signIn(account: identity.account, token: identity.token)
    }
    #expect(try await press(rig) == Outcome(answer: nil, reads: 2, ai: Outcome().ai + Outcome().ai,
                                            telemetry: [subscriptionFailed("http", status: 404)]))
  }

  @Test func aSeatChangedDuringBothChecksIsBusy() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined)
    rig.door.arrived = { [client = rig.access.client] request in
      if request.path == "/v1/allowance" { client.seatWillChange() }
    }
    #expect(try await press(rig) == Outcome(answer: .busy, reads: 2, ai: Outcome().ai + Outcome().ai, telemetry: [refused("busy")]))
  }

  @Test func aSignOutDuringTheReadsIsSignedOut() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"))
    rig.door.arrived = { [runtime = rig.runtime, host = rig.host] request in
      guard request.path == "/v1/allowance" else { return }
      let held = try await PlayedSubscriptionRoute.holding(on: host)
      let signOut = try await runtime.engine.signOut()
      _ = try await signOut.finish(.keep)
      held.answer(200, try Contract.subscription("active"))
    }
    #expect(try await press(rig) == Outcome(answer: .signedOut, telemetry: [refused("signedOut")]))
  }

  @Test func aCancelledPressThrowsAndTellsNothing() async throws {
    let rig = try await rig(try active(), .held, wait: .seconds(30))
    let pressed = Task { try await rig.access.check() }
    for _ in 0..<400 where rig.door.requests.count < 2 { try await Task.sleep(for: .milliseconds(5)) }
    pressed.cancel()
    await #expect(throws: CancellationError.self) { try await pressed.value }
    #expect(rig.telemetry.all.isEmpty && rig.microphone.asked == 0)
  }

  // MARK: - The factory, and a take refused as it opens

  @Test func theAppsTalkReadsTheShellsSessionAndConnection() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), signedIn: false)
    let telemetry = TelemetryLog()
    let access = try TalkAccess.make(runtime: rig.runtime, telemetry: telemetry, microphone: rig.microphone)
    #expect(try await access.check() == .signedOut)
    let identity = rig.server.identity(email: "talk-access@example.com")
    _ = try await rig.runtime.engine.signIn(account: identity.account, token: identity.token)
    try await goOffline(rig)
    #expect(try await access.check() == .offline)
    #expect(telemetry.all == [refused("signedOut"), refused("offline")])
    #expect(PlayedSubscriptionRoute.requests(on: rig.host).isEmpty && rig.microphone.asked == 0)
  }

  @Test func aTakeRefusedAsItOpensReadsItsFirstFailureAsTheTableDoes() throws {
    let expected: [String: TalkRefusal] = [
      "funding_required": .notFunded, "subject_exhausted": .allowanceUsed(returnsAt: Instant(ms: 1_801_440_000_000)),
      "concurrency_exhausted": .anotherRequest, "busy": .busy, "rate_limited": .busy, "accounting_unavailable": .busy,
      "provider_unavailable": .off, "paused": .off, "invalid_request": .defect, "conflict": .defect,
    ]
    let failures = try Contract.wire().member("liveFirstFailures").asObject()
    #expect(Set(failures.keys) == Set(expected.keys))
    for (code, failure) in failures.members {
      let allowance = try failure.member("allowance")
      #expect(TalkRefusal(firstFailure: try failure.member("code").asString(), allowance: allowance == .null ? nil : allowance) == expected[code])
    }
    #expect(TalkRefusal(firstFailure: "provider_failed", allowance: nil) == .defect)
    #expect(TalkRefusal(firstFailure: nil, allowance: nil) == .defect)
    // The day a spent allowance returns is when its budget returns, not when its period does: these two differ.
    let periodAndBudget = try Contract.wire().member("allowances").member("free_day_exhausted")
    #expect(TalkRefusal(firstFailure: "subject_exhausted", allowance: periodAndBudget) == .allowanceUsed(returnsAt: Instant(ms: 1_800_057_600_000)))
  }

  @Test func everyRefusalTalkTellsPassesThePrivacyFilterWhole() {
    let log = TelemetryLog(), talk = TalkTelemetry(log)
    let refusals: [TalkRefusal] = [.signedOut, .offline, .updateRequired, .noWindmillOne, .notFunded, .allowanceUsed(returnsAt: nil),
                                   .microphone, .anotherRequest, .busy, .off, .defect]
    for refusal in refusals {
      for phase in TalkRefusal.Phase.allCases {
        talk.refused(refusal, phase: phase, code: nil)
        for code in TalkRefusal.codes { talk.refused(refusal, phase: phase, code: code) }
        talk.refused(refusal, phase: phase, code: "private-marker")
      }
    }
    talk.failure(operation: "ai-call", kind: "wire")
    talk.failure(operation: "ai-pass", kind: "transport")
    talk.failure("journal-talk-access", kind: "refusal", properties: ["route": "/v1/allowance", "code": "other"])
    talk.failure("journal-talk-access", kind: "refusal", properties: ["route": "/v1/ai", "code": "paused"])
    talk.failure("journal-talk-access", kind: "http", properties: ["route": "/v1/subscription", "status": "404"])
    let entries = log.all
    #expect(entries.count == refusals.count * 2 * (TalkRefusal.codes.count + 2) + 5)
    #expect(TelemetryLog.admitted(entries))
    #expect(!entries.contains { if case .event(_, let properties) = $0 { properties.values.contains("private-marker") } else { false } })
    #expect(talk.filed == 5)
  }
}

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
import SyncAPI
@testable import Windmill

// The pass door and the AI service as a test plays them: each request kept, and each route answered by the next of its
// answers, the last kept for every request after it, from the contract's own bodies, or by the pass it carries where the
// test names one. A held answer waits until its request is cancelled, at most a minute; a page is a proxy's error page in
// place of either door. Each seat change the client tells its transport is counted.
@MainActor final class PlayedAiDoor: AiTransport {
  enum Answer { case json(JSON, status: Int), page(status: Int), offline, held }
  var passes = [Answer.json(["pass": "played-pass", "expiresIn": 600_000], status: 200)]
  var allowances: [Answer]
  var allowanceByPass: [String: Answer] = [:]
  var requests: [AiRequest] = []
  var cancels = 0
  // Runs as each request arrives, before it is answered.
  var arrived: (@MainActor (AiRequest) async throws -> Void)?

  init(allowance: Answer) { allowances = [allowance] }

  var paths: [String] { requests.map { $0.method + " " + $0.path } }

  func cancel() { cancels += 1 }

  func send(_ request: AiRequest) async throws -> AiResponse {
    requests.append(request)
    try await arrived?(request)
    let answer = request.path == "/v1/ai/passes" ? (passes.count > 1 ? passes.removeFirst() : passes[0])
      : allowanceByPass[request.headers["Authorization"] ?? ""] ?? (allowances.count > 1 ? allowances.removeFirst() : allowances[0])
    switch answer {
    case .json(let value, let status):
      return AiResponse(status: status, contentType: "application/json", bytes: AsyncThrowingStream { $0.yield(value.jcs); $0.finish() })
    case .page(let status):
      return AiResponse(status: status, contentType: "text/html", bytes: AsyncThrowingStream {
        $0.yield(Array("<html><body>Bad Gateway</body></html>".utf8)); $0.finish()
      })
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

  static func pass(_ value: String) -> Answer { .json(["pass": .string(value), "expiresIn": 600_000], status: 200) }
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
    let microphone: TestMicrophone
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

  static let read = ["POST /v1/ai/passes", "GET /v1/allowance"]

  func rig(_ subscription: PlayedSubscriptionRoute.Reply, _ allowance: PlayedAiDoor.Answer, pass: PlayedAiDoor.Answer? = nil,
           permission: MicrophonePermission = .granted, signedIn: Bool = true, pulled: Bool = true, deadline: TimeInterval = 10,
           wait: Duration = .seconds(10), server origin: String? = nil, services: AiServicesModel = .answered(on: [.talk])) async throws -> Rig {
    let host = UUID().uuidString.lowercased() + ".invalid"
    let server = JournalModelTransport(), tokens = InMemoryTokenStore(), network = SwitchedConnectivity()
    let store = try Store.inMemory(registry: SyncSchema.registry, deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store,
                                transport: server, tokens: tokens, forkGuard: InMemoryForkGuardStore(), clock: .system,
                                random: SeededRandomSource(seed: 17), connectivity: network)
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-server", origin ?? "https://" + host]), engine: engine,
                             auth: NativeAuth(baseURL: nil, fake: server), runner: runner, revocations: InMemoryTokenStore())
    if signedIn {
      let identity = server.identity(email: "talk-access@example.com")
      _ = try await engine.signIn(account: identity.account, token: identity.token)
    }
    PlayedSubscriptionRoute.play(subscription, on: host)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [PlayedSubscriptionRoute.self]
    let telemetry = TelemetryLog(), talk = TalkTelemetry(telemetry)
    let door = PlayedAiDoor(allowance: allowance)
    if let pass { door.passes = [pass] }
    let clock = AiSystemClock()
    let client = ServiceAiClient(transport: door, clock: clock, diagnostics: talk,
                                 credentials: { seat in AiCredentials(session: tokens.token(for: seat.key)?.value) },
                                 connection: { engine.status.online })
    let microphone = TestMicrophone()
    microphone.permission = permission
    let reader = SubscriptionREST(runtime: runtime, telemetry: talk, session: URLSession(configuration: configuration), deadline: deadline)
    let access = TalkAccess(session: { TalkAccess.Session(runtime) }, pulled: { pulled }, subscription: reader, client: client,
                            microphone: microphone, telemetry: talk, standings: TalkStandingPreferences(UserDefaults(suiteName: UUID().uuidString)!),
                            services: services, clock: clock, wait: wait)
    return Rig(access: access, runtime: runtime, server: server, network: network, door: door, microphone: microphone,
               telemetry: telemetry, host: host)
  }

  // A press, and what it came to; whatever it told passes the app's privacy filter whole.
  func press(_ rig: Rig) async throws -> Outcome {
    let answer = try await rig.access.check(quick: false)
    let outcome = Outcome(answer: answer, reads: PlayedSubscriptionRoute.requests(on: rig.host).count, ai: rig.door.paths,
                          asked: rig.microphone.asked, telemetry: rig.telemetry.all)
    #expect(TelemetryLog.admitted(outcome.telemetry))
    return outcome
  }

  func refused(_ reason: String, code: String? = nil) -> TelemetryLog.Entry {
    var properties = ["reason": reason, "phase": "before", "open": "slow"]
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

  func talkReported(_ kind: String, _ properties: [String: String]) -> TelemetryLog.Entry {
    .failure("journal-talk-access", kind: kind, properties)
  }

  func clientReported(_ operation: String, _ kind: String) -> TelemetryLog.Entry { .failure(operation, kind: kind, ["room": "journal"]) }

  func active() throws -> PlayedSubscriptionRoute.Reply { .http(200, try Contract.subscription("active")) }
  func none() throws -> PlayedSubscriptionRoute.Reply { .http(200, try Contract.subscription("never_subscribed_line_closed")) }

  // The contract's funded allowance with another code, one no row of Talk's names.
  func funded(code: String) throws -> PlayedAiDoor.Answer {
    var allowance = try Contract.wire().member("allowances").member("one_subscription").asObject()
    allowance["code"] = .string(code)
    return .json(.object(allowance), status: 200)
  }

  func pause(_ rig: Rig) async throws {
    let account = try #require(try rig.runtime.account())
    try rig.server.revoke(try #require(rig.runtime.journalEngine.tokens.token(for: account)))
    await rig.runtime.journalEngine.start()
    for _ in 0..<200 where !rig.runtime.journalEngine.status.authPaused { try await Task.sleep(for: .milliseconds(5)) }
    #expect(rig.runtime.journalEngine.status.authPaused)
  }

  func goOffline(_ rig: Rig) async throws {
    rig.network.set(online: false)
    for _ in 0..<200 where rig.runtime.journalEngine.status.online { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!rig.runtime.journalEngine.status.online)
  }

  func signOut(_ rig: Rig) async throws {
    let signOut = try await rig.runtime.journalEngine.signOut()
    _ = try await signOut.finish(.keep)
  }

  func signIn(_ rig: Rig, as email: String) async throws {
    let identity = rig.server.identity(email: email)
    _ = try await rig.runtime.journalEngine.signIn(account: identity.account, token: identity.token)
  }

  // MARK: - Talk not turned on (ai-consent.md)

  // Every row of §4 holds first, signed out with no read; once every read passed, Talk not turned on holds in the place of
  // the microphone's prompt, which is never asked.
  @Test func talkNotTurnedOnHoldsAfterEveryCheckAndBeforeTheMicrophone() async throws {
    let signedOut = try await rig(try active(), try Contract.allowance("one_subscription"), signedIn: false, services: AiServicesModel())
    let passed = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined, services: AiServicesModel())

    #expect(try await press(signedOut) == Outcome(answer: .signedOut, reads: 0, ai: [], telemetry: [refused("signedOut")]))
    #expect(try await press(passed) == Outcome(answer: .notTurnedOn, telemetry: [refused("notTurnedOn")]))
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

  // §5.1 step 1: a press waits for the journal's scope pulled whole since the app started, reading nothing meanwhile, and
  // the connection lost while it waits is Offline at its next look, well before OPEN_WAIT (15 s).
  @Test func aPressWaitingForTheJournalsPullIsOfflineOnceTheConnectionGoes() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), pulled: false)
    let began = ContinuousClock.now
    let pressed = Task { try await press(rig) }
    try await Task.sleep(for: .milliseconds(300))
    #expect(rig.access.running != nil && PlayedSubscriptionRoute.requests(on: rig.host).isEmpty && rig.door.requests.isEmpty)

    try await goOffline(rig)

    #expect(try await pressed.value == Outcome(answer: .offline, reads: 0, ai: [], telemetry: [refused("offline")]))
    #expect(ContinuousClock.now - began < .seconds(5))
  }

  // A session the server refuses while the press waits for the pull is signed out at the wait's next look, as §4's first
  // row holds, not offline at OPEN_WAIT.
  @Test func aPressWaitingForTheJournalsPullIsSignedOutOnceItsSessionIsRefused() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), pulled: false)
    let began = ContinuousClock.now
    let pressed = Task { try await press(rig) }
    try await Task.sleep(for: .milliseconds(300))
    #expect(rig.access.running != nil && PlayedSubscriptionRoute.requests(on: rig.host).isEmpty && rig.door.requests.isEmpty)

    try await pause(rig)

    #expect(try await pressed.value == Outcome(answer: .signedOut, reads: 0, ai: [], telemetry: [refused("signedOut")]))
    #expect(ContinuousClock.now - began < .seconds(5))
  }

  // R14: a check under an account other than the last one's, none included, first tells the client its seat changed, so
  // the next account's press fetches a pass of its own.
  @Test func aCheckUnderAnotherAccountTellsTheClientItsSeatChanged() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"))
    #expect(try await press(rig) == Outcome(answer: nil))
    #expect(rig.door.cancels == 0)
    try await signOut(rig)
    #expect(try await rig.access.check(quick: false) == .signedOut)
    #expect(rig.door.cancels == 1)
    try await signIn(rig, as: "other-talk-access@example.com")
    #expect(try await press(rig) == Outcome(answer: nil, reads: 2, ai: Self.read + Self.read, telemetry: [refused("signedOut")]))
    #expect(rig.door.cancels == 2)
  }

  // MARK: - Step 3: both reads at once

  @Test func bothReadsAreInFlightTogether() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"))
    let pressed = Task { try await rig.access.check(quick: false) }
    let held = try await PlayedSubscriptionRoute.holding(on: rig.host)
    for _ in 0..<400 where rig.door.requests.count < 2 { try await Task.sleep(for: .milliseconds(5)) }
    #expect(rig.door.paths == Self.read)
    held.answer(200, try Contract.subscription("active"))
    #expect(try await pressed.value == nil)
    let pass = try #require(rig.door.requests.first)
    let account = try #require(try rig.runtime.account())
    let token = try #require(rig.runtime.journalEngine.tokens.token(for: account))
    let session = pass.headers["Authorization"] == "Bearer \(token.value)"
    #expect(session && pass.headers["X-Windmill-Installation"] == nil)
    #expect(pass.body.map { String(decoding: $0, as: UTF8.self) } == #"{"client":"ios","use":"journal.talk","version":1}"#)
    #expect(rig.telemetry.all.isEmpty)
  }

  // MARK: - Step 4: the rows over both answers, in order

  @Test(arguments: ["offline", "deadline"])
  func aSubscriptionReadThatMeetsNoConnectionOrRunsOutOfTimeIsOffline(read: String) async throws {
    let rig = try await rig(read == "offline" ? .failure(.notConnectedToInternet) : .held, try Contract.allowance("one_subscription"),
                            permission: .refused, deadline: 0.2)
    let told = read == "offline" ? [subscriptionFailed("offline"), refused("offline")]
      : [subscriptionFailed("timeout"), subscriptionReported("timeout"), refused("offline")]
    #expect(try await press(rig) == Outcome(answer: .offline, telemetry: told))
  }

  @Test func offlineComesBeforeARetiredBuild() async throws {
    let rig = try await rig(.failure(.notConnectedToInternet), try Contract.allowance("one_subscription"),
                            pass: PlayedAiDoor.passRefused("client-update-required", status: 426))
    #expect(try await press(rig) == Outcome(answer: .offline, ai: ["POST /v1/ai/passes"], telemetry: [subscriptionFailed("offline"), refused("offline")]))
  }

  @Test func aRetiredBuildIsAskedForAnUpdate() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), pass: PlayedAiDoor.passRefused("client-update-required", status: 426))
    #expect(try await press(rig) == Outcome(answer: .updateRequired, ai: ["POST /v1/ai/passes"],
                                            telemetry: [refused("updateRequired", code: "client-update-required")]))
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

  @Test(arguments: ["unauthenticated", "invalid_installation"])
  func aSessionThePassDoorRefusesIsSignedOutBeforeNoWindmillOne(code: String) async throws {
    let rig = try await rig(try none(), try Contract.allowance("free"), pass: PlayedAiDoor.passRefused(code, status: 401))
    #expect(try await press(rig) == Outcome(answer: .signedOut, ai: ["POST /v1/ai/passes"], telemetry: [refused("signedOut", code: code)]))
  }

  @Test func withoutWindmillOneTheStoreDoorOpensAndTheMicrophoneIsNotAsked() async throws {
    let free = try await rig(try none(), try Contract.allowance("free"), permission: .undetermined)
    #expect(try await press(free) == Outcome(answer: .noWindmillOne, telemetry: [refused("noWindmillOne")]))
    let refusedMicrophone = try await rig(try none(), try Contract.allowance("one_subscription"), permission: .refused)
    #expect(try await press(refusedMicrophone) == Outcome(answer: .noWindmillOne, telemetry: [refused("noWindmillOne")]))
  }

  @Test func windmillOneWithNoFundedPeriodIsToldTalkReturnsWhenThePeriodIsPaid() async throws {
    let unfunded = try await rig(try active(), try Contract.allowance("one_without_grant"))
    #expect(try await press(unfunded) == Outcome(answer: .notFunded, telemetry: [refused("notFunded")]))
    let spentFree = try await rig(try active(), try Contract.allowance("subject_exhausted"), permission: .refused)
    #expect(try await press(spentFree) == Outcome(answer: .notFunded, telemetry: [refused("notFunded")]))
  }

  // R2: each press reads its allowance under a pass fetched for it, so a pass from before a purchase answers nothing after it.
  @Test func aPersonWhoJustBoughtWindmillOneIsNotToldTheirPeriodIsUnpaid() async throws {
    let rig = try await rig(try none(), try Contract.allowance("free"))
    rig.door.passes = [PlayedAiDoor.pass("before-the-purchase"), PlayedAiDoor.pass("after-the-purchase")]
    rig.door.allowances = [try Contract.allowance("free"), try Contract.allowance("one_subscription")]
    #expect(try await press(rig) == Outcome(answer: .noWindmillOne, telemetry: [refused("noWindmillOne")]))
    PlayedSubscriptionRoute.play(try active(), on: rig.host)
    #expect(try await press(rig) == Outcome(answer: nil, reads: 1, ai: Self.read + Self.read, telemetry: [refused("noWindmillOne")]))
    let renewed = rig.door.requests.last?.headers["Authorization"] == "Bearer after-the-purchase"
    #expect(renewed)
  }

  // The rows reviewer's form of the same: the AI service answers by the plan the pass states, as it does.
  @Test func anAllowanceIsAnsweredByThePlanOfThePassFetchedAtThePress() async throws {
    let rig = try await rig(try none(), try Contract.allowance("free"))
    rig.door.passes = [PlayedAiDoor.pass("plan-none"), PlayedAiDoor.pass("plan-one")]
    rig.door.allowanceByPass = ["Bearer plan-none": try Contract.allowance("free"), "Bearer plan-one": try Contract.allowance("one_subscription")]
    #expect(try await rig.access.check(quick: false) == .noWindmillOne)
    PlayedSubscriptionRoute.play(try active(), on: rig.host)
    #expect(try await rig.access.check(quick: false) == nil)
    #expect(rig.door.paths == Self.read + Self.read)
  }

  // Row 6: Windmill One unknown and no funded allowance read: no date is promised and no one is sent to Settings; the row is
  // that of what failed.
  @Test(arguments: ["429-spent", "503-held", "503-pass-404", "503-paused", "404", "unreadable"])
  func aSubscriptionNotReadBesideNoFundedAllowanceTakesTheRowOfWhatFailed(failure: String) async throws {
    let subscription: PlayedSubscriptionRoute.Reply = switch failure {
    case "429-spent": .http(429, "{}")
    case "404": .http(404, "{}")
    case "unreadable": .http(200, "private-marker")
    default: .http(503, "{}")
    }
    let allowance: PlayedAiDoor.Answer = switch failure {
    case "429-spent", "unreadable": try Contract.allowance("subject_exhausted")
    case "503-held": try Contract.allowance("concurrency_exhausted")
    case "503-paused": try Contract.refused("paused")
    default: try Contract.allowance("free")
    }
    let rig = try await rig(subscription, allowance, pass: failure == "503-pass-404" ? .json([:], status: 404) : nil, permission: .refused)
    let expected: Outcome = switch failure {
    case "429-spent": Outcome(answer: .busy, telemetry: [subscriptionFailed("http", status: 429), refused("busy")])
    case "503-held": Outcome(answer: .busy, telemetry: [subscriptionFailed("http", status: 503), refused("busy")])
    case "503-pass-404": Outcome(answer: .off, ai: ["POST /v1/ai/passes"], telemetry: [subscriptionFailed("http", status: 503), refused("off", code: "not-found")])
    case "503-paused": Outcome(answer: .defect, telemetry: [
      subscriptionFailed("http", status: 503), talkReported("refusal", ["route": "/v1/allowance", "code": "paused"]), refused("defect", code: "paused"),
    ])
    case "404": Outcome(answer: .defect, telemetry: [
      subscriptionFailed("http", status: 404), talkReported("http", ["route": "/v1/subscription", "status": "404"]), refused("defect"),
    ])
    default: Outcome(answer: .defect, telemetry: [subscriptionFailed("decode", status: 200), subscriptionReported("decode", status: 200), refused("defect")])
    }
    #expect(try await press(rig) == expected)
  }

  @Test(arguments: ["429", "503", "404", "unreadable"])
  func aSubscriptionNotReadBesideAFundedAllowanceTurnsNoPayingPersonAway(failure: String) async throws {
    let subscription: PlayedSubscriptionRoute.Reply = switch failure {
    case "429": .http(429, "{}")
    case "503": .http(503, "{}")
    case "404": .http(404, "{}")
    default: .http(200, "private-marker")
    }
    let rig = try await rig(subscription, try Contract.allowance("one_subscription"))
    let told = switch failure {
    case "429": [subscriptionFailed("http", status: 429)]
    case "503": [subscriptionFailed("http", status: 503)]
    case "404": [subscriptionFailed("http", status: 404)]
    default: [subscriptionFailed("decode", status: 200), subscriptionReported("decode", status: 200)]
    }
    #expect(try await press(rig) == Outcome(answer: nil, telemetry: told))
  }

  @Test func aSubscriptionNotReadBesideAFundedAllowanceGoesOnToItsRows() async throws {
    let rig = try await rig(.http(503, "{}"), try Contract.carried("subject_exhausted"))
    #expect(try await press(rig) == Outcome(answer: .allowanceUsed(returnsAt: Instant(ms: 1_801_440_000_000)),
                                            telemetry: [subscriptionFailed("http", status: 503), refused("allowanceUsed", code: "subject_exhausted")]))
  }

  @Test func aSpentAllowanceSaysWhenItReturnsBeforeARefusedMicrophone() async throws {
    let rig = try await rig(try active(), try Contract.carried("subject_exhausted"), permission: .refused)
    #expect(try await press(rig) == Outcome(answer: .allowanceUsed(returnsAt: Instant(ms: 1_801_440_000_000)),
                                            telemetry: [refused("allowanceUsed", code: "subject_exhausted")]))
  }

  @Test(arguments: [MicrophonePermission.refused, .undetermined])
  func anotherRequestRunningIsSaidBeforeTheMicrophoneIsAskedOrPointedTo(permission: MicrophonePermission) async throws {
    let rig = try await rig(try active(), try Contract.carried("concurrency_exhausted"), permission: permission)
    #expect(try await press(rig) == Outcome(answer: .anotherRequest, telemetry: [refused("anotherRequest", code: "concurrency_exhausted")]))
  }

  @Test(arguments: ["busy", "rate_limited", "accounting_unavailable", "pass-rate_limited"])
  func aServiceOrPassDoorTooBusyIsBusyBeforeARefusedMicrophone(code: String) async throws {
    let fromPass = code.hasPrefix("pass-")
    let rig = try await rig(try active(), fromPass ? try Contract.allowance("one_subscription") : try Contract.refused(code),
                            pass: fromPass ? PlayedAiDoor.passRefused("rate_limited", status: 429) : nil, permission: .refused)
    #expect(try await press(rig) == Outcome(answer: .busy, ai: fromPass ? ["POST /v1/ai/passes"] : Self.read,
                                            telemetry: [refused("busy", code: fromPass ? "rate_limited" : code)]))
  }

  // R1: a proxy's page in place of either AI door, which the client cannot read, is busy while the backend answered, and is
  // reported once: in place of the allowance door Talk reports it, and in place of the pass door, a 5xx that names no
  // refusal, the AI client does, as `proxy-5xx`, whenever its read ends beside the subscription's. The backend's own answer
  // decides the rows above it.
  @Test(arguments: ["pass", "allowance"], ["active", "none", "503", "unreadable", "offline"])
  func aProxyPageFromAnAiDoorIsBusyWhileTheBackendAnswered(door: String, backend: String) async throws {
    let rig = try await rig(try subscription(backend), door == "allowance" ? .page(status: 502) : try Contract.allowance("one_subscription"),
                            pass: door == "pass" ? .page(status: 502) : nil, permission: .refused)
    let ai = door == "pass" ? ["POST /v1/ai/passes"] : Self.read
    let failing = clientReported("ai-pass", "proxy-5xx")
    let unreadable = door == "allowance" ? [talkReported("transport", ["route": "/v1/ai"])] : []
    let expected: Outcome = switch backend {
    case "active": Outcome(answer: .busy, ai: ai, telemetry: unreadable + [refused("busy")])
    case "none": Outcome(answer: .noWindmillOne, ai: ai, telemetry: [refused("noWindmillOne")])
    case "503": Outcome(answer: .busy, ai: ai, telemetry: [subscriptionFailed("http", status: 503)] + unreadable + [refused("busy")])
    case "unreadable": Outcome(answer: .busy, ai: ai, telemetry: [
      subscriptionFailed("decode", status: 200), subscriptionReported("decode", status: 200)] + unreadable + [refused("busy"),
    ])
    default: Outcome(answer: .offline, ai: ai, telemetry: [subscriptionFailed("offline"), refused("offline")])
    }
    let outcome = try await press(rig)
    var told = outcome
    told.telemetry.removeAll { $0 == failing }
    #expect(told == expected)
    #expect(outcome.telemetry.filter { $0 == failing }.count == (door == "pass" ? 1 : 0))
  }

  func subscription(_ backend: String) throws -> PlayedSubscriptionRoute.Reply {
    switch backend {
    case "active": try active()
    case "none": try none()
    case "503": .http(503, "{}")
    case "unreadable": .http(200, "private-marker")
    default: .failure(.notConnectedToInternet)
    }
  }

  @Test(arguments: ["pass", "allowance", "deadline"])
  func anAiReadThatMeetsNoConnectionOrRunsOutOfTimeWhileTheBackendAnsweredIsBusy(read: String) async throws {
    let rig = try await rig(try active(), read == "allowance" ? .offline : read == "deadline" ? .held : try Contract.allowance("one_subscription"),
                            pass: read == "pass" ? .offline : nil, wait: .milliseconds(200))
    let told = read == "deadline" ? [refused("busy")] : [talkReported("transport", ["route": "/v1/ai"]), refused("busy")]
    #expect(try await press(rig) == Outcome(answer: .busy, ai: read == "pass" ? ["POST /v1/ai/passes"] : Self.read, telemetry: told))
  }

  @Test(arguments: [404, 503])
  func aPassDoorWithNoAiOrThatCannotIssueIsOffBeforeARefusedMicrophone(status: Int) async throws {
    let pass = status == 404 ? PlayedAiDoor.Answer.json([:], status: 404) : PlayedAiDoor.passRefused("unavailable", status: 503)
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), pass: pass, permission: .refused)
    #expect(try await press(rig) == Outcome(answer: .off, ai: ["POST /v1/ai/passes"],
                                            telemetry: [refused("off", code: status == 404 ? "not-found" : "unavailable")]))
  }

  @Test func offComesBeforeADefectOfTheSubscription() async throws {
    let rig = try await rig(.http(404, "{}"), try Contract.allowance("one_subscription"), pass: .json([:], status: 404))
    #expect(try await press(rig) == Outcome(answer: .off, ai: ["POST /v1/ai/passes"],
                                            telemetry: [subscriptionFailed("http", status: 404), refused("off", code: "not-found")]))
  }

  @Test func aDefectTheAiClientReportedIsNotReportedAgainAndComesBeforeARefusedMicrophone() async throws {
    let unreadable = try await rig(try active(), .json(["tier": "one"], status: 200), permission: .refused)
    #expect(try await press(unreadable) == Outcome(answer: .defect, telemetry: [clientReported("ai-call", "wire"), refused("defect", code: "invalid-answer")]))
    let invalid = try await rig(try active(), try Contract.allowance("one_subscription"), pass: PlayedAiDoor.passRefused("invalid_request", status: 400))
    #expect(try await press(invalid) == Outcome(answer: .defect, ai: ["POST /v1/ai/passes"],
                                                telemetry: [clientReported("ai-pass", "refusal"), refused("defect", code: "invalid_request")]))
    let signature = try await rig(try active(), try Contract.refused("pass_signature"))
    #expect(try await press(signature) == Outcome(answer: .defect, telemetry: [clientReported("ai-call", "wire"), refused("defect", code: "pass_signature")]))
  }

  @Test func aRefusalTalkHasNoRowForIsReportedOnceByTalk() async throws {
    let paused = try await rig(try active(), try Contract.refused("paused"))
    #expect(try await press(paused) == Outcome(answer: .defect, telemetry: [
      talkReported("refusal", ["route": "/v1/allowance", "code": "paused"]), refused("defect", code: "paused"),
    ]))
    let bound = try await rig(try active(), try Contract.allowance("one_subscription"), pass: PlayedAiDoor.passRefused("device_bound", status: 409))
    #expect(try await press(bound) == Outcome(answer: .defect, ai: ["POST /v1/ai/passes"], telemetry: [
      talkReported("refusal", ["route": "/v1/ai", "code": "device_bound"]), refused("defect", code: "device_bound"),
    ]))
  }

  // R7: a funded allowance whose code no row names does not open a take.
  @Test func aFundedAllowanceWhoseCodeNoRowNamesIsADefect() async throws {
    let rig = try await rig(try active(), try funded(code: "device_bound"))
    #expect(try await press(rig) == Outcome(answer: .defect, telemetry: [
      talkReported("refusal", ["route": "/v1/allowance", "code": "device_bound"]), refused("defect", code: "device_bound"),
    ]))
  }

  // R9: a defect is reported for the read that made it hold, whatever the other read filed.
  @Test func aDefectIsReportedForItsOwnReadWhenTheOtherReadFiled() async throws {
    let rig = try await rig(.http(200, "private-marker"), try Contract.refused("paused"))
    #expect(try await press(rig) == Outcome(answer: .defect, telemetry: [
      subscriptionFailed("decode", status: 200), subscriptionReported("decode", status: 200),
      talkReported("refusal", ["route": "/v1/allowance", "code": "paused"]), refused("defect", code: "paused"),
    ]))
  }

  @Test func aRefusedMicrophonePointsToSettingsWithoutAsking() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .refused)
    #expect(try await press(rig) == Outcome(answer: .microphone, telemetry: [refused("microphone")]))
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

  // R6: the session is read again once the system's prompt is answered.
  @Test func aSignOutWhileTheMicrophoneIsAskedStartsTheCheckOver() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined)
    rig.microphone.prompt = { [runtime = rig.runtime] in
      let signOut = try? await runtime.journalEngine.signOut()
      _ = try? await signOut?.finish(.keep)
    }
    #expect(try await press(rig) == Outcome(answer: .signedOut, asked: 1, telemetry: [refused("signedOut")]))
  }

  @Test func aPressCancelledWhileTheMicrophoneIsAskedThrowsAndTellsNothing() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined)
    rig.microphone.answer = .refused
    rig.microphone.prompt = { try? await Task.sleep(for: .seconds(30)) }
    let pressed = Task { try await rig.access.check(quick: false) }
    for _ in 0..<400 where rig.microphone.asked == 0 { try await Task.sleep(for: .milliseconds(5)) }
    pressed.cancel()
    await #expect(throws: CancellationError.self) { try await pressed.value }
    #expect(rig.telemetry.all.isEmpty && rig.microphone.asked == 1)
  }

  // MARK: - The standing kept for the next press (D-7)

  // A check whose reads both answered keeps what they found for its account: Windmill One with Talk funded opens the next
  // press quick, while the microphone stays allowed and the phone has a connection; another account's press opens slow.
  @Test func aCheckThatFoundTalkFundedOpensTheNextPressQuick() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"))
    #expect(!rig.access.opensQuick(), "a first press opens slow")
    #expect(try await press(rig) == Outcome(answer: nil))
    #expect(rig.access.opensQuick())
    let account = try #require(TalkAccess.Session(rig.runtime)).account
    #expect(rig.access.standings.load() == TalkAccess.Standing(account: account, opensQuick: true))
    rig.microphone.permission = .refused
    #expect(!rig.access.opensQuick(), "the microphone no longer allowed")
    rig.microphone.permission = .granted
    try await goOffline(rig)
    #expect(!rig.access.opensQuick(), "no connection")
    rig.network.set(online: true)
    for _ in 0..<200 where !rig.runtime.journalEngine.status.online { try await Task.sleep(for: .milliseconds(5)) }
    #expect(rig.access.opensQuick())
    rig.access.services.turn(.talk, on: false)
    #expect(!rig.access.opensQuick(), "Talk turned off")
    rig.access.services.turn(.talk, on: true)
    #expect(rig.access.opensQuick())
    try await signOut(rig)
    try await signIn(rig, as: "another-talk-access@example.com")
    #expect(!rig.access.opensQuick(), "another account")
  }

  // A check whose reads found no Windmill One, no funded period or the allowance used keeps that, and the next press opens
  // slow; another request running leaves the allowance unused.
  @Test(arguments: [("none", "ok", false), ("active", "unfunded", false), ("active", "subject_exhausted", false),
                    ("active", "concurrency_exhausted", true)])
  func aCheckKeepsWhatItsReadsFound(_ subscription: String, _ allowance: String, _ quick: Bool) async throws {
    let rig = try await rig(subscription == "none" ? try none() : try active(),
                            allowance == "unfunded" ? try Contract.allowance("one_without_grant") : try funded(code: allowance))
    rig.access.standings.keep(TalkAccess.Standing(account: try #require(TalkAccess.Session(rig.runtime)).account, opensQuick: !quick))
    _ = try await rig.access.check(quick: false)
    #expect(rig.access.opensQuick() == quick)
  }

  // MARK: - Presses at once (R5)

  @Test func twoPressesAtOnceShareOneCheck() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined)
    rig.microphone.prompt = { try? await Task.sleep(for: .milliseconds(50)) }
    async let one = rig.access.check(quick: false)
    async let two = rig.access.check(quick: false)
    #expect(try await [one, two] == [nil, nil])
    #expect(try await press(rig) == Outcome(answer: nil, reads: 2, ai: Self.read + Self.read, asked: 1))
  }

  @Test func twoPressesRefusedAtOnceTellOneEvent() async throws {
    let rig = try await rig(.held, try Contract.allowance("free"))
    PlayedSubscriptionRoute.play(.held, try none(), on: rig.host)
    let one = Task { try await rig.access.check(quick: false) }
    let held = try await PlayedSubscriptionRoute.holding(on: rig.host)
    let two = Task { try await rig.access.check(quick: false) }
    for _ in 0..<400 where rig.access.running?.presses != 2 { try await Task.sleep(for: .milliseconds(5)) }
    held.answer(200, try Contract.subscription("never_subscribed_line_closed"))
    #expect(try await [one.value, two.value] == [.noWindmillOne, .noWindmillOne])
    #expect(PlayedSubscriptionRoute.requests(on: rig.host).count == 1 && rig.telemetry.all == [refused("noWindmillOne")])
  }

  // A cancelled press leaving a check that has already ended changes nothing for the one running now, as when its
  // cancellation lands after the check it waited on has given its answer.
  @Test func aPressLeavingACheckThatHasEndedChangesNothingForTheNext() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"))
    let pressed = Task { try await rig.access.check(quick: false) }
    let held = try await PlayedSubscriptionRoute.holding(on: rig.host)
    let running = try #require(rig.access.running)
    let ended = Task<TalkRefusal?, any Error> { nil }
    rig.access.leave(running.check - 1, cancelling: ended)
    #expect(rig.access.running?.check == running.check && rig.access.running?.presses == 1 && !ended.isCancelled)
    held.answer(200, try Contract.subscription("active"))
    #expect(try await pressed.value == nil)
  }

  @Test func aPressCancelledWhileAnotherWaitsLeavesTheCheckRunningForIt() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"))
    let one = Task { try await rig.access.check(quick: false) }
    let held = try await PlayedSubscriptionRoute.holding(on: rig.host)
    let two = Task { try await rig.access.check(quick: false) }
    for _ in 0..<400 where rig.access.running?.presses != 2 { try await Task.sleep(for: .milliseconds(5)) }
    one.cancel()
    for _ in 0..<400 where rig.access.running?.presses != 1 { try await Task.sleep(for: .milliseconds(5)) }
    held.answer(200, try Contract.subscription("active"))
    #expect(try await two.value == nil)
    await #expect(throws: CancellationError.self) { try await one.value }
    #expect(PlayedSubscriptionRoute.requests(on: rig.host).count == 1 && rig.door.paths == Self.read && rig.telemetry.all.isEmpty)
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
      let signOut = try await runtime.journalEngine.signOut()
      _ = try await signOut.finish(.keep)
      let identity = server.identity(email: "other-talk-access@example.com")
      _ = try await runtime.journalEngine.signIn(account: identity.account, token: identity.token)
      held.answer(200, try Contract.subscription("active"))
    }
    #expect(try await press(rig) == Outcome(answer: nil, reads: 2, ai: Self.read + Self.read, asked: 1))
    #expect(rig.door.cancels == 1)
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
      let signOut = try await runtime.journalEngine.signOut()
      _ = try await signOut.finish(.keep)
      let identity = server.identity(email: "other-talk-access@example.com")
      _ = try await runtime.journalEngine.signIn(account: identity.account, token: identity.token)
    }
    #expect(try await press(rig) == Outcome(answer: nil, reads: 2, ai: Self.read + Self.read,
                                            telemetry: [subscriptionFailed("http", status: 404)]))
  }

  // Row 1's other half: the app's own connection flag gone off by the time both reads have answered.
  @Test func theConnectionGoesDuringTheAiRead() async throws {
    let rig = try await rig(try active(), .offline)
    rig.door.arrived = { [network = rig.network, engine = rig.runtime.journalEngine, host = rig.host] request in
      guard request.path == "/v1/allowance" else { return }
      for _ in 0..<400 where PlayedSubscriptionRoute.requests(on: host).isEmpty { try await Task.sleep(for: .milliseconds(5)) }
      network.set(online: false)
      for _ in 0..<400 where engine.status.online { try await Task.sleep(for: .milliseconds(5)) }
    }
    #expect(try await press(rig) == Outcome(answer: .offline, telemetry: [refused("offline")]))
  }

  @Test func aSeatChangedDuringBothChecksIsBusy() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), permission: .undetermined)
    rig.door.arrived = { [client = rig.access.client] request in
      if request.path == "/v1/allowance" { client.seatWillChange() }
    }
    #expect(try await press(rig) == Outcome(answer: .busy, reads: 2, ai: Self.read + Self.read, telemetry: [refused("busy")]))
  }

  @Test func aSignOutDuringTheReadsIsSignedOut() async throws {
    let rig = try await rig(.held, try Contract.allowance("one_subscription"))
    rig.door.arrived = { [runtime = rig.runtime, host = rig.host] request in
      guard request.path == "/v1/allowance" else { return }
      let held = try await PlayedSubscriptionRoute.holding(on: host)
      let signOut = try await runtime.journalEngine.signOut()
      _ = try await signOut.finish(.keep)
      held.answer(200, try Contract.subscription("active"))
    }
    #expect(try await press(rig) == Outcome(answer: .signedOut, telemetry: [refused("signedOut")]))
  }

  @Test(arguments: ["signedOut", "offline"])
  func aPressCancelledBeforeItStartsTellsNothing(state: String) async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), signedIn: state != "signedOut")
    if state == "offline" { try await goOffline(rig) }
    let pressed = Task {
      withUnsafeCurrentTask { $0?.cancel() }
      return try await rig.access.check(quick: false)
    }
    await #expect(throws: CancellationError.self) { try await pressed.value }
    #expect(rig.telemetry.all.isEmpty && rig.door.requests.isEmpty && rig.access.running == nil)
  }

  @Test func aCancelledPressThrowsAndTellsNothing() async throws {
    let rig = try await rig(try active(), .held, wait: .seconds(30))
    let pressed = Task { try await rig.access.check(quick: false) }
    for _ in 0..<400 where rig.door.requests.count < 2 { try await Task.sleep(for: .milliseconds(5)) }
    pressed.cancel()
    await #expect(throws: CancellationError.self) { try await pressed.value }
    #expect(rig.telemetry.all.isEmpty && rig.microphone.asked == 0)
  }

  // MARK: - The factory, and a take refused as it opens

  @Test func theAppsTalkReadsTheShellsSessionAndConnection() async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), signedIn: false)
    let telemetry = TelemetryLog()
    let access = try TalkAccess.make(runtime: rig.runtime, telemetry: telemetry, standings: TalkStandingPreferences(UserDefaults(suiteName: UUID().uuidString)!),
                                     services: .answered(on: [.talk]), microphone: rig.microphone)
    #expect(try await access.check(quick: false) == .signedOut)
    try await signIn(rig, as: "talk-access@example.com")
    try await goOffline(rig)
    #expect(try await access.check(quick: false) == .offline)
    #expect(telemetry.all == [refused("signedOut"), refused("offline")])
    #expect(PlayedSubscriptionRoute.requests(on: rig.host).isEmpty && rig.microphone.asked == 0)
  }

  // R12: the AI transport decides which origins may be plain HTTP: the loopback addresses alone.
  @Test(arguments: [("https://talk-access.invalid", true), ("http://127.0.0.1:8089", true), ("http://[::1]:8089", true),
                    ("http://localhost:8089", false), ("http://192.168.1.5:8089", false)])
  func theFactoryAcceptsPlainHTTPOnLoopbackAlone(origin: String, builds: Bool) async throws {
    let rig = try await rig(try active(), try Contract.allowance("one_subscription"), server: origin)
    let built = (try? TalkAccess.make(runtime: rig.runtime, telemetry: TelemetryLog(), standings: TalkStandingPreferences(UserDefaults(suiteName: UUID().uuidString)!),
                                      services: .answered(on: [.talk]), microphone: rig.microphone)) != nil
    #expect(built == builds)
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
        for quick in [true, false] {
          talk.refused(refusal, phase: phase, code: nil, quick: quick)
          for code in TalkRefusal.codes { talk.refused(refusal, phase: phase, code: code, quick: quick) }
          talk.refused(refusal, phase: phase, code: "private-marker", quick: quick)
        }
      }
    }
    talk.failure(operation: "ai-call", kind: "wire")
    talk.failure(operation: "ai-pass", kind: "transport")
    talk.failure(operation: "ai-pass", kind: "refusal")
    for properties in [["route": "/v1/allowance", "code": "other"], ["route": "/v1/ai", "code": "pass_signature"]] {
      talk.failure("journal-talk-access", kind: "refusal", properties: properties)
    }
    talk.failure("journal-talk-access", kind: "transport", properties: ["route": "/v1/ai"])
    talk.failure("journal-talk-access", kind: "http", properties: ["route": "/v1/subscription", "status": "404"])
    talk.failure("journal-talk-access", kind: "decode", properties: ["route": "/v1/subscription"])
    let entries = log.all
    #expect(entries.count == refusals.count * 2 * 2 * (TalkRefusal.codes.count + 2) + 8)
    #expect(TelemetryLog.admitted(entries))
    #expect(!entries.contains { if case .event(_, let properties) = $0 { properties.values.contains("private-marker") } else { false } })
    #expect(talk.filed == ["ai-call": 1, "ai-pass": 2, "journal-talk-access": 5])
  }

  // R13: what the check holds describes itself with no account and no wire code.
  @Test func theChecksValuesDescribeThemselvesWithoutTheAccountOrACode() throws {
    let account = "account-private-marker"
    let allowance = TalkAccess.Allowance(try Contract.wire().member("liveFirstFailures").member("subject_exhausted").member("allowance"))
    let held = TalkAccess.Held(failed: AiFailure(source: .text, code: "private_marker_code"))
    var said: [String] = []
    for value in [TalkAccess.Session(account: account, paused: false) as Any, allowance, held] {
      var dumped = ""
      dump(value, to: &dumped)
      said += [String(describing: value), String(reflecting: value), dumped]
    }
    #expect(!said.contains { $0.contains(account) || $0.contains("private_marker_code") || $0.contains("subject_exhausted") })
  }
}

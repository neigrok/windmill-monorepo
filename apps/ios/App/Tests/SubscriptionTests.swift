import Foundation
import Testing
import Synchronization
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncCore
import SyncEngine
import SyncSchema
import SyncStore
import SyncTesting
import SyncAPI
@testable import Windmill

// `GET /v1/subscription` as a test plays it: one route for each test's own host, so tests run side by side. Each request
// takes the next of its replies, the last kept for every request after it. A held answer waits for the test to give it; a
// redirect sends the request on to another address.
nonisolated final class PlayedSubscriptionRoute: URLProtocol, @unchecked Sendable {
  enum Reply: Sendable { case http(Int, String), failure(URLError.Code), held, redirect(String) }
  struct Route: Sendable {
    var replies: [Reply]
    var requests: [URLRequest] = []
    var holding: PlayedSubscriptionRoute?
  }
  static let routes = Mutex<[String: Route]>([:])

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    let host = request.url?.host ?? ""
    let reply = Self.routes.withLock { routes -> Reply? in
      guard var route = routes[host], let reply = route.replies.first else { return nil }
      if route.replies.count > 1 { route.replies.removeFirst() }
      route.requests.append(request)
      if case .held = reply { route.holding = self }
      routes[host] = route
      return reply
    }
    switch reply {
    case .http(let status, let body)?: answer(status, body)
    case .failure(let code)?: client?.urlProtocol(self, didFailWithError: URLError(code, userInfo: [NSLocalizedDescriptionKey: "private-marker"]))
    case .redirect(let target)?:
      let moved = HTTPURLResponse(url: request.url!, statusCode: 302, httpVersion: nil, headerFields: ["Location": target])!
      client?.urlProtocol(self, wasRedirectedTo: URLRequest(url: URL(string: target)!), redirectResponse: moved)
      client?.urlProtocol(self, didReceive: moved, cacheStoragePolicy: .notAllowed)
      client?.urlProtocolDidFinishLoading(self)
    case .held?, nil: break
    }
  }

  override func stopLoading() {}

  func answer(_ status: Int, _ body: String) {
    client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                                       headerFields: ["Content-Type": "application/json", "Cache-Control": "no-store"])!,
                        cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: Data(body.utf8))
    client?.urlProtocolDidFinishLoading(self)
  }

  static func play(_ replies: Reply..., on host: String) { routes.withLock { $0[host] = Route(replies: replies) } }
  static func requests(on host: String) -> [URLRequest] { routes.withLock { $0[host]?.requests ?? [] } }

  // The request a held answer keeps, waited for within a bound.
  static func holding(on host: String) async throws -> PlayedSubscriptionRoute {
    for _ in 0..<400 {
      if let held = routes.withLock({ $0[host]?.holding }) { return held }
      try await Task.sleep(for: .milliseconds(5))
    }
    return try #require(routes.withLock { $0[host]?.holding })
  }
}

// Every event and report handed to the app's telemetry, its properties whole.
nonisolated final class TelemetryLog: EventTelemetry {
  enum Entry: Equatable, Sendable {
    case event(String, [String: String])
    case failure(String, kind: String, [String: String])
  }
  let entries = Mutex<[Entry]>([])

  var all: [Entry] { entries.withLock { $0 } }

  func event(_ name: String, properties: [String: String], durationMs: Int64?) { entries.withLock { $0.append(.event(name, properties)) } }
  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    entries.withLock { $0.append(.failure(operation, kind: kind, properties)) }
  }

  // Whether each entry leaves the app's privacy filter whole: an allowlisted event with every label kept, and a report
  // whose tags, its operation and kind among them, Sentry's scrub keeps and whose `client_error` keeps them too.
  static func admitted(_ entries: [Entry]) -> Bool {
    entries.allSatisfy { entry in
      switch entry {
      case .event(let name, let properties):
        return TelemetryPrivacy.events.contains(name) && TelemetryPrivacy.properties(properties) == properties.mapValues { .label($0) }
      case .failure(let operation, let kind, let properties):
        let tags = properties.merging(["operation": operation, "failure_kind": kind]) { _, set in set }
        return TelemetryPrivacy.events.contains("client_error") && TelemetryPrivacy.properties(tags) == tags.mapValues { .label($0) }
      }
    }
  }
}

extension Contract {
  // The subscription route's examples, each by its name.
  static func subscriptions() throws -> [(name: String, body: JSON)] {
    try json("subscriptions/subscription.json").member("examples").asArray().map {
      (try $0.member("name").asString(), try $0.member("body"))
    }
  }

  static func subscription(_ name: String) throws -> String {
    try #require(try subscriptions().first { $0.name == name }).body.jcsText
  }
}

@Suite(.timeLimit(.minutes(1))) @MainActor struct SubscriptionTests {
  struct Rig {
    let reader: SubscriptionREST
    let runtime: AppRuntime
    let server: JournalModelTransport
    let network: SwitchedConnectivity
    let telemetry: TelemetryLog
    let host: String
  }

  func rig(_ reply: PlayedSubscriptionRoute.Reply, signedIn: Bool = true, deadline: TimeInterval = 10) async throws -> Rig {
    let host = UUID().uuidString.lowercased() + ".invalid"
    let server = JournalModelTransport(), tokens = InMemoryTokenStore(), network = SwitchedConnectivity()
    let store = try Store.inMemory(registry: SyncSchema.registry, deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store,
                                transport: server, tokens: tokens, forkGuard: InMemoryForkGuardStore(), clock: .system,
                                random: SeededRandomSource(seed: 17), connectivity: network)
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-server", "https://" + host], bundle: .tests), engine: engine,
                             auth: NativeAuth(baseURL: nil, fake: server), runner: runner, revocations: InMemoryTokenStore())
    if signedIn {
      let identity = server.identity(email: "subscription-reader@example.com")
      _ = try await engine.signIn(account: identity.account, token: identity.token)
    }
    PlayedSubscriptionRoute.play(reply, on: host)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [PlayedSubscriptionRoute.self]
    let telemetry = TelemetryLog()
    let reader = SubscriptionREST(runtime: runtime, telemetry: telemetry, session: URLSession(configuration: configuration), deadline: deadline)
    return Rig(reader: reader, runtime: runtime, server: server, network: network, telemetry: telemetry, host: host)
  }

  func failure(of read: () async throws -> Subscription) async -> (any Error)? {
    do { _ = try await read(); return nil } catch { return error }
  }

  @Test func everyExampleOfTheContractReadsAsItsWindmillOne() async throws {
    let examples = try Contract.subscriptions()
    #expect(Set(try examples.map { try $0.body.member("windmillOne").asBool() }) == [true, false])
    for example in examples {
      let rig = try await rig(.http(200, example.body.jcsText))
      #expect(try await rig.reader.read() == Subscription(windmillOne: try example.body.member("windmillOne").asBool()), "\(example.name)")
      #expect(rig.telemetry.all.isEmpty)
    }
  }

  @Test func aReadIsOneAuthorizedGETOfTheRouteWithNoCookieAndNoCache() async throws {
    let rig = try await rig(.http(200, try Contract.subscription("active")))
    #expect(try await rig.reader.read() == Subscription(windmillOne: true))
    let requests = PlayedSubscriptionRoute.requests(on: rig.host)
    #expect(requests.map { $0.url?.absoluteString } == ["https://\(rig.host)/v1/subscription"])
    let request = try #require(requests.first)
    let account = try #require(try rig.runtime.account())
    let token = try #require(rig.runtime.replicas.primary.tokens.token(for: account))
    let bearer = request.value(forHTTPHeaderField: "Authorization") == "Bearer \(token.value)"
    #expect(bearer)
    #expect(request.httpMethod == "GET" && request.httpBody == nil)
    #expect(request.value(forHTTPHeaderField: "Accept") == "application/json")
    #expect(request.value(forHTTPHeaderField: "Cache-Control") == "no-store")
    #expect(request.value(forHTTPHeaderField: "Cookie") == nil && !request.httpShouldHandleCookies)
    #expect(request.cachePolicy == .reloadIgnoringLocalAndRemoteCacheData && request.timeoutInterval == 10)
    let configuration = rig.reader.session.configuration
    #expect(configuration.urlCache == nil && configuration.httpCookieStorage == nil && !configuration.httpShouldSetCookies)
    #expect(configuration.timeoutIntervalForRequest == 10 && configuration.timeoutIntervalForResource == 10 && !configuration.waitsForConnectivity)
  }

  @Test func aRefusedSessionIsSignedOutAndOnlyAMetric() async throws {
    let rig = try await rig(.http(401, #"{"error":"sign in first"}"#))
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .signedOut)
    #expect(rig.telemetry.all == [.event("api_request_failed", ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read",
                                                                 "failure_kind": "http", "status": "401"])])
    #expect(TelemetryLog.admitted(rig.telemetry.all))
  }

  // R11: an outage the backend reports itself, its 429 or 5xx, is a metric alone.
  @Test(arguments: [(429, #"{"error":"slow down"}"#), (500, "{}"), (502, "<html><body>Bad Gateway</body></html>"),
                    (503, #"{"error":"Your subscription can't be read right now.","code":"subscription_unavailable"}"#)])
  func aSubscriptionTheBackendCannotReadNowIsRefusedAndOnlyAMetric(status: Int, body: String) async throws {
    let rig = try await rig(.http(status, body))
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .refused(status: status))
    #expect(rig.telemetry.all == [.event("api_request_failed", ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read",
                                                                 "failure_kind": "http", "status": String(status)])])
  }

  @Test func aStatusNoOneExpectsIsRefusedAndReported() async throws {
    let rig = try await rig(.http(418, "{}"))
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .refused(status: 418))
    let properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": "http", "status": "418"]
    #expect(rig.telemetry.all == [.event("api_request_failed", properties), .failure("subscription_read", kind: "http", properties)])
    #expect(TelemetryLog.admitted(rig.telemetry.all))
  }

  // R8: a redirect is refused, so no answer from another origin is believed and nothing is sent there.
  @Test func aRedirectToAnotherOriginIsRefused() async throws {
    let rig = try await rig(.http(200, "{}"))
    let elsewhere = UUID().uuidString.lowercased() + ".invalid"
    PlayedSubscriptionRoute.play(.redirect("https://\(elsewhere)/v1/subscription"), on: rig.host)
    PlayedSubscriptionRoute.play(.http(200, try Contract.subscription("active")), on: elsewhere)
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .refused(status: 302))
    #expect(PlayedSubscriptionRoute.requests(on: elsewhere).isEmpty)
    let properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": "http", "status": "302"]
    #expect(rig.telemetry.all == [.event("api_request_failed", properties), .failure("subscription_read", kind: "http", properties)])
  }

  @Test(arguments: [#"{"windmillOne":"yes"}"#, #"{"plan":"windmill_one"}"#, "private-marker", ""])
  func anAnswerThatIsNotASubscriptionIsUnreadableAndReported(body: String) async throws {
    let rig = try await rig(.http(200, body))
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .unreadable)
    let properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": "decode", "status": "200"]
    #expect(rig.telemetry.all == [.event("api_request_failed", properties), .failure("subscription_read", kind: "decode", properties)])
    #expect(TelemetryLog.admitted(rig.telemetry.all))
  }

  @Test func withNoConnectionNoRequestIsMadeAndTheMetricSaysOffline() async throws {
    let rig = try await rig(.http(200, try Contract.subscription("active")))
    rig.network.set(online: false)
    for _ in 0..<200 where rig.runtime.replicas.primary.status.online { try await Task.sleep(for: .milliseconds(5)) }
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .offline)
    #expect(PlayedSubscriptionRoute.requests(on: rig.host).isEmpty)
    #expect(rig.telemetry.all == [.event("api_request_failed", ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read",
                                                                 "failure_kind": "offline"])])
  }

  @Test func aRequestThatMeetsNoConnectionIsOffline() async throws {
    let rig = try await rig(.failure(.networkConnectionLost))
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .offline)
    #expect(rig.telemetry.all == [.event("api_request_failed", ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read",
                                                                 "failure_kind": "offline"])])
  }

  @Test func anAnswerPastTheDeadlineTimesOut() async throws {
    let rig = try await rig(.held, deadline: 0.2)
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .timedOut)
    let properties = ["method": "GET", "route": "/v1/subscription", "operation": "subscription_read", "failure_kind": "timeout"]
    #expect(rig.telemetry.all == [.event("api_request_failed", properties), .failure("subscription_read", kind: "timeout", properties)])
  }

  @Test func signedOutOrPausedNoRequestIsMade() async throws {
    let rig = try await rig(.http(200, try Contract.subscription("active")), signedIn: false)
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .signedOut)
    let identity = rig.server.identity(email: "subscription-reader@example.com")
    _ = try await rig.runtime.replicas.signIn(account: identity.account, token: identity.token)
    try rig.server.revoke(identity.token)
    await rig.runtime.replicas.start()
    for _ in 0..<200 where !rig.runtime.replicas.primary.status.authPaused { try await Task.sleep(for: .milliseconds(5)) }
    #expect(rig.runtime.replicas.primary.status.authPaused)
    #expect(await failure { try await rig.reader.read() } as? SubscriptionFailure == .signedOut)
    #expect(PlayedSubscriptionRoute.requests(on: rig.host).isEmpty)
    #expect(rig.telemetry.all.isEmpty)
  }

  @Test(arguments: ["account", "token", "paused"])
  func anAnswerAfterTheAccountOrItsSessionChangedIsStaleAndQuiet(change: String) async throws {
    let rig = try await rig(.held)
    let read = Task { try await rig.reader.read() }
    let held = try await PlayedSubscriptionRoute.holding(on: rig.host)
    let account = try #require(try rig.runtime.account())
    switch change {
    case "account":
      let signOut = try await rig.runtime.replicas.signOut()
      _ = try await signOut.finish(.keep)
      let identity = rig.server.identity(email: "other-subscription-reader@example.com")
      _ = try await rig.runtime.replicas.signIn(account: identity.account, token: identity.token)
    case "token": try rig.runtime.replicas.primary.tokens.save(SessionToken("replacement-token"), for: account)
    default:
      try rig.server.revoke(try #require(rig.runtime.replicas.primary.tokens.token(for: account)))
      await rig.runtime.replicas.start()
      for _ in 0..<200 where !rig.runtime.replicas.primary.status.authPaused { try await Task.sleep(for: .milliseconds(5)) }
      #expect(rig.runtime.replicas.primary.status.authPaused)
    }
    held.answer(200, try Contract.subscription("active"))
    #expect(await failure { try await read.value } as? SubscriptionFailure == .stale)
    #expect(rig.telemetry.all.isEmpty)
  }

  @Test func aCancelledReadThrowsCancellationAndTellsNothing() async throws {
    let rig = try await rig(.held)
    let read = Task { try await rig.reader.read() }
    _ = try await PlayedSubscriptionRoute.holding(on: rig.host)
    read.cancel()
    #expect(await failure { try await read.value } is CancellationError)
    #expect(rig.telemetry.all.isEmpty)
  }
}

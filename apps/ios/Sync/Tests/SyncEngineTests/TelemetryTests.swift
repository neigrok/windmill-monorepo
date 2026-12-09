import Foundation
import GRDB
import SyncAPI
import SyncCore
@testable import SyncEngine
import SyncReplica
import SyncSchema
@testable import SyncTesting
@testable import SyncStore
import Synchronization
import Testing

struct TelemetryTests {
  struct Recorded: Sendable, Equatable {
    let name: String
    let kind: String?
    let properties: [String: String]
    let durationMs: Int64?
  }

  final class Recorder: Telemetry {
    let records = Mutex<[Recorded]>([])
    var events: [Recorded] { records.withLock { $0.filter { $0.kind == nil } } }
    var failures: [Recorded] { records.withLock { $0.filter { $0.kind != nil } } }
    // Every record in order, without the durations a real clock measured.
    var undated: [Recorded] {
      records.withLock { $0.map { Recorded(name: $0.name, kind: $0.kind, properties: $0.properties, durationMs: nil) } }
    }
    func event(_ name: String, properties: [String: String], durationMs: Int64?) {
      records.withLock { $0.append(Recorded(name: name, kind: nil, properties: properties, durationMs: durationMs)) }
    }
    func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
      records.withLock { $0.append(Recorded(name: operation, kind: kind, properties: properties, durationMs: durationMs)) }
    }
  }

  final class BlockedSink: Telemetry {
    let recorder = Recorder()
    let entered = DispatchSemaphore(value: 0)
    let release = DispatchSemaphore(value: 0)
    let first = Mutex(true)
    let afterRelease: @Sendable () -> Void

    init(afterRelease: @escaping @Sendable () -> Void = {}) { self.afterRelease = afterRelease }

    func event(_ name: String, properties: [String: String], durationMs: Int64?) {
      block()
      recorder.event(name, properties: properties, durationMs: durationMs)
    }

    func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
      block()
      recorder.failure(operation, kind: kind, properties: properties, durationMs: durationMs)
    }

    func block() {
      guard first.withLock({ first in defer { first = false }; return first }) else { return }
      entered.signal()
      release.wait()
      afterRelease()
    }
  }

  // Tests join the worker only after engine operations have returned, outside its writer and publisher locks.
  func drain(_ telemetry: any Telemetry) async {
    guard let telemetry = telemetry as? BoundedTelemetry else { return }
    await withCheckedContinuation { continuation in
      telemetry.worker.async { continuation.resume() }
    }
  }

  func wait(_ signal: DispatchSemaphore, seconds: Int) async -> Bool {
    await withCheckedContinuation { continuation in
      DispatchQueue(label: "windmill.test.telemetry-wait").async {
        continuation.resume(returning: signal.wait(timeout: .now() + .seconds(seconds)) == .success)
      }
    }
  }

  // A record the store's open could not decode is left as it stands; the engine reports how many, and nothing of it.
  @Test func aRecordTheStoreCouldNotReadAtOpenIsReportedByCountAlone() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let path = directory.appendingPathComponent("sync.sqlite").path
    do {
      let rig = try Rig(account: "A", path: path)
      try rig.store.writer.write { try $0.execute(sql: "INSERT INTO journal_act (act_id, replica, act) VALUES ('broken', 1, X'7B')") }
    }
    let recorder = Recorder()
    _ = try Rig(path: path, telemetry: recorder)
    #expect(recorder.undated.filter { $0.name == "storage_read" } == [Recorded(name: "storage_read", kind: "decode", properties: ["reads_failed": "1"], durationMs: nil)])
  }

  @Test func aBlockedSinkDoesNotDelayWritersOrSubscriptionsOrInflateWriterMeasurements() async throws {
    let clock = Mutex<SimClock?>(nil)
    let sink = BlockedSink { clock.withLock { $0 }?.advance(ms: 10_000) }
    defer { sink.release.signal() }
    let rig = try Rig(telemetry: sink)
    clock.withLock { $0 = rig.clock }
    let writeFinished = DispatchSemaphore(value: 0)
    let written = Mutex<Result<Duration, any Error>?>(nil)
    DispatchQueue.global(qos: .userInitiated).async {
      defer { writeFinished.signal() }
      let result = Result {
        try rig.engine.core.timedWrite { _, _ in
          rig.clock.advance(ms: 6)
          return Written(value: (), events: [.pushMalformed], change: StoreChange())
        }.held
      }
      written.withLock { $0 = result }
    }
    #expect(await wait(sink.entered, seconds: 5))
    let writeCompleted = await wait(writeFinished, seconds: 2)
    #expect(writeCompleted)

    let operationsFinished = DispatchSemaphore(value: 0)
    let operations = Mutex<Result<SubscribeOutcome, any Error>?>(nil)
    DispatchQueue.global(qos: .userInitiated).async {
      defer { operationsFinished.signal() }
      let result = Result {
        let stream = rig.engine.events()
        let subscribed = try rig.engine.subscribe(.tree("b_00000001"))
        try rig.commit(Gesture(changes: [Rig.card("card0001", "private")], gestureId: "g1"))
        withExtendedLifetime(stream) {}
        return subscribed
      }
      operations.withLock { $0 = result }
    }
    let operationsCompleted = await wait(operationsFinished, seconds: 2)
    #expect(operationsCompleted)
    sink.release.signal()
    if !writeCompleted { #expect(await wait(writeFinished, seconds: 5)) }
    if !operationsCompleted { #expect(await wait(operationsFinished, seconds: 5)) }
    let measured = try #require(written.withLock { $0 }).get()
    let subscribed = try #require(operations.withLock { $0 }).get()
    #expect(subscribed == .subscribed)
    #expect(measured == .milliseconds(6))
    rig.engine.core.slices.withLock { $0.record(.chunk(Rig.scope), took: 64, held: measured) }
    #expect(rig.engine.slices.size(.chunk(Rig.scope)) == 128)
    await drain(rig.engine.core.telemetry)
    #expect(sink.recorder.failures == [Recorded(name: "sync_admission", kind: "malformed", properties: [:], durationMs: nil)])
  }

  @Test func aBlockedSinkKeepsOnlyTheBoundedFIFOAndDropsOverflowWithoutReportingIt() async {
    let sink = BlockedSink()
    defer { sink.release.signal() }
    let telemetry = BoundedTelemetry(sink)
    telemetry.failure("sync_admission", kind: "malformed")
    #expect(await wait(sink.entered, seconds: 5))
    for index in 0..<(BoundedTelemetry.capacity + 1_024) {
      telemetry.event("sync_pull_outcome", properties: ["outcome": "ok"], durationMs: Int64(index))
    }
    #expect(telemetry.state.withLock { $0.pending.count } == 128)
    sink.release.signal()
    await drain(telemetry)
    #expect(sink.recorder.failures == [Recorded(name: "sync_admission", kind: "malformed", properties: [:], durationMs: nil)])
    #expect(sink.recorder.events == (0..<128).map {
      Recorded(name: "sync_pull_outcome", kind: nil, properties: ["outcome": "ok"], durationMs: Int64($0))
    })
  }

  final class FailedRequest: URLProtocol, @unchecked Sendable {
    static let codes = Mutex<[String: URLError.Code]>([:])
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
      let code = Self.codes.withLock { $0[request.url!.host!]! }
      client?.urlProtocol(self, didFailWithError: URLError(code))
    }
    override func stopLoading() {}
    static func transport(_ code: URLError.Code, telemetry: any Telemetry) -> HTTPTransport {
      let host = "telemetry-url-error-\(abs(code.rawValue)).test"
      codes.withLock { $0[host] = code }
      let configuration = URLSessionConfiguration.ephemeral
      configuration.protocolClasses = [FailedRequest.self]
      return HTTPTransport(baseURL: URL(string: "https://\(host)/")!, schema: 3, configuration: configuration, telemetry: telemetry)
    }
  }

  @Test func expectedHTTPFailuresAreMetricsWithoutIssuesOrSensitiveData() async throws {
    let recorder = Recorder()
    #expect(ExpectedStatuses.all == [400, 401, 403, 404, 409, 410, 422, 426, 429])
    for status in ExpectedStatuses.all.sorted() {
      let transport = TransportTests.Stub.transport("telemetry-status-\(status).test", telemetry: recorder) { _, _ in
        (status, #"{"error":"private journal and bearer token","email":"person@example.test"}"#)
      }
      _ = await transport.hello(token: SessionToken("secret-session"))
    }
    #expect(recorder.failures.isEmpty)
    #expect(recorder.events.count == ExpectedStatuses.all.count)
    for event in recorder.events {
      #expect(event.name == "api_request_failed")
      #expect(event.properties["operation"] == "sync_hello")
      #expect(event.properties["method"] == "GET")
      #expect(event.properties["route"] == "/v1/sync")
      #expect(event.properties["failure_kind"] == "http")
      #expect(Set(event.properties.keys) == ["operation", "method", "route", "failure_kind", "status"])
      #expect(try #require(event.durationMs) >= 0)
    }
  }

  // §9.6: the server's own 503 — `unavailable` in the sync envelope — is a transient the engine backs off from, so it is
  // a metric on every sync route and never an Issue.
  @Test func theServersUnavailableIsAMetricWithoutAnIssueOnEverySyncRoute() async throws {
    let recorder = Recorder()
    let transport = TransportTests.Stub.transport("telemetry-unavailable.test", telemetry: recorder) { _, _ in
      (503, #"{"serverTime":2001,"epoch":"ep-1","error":"unavailable","retryAfterMs":1000}"#)
    }
    _ = await transport.hello(token: SessionToken("secret-session"))
    _ = await transport.push(TransportTests.request, token: SessionToken("secret-session"))
    _ = await transport.pull(PullRequest(scopes: [PullRequest.Pulled(scope: .product("probe"), cursor: nil)]),
                             token: SessionToken("secret-session"))
    func metric(_ operation: String, _ method: String) -> Recorded {
      Recorded(name: "api_request_failed", kind: nil,
               properties: ["operation": operation, "method": method, "route": "/v1/sync", "failure_kind": "http", "status": "503"],
               durationMs: nil)
    }
    #expect(recorder.undated == [metric("sync_hello", "GET"), metric("sync_push", "POST"), metric("sync_pull", "POST")])
  }

  // §9.6: a 503 without the server's envelope — an edge with no upstream, a maintenance page, an envelope missing its
  // epoch — is an outage the server may never see, so it files its once-per-outage Issue.
  @Test(arguments: ["", "<html>maintenance</html>", #"{"error":"unavailable","serverTime":2001}"#])
  func aForeign503IsAnOutageThatFilesOneIssue(_ body: String) async throws {
    let recorder = Recorder()
    let transport = TransportTests.Stub.transport("telemetry-foreign-\(body.count).test", telemetry: recorder) { _, _ in (503, body) }
    for _ in 0..<2 {
      _ = await transport.pull(PullRequest(scopes: [PullRequest.Pulled(scope: .product("probe"), cursor: nil)]),
                               token: SessionToken("secret-session"))
    }
    let pull = ["operation": "sync_pull", "method": "POST", "route": "/v1/sync", "failure_kind": "http", "status": "503"]
    #expect(recorder.undated == [
      Recorded(name: "api_request_failed", kind: nil, properties: pull, durationMs: nil),
      Recorded(name: "sync_pull", kind: "http", properties: pull, durationMs: nil),
      Recorded(name: "api_request_failed", kind: nil, properties: pull, durationMs: nil),
    ])
  }

  // §7.4 halves a push the server finds too large, or refuses its one intent too-large, so a push's 413 is a metric. No
  // other request answers 413 on purpose: a pull's is an Issue.
  @Test func onlyAPushesTooLargeIsExpected() async throws {
    let recorder = Recorder()
    let transport = TransportTests.Stub.transport("telemetry-too-large.test", telemetry: recorder) { _, _ in
      (413, #"{"error":"request-too-large"}"#)
    }
    _ = await transport.push(TransportTests.request, token: SessionToken("secret-session"))
    _ = await transport.pull(PullRequest(scopes: [PullRequest.Pulled(scope: .product("probe"), cursor: nil)]),
                             token: SessionToken("secret-session"))
    let push = ["operation": "sync_push", "method": "POST", "route": "/v1/sync", "failure_kind": "http", "status": "413"]
    let pull = ["operation": "sync_pull", "method": "POST", "route": "/v1/sync", "failure_kind": "http", "status": "413"]
    #expect(recorder.undated == [
      Recorded(name: "api_request_failed", kind: nil, properties: push, durationMs: nil),
      Recorded(name: "api_request_failed", kind: nil, properties: pull, durationMs: nil),
      Recorded(name: "sync_pull", kind: "http", properties: pull, durationMs: nil),
    ])
  }

  // Each failed attempt is a metric, and an outage files one Issue: a failure like its operation's last files none until
  // the operation succeeds or fails another way, offline included. Each operation keeps its own.
  @Test func anOutageFilesOneIssueUntilItsOperationSucceedsOrFailsAnotherWay() async throws {
    let recorder = Recorder()
    let pushes: Mutex<[Int?]> = Mutex([500, 500, 500, 200, 500, 502, 500, nil, 500, 500])
    let transport = TransportTests.Stub.transport("telemetry-outage.test", telemetry: recorder) { request, _ in
      guard request.url?.path == "/v1/sync/push" else { return (500, "") }
      guard let status = pushes.withLock({ $0.removeFirst() }) else { return nil }
      guard status == 200 else { return (status, #"{"error":"internal"}"#) }
      return (200, #"{"serverTime": 1000, "epoch": "ep-1", "as": "A", "lastN": 5, "results": [{"n": 5, "s": "ok", "seq": 12, "write": []}]}"#)
    }
    for _ in 0..<10 { _ = await transport.push(TransportTests.request, token: SessionToken("secret-session")) }
    for _ in 0..<2 {
      _ = await transport.pull(PullRequest(scopes: [PullRequest.Pulled(scope: .product("probe"), cursor: nil)]),
                               token: SessionToken("secret-session"))
    }
    func push(_ status: Int) -> [String: String] {
      ["operation": "sync_push", "method": "POST", "route": "/v1/sync", "failure_kind": "http", "status": String(status)]
    }
    let offline = ["operation": "sync_push", "method": "POST", "route": "/v1/sync", "failure_kind": "offline"]
    let pull = ["operation": "sync_pull", "method": "POST", "route": "/v1/sync", "failure_kind": "http", "status": "500"]
    func metric(_ properties: [String: String]) -> Recorded {
      Recorded(name: "api_request_failed", kind: nil, properties: properties, durationMs: nil)
    }
    func issue(_ properties: [String: String]) -> Recorded {
      Recorded(name: properties["operation"]!, kind: properties["failure_kind"]!, properties: properties, durationMs: nil)
    }
    #expect(recorder.undated == [
      metric(push(500)), issue(push(500)), metric(push(500)), metric(push(500)),
      metric(push(500)), issue(push(500)),
      metric(push(502)), issue(push(502)),
      metric(push(500)), issue(push(500)),
      metric(offline),
      metric(push(500)), issue(push(500)), metric(push(500)),
      metric(pull), issue(pull), metric(pull),
    ])
  }

  // A socket the server or the network drops fails with its POSIX error, not a URLError, and is offline as one is; any
  // other socket error is a transport fault.
  @Test func aDroppedSocketsPOSIXErrorIsOffline() {
    #expect(TransportDiagnostics.kind(POSIXError(.ENOTCONN)) == "offline")
    #expect(TransportDiagnostics.kind(POSIXError(.ECONNRESET)) == "offline")
    #expect(TransportDiagnostics.kind(NSError(domain: NSPOSIXErrorDomain, code: Int(POSIXErrorCode.ENOTCONN.rawValue))) == "offline")
    #expect(TransportDiagnostics.kind(POSIXError(.ETIMEDOUT)) == "timeout")
    #expect(TransportDiagnostics.kind(POSIXError(.EMSGSIZE)) == "transport")
  }

  @Test func serverAndMalformedSuccessfulResponsesReportOnlyBoundedDiagnostics() async throws {
    let recorder = Recorder()
    let server = TransportTests.Stub.transport("telemetry-server.test", telemetry: recorder) { _, _ in (500, "secret response body") }
    let malformed = TransportTests.Stub.transport("telemetry-decode.test", telemetry: recorder) { _, _ in (200, "private journal") }
    _ = await server.hello(token: nil)
    _ = await malformed.hello(token: nil)
    #expect(recorder.events.count == 2)
    #expect(recorder.failures.map(\.kind) == ["http", "decode"])
    #expect(recorder.failures.map(\.name) == ["sync_hello", "sync_hello"])
    #expect(recorder.failures.map(\.properties) == recorder.events.map(\.properties))
    #expect(!String(describing: recorder.failures).contains("private journal"))
    #expect(!String(describing: recorder.failures).contains("secret response body"))
  }

  @Test(arguments: [URLError.Code.notConnectedToInternet, .networkConnectionLost])
  func offlineRequestsAreMetricsWithoutIssues(_ code: URLError.Code) async throws {
    let recorder = Recorder()
    let transport = FailedRequest.transport(code, telemetry: recorder)
    _ = await transport.hello(token: nil)
    #expect(recorder.events.count == 1)
    #expect(recorder.events.first?.properties["failure_kind"] == "offline")
    #expect(recorder.failures.isEmpty)
  }

  @Test(.timeLimit(.minutes(1)), arguments: [nil, "A"] as [String?])
  func aSilentStartupHelloHasADeadlineWhileLocalChangesAndForegroundRemainAvailable(_ account: String?) async throws {
    let recorder = Recorder(), rig = try Rig(account: account, telemetry: recorder)
    rig.transport.willNotAnswerHello()
    let starting = Task { await rig.engine.start() }
    await rig.clock.asleep(until: Constants.requestTimeoutMs)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Private")], gestureId: "g1"))
    try rig.engine.leave()
    rig.engine.foreground()
    #expect(try rig.engine.read(Rig.scope) { try $0.drawn("card").map(\.id) } == ["card0001"])
    rig.clock.advance(ms: Constants.requestTimeoutMs)
    await starting.value
    await drain(rig.engine.core.telemetry)
    #expect(try rig.meta().account == account)
    #expect(try !rig.meta().authPaused)
    #expect(try rig.outbox() == ["g1/0 ready"])
    let properties = [
      "operation": "sync_hello", "method": "GET", "route": "/v1/sync", "failure_kind": "timeout",
    ]
    #expect(recorder.events == [Recorded(name: "api_request_failed", kind: nil, properties: properties,
                                       durationMs: Constants.requestTimeoutMs)])
    #expect(recorder.failures == [Recorded(name: "sync_hello", kind: "timeout", properties: properties,
                                         durationMs: Constants.requestTimeoutMs)])
  }

  @Test func timeoutAndTLSAreReportableWhileCancellationIsQuiet() async throws {
    let recorder = Recorder()
    for code in [URLError.Code.timedOut, .secureConnectionFailed, .cancelled] {
      _ = await FailedRequest.transport(code, telemetry: recorder).hello(token: SessionToken("secret-session"))
    }
    #expect(recorder.events.map { $0.properties["failure_kind"] } == ["timeout", "tls"])
    #expect(recorder.failures.map(\.kind) == ["timeout", "tls"])
    #expect(recorder.failures.allSatisfy { $0.durationMs != nil })
  }

  // §7.1: a write planned under a seat that no longer stands is a refused, not-writable commit, never a failure.
  @Test(.timeLimit(.minutes(1))) func aWritePlannedUnderAnotherSeatReportsARefusalAndNoFailure() async throws {
    let recorder = Recorder()
    let rig = try Rig(telemetry: recorder)
    let planned = rig.engine.activeBinding()
    #expect(try await rig.signIn("A", holds: ["probe": false]).isComplete)
    #expect(throws: ReplicaChanged()) { try rig.engine.commit(Rig.scope, planned: planned) { _ in (nil as Gesture?, ()) } }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.events.filter { $0.name == "sync_commit" }
      == [Recorded(name: "sync_commit", kind: nil, properties: ["outcome": "refused", "code": "not-writable"], durationMs: nil)])
    #expect(recorder.failures.isEmpty)
  }

  @Test(.timeLimit(.minutes(1))) func engineAndTransportOwnOnlyOneReportWhenTheRequestDeadlineWins() async throws {
    let recorder = Recorder()
    let rig = try Rig(telemetry: recorder)
    rig.transport.willNotAnswerPush()
    async let exchanging = rig.engine.core.answered(operation: "sync_push") {
      let reply = await rig.transport.push(TransportTests.request, token: SessionToken("private-session"))
      // A late transport callback after the engine cancels it must not create a second metric or Issue.
      TransportDiagnostics(recorder).report(operation: "sync_push", method: "POST", kind: "transport", durationMs: 60_000)
      return reply
    }
    await rig.clock.asleep(until: Constants.requestTimeoutMs)
    rig.clock.advance(ms: Constants.requestTimeoutMs)
    let exchange = await exchanging
    await drain(rig.engine.core.telemetry)
    #expect(exchange.failureKind == "timeout")
    #expect(recorder.events.count == 1)
    #expect(recorder.failures.count == 1)
    #expect(recorder.failures.first?.kind == "timeout")
    #expect(recorder.failures.first?.durationMs == Constants.requestTimeoutMs)
  }

  // The engine's deadline files once per outage as the wire does: a second deadline in a row is a metric alone, and one
  // after a request the server answered files again.
  @Test(.timeLimit(.minutes(1))) func repeatedDeadlinesFileOneIssueUntilARequestSucceeds() async throws {
    let recorder = Recorder()
    let rig = try Rig(telemetry: recorder)
    for answered in [false, false, true, false] {
      if answered {
        rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 2)]))
      } else {
        rig.transport.willNotAnswerPush()
      }
      let deadline = rig.clock.reading().mono + Constants.requestTimeoutMs
      async let exchanging = rig.engine.core.answered(operation: "sync_push") {
        await rig.transport.push(TransportTests.request, token: SessionToken("private-session"))
      }
      if !answered {
        await rig.clock.asleep(until: deadline)
        rig.clock.advance(ms: Constants.requestTimeoutMs)
      }
      _ = await exchanging
    }
    await drain(rig.engine.core.telemetry)
    let properties = ["operation": "sync_push", "method": "POST", "route": "/v1/sync", "failure_kind": "timeout"]
    let metric = Recorded(name: "api_request_failed", kind: nil, properties: properties, durationMs: Constants.requestTimeoutMs)
    let issue = Recorded(name: "sync_push", kind: "timeout", properties: properties, durationMs: Constants.requestTimeoutMs)
    #expect(recorder.records.withLock { $0 } == [metric, issue, metric, metric, issue])
  }

  // The heartbeat too: pongs missed on socket after socket file one Issue, and a miss after a pong files again.
  @Test func missedPongsFileOneIssueUntilAPongIsHeard() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    for pongs in [false, false, true] {
      let socket = FakeLiveConnection()
      rig.transport.willOpenLive(socket)
      #expect(await rig.engine.live.step() == .open(ms: 25_000))
      rig.clock.advance(ms: 25_000)
      #expect(await rig.engine.live.step() == .open(ms: 10_000))
      if pongs {
        socket.deliver(.pong)
        #expect(await rig.engine.live.receiveNext())
        rig.clock.advance(ms: 25_000)
        #expect(await rig.engine.live.step() == .open(ms: 10_000))
      }
      rig.clock.advance(ms: 10_000)
      guard case .backoff(let ms) = await rig.engine.live.step() else { throw RigError("a missed pong kept the socket") }
      rig.clock.advance(ms: ms)
    }
    await drain(rig.engine.core.telemetry)
    let properties = ["operation": "sync_live", "method": "GET", "route": "/v1/sync", "failure_kind": "timeout"]
    let metric = Recorded(name: "api_request_failed", kind: nil, properties: properties, durationMs: Constants.livePongMs)
    let issue = Recorded(name: "sync_live", kind: "timeout", properties: properties, durationMs: Constants.livePongMs)
    #expect(recorder.records.withLock { $0 } == [metric, issue, metric, metric, issue])
  }

  @Test(.timeLimit(.minutes(1)), arguments: [false, true])
  func aRequestDeadlineReturnsEvenWhenTheTransportIgnoresCancellation(_ cancelled: Bool) throws {
    let recorder = Recorder(), gate = Gate(), finished = DispatchSemaphore(value: 0)
    let rig = try Rig(telemetry: recorder)
    CallerThread.run {
      let exchanging = SyncEngine.task {
        let exchange = await rig.engine.core.answered(operation: "sync_push") {
          await gate.pass()
          if !Task.isCancelled {
            TransportDiagnostics(recorder).report(operation: "sync_push", method: "POST", kind: "transport", durationMs: 60_000)
          }
          return Reply<PushResponse>.unreachable
        }
        finished.signal()
        return exchange
      }
      await gate.arrival()
      await rig.clock.asleep(until: Constants.requestTimeoutMs)
      if cancelled { exchanging.cancel() }
      rig.clock.advance(ms: Constants.requestTimeoutMs)
      #expect(await TelemetryTests().wait(finished, seconds: 2))
      gate.open()
      let exchange = await exchanging.value
      await TelemetryTests().drain(rig.engine.core.telemetry)
      #expect(exchange.failureKind == (cancelled ? nil : "timeout"))
      #expect(recorder.events.count == (cancelled ? 0 : 1))
      #expect(recorder.failures.count == (cancelled ? 0 : 1))
      if !cancelled {
        #expect(recorder.events.first?.properties == ["operation": "sync_push", "method": "POST", "route": "/v1/sync", "failure_kind": "timeout"])
      }
    }
  }

  @Test func syncPullAndPushOutcomesCarryDurationAndNoRecordContent() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    let card = try Rig.cardRow("card0001", "private", seq: 1)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([card], seq: 1)]))
    _ = await rig.engine.puller.step()
    try rig.commit(Gesture(changes: [Rig.card("card0002", "secret")], gestureId: "private-id"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.admitted(1, seq: 2)]))
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    #expect(recorder.events.map(\.name) == ["sync_pull_outcome", "sync_push_outcome"])
    #expect(recorder.events.allSatisfy { $0.properties == ["outcome": "ok"] && $0.durationMs == 0 })
    #expect(recorder.failures.isEmpty)
  }

  @Test func digestMismatchReportsScopeKindWithoutDigestOrRecordIdentifiers() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    let card = try Rig.cardRow("card0001", "private", seq: 1)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([card], seq: 1, digestOf: [])]))
    _ = await rig.engine.puller.step()
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "sync_digest", kind: "digest_mismatch", properties: ["scope_kind": "product"], durationMs: nil)])
  }

  @Test func aSuccessfulPullWhoseStoreTransactionFailsHasAFailedSyncOutcome() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", crashPoints: CrashPoints { point in
      if point == .beforeCommit(.pullPage) { throw StoreError.corrupt("private stored value") }
    }, telemetry: recorder)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: 1)]))
    _ = await rig.engine.puller.step()
    await drain(rig.engine.core.telemetry)
    #expect(recorder.events == [Recorded(name: "sync_pull_outcome", kind: nil,
                                        properties: ["outcome": "failed", "failure_kind": "storage"], durationMs: 0)])
    #expect(recorder.failures == [Recorded(name: "sync_pull", kind: "storage", properties: ["pull_step": "page_chunk"], durationMs: nil)])
  }

  @Test func unexpectedAdmissionReportsWithoutRefusalDetails() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "private")], gestureId: "secret-id"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.refused(1, "internal")]))
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "sync_admission", kind: "unexpected_admission", properties: [:], durationMs: nil)])
  }

  // engine.md §7.7 step 3: an orphan whose origin notice the replica holds in no form ends in a notice of its own, and the
  // engine reports it once, with no content: no notice an orphan names is ever deleted.
  @Test func anOrphanWhoseOriginNoticeIsGoneReportsOnceAndKeepsItsWorkInANoticeOfItsOwn() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "private")], gestureId: "secret-id"))
    let replica = try rig.active()
    var orphan = try #require(replica.outbox.first)
    orphan.orphanOf = "gone/0"
    _ = try rig.store.write(.commit) { _ in Planned((), ReplicaBatch(writes: [.replica(replica.meta.replica, .putEntry(orphan))])) }
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.refused(1, "invalid")]))
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "sync_refusal", kind: "orphan_origin_gone", properties: [:], durationMs: nil)])
    #expect(try rig.store.read { try $0.replica($0.activeReplica(), notices: true)!.notices.map(\.id) } == ["notice:\(orphan.localId)"])
  }

  @Test func malformedRecoveryEnvelopeReportsDecodeFailureWithoutItsContent() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "private")], gestureId: "secret-id"))
    rig.transport.willAnswerPush(409, ["error": "gap", "serverTime": JSON(Rig.startMs), "epoch": ["private"], "as": "A"])
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    #expect(recorder.events == [Recorded(name: "sync_push_outcome", kind: nil,
      properties: ["outcome": "failed", "failure_kind": "decode"], durationMs: 0)])
    #expect(recorder.failures == [Recorded(name: "sync_push", kind: "decode", properties: [:], durationMs: nil)])
  }

  // §7.4: a scoped receipt that does not decode still acknowledges its entry, with no receipt, so its projections end at
  // once and the pull brings the rows; it reports as a malformed admission carrying none of its ids.
  @Test func aMalformedScopedReceiptAcknowledgesItsEntryAndReportsMalformed() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    try rig.commit(Gesture(changes: [], command: Command(name: "probe.capture", args: [:]), gestureId: "secret-id"))
    let receipt: JSON = ["windmillKit": ["v": 1, "effects": [["scope": "self/probe", "beforeSeq": 1, "seq": 1, "rows": [], "private": "x"]]]]
    let result: JSON = ["n": 1, "s": "ok", "seq": 1, "write": [], "detail": receipt]
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [result]))
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    let outcome = Recorded(name: "sync_push_outcome", kind: nil, properties: ["outcome": "ok"], durationMs: 0)
    let failure = Recorded(name: "sync_admission", kind: "malformed", properties: [:], durationMs: nil)
    #expect(try rig.outbox() == [])
    #expect(recorder.events == [outcome])
    #expect(recorder.failures == [failure])
  }

  // §7.3 Undo of an act: a request reports its outcome, one still waiting at engine start its count and the oldest one's
  // age, and its settlement in a later transaction its operation counts; never an id or a value. Each engine hands its
  // reports over on a queue of its own, so the first engine's are drained before the second is built.
  @Test func anInverseRequestReportsItsOutcomeAndSettlementByCountsAlone() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([try Rig.cardRow("card0001", "private", seq: 1)], seq: 1)]))
    _ = await rig.engine.puller.step()
    let target = Target(RecordAddress(scope: Rig.scope, key: RecordKey("card", "card0001")), .field("title"))
    let undo = ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.fields(restoreCommand: "probe.restore", targets: [RestoreTarget(target: target)])])])
    let act = try rig.engine.commitAct({ _ in (ActRequest(scopes: [Rig.scope], undo: undo), ()) }, segment: { _, _, _ in
      Gesture(changes: [.update("card", "card0001", ["title": "secret"])])
    })
    guard case .committed(let receipt)? = act.outcome else { Issue.record("the act did not commit"); return }
    guard case .pending = try rig.engine.requestInverse(receipt.gestureId) else { Issue.record("the Undo is not pending"); return }
    await drain(rig.engine.core.telemetry)
    rig.clock.advance(ms: 5_000)
    let relaunched = try Rig.engine(over: rig.store, clock: rig.clock, random: rig.random, transport: rig.transport, tokens: rig.tokens,
                                    forkGuard: rig.forkGuard, connectivity: rig.connectivity, slicing: rig.slicing, drivesLoops: false,
                                    bindings: [], events: rig.events, telemetry: recorder)
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [Rig.refused(1, "invalid")]))
    #expect(await relaunched.sender.step() == .again)
    #expect(await relaunched.sender.step() == .idle)
    await drain(rig.engine.core.telemetry)
    await drain(relaunched.core.telemetry)
    let requested = Recorded(name: "sync_inverse", kind: nil, properties: ["outcome": "pending"], durationMs: nil)
    let waiting = Recorded(name: "sync_inverse", kind: nil, properties: ["outcome": "pending", "waiting": "1", "age_ms": "5000"], durationMs: nil)
    let settled = Recorded(name: "sync_inverse", kind: nil, properties: ["outcome": "settled", "applied": "0", "skipped": "0", "skip_reason": "none"],
                           durationMs: nil)
    let reported: [Recorded] = recorder.events.filter { $0.name == "sync_inverse" }
    #expect(reported == [requested, waiting, settled])
    #expect(try rig.outbox() == [])
  }

  // §7.3 Materialize: an Undo whose act's receipt shows a write the device had not seen before its own skips the restore,
  // and its settlement names why from the engine's closed list, still with no id or value.
  @Test func anInverseRequestThatSkipsARestoreSaysWhyWhenItSettles() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([try Rig.cardRow("card0001", "private", seq: 1)], seq: 1)]))
    _ = await rig.engine.puller.step()
    let target = Target(RecordAddress(scope: Rig.scope, key: RecordKey("card", "card0001")), .field("title"))
    let undo = ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.fields(restoreCommand: "probe.restore", targets: [RestoreTarget(target: target)])])])
    let act = try rig.engine.commitAct({ _ in (ActRequest(scopes: [Rig.scope], undo: undo), ()) }, segment: { _, _, _ in
      Gesture(changes: [.update("card", "card0001", ["title": "secret"])])
    })
    guard case .committed(let receipt)? = act.outcome else { Issue.record("the act did not commit"); return }
    guard case .pending = try rig.engine.requestInverse(receipt.gestureId) else { Issue.record("the Undo is not pending"); return }
    let row: JSON = ["t": "card", "id": "card0001", "beforeRowSeq": 2, "rowSeq": 3,
                     "slots": [["slot": ["kind": "field", "name": "title"], "version": ["kind": "stamp", "stamp": "2000:0:r_server00001"]]]]
    let effects: JSON = ["windmillKit": ["v": 1, "effects": [["scope": "self/probe", "beforeSeq": 2, "seq": 3, "rows": [row]]]]]
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 1, [["n": 1, "s": "ok", "seq": 3, "write": [], "detail": effects]]))
    #expect(await rig.engine.sender.step() == .again)
    #expect(await rig.engine.sender.step() == .idle)
    await drain(rig.engine.core.telemetry)
    let requested = Recorded(name: "sync_inverse", kind: nil, properties: ["outcome": "pending"], durationMs: nil)
    let settled = Recorded(name: "sync_inverse", kind: nil,
                           properties: ["outcome": "settled", "applied": "0", "skipped": "1", "skip_reason": "history-changed"], durationMs: nil)
    #expect(recorder.events.filter { $0.name == "sync_inverse" } == [requested, settled])
  }

  // §7.10 Add: an act made signed out gives up at sign-in each target the account's dormant replica holds a write of,
  // and the Add reports how many, with no id or value; an act whose records the dormant replica never wrote gives up
  // nothing, and the Add then reports nothing.
  @Test func anAddReportsHowManyUndoTargetsTheActsItAdoptedGaveUp() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    rig.connectivity.set(online: false)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "Kept")]))
    try await rig.engine.signOut().finish(.keep)
    let titles = ["card0001", "card0002"].map { (id: String) -> RestoreTarget in
      RestoreTarget(target: Target(RecordAddress(scope: Rig.scope, key: RecordKey("card", RecordID(id))), .field("title")), defaultValue: "Untitled")
    }
    for (index, id) in ["card0001", "card0002"].enumerated() {
      let undo = ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.fields(restoreCommand: "probe.restore", targets: [titles[index]])])])
      let act = try rig.engine.commitAct({ _ in (ActRequest(scopes: [Rig.scope], undo: undo), ()) }, segment: { _, _, _ in
        Gesture(changes: [Rig.card(id, "private")])
      })
      guard case .committed? = act.outcome else { Issue.record("the act did not commit"); return }
    }
    rig.connectivity.set(online: true)
    try await rig.signIn("A", holds: ["probe": true]).complete(["probe": .add])
    await drain(rig.engine.core.telemetry)
    #expect(recorder.events.filter { $0.name == "sync_inverse" } ==
            [Recorded(name: "sync_inverse", kind: nil, properties: ["outcome": "adopted", "given_up": "1"], durationMs: nil)])
    let adopted = try rig.store.read { tx in try tx.replica(tx.activeReplica()) }?.journal.acts.flatMap(\.sourceEntries).flatMap(\.preimages)
    #expect(adopted?.map(\.target) == [titles[1].target])
  }

  // Gym and Journal journal no act: their registries give their scopes no capture or restore command, so an act there
  // opted into Undo throws before it writes, and sign-in's Add of their signed-out work over the dormant replica's writes
  // of the same records gives nothing up and reports nothing.
  @Test func anAddOfGymAndJournalWorkGivesNothingUp() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", registry: SyncSchema.registry, telemetry: recorder)
    let gym = ScopeRef.product("gym")
    let note = { (title: String) -> Gesture in Gesture(changes: [.create("note", id: .given(RecordID("noteAAAA00000001")), ["title": .string(title)])]) }
    let opted = [(RecordAddress(scope: gym, key: RecordKey("note", RecordID("noteAAAA00000001"))), EffectSlot.Slot.field("title"), "gym.restore"),
                 (RecordAddress(scope: .product("journal"), key: RecordKey("page", RecordID("2026-11-24"))), EffectSlot.Slot.text("body"), "journal.restore")]
    for (record, slot, restore) in opted {
      let undo = ActUndo(segments: [ActUndo.Segment(index: 0, recipes: [.fields(restoreCommand: restore, targets: [RestoreTarget(target: Target(record, slot))])])])
      let failure = #expect(throws: CommitFailure.self) {
        try rig.engine.commitAct({ _ in (ActRequest(scopes: [record.scope], undo: undo), ()) }, segment: { _, _, _ in note("Opted") })
      }
      #expect(failure?.kind == .malformed && failure?.description.contains("undo recipe") == true, Comment(rawValue: restore))
    }
    rig.connectivity.set(online: false)
    try rig.commit(note("Kept"), in: gym)
    try await rig.engine.signOut().finish(.keep)
    try rig.commit(note("Signed out"), in: gym)
    rig.connectivity.set(online: true)
    try await rig.signIn("A", holds: ["gym": true]).complete(["gym": .add])
    await drain(rig.engine.core.telemetry)
    let active = try rig.store.read { tx in try tx.replica(tx.activeReplica()) }
    #expect(active?.journal.isEmpty == true && active?.outbox.count == 2)
    #expect(recorder.events.filter { $0.name == "sync_inverse" } == [])
  }

  // A request skipped for several reasons is named by the first in the engine's order, the device's own refusals to send
  // before the server's conditions; a code outside the list, a refusal's or a discard's, is `other`.
  @Test func aSkipReasonNamesTheFirstReasonInItsOrder() {
    let named = { (codes: [String]) -> String in InverseSkipReason(codes: codes).rawValue }
    #expect([named([]), named(["version-changed", "history-changed"]), named(["record-present", "epoch-changed"]),
             named(["stale", "scope-changed"]), named(["stale", "discarded"]), named(["reference-unbound", "other"])] ==
            ["none", "history-changed", "epoch-changed", "scope-changed", "other", "reference-unbound"])
  }

  @Test func corruptStoreReadEnqueuesAStaticDiagnosticAndPropagatesTheFailure() async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(crashPoints: CrashPoints { point in
      if point == .read, armed.withLock({ $0 }) { throw StoreError.corrupt("private stored value") }
    }, telemetry: recorder)
    armed.withLock { $0 = true }
    #expect(throws: StoreError.corrupt("private stored value")) { try rig.engine.activeReplica() }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "storage_read", kind: "storage", properties: [:], durationMs: nil)])
  }

  @Test func sqliteReadFailureReportsWithoutSQLOrBindings() async throws {
    let recorder = Recorder()
    let rig = try Rig(telemetry: recorder)
    try await rig.store.writer.write { db in try db.execute(sql: "DROP TABLE device") }
    #expect(throws: DatabaseError.self) { try rig.engine.activeReplica() }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "storage_read", kind: "sqlite", properties: [:], durationMs: nil)])
  }

  @Test func corruptStoreWriteIsReportedOnceAndProductBodyFailuresStayProductFailures() async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(crashPoints: CrashPoints { point in
      if point == .beforeCommit(.commit), armed.withLock({ $0 }) { throw StoreError.corrupt("private stored value") }
    }, telemetry: recorder)
    #expect(throws: RigError.self) {
      try rig.engine.commit(Rig.scope) { _ -> (Gesture?, ()) in throw RigError("private body") }
    }
    #expect(recorder.failures.isEmpty)
    armed.withLock { $0 = true }
    #expect(throws: CommitFailure.self) {
      try rig.commit(Gesture(changes: [Rig.card("card0001", "private")], gestureId: "secret-id"))
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "storage_write", kind: "storage", properties: [:], durationMs: nil)])
  }

  @Test func anActStorageFaultReportsOnceAndItsBodyFailureIsNotStorage() async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(crashPoints: CrashPoints { point in
      if point == .beforeCommit(.commit), armed.withLock({ $0 }) { throw StoreError.corrupt("private stored value") }
    }, telemetry: recorder)
    #expect(throws: RigError.self) {
      try rig.engine.commitAct({ _ -> (ActRequest?, Void) in throw RigError("private body") }, segment: { _, _, _ in Gesture(changes: []) })
    }
    armed.withLock { $0 = true }
    #expect(throws: CommitFailure.self) {
      try rig.engine.commitAct([ScopedGesture(scope: Rig.scope, gesture: Gesture(changes: [Rig.card("card0001", "private")]))])
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "storage_write", kind: "storage", properties: [:], durationMs: nil)])
  }

  // An engine write whose planner reads what its load left out reports `storage_write` as unloaded, once, with nothing
  // of the replica, writes nothing, and the next write commits; an engine read that does reports `storage_read`.
  @Test func aWriteReadingWhatItsLoadLeftOutReportsOnceAsUnloaded() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    let before = try rig.store.read { try $0.device(rows: true).json }
    #expect(throws: StoreError.unloaded(.journal)) {
      try rig.engine.core.write { store, _ in
        try store.write(.settle) { tx in
          var replica = try #require(try tx.replica(try tx.activeReplica(), entries: EntrySelection(), journal: .unread))
          _ = replica.journal
          replica.apply(.putDeviceRow(product: "probe", key: "planned", "yes"))
          return Planned((), replica.batch)
        }
      }
    }
    #expect(try rig.store.read { try $0.device(rows: true).json } == before)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "a")], gestureId: "g1"))
    #expect(try rig.outbox() == ["g1/0 ready"])
    #expect(throws: StoreError.unloaded(.notices)) {
      try rig.engine.core.storageRead { tx in try #require(try tx.replica(try tx.activeReplica(), journal: .unread)).notices }
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "storage_write", kind: "unloaded", properties: [:], durationMs: nil),
                                  Recorded(name: "storage_read", kind: "unloaded", properties: [:], durationMs: nil)])
  }

  // A commit whose store failed is a store failure the engine has reported, which a product does not report again; a
  // failure of the commit's own body, or one the engine did not report, is the product's to report.
  @Test func aProductReportsOnlyTheCommitFailuresTheEngineDidNotReport() async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(crashPoints: CrashPoints { point in
      if point == .beforeCommit(.commit), armed.withLock({ $0 }) { throw StoreError.unloaded(.journal) }
    }, telemetry: recorder)
    let body = #expect(throws: RigError.self) {
      try rig.engine.commit(Rig.scope) { _ -> (Gesture?, ()) in throw RigError("private body") }
    }
    armed.withLock { $0 = true }
    let store = #expect(throws: CommitFailure.self) { try rig.commit(Gesture(changes: [Rig.card("card0001", "private")])) }
    #expect(store?.kind == .storeFailure)
    #expect(store?.alreadyReported == true)
    #expect(SyncEngine.reported(try #require(store)))
    #expect(SyncEngine.reported(StoreError.unloaded(.rows)))
    #expect(!SyncEngine.reported(try #require(body)))
    #expect(!SyncEngine.reported(CommitFailure(.storeFailure, "not through the engine")))
    #expect(!SyncEngine.reported(CommitFailure.malformed("a body's misuse")))
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "storage_write", kind: "unloaded", properties: [:], durationMs: nil)])
  }

  @Test func doubtAtTheBackoffCeilingReportsOnceUntilARowsPageSettlesIt() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    for _ in 0..<8 {
      rig.transport.willAnswerPull(200, Rig.pulled([Rig.page(Rig.scope, "gone")]))
      _ = await rig.engine.puller.step()
      rig.clock.advance(ms: 31_000)
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "sync_doubt", kind: "backoff_exhausted", properties: ["scope_kind": "product"], durationMs: nil)])
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: 1)]))
    _ = await rig.engine.puller.step()
    rig.clock.advance(ms: 31_000)
    for _ in 0..<8 {
      rig.transport.willAnswerPull(200, Rig.pulled([Rig.page(Rig.scope, "gone")]))
      _ = await rig.engine.puller.step()
      rig.clock.advance(ms: 31_000)
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures.count == 2)
  }

  // §7.7: an acknowledged command whose write map joined board b_00000001 to b_00000002 predicted a tag in the joined
  // board's tree that no receipt stamped, so it waits for that tree's pull.
  static let joinedTree = ScopeRef.tree("b_00000002")

  static func waitingOnAJoin(_ rig: Rig) throws {
    let stamp = "\(Rig.startMs):0:r_aaaaaaaaaaaa"
    let command = try OutboxEntry(json: JSON(parsing: """
      {"localId": "g9/0", "gestureId": "g9", "lineage": "A", "scope": "self/probe", "state": "acked", "commitOrder": 1,
       "releaseAt": 0, "stamp": "\(stamp)", "resultSeq": 3, "resultEpoch": "ep-1",
       "intent": {"scope": "self/probe", "n": 1, "cmd": {"name": "probe.plant", "args": {}}, "d": [], "gestureId": "g9"},
       "writeTargets": [{"t": "board", "from": "b_00000001", "id": "b_00000002"}],
       "predictions": [{"scope": "tree/b_00000002", "resultSeq": 4,
         "d": [{"t": "tag", "id": "tag00001", "born": "\(stamp)", "life": ["alive", "\(stamp)"], "f": {}}]}]}
      """))
    _ = try rig.store.write(.settle) { tx in
      var replica = try tx.replica(try tx.activeReplica())!
      replica.update(meta: { $0.serverEpoch = "ep-1" })
      replica.apply(.putEntry(command))
      return Planned((), replica.batch)
    }
  }

  // The joined tree goes alone, taking turns with the product scope's batch, which the fallback pull wants again at five
  // minutes; the server answers the product scope and fails the tree.
  @Test func aJoinedScopePulledAloneThatKeepsFailingWhileTheServerAnswersIsReleasedAtTheBoundAndReportedOnce() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    try Self.waitingOnAJoin(rig)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: 1)]))
    _ = await rig.engine.puller.step()
    let failedPull = {
      rig.transport.willAnswerPull(500, ["error": "internal"])
      _ = await rig.engine.puller.step()
    }
    await failedPull()
    rig.clock.advance(ms: Constants.joinedPullFaultMs - 1)
    await failedPull()
    #expect(try rig.outbox() == ["g9/0 acked 1"])
    rig.clock.advance(ms: 1)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: 1)]))
    _ = await rig.engine.puller.step()
    await failedPull()
    #expect(try rig.outbox() == [])
    #expect(rig.transport.pulls.map { $0.scopes.map(\.scope) } == [[Rig.scope], [Self.joinedTree], [Self.joinedTree], [Rig.scope], [Self.joinedTree]])
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "sync_joined", kind: "pull_fault", properties: ["scope_kind": "tree"], durationMs: nil)])
  }

  // A server that answers every pull 503 is down, not failing one scope: ten minutes of it release nothing.
  @Test func aJoinedScopeIsNeverReleasedWhileTheWholeServerAnswers503() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", telemetry: recorder)
    try Self.waitingOnAJoin(rig)
    for _ in 0...10 {
      rig.transport.willAnswerPull(503, ["error": "unavailable", "retryAfterMs": 0])
      _ = await rig.engine.puller.step()
      rig.clock.advance(ms: 60_000)
    }
    #expect(try rig.outbox() == ["g9/0 acked 1"])
    #expect(rig.transport.pulls.contains { $0.scopes.map(\.scope) == [Self.joinedTree] })
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures.filter { $0.name == "sync_joined" } == [])
  }

  // A page chunk that keeps failing is one stuck run: it reports `sync_pull` once, naming the chunk and the part its load
  // left out, however many backoff rounds retry it; once the page lands, the next failure reports again, and so does a
  // different failure of the same chunk.
  @Test func aPageChunkStuckAcrossBackoffRoundsReportsOnceUntilItsPageLands() async throws {
    let recorder = Recorder()
    let fault = Mutex<StoreError?>(.unloaded(.spentIds))
    let rig = try Rig(account: "A", crashPoints: CrashPoints { point in
      if point == .beforeCommit(.pullPage), let error = fault.withLock({ $0 }) { throw error }
    }, telemetry: recorder)
    let pull = { (seq: Int64) async -> PullerStep in
      rig.engine.core.pullWants.all()
      rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: seq)]))
      return await rig.engine.puller.step()
    }
    for _ in 0..<4 {
      guard case .backoff(let ms) = await pull(1) else { Issue.record("a failed chunk backs off"); return }
      rig.clock.advance(ms: ms)
    }
    await drain(rig.engine.core.telemetry)
    let stuck = Recorded(name: "sync_pull", kind: "unloaded", properties: ["pull_step": "page_chunk", "unloaded_part": "spent_ids"],
                         durationMs: nil)
    #expect(recorder.failures == [stuck])
    #expect(recorder.events.map(\.properties) == Array(repeating: ["outcome": "failed", "failure_kind": "unloaded"], count: 4))
    fault.withLock { $0 = nil }
    #expect(await pull(1) == .pulled([PageReport(scope: Rig.scope, outcome: .applied)]))
    fault.withLock { $0 = .unloaded(.spentIds) }
    #expect({ if case .backoff = $0 { true } else { false } }(await pull(2)))
    #expect({ if case .backoff = $0 { true } else { false } }(await pull(2)))
    fault.withLock { $0 = .corrupt("private stored value") }
    #expect({ if case .backoff = $0 { true } else { false } }(await pull(2)))
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [stuck, stuck, Recorded(name: "sync_pull", kind: "storage", properties: ["pull_step": "page_chunk"], durationMs: nil)])
  }

  // A page that keeps failing reports once per stuck run, at its own scope, whatever page heads the transaction it fails
  // in: pages that fail a transaction together report nothing and go again apart. A round whose product page holds a
  // board, which may move the set, ends that page's transaction there, so the failing page's starts at the tree page.
  @Test(arguments: [1, 64])
  func aPageFailingWithOthersReportsOncePerStuckRunAtItsOwnScope(_ joinedPages: Int) async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", slicing: .fixed(.init(joinedPages: joinedPages)), telemetry: recorder)
    try rig.engine.subscribe(PullerTests.tree)
    let failing = Rig.rows(in: PullerTests.overlay, seq: 1, cursor: "not-a-cursor")
    let tree = Rig.rows(in: PullerTests.tree, seq: 0)
    let product = { (rows: [SyncCore.Row], seq: Int64) in Rig.rows(rows, seq: 100 + seq, cursor: PullerTests.live(seq)) }
    let rounds: [(seq: Int64, rows: [SyncCore.Row])] = [
      (0, []), (1, [try PullerTests.board(seq: 1)]), (2, [try Rig.cardRow("card0001", "One", seq: 2)]),
      (3, [try PullerTests.board(seq: 3, ms: 3_000)]), (3, []),
    ]
    for (seq, rows) in rounds {
      rig.engine.puller.wants.all()
      rig.transport.willAnswerPull(200, Rig.pulled([product(rows, seq), tree, failing]))
      guard case .backoff = await rig.engine.puller.step() else { Issue.record("a page that fails backs off"); return }
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [Recorded(name: "sync_pull", kind: "unexpected", properties: ["pull_step": "page_chunk"], durationMs: nil)])
    #expect(rig.engine.core.stuckPulls.withLock { Array($0.reported.keys) } == [PullFailure.Site(scope: PullerTests.overlay, transaction: .pageChunk)])
  }

  // Pages that fail a transaction together and then each land alone show a failure of the pack's own, an engine bug: it
  // reports `sync_pull` as page_pack, with the pack's failure kind, once per process however many packs fail so.
  @Test func aPackThatFailsWhileEachOfItsPagesLandsAloneReportsOncePerProcess() async throws {
    let recorder = Recorder()
    let failsNext = Mutex(false)
    let rig = try Rig(account: "A", crashPoints: CrashPoints { point in
      guard point == .beforeCommit(.pullPage), failsNext.withLock({ fails in defer { fails = false }; return fails }) else { return }
      throw StoreError.unloaded(.rows)
    }, telemetry: recorder)
    try rig.engine.subscribe(PullerTests.tree)
    for round in Int64(1)...2 {
      failsNext.withLock { $0 = true }
      rig.engine.puller.wants.all()
      rig.transport.willAnswerPull(200, Rig.pulled([
        Rig.rows(seq: round), Rig.rows(in: PullerTests.tree, seq: round), Rig.rows(in: PullerTests.overlay, seq: round),
      ]))
      #expect(await rig.engine.puller.step() == PullerTests.applied(Rig.scope, PullerTests.tree, PullerTests.overlay))
    }
    await drain(rig.engine.core.telemetry)
    #expect(recorder.failures == [
      Recorded(name: "sync_pull", kind: "unloaded", properties: ["pull_step": "page_pack", "unloaded_part": "rows"], durationMs: nil),
    ])
  }

  // The stuck runs belong to the replica: after a sign-out taken offline and a sign-in as another account, that
  // account's first failure of the same chunk reports again.
  @Test func aStuckRunEndsWithTheReplicaThatHadIt() async throws {
    let recorder = Recorder()
    let rig = try Rig(account: "A", crashPoints: CrashPoints { point in
      if point == .beforeCommit(.pullPage) { throw StoreError.unloaded(.spentIds) }
    }, telemetry: recorder)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: 1)]))
    _ = await rig.engine.puller.step()
    rig.connectivity.set(online: false)
    try await rig.engine.signOut().finish(.keep)
    _ = await rig.engine.puller.step()
    rig.connectivity.set(online: true)
    _ = try await rig.signIn("B", holds: ["probe": false])
    for _ in 0..<2 {
      rig.engine.core.pullWants.all()
      rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows([], seq: 1)], as: "B"))
      guard case .backoff = await rig.engine.puller.step() else { Issue.record("a failed chunk backs off"); return }
      rig.clock.advance(ms: 60_000)
    }
    await drain(rig.engine.core.telemetry)
    let stuck = Recorded(name: "sync_pull", kind: "unloaded", properties: ["pull_step": "page_chunk", "unloaded_part": "spent_ids"],
                         durationMs: nil)
    #expect(recorder.failures == [stuck, stuck])
  }

  // A failed frame is not tried again; the pull it asks for repairs the scope, and a landed page ends the frame's stuck
  // run, so a later frame that fails the same way reports again.
  @Test func aLandedPageEndsItsScopesStuckFrame() async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(account: "A", crashPoints: CrashPoints { point in
      if point == .beforeCommit(.liveFrame), armed.withLock({ $0 }) { throw StoreError.corrupt("private stored value") }
    }, telemetry: recorder)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows(seq: 0)]))
    _ = await rig.engine.puller.step()
    armed.withLock { $0 = true }
    await rig.engine.puller.enqueue(try Rig.change(rows: [], seq: 1, digestOf: []), for: try rig.meta().replica)
    #expect({ if case .backoff = $0 { true } else { false } }(await rig.engine.puller.step()))
    armed.withLock { $0 = false }
    rig.clock.advance(ms: 60_000)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows(seq: 1)]))
    #expect(await rig.engine.puller.step() == .pulled([PageReport(scope: Rig.scope, outcome: .applied)]))
    armed.withLock { $0 = true }
    await rig.engine.puller.enqueue(try Rig.change(rows: [], seq: 2, digestOf: []), for: try rig.meta().replica)
    #expect({ if case .backoff = $0 { true } else { false } }(await rig.engine.puller.step()))
    await drain(rig.engine.core.telemetry)
    let frame = Recorded(name: "sync_pull", kind: "storage", properties: ["pull_step": "frame"], durationMs: nil)
    #expect(recorder.failures == [frame, frame])
  }

  // A settling slice that fails reports `sync_pull` naming the settle, as storage or unexpected, and the pull's outcome
  // carries that kind, never an unexpected admission. The slice is the one after the page, which settles the first
  // covered entry with its cursor.
  @Test(arguments: ["storage", "unexpected"])
  func aSettlingSliceAfterAPageThatFailsReportsAsTheSettle(_ kind: String) async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(account: "A", slicing: .fixed(.init(settleEntries: 1)), crashPoints: CrashPoints { point in
      guard point == .beforeCommit(.settle), armed.withLock({ $0 }) else { return }
      if kind == "storage" { throw StoreError.corrupt("private stored value") }
      throw SettleFault()
    }, telemetry: recorder)
    try rig.commit(Gesture(changes: [Rig.card("card0001", "a")], gestureId: "g1"))
    try rig.commit(Gesture(changes: [Rig.card("card0002", "b")], gestureId: "g2"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 2, [Rig.admitted(1, seq: 1), Rig.admitted(2, seq: 2)]))
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    recorder.records.withLock { $0 = [] }
    armed.withLock { $0 = true }
    let rows = [try Rig.cardRow("card0001", "a", seq: 1), try Rig.cardRow("card0002", "b", seq: 2)]
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows(rows, seq: 2)]))
    _ = await rig.engine.puller.step()
    await drain(rig.engine.core.telemetry)
    #expect(try rig.outbox() == ["g2/0 acked 2"])
    #expect(recorder.failures == [Recorded(name: "sync_pull", kind: kind, properties: ["pull_step": "settle"], durationMs: nil)])
    #expect(recorder.events == [Recorded(name: "sync_pull_outcome", kind: nil, properties: ["outcome": "failed", "failure_kind": kind], durationMs: 0)])
  }

  // A live frame's settling slice that fails reports `sync_pull` naming the settle, and a frame's own transaction that
  // fails names the frame; a frame has no request outcome to carry either.
  @Test(arguments: [(TxName.settle, "storage", "settle"), (.settle, "unexpected", "settle"), (.liveFrame, "storage", "frame"),
                    (.liveFrame, "unexpected", "frame")])
  func aLiveFrameThatFailsReportsTheStepThatFailed(_ tx: TxName, _ kind: String, _ pullStep: String) async throws {
    let recorder = Recorder()
    let armed = Mutex(false)
    let rig = try Rig(account: "A", slicing: .fixed(.init(settleEntries: 1)), crashPoints: CrashPoints { point in
      guard point == .beforeCommit(tx), armed.withLock({ $0 }) else { return }
      if kind == "storage" { throw StoreError.corrupt("private stored value") }
      throw SettleFault()
    }, telemetry: recorder)
    rig.transport.willAnswerPull(200, Rig.pulled([Rig.rows(seq: 0)]))
    _ = await rig.engine.puller.step()
    try rig.commit(Gesture(changes: (1...2).map { .put("day", RecordID("2026-09-0\($0)"), present: true, ["score": JSON($0)]) }, gestureId: "g1"))
    rig.transport.willAnswerPush(200, Rig.ok(lastN: 2, (1...2).map { Rig.admitted($0, seq: 1) }))
    _ = await rig.engine.sender.step()
    await drain(rig.engine.core.telemetry)
    recorder.records.withLock { $0 = [] }
    armed.withLock { $0 = true }
    await rig.engine.puller.enqueue(try Rig.change(rows: [], seq: 1, digestOf: []), for: try rig.meta().replica)
    let step = await rig.engine.puller.step()
    #expect({ if case .backoff = step { true } else { false } }(), "\(step)")
    await drain(rig.engine.core.telemetry)
    #expect(try rig.outbox().count == (tx == .settle ? 1 : 2))
    #expect(recorder.failures == [Recorded(name: "sync_pull", kind: kind, properties: ["pull_step": pullStep], durationMs: nil)])
    #expect(recorder.events == [])
  }
}

// A fault a test throws inside a transaction that is not the store's.
struct SettleFault: Error {}

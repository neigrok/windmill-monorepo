import Foundation
import SyncCore
import Synchronization

// The wire to the sync server (§9): the `SyncTransport` port with its live socket, and their `URLSession`
// implementations. A transport only encodes, sends, decodes and classifies; the engine reads the clocks around each call
// and decides every retry.

// One exchange: the server's answer, a 200 body or a failure with what its body carried; a response of any status the
// engine cannot read; or none at all.
public enum Reply<Body: Sendable>: Sendable {
  case answered(Answer<Body>)
  // A 200 whose body is not a response of its kind, or a response of any status larger than the request allows: retried
  // with backoff, as no response is, though the server did answer.
  case unreadable
  // No response (offline, timeout, reset, TLS): retried with backoff.
  case unreachable
}

extension Reply {
  // Whether the server itself answered: a 5xx is its edge's, as no answer is; a response the engine cannot read is the
  // server's.
  var fromServer: Bool {
    switch self {
    case .answered(.failed(let failure)): failure.status < 500
    case .answered(.ok), .unreadable: true
    case .unreachable: false
    }
  }
}

extension Reply where Body: ResponseBody {
  // A status and its JSON body, as every transport classifies them. A failure keeps what its body carries (`serverTime`
  // and `epoch` for the offset sample, `retryAfterMs`), or only its status when the body is not JSON of that shape.
  public init(status: Int, body: JSON?) {
    guard status == 200 else {
      self = .answered(.failed((try? HTTPFailure(status: status, body: body)) ?? HTTPFailure(status: status)))
      return
    }
    guard let body, let response = try? Body(json: body) else {
      self = .unreadable
      return
    }
    self = .answered(.ok(response))
  }
}

public protocol SyncTransport: Sendable {
  // §9.2 `GET /v1/sync/hello`; `holdsRecords` comes only with a token.
  func hello(token: SessionToken?) async -> Reply<HelloResponse>
  // §9.3 `POST /v1/sync/push`.
  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse>
  // §9.4 `POST /v1/sync/pull`; readable trees pull without a token.
  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse>
  // §9.5 `WebSocket /v1/sync/live`: an open socket, or the handshake's failure by its status (a 401, a 426).
  func openLive(token: SessionToken) async -> Reply<any LiveConnection>
}

// §9.5 one open socket. `receive` answers the next frame, nil once the socket has closed, and throws when it failed or a
// frame could not be read; one caller receives at a time.
public protocol LiveConnection: Sendable {
  func send(_ request: LiveRequest) async throws
  func receive() async throws -> LiveFrame?
  func close()
}

// HTTPS through an ephemeral `URLSession`: no cookies, no cache, no waiting for connectivity, since the engine decides
// retries; 30 s of silence or REQUEST_TIMEOUT_MS in all ends a request, so a trickling server cannot hold the one push in
// flight. The live socket has a session of its own, which ends a handshake after 30 s of silence and never ends an open
// socket for its age. Every request names the registry version it speaks (§9.1): hello, push and pull in the header
// `Sync-Schema`, the live socket's upgrade in the query parameter `schema`. Bodies and live messages are JCS bytes. A hello
// is answered within HELLO_RESPONSE_MAX_BYTES of actual body bytes (§9.2), a push naming a command with scoped effects
// within SCOPED_RESPONSE_MAX_BYTES (§9.3) and any other push within PUSH_RESPONSE_MAX_BYTES, whatever the status, or is
// unreadable.
public final class HTTPTransport: SyncTransport {
  let baseURL: URL
  let schema: Int
  let scopedCommands: Set<String>
  let scopedResponseMaxBytes: Int
  let pushResponseMaxBytes: Int
  let session: URLSession
  let liveSession: URLSession
  let diagnostics: TransportDiagnostics

  // `schema`: the registry version the engine was built with; `scopedCommands`: its commands with scoped effects.
  // `scopedResponseMaxBytes` and `pushResponseMaxBytes` may only shrink, in a test.
  public init(baseURL: URL, schema: Int, scopedCommands: Set<String> = [], scopedResponseMaxBytes: Int = Constants.scopedResponseMaxBytes,
              pushResponseMaxBytes: Int = Constants.pushResponseMaxBytes, configuration: URLSessionConfiguration = .ephemeral,
              telemetry: any Telemetry = NoopTelemetry()) {
    precondition((1...Constants.scopedResponseMaxBytes).contains(scopedResponseMaxBytes), "SCOPED_RESPONSE_MAX_BYTES only shrinks")
    precondition((1...Constants.pushResponseMaxBytes).contains(pushResponseMaxBytes), "PUSH_RESPONSE_MAX_BYTES only shrinks")
    let configuration = configuration.copy() as! URLSessionConfiguration
    configuration.timeoutIntervalForRequest = 30
    configuration.waitsForConnectivity = false
    configuration.httpCookieStorage = nil
    configuration.urlCache = nil
    let live = configuration.copy() as! URLSessionConfiguration
    configuration.timeoutIntervalForResource = TimeInterval(Constants.requestTimeoutMs) / 1000
    self.baseURL = baseURL
    self.schema = schema
    self.scopedCommands = scopedCommands
    self.scopedResponseMaxBytes = scopedResponseMaxBytes
    self.pushResponseMaxBytes = pushResponseMaxBytes
    diagnostics = TransportDiagnostics(telemetry)
    session = URLSession(configuration: configuration)
    liveSession = URLSession(configuration: live)
  }

  public func hello(token: SessionToken?) async -> Reply<HelloResponse> {
    await exchange("GET", "v1/sync/hello", operation: "sync_hello", body: nil, token: token, maxBytes: Constants.helloResponseMaxBytes)
  }

  public func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    let scoped = request.intents.contains { intent in intent.command.map { scopedCommands.contains($0.name) } ?? false }
    return await exchange("POST", "v1/sync/push", operation: "sync_push", expected: ExpectedStatuses.push, body: request.body,
                          token: token, maxBytes: scoped ? scopedResponseMaxBytes : pushResponseMaxBytes)
  }

  public func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    await exchange("POST", "v1/sync/pull", operation: "sync_pull", body: request.body, token: token)
  }

  // §9.5 `GET /v1/sync/live?schema=<version>`, over `ws` or `wss` as the base URL goes over `http` or `https`; frames
  // above LIVE_FRAME_BYTES fail the socket.
  public func openLive(token: SessionToken) async -> Reply<any LiveConnection> {
    let start = ContinuousClock.now
    var components = URLComponents(url: baseURL.appending(path: "v1/sync/live"), resolvingAgainstBaseURL: false)!
    components.scheme = components.scheme == "http" ? "ws" : "wss"
    components.queryItems = [URLQueryItem(name: "schema", value: String(schema))]
    var request = URLRequest(url: components.url!)
    request.setValue("Bearer \(token.value)", forHTTPHeaderField: "Authorization")
    let task = liveSession.webSocketTask(with: request)
    task.maximumMessageSize = Constants.liveFrameBytes
    let opening = WebSocketOpening()
    task.delegate = opening
    task.resume()
    switch await withTaskCancellationHandler(operation: { await opening.outcome() }, onCancel: { task.cancel() }) {
    case .open:
      diagnostics.succeeded("sync_live")
      return .answered(.ok(WebSocketConnection(task: task, diagnostics: diagnostics)))
    case .refused(let status):
      task.cancel()
      if !Task.isCancelled {
        diagnostics.report(operation: "sync_live", method: "GET", kind: "http", status: status,
                           expected: ExpectedStatuses.liveUpgrade, durationMs: TransportDiagnostics.elapsed(since: start))
      }
      return .answered(.failed(HTTPFailure(status: status)))
    case .unanswered(let kind):
      task.cancel()
      if !Task.isCancelled, let kind {
        diagnostics.report(operation: "sync_live", method: "GET", kind: kind,
                           durationMs: TransportDiagnostics.elapsed(since: start))
      }
      return .unreachable
    }
  }

  // `maxBytes`: a response whose body exceeds it is unreadable, whatever its status.
  func exchange<Body: ResponseBody>(_ method: String, _ path: String, operation: String,
                                    expected: Set<Int> = ExpectedStatuses.all, body: [UInt8]?,
                                    token: SessionToken?, maxBytes: Int? = nil) async -> Reply<Body> {
    let start = ContinuousClock.now
    var request = URLRequest(url: baseURL.appending(path: path))
    request.httpMethod = method
    request.setValue(String(schema), forHTTPHeaderField: "Sync-Schema")
    if let token { request.setValue("Bearer \(token.value)", forHTTPHeaderField: "Authorization") }
    if let body {
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      request.httpBody = Data(body)
    }
    do {
      let (data, response) = try await session.data(for: request)
      guard !Task.isCancelled else { return .unreachable }
      guard let http = response as? HTTPURLResponse else {
        diagnostics.report(operation: operation, method: method, kind: "transport",
                           durationMs: TransportDiagnostics.elapsed(since: start))
        return .unreachable
      }
      let bounded = maxBytes.map { data.count <= $0 } ?? true
      let reply = bounded ? Reply<Body>(status: http.statusCode, body: try? JSON(parsing: [UInt8](data))) : .unreadable
      if case .unreadable = reply {
        diagnostics.report(operation: operation, method: method, kind: "decode", status: http.statusCode, expected: [],
                           durationMs: TransportDiagnostics.elapsed(since: start))
      } else if http.statusCode != 200 {
        let unavailable = if case .answered(.failed(let failure)) = reply { failure.isUnavailable } else { false }
        diagnostics.report(operation: operation, method: method, kind: "http", status: http.statusCode,
                           expected: unavailable ? expected.union([503]) : expected,
                           durationMs: TransportDiagnostics.elapsed(since: start))
      } else {
        diagnostics.succeeded(operation)
      }
      return reply
    } catch {
      if !Task.isCancelled, let kind = TransportDiagnostics.kind(error) {
        diagnostics.report(operation: operation, method: method, kind: kind,
                           durationMs: TransportDiagnostics.elapsed(since: start))
      }
      return .unreachable
    }
  }
}

// A socket's handshake as its task reports it: open, refused with the status the upgrade was answered with, or not
// answered at all.
final class WebSocketOpening: NSObject, URLSessionWebSocketDelegate, Sendable {
  enum Outcome: Sendable {
    case open
    case refused(status: Int)
    case unanswered(kind: String?)
  }

  struct State {
    var outcome: Outcome?
    var waiter: CheckedContinuation<Outcome, Never>?
  }

  let state = Mutex(State())

  func outcome() async -> Outcome {
    await withCheckedContinuation { continuation in
      let settled = state.withLock { state -> Outcome? in
        if state.outcome == nil { state.waiter = continuation }
        return state.outcome
      }
      if let settled { continuation.resume(returning: settled) }
    }
  }

  // The first report settles the handshake; a socket that opened and later ends reports again, unheard.
  func settle(_ outcome: Outcome) {
    let waiter = state.withLock { state -> CheckedContinuation<Outcome, Never>? in
      guard state.outcome == nil else { return nil }
      state.outcome = outcome
      defer { state.waiter = nil }
      return state.waiter
    }
    waiter?.resume(returning: outcome)
  }

  func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didOpenWithProtocol protocol: String?) {
    settle(.open)
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
    guard let status = (task.response as? HTTPURLResponse)?.statusCode else {
      return settle(.unanswered(kind: error.map { TransportDiagnostics.kind($0) } ?? "transport"))
    }
    settle(.refused(status: status))
  }
}

// An open `URLSessionWebSocketTask`: each message one JCS text frame, each frame read by the `SyncCore` parser. A close
// frame ends the socket quietly on a normal closure or going away, as a refusal on the server's session-ended 1008, and
// as a fault on any other code; a socket that ends with none fails as it ended.
final class WebSocketConnection: LiveConnection {
  let task: URLSessionWebSocketTask
  let diagnostics: TransportDiagnostics

  init(task: URLSessionWebSocketTask, diagnostics: TransportDiagnostics) {
    self.task = task
    self.diagnostics = diagnostics
  }

  func send(_ request: LiveRequest) async throws {
    let start = ContinuousClock.now
    do { try await task.send(.string(request.json.jcsText)) }
    catch {
      report(error, operation: "sync_live_send", since: start)
      throw error
    }
    diagnostics.succeeded("sync_live_send")
  }

  func receive() async throws -> LiveFrame? {
    let start = ContinuousClock.now
    let message: URLSessionWebSocketTask.Message
    do {
      message = try await task.receive()
    } catch {
      switch task.closeCode {
      case .normalClosure, .goingAway:
        return nil
      case .policyViolation:
        // The server closes with 1008 once the socket's session stops resolving: a refusal metric, never an Issue.
        if !Task.isCancelled {
          diagnostics.report(operation: "sync_live_receive", method: "GET", kind: "refused",
                             durationMs: TransportDiagnostics.elapsed(since: start))
        }
        return nil
      case .invalid:
        report(error, operation: "sync_live_receive", since: start)
        throw error
      default:
        if !Task.isCancelled {
          diagnostics.report(operation: "sync_live_receive", method: "GET", kind: "transport",
                             durationMs: TransportDiagnostics.elapsed(since: start))
        }
        return nil
      }
    }
    let frame: LiveFrame
    do {
      switch message {
      case .string(let text): frame = try LiveFrame(json: JSON(parsing: Array(text.utf8)))
      case .data(let data): frame = try LiveFrame(json: JSON(parsing: [UInt8](data)))
      @unknown default: throw JSONError.shape("a live message of an unknown kind")
      }
    } catch {
      diagnostics.report(operation: "sync_live_receive", method: "GET", kind: "decode",
                         durationMs: TransportDiagnostics.elapsed(since: start))
      throw error
    }
    diagnostics.succeeded("sync_live_receive")
    return frame
  }

  func report(_ error: any Error, operation: String, since start: ContinuousClock.Instant) {
    if !Task.isCancelled, let kind = TransportDiagnostics.kind(error) {
      diagnostics.report(operation: operation, method: "GET", kind: kind,
                         durationMs: TransportDiagnostics.elapsed(since: start))
    }
  }

  func close() {
    task.cancel(with: .normalClosure, reason: nil)
  }
}

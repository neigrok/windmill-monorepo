#if DEBUG && targetEnvironment(simulator)
import Foundation
import Synchronization
import SyncCore
import WindmillPlatform

// The AI service as Talk calls it, played inside a test or a Debug launch (journal-talk.md §9: no test calls the service):
// the pass door and the allowance answered at once, each pass numbered in the order fetched, and each live door's upgrade
// and each result read answered by what is given for its callId, in the order given, a request waiting until its answer
// is. Whoever gives an answer gives it in the wire's own shapes (packages/api-contract/ai/wire/fixtures.json). Every
// request is kept.
@MainActor final class PlayedTalkService: AiTransport {
  enum Upgrade: Sendable {
    case open(PlayedLiveSocket)
    case refused(status: Int)
    case offline
  }

  enum Reply: Sendable {
    case json(JSON, status: Int)
    case offline
  }

  var allowance: JSON
  private(set) var requests: [AiRequest] = []
  private(set) var passes = 0
  let upgrades = PlayedAnswers<Upgrade>()
  let results = PlayedAnswers<Reply>()

  init(allowance: JSON) { self.allowance = allowance }

  var paths: [String] { requests.map { $0.method + " " + $0.path } }

  func send(_ request: AiRequest) async throws -> AiResponse {
    requests.append(request)
    switch (request.method, request.path) {
    case ("POST", "/v1/ai/passes"):
      passes += 1
      return Self.json(["pass": .string("played-pass-\(passes)"), "expiresIn": 600_000], status: 200)
    case ("GET", "/v1/allowance"): return Self.json(allowance, status: 200)
    case ("GET", let path) where path.hasPrefix("/v1/calls/") && path.hasSuffix("/result"):
      switch await results.next(for: Self.callId(path)) {
      case .json(let body, let status)?: return Self.json(body, status: status)
      case .offline?: throw AiTransportFailure.offline
      case nil: throw CancellationError()
      }
    default: throw AiTransportFailure.transport
    }
  }

  func upgrade(_ request: AiRequest, subprotocol: String) async throws -> AiUpgrade {
    requests.append(request)
    switch await upgrades.next(for: Self.callId(request.path)) {
    case .open(let socket)?: return .open(socket)
    case .refused(let status)?: return .refused(status: status)
    case .offline?: throw AiTransportFailure.offline
    case nil: throw CancellationError()
    }
  }

  // The session's next opening answered on a new socket, which is returned.
  func open(_ callId: String) -> PlayedLiveSocket {
    let socket = PlayedLiveSocket()
    upgrades.give(.open(socket), to: callId)
    return socket
  }

  static func callId(_ path: String) -> String { String(path.dropFirst("/v1/calls/".count).prefix(22)) }

  static func json(_ value: JSON, status: Int) -> AiResponse {
    AiResponse(status: status, contentType: "application/json", bytes: AsyncThrowingStream {
      $0.yield(value.jcs)
      $0.finish()
    })
  }
}

// Answers by key, each taken by the next request for its key in the order given; a request that finds none waits for one,
// or for its own cancellation, which it answers with none.
@MainActor final class PlayedAnswers<Answer: Sendable> {
  var given: [String: [Answer]] = [:]
  var waiting: [String: [(request: Int, continuation: CheckedContinuation<Answer?, Never>)]] = [:]
  var requests = 0
  // The requests let go, known at once, while their waits end a turn of the main actor later.
  nonisolated let cancelled = Mutex<Set<Int>>([])

  func give(_ answer: Answer, to key: String) {
    let gone = cancelled.withLock { $0 }
    while let waiter = waiting[key]?.first, gone.contains(waiter.request) {
      waiting[key]?.removeFirst()
      waiter.continuation.resume(returning: nil)
    }
    guard let waiter = waiting[key]?.first else { return given[key, default: []].append(answer) }
    waiting[key]?.removeFirst()
    waiter.continuation.resume(returning: answer)
  }

  // How many requests for the key wait for their answer, none of them one let go.
  func waiters(for key: String) -> Int {
    let gone = cancelled.withLock { $0 }
    return waiting[key]?.filter { !gone.contains($0.request) }.count ?? 0
  }

  func next(for key: String) async -> Answer? {
    if let answer = given[key]?.first {
      given[key]?.removeFirst()
      return answer
    }
    requests += 1
    let request = requests
    return await withTaskCancellationHandler {
      await withCheckedContinuation { waiting[key, default: []].append((request, $0)) }
    } onCancel: {
      self.cancelled.withLock { _ = $0.insert(request) }
      Task { @MainActor in
        guard let index = self.waiting[key]?.firstIndex(where: { $0.request == request }) else { return }
        self.waiting[key]?.remove(at: index).continuation.resume(returning: nil)
      }
    }
  }
}

// A live door's socket as the played service holds it: every frame the client sends kept, each ping answered unless told
// not to, and what is said on it handed to the client's reads in order. A hang-up is the far end closing.
@MainActor final class PlayedLiveSocket: AiSocket {
  private(set) var sent: [AiSocketFrame] = []
  private(set) var closed = false
  var answersPings = true
  var arriving: [Result<AiSocketFrame?, AiTransportFailure>] = []
  var reader: (read: Int, continuation: CheckedContinuation<AiSocketFrame?, any Error>)?
  var reads = 0

  func send(_ frame: AiSocketFrame, sent done: @escaping @MainActor () -> Void) {
    guard !closed else { return }
    sent.append(frame)
    done()
  }

  func receive() async throws -> AiSocketFrame? {
    if !arriving.isEmpty { return try arriving.removeFirst().get() }
    if closed { return nil }
    reads += 1
    let read = reads
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { reader = (read, $0) }
    } onCancel: {
      Task { @MainActor in
        guard let reader = self.reader, reader.read == read else { return }
        self.reader = nil
        reader.continuation.resume(throwing: CancellationError())
      }
    }
  }

  func ping(answered: @escaping @MainActor () -> Void) {
    if answersPings { answered() }
  }

  func close() {
    closed = true
    guard let reader else { return }
    self.reader = nil
    reader.continuation.resume(returning: nil)
  }

  // A message of the service, whole, as its text frame.
  func say(_ message: JSON) { arrive(.success(.text(message.jcsText))) }

  // A text frame that is no message of the wire.
  func garble() { arrive(.success(.text("{"))) }

  func hangUp() { arrive(.success(nil)) }

  func fail(_ failure: AiTransportFailure) { arrive(.failure(failure)) }

  func arrive(_ frame: Result<AiSocketFrame?, AiTransportFailure>) {
    guard let reader else { return arriving.append(frame) }
    self.reader = nil
    reader.continuation.resume(with: frame.mapError { $0 as any Error })
  }
}
#endif

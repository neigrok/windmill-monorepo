import Foundation
import Testing
import Synchronization
import DomainKit
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncSchema
import SyncStore
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The account's door as a server answers it: each request takes the next reply, and is kept as its method, path, bearer and
// body.
nonisolated final class AiServicesWireProtocol: URLProtocol, @unchecked Sendable {
  struct Reply: Sendable {
    let status: Int
    let body: String
  }

  struct State: Sendable {
    var replies: [Reply] = []
    var requests: [String] = []
  }

  static let state = Mutex(State())

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    let sent = request.httpBodyStream.map(Self.bytes) ?? request.httpBody ?? Data()
    let bearer = request.value(forHTTPHeaderField: "Authorization")?.hasPrefix("Bearer ") == true ? "bearer" : "no bearer"
    let line = "\(request.httpMethod ?? "") \(request.url?.path ?? "") \(bearer) \(String(decoding: sent, as: UTF8.self))"
    let reply = Self.state.withLock { state in
      state.requests.append(line.trimmingCharacters(in: .whitespaces))
      return state.replies.isEmpty ? nil : state.replies.removeFirst()
    }

    guard let reply, let url = request.url,
          let response = HTTPURLResponse(url: url, statusCode: reply.status, httpVersion: nil, headerFields: ["Cache-Control": "no-store"]) else {
      client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
      return
    }
    client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: Data(reply.body.utf8))
    client?.urlProtocolDidFinishLoading(self)
  }

  override func stopLoading() {}

  static func bytes(_ stream: InputStream) -> Data {
    stream.open()
    defer { stream.close() }
    var data = Data()
    var buffer = [UInt8](repeating: 0, count: 1_024)
    while stream.hasBytesAvailable {
      let read = stream.read(&buffer, maxLength: buffer.count)
      guard read > 0 else { break }
      data.append(buffer, count: read)
    }
    return data
  }
}

@Suite(.serialized) @MainActor struct AiServicesDoorTests {
  struct Rig {
    let door: AiServicesREST
    let account: String
    let telemetry: TelemetryRecorder
  }

  // The door of a phone signed in, whose server answers with `replies` in turn.
  func rig(_ replies: [AiServicesWireProtocol.Reply]) async throws -> Rig {
    let server = JournalModelTransport()
    let store = try Store.inMemory(registry: SyncSchema.registry, deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios, drivesLoops: false), store: store,
                                transport: server, tokens: InMemoryTokenStore(), forkGuard: InMemoryForkGuardStore(), clock: .system,
                                random: SeededRandomSource(seed: 17), connectivity: SwitchedConnectivity())
    let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-server", "https://answers.invalid"]),
                             engine: engine, auth: NativeAuth(baseURL: nil, fake: server), runner: runner, revocations: InMemoryTokenStore())
    let identity = server.identity(email: "ai-services-door@example.com")
    _ = try await engine.signIn(account: identity.account, token: identity.token)

    AiServicesWireProtocol.state.withLock { $0 = AiServicesWireProtocol.State(replies: replies) }
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [AiServicesWireProtocol.self]
    let telemetry = TelemetryRecorder()
    let door = AiServicesREST(runtime: runtime, telemetry: telemetry, session: URLSession(configuration: configuration))
    return Rig(door: door, account: identity.account, telemetry: telemetry)
  }

  // The door reads the account's answers and writes one feature, each answered whole under the session's bearer. A refused
  // session is signed out; of the failures only this phone's defects are reported, a 400 or 404 for a body or feature the
  // door sent and a body it cannot read, while a refused session and an outage the server reports itself are metrics alone.
  @Test func theDoorAnswersWholeAndReportsOnlyThisPhonesDefects() async throws {
    let answers = #"{"coach":{"answer":"on","answeredAt":1797000000000},"echoes":{"answer":"off","answeredAt":1797000000000},"talk":{"answer":"unasked","answeredAt":null}}"#
    let rig = try await rig([
      AiServicesWireProtocol.Reply(status: 200, body: answers),
      AiServicesWireProtocol.Reply(status: 200, body: answers),
      AiServicesWireProtocol.Reply(status: 401, body: #"{"code":"unauthenticated"}"#),
      AiServicesWireProtocol.Reply(status: 404, body: #"{"code":"unknown-feature"}"#),
      AiServicesWireProtocol.Reply(status: 400, body: #"{"code":"malformed"}"#),
      AiServicesWireProtocol.Reply(status: 503, body: #"{"code":"unavailable"}"#),
      AiServicesWireProtocol.Reply(status: 200, body: #"{"coach":{"answer":"on"}}"#),
    ])

    let read = try await rig.door.read(for: rig.account)
    let written = try await rig.door.write(AiWrite(feature: .coach, answer: .on, answeredAt: 1_797_000_000_000), for: rig.account)
    var failures: [AiServicesFailure] = []
    for _ in 0..<5 {
      do {
        _ = try await rig.door.read(for: rig.account)
      } catch let failure as AiServicesFailure {
        failures.append(failure)
      }
    }

    #expect(read.json.jcsText == answers && written == read)
    #expect(failures == [.signedOut, .refused(status: 404), .refused(status: 400), .refused(status: 503), .unreadable])
    #expect(AiServicesWireProtocol.state.withLock { $0.requests } == [
      "GET /v1/me/ai-services bearer",
      #"PUT /v1/me/ai-services/coach bearer {"answer":"on","answeredAt":1797000000000}"#,
      "GET /v1/me/ai-services bearer",
      "GET /v1/me/ai-services bearer",
      "GET /v1/me/ai-services bearer",
      "GET /v1/me/ai-services bearer",
      "GET /v1/me/ai-services bearer",
    ])

    #expect(rig.telemetry.entries.withLock { $0.filter { $0.name == "api_request_failed" }.map { $0.properties["status"] ?? "" } } == ["401", "404", "400", "503", "200"])
    #expect(rig.telemetry.failures.withLock { $0.map { "\($0.name) \($0.properties["failure_kind"] ?? "") \($0.properties["status"] ?? "")" } } == [
      "ai_services_read http 404",
      "ai_services_read http 400",
      "ai_services_read decode 200",
    ])
  }
}

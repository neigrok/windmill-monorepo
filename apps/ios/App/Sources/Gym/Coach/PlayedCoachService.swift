#if DEBUG && targetEnvironment(simulator)
import Foundation
import DomainKit
import GymDomain
import SyncCore
import SyncSchema
import WindmillPlatform

// The AI service a `-coach-fixture` launch plays inside the app for gym's Coach, so the room's flows and the boards' captures
// run a turn with no service and no provider (no test in CI calls either). It answers in the shapes of
// packages/api-contract/ai/wire/fixtures.json and plays the fixture's conversation (`CoachFixtureConversation`): a turn's
// first round calls the conversation's abilities, which the phone runs for real, and the round after their results says its
// words and ends as the conversation does — whole, cut short, declined, failed, held until Stop, or with its stream cut,
// whose result read goes on from where it broke where the board resumes (08.52) and finds the round gone otherwise, as a
// launch again does (08.50). A deployment without Coach
// (`-coach-unavailable`) has no pass door, and the send after a board's first answer meets the refusal the launch names: a
// spent allowance (`-coach-allowance-spent`), the pass's rate limit (`-coach-daily-cap`), or the board's own.
@MainActor final class PlayedCoachService: AiTransport {
  // A refusal the service answers, at the pass door or at the call, by its code and status.
  struct Refusal {
    let code: String
    let status: Int
    var resetsAtMs: Int64?
    var atPass: Bool { ["invalid_installation", "client-update-required", "rate_limited"].contains(code) }
  }

  let runner: ActionRunner
  let arguments: [String]
  let pace: Duration
  // The turns asked so far, counted at each turn's first round, and whether the pass was asked signed out.
  var turns = 0
  var anonymous = false
  // The refusal the pass door holds for the turn now asking.
  var passRefusal: Refusal?
  // The rounds held until their turn is stopped, each to go on once it is.
  var held: [CheckedContinuation<Void, Never>] = []
  // The round whose stream was cut, by its call, with every event it had to say.
  var cut: (callId: String, events: [(name: String, data: JSON)])?

  init(runner: ActionRunner, arguments: [String] = ProcessInfo.processInfo.arguments, pace: Duration = .milliseconds(40)) {
    self.runner = runner; self.arguments = arguments; self.pace = pace
  }

  // The service a launch asks for, none where it plays no service.
  static func asked(runner: ActionRunner, _ arguments: [String] = ProcessInfo.processInfo.arguments) -> PlayedCoachService? {
    arguments.contains("-coach-fixture") ? PlayedCoachService(runner: runner, arguments: arguments) : nil
  }

  // What the send after the board's first answer meets, none where it is admitted.
  var secondSend: Refusal? {
    if arguments.contains("-coach-allowance-spent") { return Refusal(code: "subject_exhausted", status: 429) }
    if arguments.contains("-coach-daily-cap") { return Refusal(code: "rate_limited", status: 429) }
    guard case .refused(let status, let code, let resetsAtMs)? = CoachBoard.current?.secondSend else { return nil }
    return Refusal(code: code, status: status, resetsAtMs: resetsAtMs)
  }

  func send(_ request: AiRequest) async throws -> AiResponse {
    if CoachFixture.offline { throw AiTransportFailure.offline }
    switch (request.method, request.path) {
    case ("POST", "/v1/ai/passes"):
      if arguments.contains("-coach-unavailable") { return Self.json(404, ["error": "not found", "code": "not-found"]) }
      if let refused = passRefusal { return Self.json(refused.status, ["error": .string(refused.code), "code": .string(refused.code)]) }
      anonymous = request.headers["Authorization"] == nil
      return Self.json(200, ["pass": "played", "expiresIn": 600_000])
    case ("GET", "/v1/allowance"): return Self.json(200, allowance(spent: false, code: "ok"))
    case ("PUT", let path) where path.hasPrefix("/v1/pictures/"): return Self.json(204, .null)
    case ("PUT", let path) where path.hasPrefix("/v1/calls/"):
      return try round(String(path.dropFirst("/v1/calls/".count).prefix(22)), JSON(parsing: request.body ?? []))
    case ("GET", let path) where path.hasPrefix("/v1/calls/"):
      return result(String(path.dropFirst("/v1/calls/".count).prefix(22)), after: Int(path.split(separator: "=").last ?? "") ?? 0)
    default: return Self.json(404, ["code": "call_unknown", "allowance": .null])
    }
  }

  // The allowance as the service answers it: the seat's own, spent or not, or a shared pool spent until the moment it names.
  func allowance(spent: Bool, code: String, budgetResetsAt: Int64? = nil) -> JSON {
    ["tier": anonymous ? "anonymous" : "free", "period": anonymous ? "lifetime" : "calendar_month_utc", "limit": "0.25",
     "used": spent ? "0.25" : "0.001", "reserved": "0", "remaining": spent ? "0" : "0.249", "resetsAt": anonymous ? .null : 1_796_083_200_000,
     "budgetResetsAt": budgetResetsAt.map { JSON($0) } ?? .null, "code": .string(code),
     "capabilities": ["text": ["large": "large", "medium": "medium", "small": "small"], "transcription": false]]
  }

  // A round as the conversation plays it: the turn's first asks its calls, the next says its words; the send after the
  // board's first answer meets its refusal at the call, or at the pass door, which a call refused `pass_expired` asks again.
  func round(_ callId: String, _ body: JSON) throws -> AiResponse {
    let messages = try body.member("messages").asArray()
    let answered = messages.contains { (try? $0.member("role").asString()) == "tool" }
    if !answered {
      turns += 1
      passRefusal = nil
      if turns > 1, let refused = secondSend {
        if refused.atPass {
          passRefusal = refused
          return Self.json(401, ["code": "pass_expired", "allowance": .null])
        }
        let spent = refused.code == "subject_exhausted"
        let carried: JSON = refused.code == "device_bound" ? .null : allowance(spent: spent, code: refused.code, budgetResetsAt: refused.resetsAtMs)
        return Self.json(refused.status, ["code": .string(refused.code), "allowance": carried])
      }
    }
    let question = (try? messages.first?.member("parts").asArray().compactMap { try? $0.member("text").asString() }.last) ?? nil
    let workout = try runner.read(Gym.scope) { try TrainingLog($0).open?.id.description }
    let said = CoachFixtureConversation(arguments: arguments, asked: question, workout: workout.map { (session: $0, proposal: "played-w") })
    var events: [(name: String, data: JSON)] = [("started", ["callId": .string(callId), "served": "large", "maxTokens": 2_000])]
    let calls = try resolved(said.calls)
    guard answered || calls.isEmpty else {
      let parts = try calls.enumerated().map { index, call -> JSON in
        ["id": .string("toolu_\(index + 1)"), "name": .string(call.0), "input": try JSON(parsing: [UInt8](JSONSerialization.data(withJSONObject: call.1)))]
      }
      events += parts.map { ("toolCall", $0) }
      events.append(("ended", ["stop": "tool_calls", "message": ["role": "assistant", "parts": .array(parts.map { ["toolCall": $0] }), "carry": "wm-carry.v1.played"],
                               "charged": "0.001", "allowance": allowance(spent: false, code: "ok")]))
      return stream(callId, events)
    }
    let pieces = said.text.isEmpty ? [] : said.text.components(separatedBy: " ")
    events += pieces.enumerated().map { ("text", ["delta": .string($0.offset == pieces.count - 1 ? $0.element : $0.element + " ")]) }
    let words: JSON = said.text.isEmpty ? [] : [["text": .string(said.text)]]
    let ended = { (stop: String) -> (name: String, data: JSON) in
      ("ended", ["stop": .string(stop), "message": ["role": "assistant", "parts": words, "carry": "wm-carry.v1.played"], "charged": "0.001",
                 "allowance": self.allowance(spent: false, code: "ok")])
    }
    switch said.end {
    case .completed: return stream(callId, events + [ended("completed")])
    case .truncated: return stream(callId, events + [ended("truncated")])
    case .declined: return stream(callId, events + [ended("declined")])
    case .failed(let code): return stream(callId, events + [("failed", ["code": .string(code), "charged": .null, "allowance": .null])])
    case .held: return stream(callId, events, holds: true)
    case .lost:
      cut = (callId, events + [ended("completed")])
      return stream(callId, events)
    }
  }

  // The board's routines as this log names them: a routine a turn created is named from that turn, so a later call that
  // names it as the board does finds it by its name.
  func resolved(_ calls: [(String, [String: Any])]) throws -> [(String, [String: Any])] {
    let routines = try runner.read(Gym.scope) { try $0.repository(Routine.self).all(in: .drawn) }
    let created = (CoachBoard.current?.turns ?? []).flatMap(\.creates)
    return calls.map { name, input in
      guard let named = input["routineId"] as? String, !routines.contains(where: { $0.id.description == named }),
            let board = created.first(where: { $0.id == named }), let routine = routines.first(where: { $0.name == board.name }) else { return (name, input) }
      var next = input
      next["routineId"] = routine.id.description
      return (name, next)
    }
  }

  // A cut round read again: on a board that resumes, from where it broke and held until its turn is stopped; on any other,
  // or in a process that did not cut it, gone.
  func result(_ callId: String, after cursor: Int) -> AiResponse {
    guard let cut, cut.callId == callId, CoachBoard.current?.situation == .resumable else {
      return Self.json(410, ["code": "result_gone", "allowance": .null])
    }
    let resumed = cut.events.enumerated().filter { $0.offset + 1 > cursor && $0.element.name != "ended" }
    return stream(callId, resumed.map(\.element), from: resumed.first.map { $0.offset + 1 } ?? cursor + 1, holds: true)
  }

  // A round's events, each a beat after the one before; one that holds stays open until its turn is stopped, then closes
  // with no end, as a stream the phone stopped reading does.
  func stream(_ callId: String, _ events: [(name: String, data: JSON)], from first: Int = 1, holds: Bool = false) -> AiResponse {
    let bytes = AsyncThrowingStream<[UInt8], Error> { continuation in
      let task = Task { @MainActor in
        for (index, event) in events.enumerated() {
          if index > 0 { try? await Task.sleep(for: pace) }
          continuation.yield(Array("id: \(first + index)\nevent: \(event.name)\ndata: \(event.data.jcsText)\n\n".utf8))
        }
        if holds { await withCheckedContinuation { held.append($0) } }
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
    return AiResponse(status: 200, contentType: "text/event-stream", bytes: bytes)
  }

  // A turn stopped (`GymCoach.stop`), or every request dropped as the seat changes: the rounds held until then close.
  func stopped() {
    let released = held
    held = []
    released.forEach { $0.resume() }
  }

  func cancel() { stopped() }

  static func json(_ status: Int, _ value: JSON) -> AiResponse {
    AiResponse(status: status, contentType: "application/json", bytes: AsyncThrowingStream { continuation in
      continuation.yield(value.jcs)
      continuation.finish()
    })
  }
}
#endif

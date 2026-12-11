#if DEBUG && targetEnvironment(simulator)
import Foundation
import SwiftUI
import UIKit
import SyncCore
import WindmillPlatform

// The AI service a Debug launch plays inside the app (`-coach-play`), so Coach's flows and captures run a turn with no
// service and no provider (roadmap-coach.md: no test in CI calls either). It answers in the shapes of
// packages/api-contract/ai/wire/fixtures.json: a pass, the allowance the launch names (`-coach-allowance spent`, `capacity`
// or none), a picture's upload, and each round's events, by the story the question names: "add a subtask: <words>" adds them
// to the step the conversation is about, or the roadmap's first, and says nothing; "I finished <step>" marks it done; "take
// your time" begins its words six seconds late and answers slowly enough to Stop; "plan a supervised sail" proposes the
// boards' three changes to Learn to sail (11.9), "add a night sail too" a fourth with them (11.9b), "remove rig the boat"
// that step's removal (11.11b), and a question with a photo four new steps after Leave the dock (11.16c), each then answering
// in words, and to the roadmap "in t_<id>" names where the question names one; anything else answers in words that name the
// roadmap's first steps. Asked from the New step form (05.9 to 05.15), whose draft the turn is told: "reefing" fills its
// name, description, kind and requires, and "draft this step" its description, kind, requires and opens, each with no
// words; "something for stronger wind" asks a question back; "make it need and open read the wind" is refused and says
// why; "how do i practise reefing" answers past three lines; and "make it open leave the dock" fills its opens only once
// the turn is stopped, so a Stop or the form closed always lands while it runs.
@MainActor final class PlayedAiService: AiTransport {
  enum Allowance: String {
    case ok, spent, capacity
  }

  let allowance: Allowance
  let pace: Duration

  // The rounds held until their turn is stopped, each to go on once it is.
  var held: [CheckedContinuation<Void, Never>] = []

  init(allowance: Allowance, pace: Duration = .milliseconds(40)) {
    self.allowance = allowance; self.pace = pace
  }

  // The service a launch asks for (`-coach-play`, as the app's settings read it) with the allowance it names, none where it
  // plays no service.
  static func asked(plays: Bool, _ arguments: [String] = ProcessInfo.processInfo.arguments) -> PlayedAiService? {
    guard plays else { return nil }
    let named = arguments.firstIndex(of: "-coach-allowance").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
    return PlayedAiService(allowance: named.flatMap(Allowance.init(rawValue:)) ?? .ok)
  }

  func send(_ request: AiRequest) async throws -> AiResponse {
    switch (request.method, request.path) {
    case ("POST", "/v1/ai/passes"): return Self.json(200, ["pass": "played", "expiresIn": 600_000])
    case ("GET", "/v1/allowance"): return Self.json(200, allowanceJSON)
    case ("PUT", let path) where path.hasPrefix("/v1/pictures/"): return Self.json(204, .null)
    case ("PUT", let path) where path.hasPrefix("/v1/calls/"):
      let callId = String(path.dropFirst("/v1/calls/".count).prefix(22))
      if allowance != .ok { return Self.json(429, ["code": .string(refusal), "allowance": allowanceJSON]) }
      return stream(callId, try JSON(parsing: request.body ?? []))
    case ("GET", let path) where path.hasPrefix("/v1/calls/"):
      return events(callId: String(path.dropFirst("/v1/calls/".count).prefix(22)), deltas: [], ending: .completed, after: 0)
    default: return Self.json(404, ["error": "not found", "code": "not-found"])
    }
  }

  var refusal: String { allowance == .spent ? "subject_exhausted" : "free_day_exhausted" }

  // The allowance as the service answers it: one that renews on 1 December, spent or not, or a free pool spent for today.
  var allowanceJSON: JSON {
    let code = switch allowance {
    case .ok: "ok"
    case .spent: "subject_exhausted"
    case .capacity: "free_day_exhausted"
    }
    return ["tier": "free", "period": "calendar_month_utc", "limit": "0.5", "used": allowance == .spent ? "0.5" : "0.01", "reserved": "0",
            "remaining": allowance == .spent ? "0" : "0.49", "resetsAt": 1_796_083_200_000, "budgetResetsAt": allowance == .capacity ? 1_795_651_200_000 : .null,
            "code": .string(code), "capabilities": ["text": ["large": "medium", "medium": "medium", "small": "small"], "transcription": false]]
  }

  enum Ending {
    case completed
    case tool(name: String, input: JSON)
  }

  // A round as the story plays it: its words, or the one direct write it calls and then the words after it.
  func stream(_ callId: String, _ body: JSON) -> AiResponse {
    let messages = (try? body.member("messages").asArray()) ?? []
    let answered = messages.contains { (try? $0.member("role").asString()) == "tool" }
    let parts = (try? messages.first?.member("parts").asArray()) ?? []
    let texts = parts.compactMap { try? $0.member("text").asString() }
    let question = texts.last ?? ""
    let context = texts.compactMap(Self.told).first
    let treeId = (try? context?.member("tree").member("id").asString()) ?? ""
    let steps = (try? context?.member("steps").asArray()) ?? []
    let step = { (label: String?) -> String in
      if let label, let found = steps.first(where: { (try? $0.member("label").asString())?.lowercased() == label.lowercased() }) {
        return (try? found.member("id").asString()) ?? ""
      }
      if let started = try? context?.member("step").member("id").asString() { return started }
      return (try? steps.first?.member("id").asString()) ?? ""
    }
    let lowered = question.lowercased()
    if texts.compactMap(Self.told).contains(where: { $0["requires"] != nil }) {
      let refused = messages.contains { (try? $0.member("role").asString()) == "tool" && $0.jcsText.contains("closes-cycle") }
      return drafting(callId, lowered, answered: answered, refused: refused, treeId: treeId, kinds: (try? context?.member("tree").member("kinds").asArray()) ?? [],
                      step: step)
    }
    let photo = parts.contains { $0["image"] != nil }
    if let proposal = proposal(lowered, photo: photo, steps: steps, kinds: (try? context?.member("tree").member("kinds").asArray()) ?? [], step: step) {
      let named = lowered.range(of: " in t_").map { "t_" + lowered[$0.upperBound...].prefix(16) } ?? treeId
      guard answered else { return events(callId: callId, deltas: [], ending: .tool(name: "propose_roadmap_change", input: ["treeId": .string(named), "changes": .array(proposal.changes)]), after: 0) }
      let pieces = proposal.words.split(separator: " ").map(String.init)
      return events(callId: callId, deltas: pieces.enumerated().map { $0.offset == pieces.count - 1 ? $0.element : $0.element + " " }, ending: .completed, after: 0)
    }
    if !answered, let range = lowered.range(of: "add a subtask:") {
      let words = question[range.upperBound...].trimmingCharacters(in: .whitespaces)
      let subtask = words.prefix(1).uppercased() + words.dropFirst()
      return events(callId: callId, deltas: [], ending: .tool(name: "update_node", input: ["treeId": .string(treeId), "nodeId": .string(step(nil)),
                                                                                             "subtasks": [.string(subtask)]]), after: 0)
    }
    if !answered, lowered.hasPrefix("i finished ") {
      let label = String(question.dropFirst("i finished ".count)).trimmingCharacters(in: .punctuationCharacters)
      return events(callId: callId, deltas: [], ending: .tool(name: "set_progress", input: ["treeId": .string(treeId), "nodeId": .string(step(label)),
                                                                                             "status": "complete"]), after: 0)
    }
    if answered { return events(callId: callId, deltas: [], ending: .completed, after: 0) }
    let open = steps.filter { (try? $0.member("state").asString()) == "available" }.compactMap { try? $0.member("label").asString() }
    let words = open.count > 1 ? "\(open[0]). It’s open now, and \(open[1]) can wait." : "\(open.first ?? "Start at the top"). It’s open now."
    let slow = lowered.contains("take your time")
    let pieces = words.split(separator: " ").map(String.init)
    let deltas = slow ? Array(repeating: "Still reading your roadmap. ", count: 60)
      : pieces.enumerated().map { $0.offset == pieces.count - 1 ? $0.element : $0.element + " " }
    return events(callId: callId, deltas: deltas, ending: .completed, after: slow ? 250 : 0, lead: slow ? .after(.seconds(6)) : .none)
  }

  // What a part of the first content tells after its lead, none for the question.
  // A context block: its lead, then its canonical JSON object. The earlier conversation's block is an array, so it is not one.
  static func told(_ text: String) -> JSON? {
    guard let newline = text.firstIndex(of: "\n"), let read = try? JSON(parsing: Array(text[text.index(after: newline)...].utf8)),
          case .object = read else { return nil }
    return read
  }

  // A round of a turn asked from the New step form, by its story: a fill with no words after it, a question back, a fill
  // refused and then why, words too long for the form's band slot, or a fill held until the turn is stopped.
  func drafting(_ callId: String, _ question: String, answered: Bool, refused: Bool, treeId: String, kinds: [JSON], step: (String?) -> String) -> AiResponse {
    let said = { (words: String) -> AiResponse in
      let pieces = words.split(separator: " ").map(String.init)
      return self.events(callId: callId, deltas: pieces.enumerated().map { $0.offset == pieces.count - 1 ? $0.element : $0.element + " " }, ending: .completed, after: 0)
    }
    let fill = { (input: JSON, lead: Lead) -> AiResponse in
      self.events(callId: callId, deltas: [], ending: .tool(name: "draft_step", input: input), after: 0, lead: lead)
    }
    let learn = (kinds.first { (try? $0.member("label").asString()) == "Learn" }).flatMap { try? $0.member("id").asString() } ?? ""
    let about = "How to reduce sail area safely in stronger wind."
    if question.contains("make it need and open") {
      guard answered else { return fill(["treeId": .string(treeId), "requires": [.string(step("Read the wind"))], "opens": [.string(step("Read the wind"))]], .none) }
      return said(refused ? "Read the wind can’t come both before and after this step, so nothing changed. Pick one side for it." : "")
    }
    if answered { return said("") }
    if question.contains("draft this step") {
      return fill(["treeId": .string(treeId), "description": .string(about), "kind": .string(learn), "requires": [.string(step("Read the wind"))],
                   "opens": [.string(step("Leave the dock"))]], .none)
    }
    if question.contains("reefing") && !question.contains("practise") {
      return fill(["treeId": .string(treeId), "label": "Reefing basics", "description": .string(about), "kind": .string(learn),
                   "requires": [.string(step("Read the wind"))]], .none)
    }
    if question.contains("make it open leave the dock") { return fill(["treeId": .string(treeId), "opens": [.string(step("Leave the dock"))]], .untilStopped) }
    if question.contains("stronger wind") { return said("Reefing or heaving to? Each is a step of its own.") }
    if question.contains("practise reefing") {
      return said("Start on a calm day at the mooring, then reef under way in a light breeze. Practise the slab reef first: ease the vang, lower the "
        + "halyard to the mark, hook the tack, tension the reefing line, and hoist again. Time yourself, and repeat until it takes under two minutes. "
        + "Then try it on each tack, and once with someone else at the helm.")
    }
    return said("Tell me what the step is for, and I’ll fill it in.")
  }

  // The proposal a story makes of Learn to sail, by its steps' and kinds' names as the context gives them, and the words that
  // follow it; none for a question that tells no such story.
  func proposal(_ question: String, photo: Bool, steps: [JSON], kinds: [JSON], step: (String?) -> String) -> (changes: [JSON], words: String)? {
    let kind = { (label: String) -> String in
      (kinds.first { (try? $0.member("label").asString()) == label }).flatMap { try? $0.member("id").asString() } ?? ""
    }
    let instructor: JSON = ["op": "add_step", "ref": "new:instructor", "label": "Sail with an instructor", "kind": .string(kind("Build")),
                            "prerequisites": [.string(step("Sail a triangle"))]]
    let rig: JSON = ["op": "describe", "nodeId": .string(step("Rig the boat")), "description": "Step the mast, bend on the sails, then check every line before launch."]
    if photo {
      let after = step("Leave the dock")
      let lessons = ["Sail with an instructor", "Capsize drill", "Man overboard", "Heave to"].enumerated().map { (at, label) -> JSON in
        ["op": "add_step", "ref": .string("new:lesson-\(at)"), "label": .string(label), "prerequisites": [.string(after)]]
      }
      return (lessons, "Six lessons. Two match steps you have; four are new. They would follow Leave the dock.")
    }
    if question.contains("night sail") {
      let night: JSON = ["op": "add_step", "ref": "new:night", "label": "Night sail", "prerequisites": ["new:instructor"]]
      return ([instructor, night, ["op": "connect", "nodeId": .string(step("Sail solo")), "prerequisiteId": "new:instructor"],
               ["op": "connect", "nodeId": .string(step("Sail solo")), "prerequisiteId": "new:night"],
               ["op": "disconnect", "nodeId": .string(step("Sail solo")), "prerequisiteId": .string(step("Sail a triangle"))], rig],
              "A night sail fits after the supervised one. Here is one suggestion with both.")
    }
    if question.contains("remove rig the boat") {
      return ([["op": "remove_step", "nodeId": .string(step("Rig the boat"))]], "Rig the boat is folded into Leave the dock already. Here is its removal.")
    }
    guard question.contains("supervised sail") else { return nil }
    return ([instructor, ["op": "connect", "nodeId": .string(step("Sail solo")), "prerequisiteId": "new:instructor"],
             ["op": "disconnect", "nodeId": .string(step("Sail solo")), "prerequisiteId": .string(step("Sail a triangle"))], rig],
            "Sail solo comes soon after your first triangle, which is a big jump. Add a supervised sail first, and rewrite Rig the boat’s description.")
  }

  // When a round's first words or call come: at once, a while after the round began, or only once its turn is stopped.
  enum Lead {
    case none
    case after(Duration)
    case untilStopped
  }

  // A round's events, each `pauseMs` after the one before, and the first after its lead.
  func events(callId: String, deltas: [String], ending: Ending, after pauseMs: Int, lead: Lead = .none) -> AiResponse {
    var played: [(String, JSON)] = [("started", ["callId": .string(callId), "served": "medium", "maxTokens": 2_000])]
    played += deltas.map { ("text", ["delta": .string($0)]) }
    let text = deltas.joined()
    let message: JSON
    let stop: String
    switch ending {
    case .completed:
      message = ["role": "assistant", "parts": text.isEmpty ? [] : [["text": .string(text)]], "carry": "wm-carry.v1.played"]
      stop = "completed"
    case .tool(let name, let input):
      let call: JSON = ["id": "played-1", "name": .string(name), "input": input]
      played.append(("toolCall", call))
      message = ["role": "assistant", "parts": [["toolCall": call]], "carry": "wm-carry.v1.played"]
      stop = "tool_calls"
    }
    played.append(("ended", ["stop": .string(stop), "message": message, "charged": "0.001", "allowance": allowanceJSON]))
    let pace = pauseMs > 0 ? Duration.milliseconds(pauseMs) : self.pace
    let bytes = AsyncThrowingStream<[UInt8], Error> { continuation in
      let task = Task {
        for (index, (name, data)) in played.enumerated() {
          if index == 1 { await self.wait(lead) }
          if index > 0 { try? await Task.sleep(for: pace) }
          continuation.yield(Array("id: \(index + 1)\nevent: \(name)\ndata: \(data.jcsText)\n\n".utf8))
        }
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
    return AiResponse(status: 200, contentType: "text/event-stream", bytes: bytes)
  }

  func wait(_ lead: Lead) async {
    switch lead {
    case .none: return
    case .after(let delay): try? await Task.sleep(for: delay)
    case .untilStopped: await withCheckedContinuation { held.append($0) }
    }
  }

  // A turn stopped (`RoadmapCoach.stop`), or every request dropped as the seat changes: the rounds held until then go on.
  func stopped() {
    let released = held
    held = []
    released.forEach { $0.resume() }
  }

  func cancel() { stopped() }

  // The photo a Debug launch hands Choose File in place of the system's importer (`-coach-photo`): a page of lines, as a
  // photographed syllabus reads (11.16b, 11.16c).
  static func photo(_ arguments: [String] = ProcessInfo.processInfo.arguments) -> Data? {
    guard arguments.contains("-coach-photo") else { return nil }
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    return UIGraphicsImageRenderer(size: CGSize(width: 300, height: 400), format: format).image { context in
      UIColor(RoadmapPalette.raised).setFill()
      context.fill(CGRect(x: 0, y: 0, width: 300, height: 400))
      UIColor(RoadmapPalette.inkDim).setFill()
      for line in 0..<9 { context.fill(CGRect(x: 30, y: 40 + line * 38, width: line.isMultiple(of: 3) ? 240 : 180, height: 10)) }
    }.jpegData(compressionQuality: 0.8)
  }

  // Why a Debug launch has every Apply in a review refused (`-coach-refuse arriving`, `heldDelete` or `gone`), for the boards
  // of a refused Apply (11.14b to 11.14d), which the model server cannot bring about: a roadmap still arriving, a cap held by
  // deletes, a roadmap deleted elsewhere.
  static func refused(_ arguments: [String] = ProcessInfo.processInfo.arguments) -> ProposalWords.Refused? {
    let named = arguments.firstIndex(of: "-coach-refuse").flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
    return switch named {
    case "arriving": .arriving
    case "heldDelete": .heldDelete
    case "gone": .gone
    default: nil
    }
  }

  static func json(_ status: Int, _ value: JSON) -> AiResponse {
    AiResponse(status: status, contentType: "application/json", bytes: AsyncThrowingStream { continuation in
      continuation.yield(value.jcs)
      continuation.finish()
    })
  }
}
#endif

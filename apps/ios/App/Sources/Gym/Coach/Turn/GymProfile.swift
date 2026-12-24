import Foundation
import Agent
import DomainKit
import GymDomain
import SyncCore

// Gym's profile for the Coach engine, for each seat (gym Coach on the AI service §3): catalog/3's tools the seat is offered,
// each strict as the catalog states it, the words every app ships (packages/api-contract/gym/coach, which the bundle carries
// under gym/coach), the limits of phone-hosted Coach abilities Appendix A, and the groups the gate allows once. The engine
// builds the first content around what the host gives it, so the words of the history and the setting are put together
// here, as web's profile puts them together.
struct GymProfile {
  static let name = "gym.coach"
  static let version = 1

  let catalog: Catalog
  let prompt: String
  let firstContent: JSON
  let refusals: JSON

  init(bundle: Bundle = .main, catalog: Catalog = .gym) throws {
    let file = { (name: String, kind: String) throws -> [UInt8] in
      guard let url = bundle.url(forResource: name, withExtension: kind, subdirectory: "gym/coach") else { throw CocoaError(.fileNoSuchFile) }
      return [UInt8](try Data(contentsOf: url))
    }
    self.catalog = catalog
    prompt = String(decoding: try file("prompt", "md"), as: UTF8.self)
    firstContent = try JSON(parsing: try file("first-content", "json"))
    refusals = try JSON(parsing: try file("refusals", "json"))
  }

  // The profile a turn under this seat runs: the anonymous seat is offered what needs no account, at low effort.
  func profile(seat: DomainKit.Seat) throws -> Profile {
    let tools = catalog.offered(seat: seat)
    let offered = Set(tools.map(\.name))
    let groups: [JSON] = [
      ("routine-proposal", ["propose_routine_change", "propose_routine_removal"], "one-proposal"),
      ("workout-proposal", ["propose_workout_change"], "one-proposal"),
      ("note", ["save_note"], "one-note"),
    ].filter { $0.1.allSatisfy(offered.contains) }.map { name, members, code in
      ["name": .string(name), "tools": .array(members.map { .string($0) }), "maxSuccesses": 1, "code": .string(code)]
    }
    return try Profile([
      "name": .string(Self.name), "version": .number(.init(Self.version)), "label": "coach",
      "system": [.string(prompt)],
      "firstContent": ["historyPrefix": "", "contextPrefix": "", "questionPrefix": "",
                       "emptyQuestion": try firstContent.member("pictureOnlyQuestion")],
      "refusals": .object(try sentences()),
      "tools": .array(tools.map { ability in
        ["name": .string(ability.name), "description": .string(ability.description), "input": ability.input,
         "countsAsWrite": .bool(ability.kind == .add), "strict": .bool(ability.strict)]
      }),
      "groups": .array(groups),
      "model": "large", "effort": seat == .bound ? "medium" : "low",
      "output": ["maxTokens": 2_000, "minTokens": 1_024],
      "limits": ["modelCalls": 8, "abilityCalls": 12, "writes": 6],
    ])
  }

  // The earlier conversation as one block, oldest first, each line under its speaker's name; nothing when there is none.
  func history(_ lines: [CoachMessage]) throws -> String {
    guard !lines.isEmpty else { return "" }
    let earlier = try firstContent.member("earlierConversation")
    return try earlier.member("marker").asString()
      + lines.map { "\n\n" + (try earlier.member($0.role.rawValue).asString()) + ": " + $0.text }.joined()
  }

  // The setting of a question: which workout is open, since the model would not know to look; nothing when none is.
  func setting(openWorkout: Session?) throws -> [String] {
    guard let openWorkout else { return [] }
    return [try firstContent.member("openWorkout").asString().replacingOccurrences(of: "{sessionId}", with: openWorkout.id.description)]
  }

  // The sentence beside each code the model may read. The gate's codes are the words' own; `one-proposal` names no target,
  // since one code answers both groups. `invalid-input` and the executor's own codes have no sentence in the words, so the
  // model reads the code alone.
  func sentences() throws -> JSON.Object {
    var said = JSON.Object()
    for (code, sentence) in try refusals.asObject().members {
      said[code] = code == "one-proposal" ? .string(try sentence.asString().replacingOccurrences(of: "{target}", with: "routine or workout")) : sentence
    }
    for code in AbilityRefusal.allCases.map(\.rawValue) where said[code] == nil { said[code] = "" }
    return said
  }
}

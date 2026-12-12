import Foundation
import Agent
import DomainKit
import RoadmapDomain
import SyncCore

// Roadmap Coach §8, engine D-3: roadmap's profile for the Coach engine, as plain data. Its words are the contract's files,
// which the app carries as they are (packages/api-contract/roadmap/coach); its tools are catalog roadmap/1's abilities: the
// reads, `list_trees` in a conversation about all roadmaps, the direct writes in one about a roadmap of the person's own, and
// `propose_roadmap_change` in both; or, in a turn asked from the New step form, the reads and `draft_step` alone, each strict
// as the catalog states it, since the AI service takes a tool that does not say as strict. The model class, effort, output and
// limits are §8's. It names no group: the tool host keeps a turn to one proposal a roadmap (§8).
struct CoachProfile {
  // The words a turn's model reads (first-content.json and refusals.json beside the prompt).
  struct Words: Decodable {
    struct Leads: Decodable {
      let roadmap: String
      let allRoadmaps: String
      let newStep: String
    }
    struct Earlier: Decodable {
      let marker: String
    }
    let contextLeads: Leads
    let earlierConversation: Earlier
    let pictureOnlyQuestion: String
  }

  static let name = "roadmap.coach"
  static let version = 1
  static let label = "roadmap.coach.turn"
  // §8: the earlier conversation the first content carries, at most 24 turns and 24,000 bytes.
  static let historyTurns = 24
  static let historyBytes = 24_000

  let prompt: String
  let words: Words
  let refusals: [String: String]
  // Each ability of catalog roadmap/1 as the model reads it, by name: its description and input schema.
  let described: [String: (description: String, input: JSON)]

  // The words as the app's bundle carries them, in its `coach` folder, and the catalog beside them.
  init(bundle: Bundle = .main) throws {
    let file = { (name: String, kind: String, folder: String?) throws -> Data in
      guard let url = bundle.url(forResource: name, withExtension: kind, subdirectory: folder) else { throw CocoaError(.fileNoSuchFile) }
      return try Data(contentsOf: url)
    }
    prompt = String(decoding: try file("prompt", "md", "coach"), as: UTF8.self)
    words = try JSONDecoder().decode(Words.self, from: try file("first-content", "json", "coach"))
    refusals = try JSONDecoder().decode([String: String].self, from: try file("refusals", "json", "coach"))
    let catalog = try JSON(parsing: Array(try file("catalog", "json", nil)))
    described = Dictionary(uniqueKeysWithValues: try catalog.member("abilities").asArray().map { ability in
      (try ability.member("name").asString(), (try ability.member("description").asString(), try ability.member("input")))
    })
  }

  // The profile of a turn under `seat`, about one roadmap (`about`) or all of the person's: the reads, the direct writes in a
  // roadmap Coach `writes` in, the person's own, and a proposal there or about any roadmap of theirs. A turn `drafting`, asked
  // from the New step form, is offered the reads of its roadmap and `draft_step`, so nothing lands behind the form.
  func profile(seat: Agent.Seat.Kind, about: String?, writes: Bool, drafting: Bool = false) throws -> Profile {
    let offered = Catalog.roadmap.abilities.filter { ability in
      if drafting { return ability.agent == .drafts || (ability.agent == .runs && ability.kind == .read && ability.name != "list_trees") }
      if ability.agent == .proposes { return about == nil || writes }
      guard ability.agent == .runs else { return false }
      if ability.name == "list_trees" { return about == nil }
      return ability.kind == .read || (about != nil && writes)
    }
    let tools: [JSON] = offered.map { ability in
      ["name": .string(ability.name), "description": .string(described[ability.name]?.description ?? ""),
       "input": described[ability.name]?.input ?? ability.input, "countsAsWrite": .bool(ability.kind != .read), "strict": .bool(ability.strict)]
    }
    let value: JSON = [
      "name": .string(Self.name), "version": JSON(Self.version), "system": [.string(prompt)],
      "firstContent": ["historyPrefix": "", "contextPrefix": "", "questionPrefix": "", "emptyQuestion": .string(words.pictureOnlyQuestion)],
      "refusals": .object(JSON.Object(uniqueKeysWithValues: refusals.map { ($0.key, JSON.string($0.value)) })),
      "tools": .array(tools), "groups": [], "model": "large", "effort": seat == .bound ? "medium" : "low",
      "output": ["maxTokens": 2_000, "minTokens": 1_024], "label": .string(Self.label),
      "limits": ["modelCalls": 8, "abilityCalls": 12, "writes": 6],
    ]
    return try Profile(value)
  }

  // The earlier conversation as one block: its marker, then the last 24 turns in canonical form, oldest first, each message
  // under its speaker, so no text it holds reads as a line of its own; fewer from the oldest where the block passes 24,000
  // bytes; nothing where there is none.
  func history(_ messages: [CoachMessage]) -> String {
    var kept: [JSON] = messages.suffix(Self.historyTurns * 2).map { ["speaker": .string($0.isCoach ? "coach" : "person"), "text": .string($0.text)] }
    let block = { words.earlierConversation.marker + "\n" + JSON.array(kept).jcsText }
    while !kept.isEmpty, block().utf8.count > Self.historyBytes { kept.removeFirst() }
    return kept.isEmpty ? "" : block()
  }

  // The context as the model reads it: its lead, then the context in canonical form.
  func context(_ told: JSON, about: String?) -> String {
    (about == nil ? words.contextLeads.allRoadmaps : words.contextLeads.roadmap) + "\n" + told.jcsText
  }

  // The New step form's draft as the model reads it after the context: its lead, then the draft in canonical form.
  func context(draft told: JSON) -> String {
    words.contextLeads.newStep + "\n" + told.jcsText
  }
}

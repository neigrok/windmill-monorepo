import Agent
import SyncCore
import Testing

// D-3: a profile's tools as a round sends them to the AI service (AI service §6.2).
struct ProfileTests {
  @Test func aToolSaysStrictOnlyWhereItsProductSays() throws {
    func tool(_ name: String, strict: JSON?) -> JSON {
      let members: [(String, JSON)] = [("name", .string(name)), ("description", "Reads."), ("input", ["type": "object"]), ("countsAsWrite", false)]
      return .object(.init(uniqueKeysWithValues: members + (strict.map { [("strict", $0)] } ?? [])))
    }
    let profile = try Profile([
      "name": "product.coach", "version": 1, "label": "coach", "system": ["Be brief."], "model": "large", "effort": "low",
      "limits": ["modelCalls": 8, "abilityCalls": 12, "writes": 6], "output": ["maxTokens": 2_000, "minTokens": 1_024],
      "firstContent": ["historyPrefix": "", "contextPrefix": "", "questionPrefix": "", "emptyQuestion": "What is in this picture?"],
      "refusals": ["not-offered": "Not offered."], "groups": [],
      "tools": [tool("held", strict: true), tool("loose", strict: false), tool("unsaid", strict: nil)],
    ])
    #expect(try profile.request(messages: []).member("tools") == [
      ["name": "held", "description": "Reads.", "input": ["type": "object"], "strict": true],
      ["name": "loose", "description": "Reads.", "input": ["type": "object"], "strict": false],
      ["name": "unsaid", "description": "Reads.", "input": ["type": "object"]],
    ])
    #expect(profile.tools.map(\.strict) == [true, false, nil])
  }
}

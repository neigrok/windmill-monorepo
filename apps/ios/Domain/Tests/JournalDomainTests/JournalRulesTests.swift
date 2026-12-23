import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncSchema
import Testing

struct JournalRulesTests {
  @Test func everySharedFileHasARunner() throws {
    let handled = ["domain/echo-quotes.json", "domain/page-actions.json", "domain/rules.json", "domain/values.json", "talk/pauses.json",
                   "talk/saves.json"].map { "journal/" + $0 }
    // TalkTests.story runs every file of Talk's stories folder.
    let stories = "journal/talk/takes/"
    // Journal's own registry and corpus are the engine's: the sync reference reads and replays them.
    let rails = "journal/sync/"
    let files = try Contract.files(under: "journal")
    #expect(files.filter { !$0.hasPrefix(stories) && !$0.hasPrefix(rails) } == handled)
    #expect(files.contains { $0.hasPrefix(stories) }, "the stories folder holds no story")
  }

  @Test func theBookIsThePinnedOne() throws {
    try RuleBookParity.check(JournalRules.book, file: "journal/domain/rules.json")
  }

  @Test func everyCodeMapsAndEveryLocalRuleHasVectors() throws {
    try RuleBookCheck.check(JournalRules.book, refusal: JournalRefusal.self, vectors: "journal/domain/values.json",
      actionVectors: ["journal/domain/page-actions.json"])
  }

  @Test func aPageMatchesTheRegistry() throws {
    let day = try #require(LocalDay("2026-10-01"))
    try RegistryCheck.entity(Page.self, sample: Page(day: day, document: PageDocument(body: "A line", mood: 4, energy: 8, source: "spoken")),
      book: JournalRules.book, registry: Journal.registry)
  }

  @Test func stateMatchesTheRegistry() throws {
    try RegistryCheck.entity(JournalState.self, sample: JournalState(retiring: ["placeholder", "privacyLine", "firstPage", "scales"]),
      book: JournalRules.book, registry: Journal.registry)
  }

  @Test(arguments: try Contract.vectors("journal/domain/values.json"))
  func value(_ vector: Vector) throws {
    let actual = try Self.value(vector)
    #expect(actual == vector.expect, "\(vector)\n  got    \(actual.jcsText)\n  expect \(vector.expect.jcsText)")
  }

  @Test(arguments: try Contract.vectors("journal/domain/echo-quotes.json"))
  func echoQuote(_ vector: Vector) throws {
    let input = vector.input
    let range = EchoQuote.locate(body: try input.member("body").asString(), text: try input.member("text").asString(),
      occurrenceHint: try input["occurrenceHint"].map { Int(try $0.asInteger()) })
    let actual: JSON = ["range": range.map { .array([JSON($0.lowerBound), JSON($0.upperBound)]) } ?? .null]
    #expect(actual == vector.expect, "\(vector)\n  got    \(actual.jcsText)\n  expect \(vector.expect.jcsText)")
  }

  @Test(arguments: try Contract.vectors("journal/domain/page-actions.json"))
  func action(_ vector: Vector) throws {
    let input = try vector.input.member("input")
    let actual: JSON
    switch try vector.input.member("action").asString() {
    case "SavePage":
      let save = SavePage(day: try Self.day(input), document: try PageDocument(form: input.member("document")),
        typedOver: try PageDocument(form: input.member("typedOver")))
      actual = try Self.decision(save, vector)
    case "DeletePage": actual = try Self.decision(DeletePage(day: Self.day(input)), vector)
    case "RetireJournalInvitation": actual = try Self.decision(RetireJournalInvitation(input.member("field").asString()), vector)
    case let name: throw ContractError("no journal action \(name)")
    }
    #expect(actual == vector.expect, "\(vector)\n  got    \(actual.jcsText)\n  expect \(vector.expect.jcsText)")
  }

  static func value(_ vector: Vector) throws -> JSON {
    let input = vector.input
    guard input["op"] == nil else {
      guard input["op"] == "deviceRow" else { throw ContractError("\(vector): no journal value operation of that name") }
      let name = try input.member("row").asString()
      guard let row = Journal.registry.product("journal")?.device.first(where: { $0.name == name }), let value = row.value else {
        throw ContractError("the journal registry declares no value of a device row \(name)")
      }
      return ["admitted": .bool(value.admits(try input.member("value")))]
    }

    do {
      return try ProductCorpus(JournalRules.book).value(vector)
    } catch is DecodeError {
      return ["error": true]
    }
  }

  static func day(_ input: JSON) throws -> LocalDay {
    guard let day = LocalDay(try input.member("day").asString()) else { throw ContractError("invalid journal vector day") }
    return day
  }

  static func decision<A: Action>(_ action: A, _ vector: Vector) throws -> JSON where A.Result == Void, A.Refusal == JournalRefusal {
    try ProductCorpus(JournalRules.book, savesOf: Page.type).decision(of: action, vector, result: { _ in .null }, refusal: \.form)
  }
}

extension PageDocument {
  init(form json: JSON) throws {
    let answer = { (name: String) throws -> Int? in
      let value = try json.member(name)
      return value.isNull ? nil : Int(try value.asInteger())
    }
    self.init(body: try json.member("body").asString(), mood: try answer("mood"), energy: try answer("energy"),
              source: try json.member("source").asString())
  }
}

extension JournalRefusal {
  var form: JSON {
    switch self {
    case .invalid(let violation): ["invalid": violation.form]
    case .tooLarge: ["tooLarge": true]
    case .other(let refused): ["other": refused.form]
    }
  }
}

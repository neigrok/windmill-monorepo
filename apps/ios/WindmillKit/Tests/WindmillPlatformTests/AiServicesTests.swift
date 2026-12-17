import Foundation
import Testing
import SyncCore
@testable import WindmillPlatform

// The answers model claims every case of packages/api-contract/ai-services, compared whole in the contract's forms.
@Suite struct AiServicesTests {
  @Test func claimsEverySharedFile() throws {
    let files = try FileManager.default.contentsOfDirectory(atPath: Self.contract().path(percentEncoded: false))

    #expect(files.filter { $0.hasSuffix(".json") }.sorted()
      == ["answering.json", "asks.json", "choices.json", "put-replies.json", "settings.json", "sign-in-merge.json"])
  }

  @Test func aPersonsAnswerIsThePhonesSignedOutAndWaitsForTheAccountSignedIn() throws {
    for (name, input, expect) in try Self.cases("answering.json") {
      let copy = try AiDeviceCopy(json: input.member("device"))
      let feature = try Self.feature(input.member("feature"))
      let position = try Self.position(input.member("answer"))
      let now = try input.member("at").asInteger()
      let account = try input.member("account").nullable { try $0.asString() }

      let change = copy.answer(feature, position, at: now, account: account)

      let actual: JSON = ["device": change.copy.json, "write": change.writes.first?.json ?? .null, "dropped": Self.json(change.dropped)]
      #expect(actual == expect, "\(name)")
      #expect(change.writes.count <= 1, "\(name)")
      #expect(change.writes.allSatisfy { write in account.map { change.copy.writes(owedTo: $0).contains(write) } ?? false }, "\(name) owes its write")
    }
  }

  @Test func theAccountsAnswersMergeFeatureByFeature() throws {
    for (name, input, expect) in try Self.cases("sign-in-merge.json") {
      let copy = try AiDeviceCopy(json: input.member("device"))
      let account = try input.member("account").member("id").asString()
      let held = try AiServiceAnswers(json: input.member("account").member("answers"))

      let change = copy.merge(held, of: account)

      let actual: JSON = ["device": change.copy.json, "writes": .array(change.writes.map(\.json)), "dropped": Self.json(change.dropped)]
      #expect(actual == expect, "\(name)")
      #expect(change.copy.writes(owedTo: account) == change.writes, "\(name) owes what it writes")
    }
  }

  @Test func aSignInKeepsOnlyWhatWasGivenSignedOutOrWaitsForThatAccount() {
    let kept = AiDeviceCopy(answers: AiServiceAnswers(coach: .answered(.on, at: 1_000), talk: .answered(.on, at: 2_000), echoes: .answered(.off, at: 3_000)),
                            givenSignedOut: [.talk], pending: AiDeviceCopy.Pending(features: [.echoes], account: "account-A"))

    let sameAccount = kept.signIn("account-A")
    let anotherAccount = kept.signIn("account-B")

    #expect(sameAccount == AiDeviceCopy.Change(
      copy: AiDeviceCopy(answers: AiServiceAnswers(coach: .unasked, talk: .answered(.on, at: 2_000), echoes: .answered(.off, at: 3_000)),
                         givenSignedOut: [.talk], pending: AiDeviceCopy.Pending(features: [.echoes], account: "account-A")),
      writes: [AiWrite(feature: .echoes, answer: .off, answeredAt: 3_000)], dropped: []))
    #expect(anotherAccount == AiDeviceCopy.Change(
      copy: AiDeviceCopy(answers: AiServiceAnswers(coach: .unasked, talk: .answered(.on, at: 2_000), echoes: .unasked), givenSignedOut: [.talk], pending: nil),
      writes: [], dropped: [.echoes]))
  }

  @Test func aWritesReplyIsAdoptedUnlessTheFeatureWasAnsweredSince() throws {
    for (name, input, expect) in try Self.cases("put-replies.json") {
      let copy = try AiDeviceCopy(json: input.member("device"))
      let account = try input.member("account").asString()
      let written = try input.member("written")
      let write = AiWrite(feature: try Self.feature(written.member("feature")), answer: try Self.position(written.member("answer")),
                          answeredAt: try written.member("answeredAt").asInteger())
      let reply = try AiServiceAnswers(json: input.member("reply"))

      let adopted = copy.adopt(reply, to: write, of: account)

      let actual: JSON = ["device": adopted.json]
      #expect(actual == expect, "\(name)")
    }
  }

  @Test func eachUseRaisesTheAskOfItsOwnFeatureOnly() throws {
    for (name, input, expect) in try Self.cases("asks.json") {
      let answers = try AiServiceAnswers(json: input.member("answers"))
      let use = try #require(AiFeatureUse(rawValue: input.member("use").asString()), "\(name)")

      let ask = answers.ask(at: use)

      let actual: JSON = ["ask": ask.map { ["feature": .string($0.feature.rawValue), "kind": .string($0.kind.rawValue)] } ?? .null]
      #expect(actual == expect, "\(name)")
    }
  }

  @Test func eachChoiceAnswersOnlyWhatItsAskOffers() throws {
    for (name, input, expect) in try Self.cases("choices.json") {
      let kind = try #require(AiAsk.Kind(rawValue: input.member("ask").member("kind").asString()), "\(name)")
      let ask = AiAsk(feature: try Self.feature(input.member("ask").member("feature")), kind: kind)
      let choice = try #require(AiAskChoice(rawValue: input.member("choice").asString()), "\(name)")

      let actual: JSON
      do {
        let answer = try ask.answer(for: choice)
        actual = ["answer": answer.map { .string($0.rawValue) } ?? .null]
      } catch {
        actual = ["error": true]
      }

      #expect(actual == expect, "\(name)")
    }
  }

  @Test func settingsDrawsASwitchPerFeatureOnOnlyWhereItIsOn() throws {
    for (name, input, expect) in try Self.cases("settings.json") {
      let switches = try AiServiceAnswers(json: input.member("answers")).switches

      let actual: JSON = ["switches": .array(switches.map { ["feature": .string($0.feature.rawValue), "on": .bool($0.on)] })]
      #expect(actual == expect, "\(name)")
    }
  }

  @Test func theFormsRefuseAnAnswerWhoseTimeOrOriginDisagreesWithIt() {
    let coachOn = AiServiceAnswers.unasked.with(.coach, .answered(.on, at: 1_797_000_000_000)).json

    #expect(throws: JSONError.self) { try AiAnswer(json: ["answer": "unasked", "answeredAt": 1_797_000_000_000]) }
    #expect(throws: JSONError.self) { try AiAnswer(json: ["answer": "on", "answeredAt": .null]) }
    #expect(throws: JSONError.self) {
      try AiDeviceCopy(json: ["answers": AiServiceAnswers.unasked.json, "givenSignedOut": [], "pending": ["account": "account-A", "features": []]])
    }
    #expect(throws: JSONError.self) { try AiDeviceCopy(json: ["answers": AiServiceAnswers.unasked.json, "givenSignedOut": ["coach"], "pending": .null]) }
    #expect(throws: JSONError.self) {
      try AiDeviceCopy(json: ["answers": coachOn, "givenSignedOut": ["coach"], "pending": ["account": "account-A", "features": ["coach"]]])
    }
  }

  @Test func aCopyKeptBeforeOriginsWereRecordedReadsAsMirroredAndNeverCarriesIntoAnotherAccount() throws {
    let kept = try AiDeviceCopy(json: ["answers": AiServiceAnswers.unasked.with(.coach, .answered(.on, at: 1_797_000_000_000)).json, "pending": .null])

    let change = kept.merge(.unasked, of: "account-B")

    #expect(kept.givenSignedOut == [])
    #expect(change == AiDeviceCopy.Change(copy: .empty, writes: [], dropped: []))
  }

  // packages/api-contract/ai-services, from this file's place in the repository.
  static func contract() -> URL {
    URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .appending(path: "packages/api-contract/ai-services")
  }

  // A file's cases as `(name, input, expect)`, each name its own.
  static func cases(_ file: String) throws -> [(String, JSON, JSON)] {
    let cases = try JSON(parsing: Array(Data(contentsOf: contract().appending(path: file)))).asArray()
    let named = try cases.map { (try $0.member("name").asString(), try $0.member("input"), try $0.member("expect")) }

    #expect(!named.isEmpty, "\(file) holds cases")
    #expect(Set(named.map(\.0)).count == named.count, "\(file) names each case once")
    return named
  }

  static func feature(_ json: JSON) throws -> AiFeature {
    try #require(AiFeature(rawValue: json.asString()))
  }

  static func position(_ json: JSON) throws -> AiPosition {
    try #require(AiPosition(rawValue: json.asString()))
  }

  static func json(_ features: [AiFeature]) -> JSON {
    .array(features.map { .string($0.rawValue) })
  }
}

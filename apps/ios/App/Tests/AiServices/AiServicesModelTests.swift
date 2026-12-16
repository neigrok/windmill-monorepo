import Foundation
import Testing
import SyncCore
import SyncEngine
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The account's door as a test plays it: each account's answers as the server keeps them, the newest answer winning, and
// every request in order. Unreachable, each request fails as offline and changes nothing.
@MainActor final class PlayedAiServicesDoor: AiServicesDoor {
  var held: [String: AiServiceAnswers] = [:]
  var reachable = true
  var requests: [String] = []
  // Runs while a read is in flight, before it is answered.
  var reading: (@MainActor () -> Void)?

  func read(for account: String) async throws -> AiServiceAnswers {
    requests.append("GET \(account)")
    reading?()
    guard reachable else { throw AiServicesFailure.offline }
    return held[account] ?? .unasked
  }

  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers {
    requests.append("PUT \(account) \(write.feature.rawValue) \(write.answer.rawValue) \(write.answeredAt)")
    guard reachable else { throw AiServicesFailure.offline }

    let stored = held[account] ?? .unasked
    if write.answered.isNewer(than: stored.answer(write.feature)) { held[account] = stored.with(write.feature, write.answered) }
    return held[account] ?? .unasked
  }
}

extension AiServicesModel {
  // A phone whose answers stand on for `features` and unasked for the rest, keeping nothing: the rooms' tests that send to
  // Coach, press Talk or open the journal past the ask.
  static func answered(on features: [AiFeature]) -> AiServicesModel {
    let model = AiServicesModel()
    for feature in features { model.turn(feature, on: true) }
    return model
  }

  // The same answers kept in `preferences`, for an app built over them, which reads its own.
  static func keep(answeredOn features: [AiFeature], in preferences: UserDefaults) {
    preferences.set(answered(on: features).copy.json.jcsText, forKey: key)
  }
}

@MainActor struct AiServicesModelTests {
  // The answers as a short line, feature by feature: what a test compares whole.
  static func line(_ copy: AiDeviceCopy) -> String {
    let answers = AiFeature.allCases.map { feature in
      switch copy.answers.answer(feature) {
      case .unasked: "\(feature.rawValue)=unasked"
      case .answered(let position, let at): "\(feature.rawValue)=\(position.rawValue)@\(at)"
      }
    }
    let pending = copy.pending.map { " pending \($0.account): " + $0.features.map(\.rawValue).joined(separator: ",") } ?? ""
    return answers.joined(separator: " ") + pending
  }

  @Test func aSignInMergesTheAccountsAnswersAndWritesThePhonesWhereTheAccountHasNone() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .unasked, talk: .answered(.off, at: 1_000), echoes: .unasked)
    let services = AiServicesModel(door: door, clock: SimClock(wallMs: 5_000))

    services.turn(.coach, on: true)
    services.turn(.talk, on: true)

    services.accountChanged(to: "account-A")
    await services.read()

    #expect(Self.line(services.copy) == "coach=on@5000 talk=off@1000 echoes=unasked")
    #expect(door.requests == ["GET account-A", "PUT account-A coach on 5000"])
  }

  @Test func anAnswerSignedInWaitsAcrossLaunchesUntilItsWriteLands() async throws {
    let door = PlayedAiServicesDoor()
    let preferences = try #require(UserDefaults(suiteName: UUID().uuidString))
    let clock = SimClock(wallMs: 5_000)
    let services = AiServicesModel(door: door, preferences: preferences, clock: clock)
    services.accountChanged(to: "account-A")
    await services.read()

    door.reachable = false
    services.turn(.echoes, on: true)
    await services.delivery?.value

    let relaunched = AiServicesModel(door: door, preferences: preferences, clock: clock)
    #expect(Self.line(relaunched.copy) == "coach=unasked talk=unasked echoes=on@5000 pending account-A: echoes")

    door.reachable = true
    relaunched.accountChanged(to: "account-A")
    await relaunched.read()

    #expect(Self.line(relaunched.copy) == "coach=unasked talk=unasked echoes=on@5000")
    #expect(Self.line(AiServicesModel(door: door, preferences: preferences, clock: clock).copy) == "coach=unasked talk=unasked echoes=on@5000")
    #expect(door.requests == ["GET account-A", "PUT account-A echoes on 5000", "GET account-A", "PUT account-A echoes on 5000"])
  }

  @Test func signingOutKeepsTheAnswersAndAnswersThenStayThePhones() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .answered(.on, at: 1_000), talk: .answered(.on, at: 1_000), echoes: .answered(.off, at: 1_000))
    let services = AiServicesModel(door: door, clock: SimClock(wallMs: 5_000))
    services.accountChanged(to: "account-A")
    await services.read()

    services.accountChanged(to: nil)
    services.turn(.talk, on: false)
    await services.read()

    #expect(Self.line(services.copy) == "coach=on@1000 talk=off@5000 echoes=off@1000")
    #expect(door.requests == ["GET account-A"])
  }

  @Test func eachAskAndSwitchTellsItsAnswerByLabelAlone() throws {
    let telemetry = TelemetryLog()
    let services = AiServicesModel(clock: SimClock(wallMs: 5_000), telemetry: telemetry)
    let coach = try #require(services.ask(at: .sendToCoach))
    let echoes = try #require(services.ask(at: .openJournal))

    services.shown(coach)
    let putOff = services.answer(coach, with: .dismissed)
    services.shown(echoes)
    let left = services.answer(echoes, with: .leaveOff)
    services.turn(.echoes, on: true)

    #expect(putOff == nil)
    #expect(left == .off)
    #expect(services.answers.switches.map(\.on) == [false, false, true])
    #expect(telemetry.all == [
      .event("ai_consent_shown", ["feature": "coach"]),
      .event("ai_consent_answered", ["feature": "coach", "answer": "dismissed"]),
      .event("ai_consent_shown", ["feature": "echoes"]),
      .event("ai_consent_answered", ["feature": "echoes", "answer": "leave_off"]),
      .event("ai_consent_changed", ["feature": "echoes", "to": "off", "where": "ask"]),
      .event("ai_consent_changed", ["feature": "echoes", "to": "on", "where": "settings"]),
    ])
    #expect(TelemetryLog.admitted(telemetry.all))
  }

  @Test func aReadAnsweredAfterTheAccountChangedChangesNothing() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .answered(.on, at: 1_000), talk: .unasked, echoes: .unasked)
    let services = AiServicesModel(door: door, clock: SimClock(wallMs: 5_000))
    door.reading = { services.accountChanged(to: "account-B") }

    services.accountChanged(to: "account-A")
    await services.read()
    await services.read()

    #expect(Self.line(services.copy) == "coach=unasked talk=unasked echoes=unasked")
    #expect(door.requests == ["GET account-A", "GET account-B"])
  }
}

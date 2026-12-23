import Foundation
import Observation
import Testing
import SyncCore
import SyncEngine
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The account's door as a test plays it: each account's answers, newest winning, every request in order, and the writes it refuses.
@Observable @MainActor final class PlayedAiServicesDoor: AiServicesDoor {
  var held: [String: AiServiceAnswers] = [:]
  var reachable = true
  var refuses: [AiFeature] = []
  var requests: [String] = []
  // Runs while a read is in flight, before it is answered.
  var reading: (@MainActor () -> Void)?
  // Reads wait here while `holdsReads`, until released.
  var holdsReads = false
  var heldReads: [CheckedContinuation<Void, Never>] = []

  func read(for account: String) async throws -> AiServiceAnswers {
    requests.append("GET \(account)")
    reading?()
    if holdsReads { await withCheckedContinuation { heldReads.append($0) } }
    guard reachable else { throw AiServicesFailure.offline }
    return held[account] ?? .unasked
  }

  func releaseReads() {
    holdsReads = false
    let released = heldReads
    heldReads = []
    for read in released {
      read.resume()
    }
  }

  func write(_ write: AiWrite, for account: String) async throws -> AiServiceAnswers {
    requests.append("PUT \(account) \(write.feature.rawValue) \(write.answer.rawValue) \(write.answeredAt)")
    guard reachable else { throw AiServicesFailure.offline }
    if refuses.contains(write.feature) { throw AiServicesFailure.refused(status: 404) }

    let stored = held[account] ?? .unasked
    if write.answered.isNewer(than: stored.answer(write.feature)) { held[account] = stored.with(write.feature, write.answered) }
    return held[account] ?? .unasked
  }
}

extension AiServicesModel {
  // A phone that keeps its answers in a suite of its own and reaches no account: on for `features`, as given signed out, and unasked for the rest.
  static func answered(on features: [AiFeature]) -> AiServicesModel {
    let model = AiServicesModel(door: UnreachableAiServicesDoor(), preferences: UserDefaults(suiteName: UUID().uuidString)!, account: nil, clock: SystemClock(),
                                telemetry: NoopTelemetry())
    for feature in features {
      model.change(feature, to: .on, from: .settings)
    }
    return model
  }

  // The same answers kept in `preferences`, for an app built over them, which reads its own.
  static func keep(answeredOn features: [AiFeature], in preferences: UserDefaults) {
    preferences.set(answered(on: features).copy.json.jcsText, forKey: key)
  }
}

@MainActor struct AiServicesModelTests {
  // The copy as a short line: each answer, the features given signed out, and those waiting for an account.
  static func line(_ copy: AiDeviceCopy) -> String {
    let answers = AiFeature.allCases.map { feature in
      switch copy.answers.answer(feature) {
      case .unasked: "\(feature.rawValue)=unasked"
      case .answered(let position, let at): "\(feature.rawValue)=\(position.rawValue)@\(at)"
      }
    }
    let givenSignedOut = copy.givenSignedOut.isEmpty ? "" : " signed out: " + copy.givenSignedOut.map(\.rawValue).joined(separator: ",")
    let pending = copy.pending.map { " pending \($0.account): " + $0.features.map(\.rawValue).joined(separator: ",") } ?? ""
    return answers.joined(separator: " ") + givenSignedOut + pending
  }

  @Test func aSignInCarriesTheAnswersGivenSignedOutWhereTheAccountHasNone() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .unasked, talk: .answered(.off, at: 1_000), echoes: .unasked)
    let services = AiServicesModel(door: door, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: nil, clock: SimClock(wallMs: 5_000),
                                   telemetry: NoopTelemetry())

    services.change(.coach, to: .on, from: .settings)
    services.change(.talk, to: .on, from: .settings)
    let signedOut = Self.line(services.copy)

    services.accountChanged(to: "account-A")
    await services.settle()

    #expect(signedOut == "coach=on@5000 talk=on@5000 echoes=unasked signed out: coach,talk")
    #expect(Self.line(services.copy) == "coach=on@5000 talk=off@1000 echoes=unasked")
    #expect(door.requests == ["GET account-A", "PUT account-A coach on 5000"])
  }

  // Answers mirrored from one account, kept through sign-out, never decide another's: it is asked at once, unread, and the first's waiting answer is dropped.
  @Test func anotherAccountSigningInIsAskedAtOnceAndTheFirstAccountsWaitingAnswerIsDropped() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .answered(.on, at: 1_000), talk: .answered(.on, at: 1_000), echoes: .answered(.off, at: 1_000))
    let telemetry = TelemetryLog()
    let services = AiServicesModel(door: door, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: nil, clock: SimClock(wallMs: 5_000),
                                   telemetry: telemetry)
    services.accountChanged(to: "account-A")
    await services.settle()

    door.reachable = false
    services.change(.talk, to: .off, from: .settings)
    await services.settle()
    services.accountChanged(to: nil)
    let signedOut = Self.line(services.copy)
    let askedSignedOut = services.ask(at: .sendToCoach)

    services.accountChanged(to: "account-B")
    await services.settle()

    #expect(signedOut == "coach=on@1000 talk=off@5000 echoes=off@1000 pending account-A: talk" && askedSignedOut == nil)
    #expect(Self.line(services.copy) == "coach=unasked talk=unasked echoes=unasked")
    #expect(services.ask(at: .sendToCoach) == AiAsk(feature: .coach, kind: .ask))
    #expect(door.requests == ["GET account-A", "PUT account-A talk off 5000"])
    #expect(telemetry.all == [
      .event("ai_consent_changed", ["feature": "talk", "to": "off", "where": "settings"]),
      .event("ai_consent_dropped", ["feature": "talk"]),
    ])
    #expect(TelemetryLog.admitted(telemetry.all))
  }

  @Test func anAnswerSignedInWaitsAcrossLaunchesUntilItsWriteLands() async throws {
    let door = PlayedAiServicesDoor()
    let preferences = try #require(UserDefaults(suiteName: UUID().uuidString))
    let clock = SimClock(wallMs: 5_000)
    let services = AiServicesModel(door: door, preferences: preferences, account: nil, clock: clock, telemetry: NoopTelemetry())
    services.accountChanged(to: "account-A")
    await services.settle()

    door.reachable = false
    services.change(.echoes, to: .on, from: .settings)
    await services.settle()
    services.accountChanged(to: nil)
    door.reachable = true

    let kept = Self.line(AiServicesModel(door: door, preferences: preferences, account: nil, clock: clock, telemetry: NoopTelemetry()).copy)
    let relaunched = AiServicesModel(door: door, preferences: preferences, account: "account-A", clock: clock, telemetry: NoopTelemetry())
    await relaunched.settle()

    #expect(kept == "coach=unasked talk=unasked echoes=on@5000 pending account-A: echoes")
    #expect(Self.line(relaunched.copy) == "coach=unasked talk=unasked echoes=on@5000")
    #expect(Self.line(AiServicesModel(door: door, preferences: preferences, account: nil, clock: clock, telemetry: NoopTelemetry()).copy) == "coach=unasked talk=unasked echoes=on@5000")
    #expect(door.requests == ["GET account-A", "PUT account-A echoes on 5000", "GET account-A", "PUT account-A echoes on 5000"])
  }

  // A launch signed in keeps the account's answers kept here, offline too; signing in again asks until the account's read lands.
  @Test func aLaunchSignedInKeepsTheAccountsAnswersWhileASignInAsksUntilItsReadLands() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .answered(.on, at: 1_000), talk: .unasked, echoes: .answered(.off, at: 1_000))
    let preferences = try #require(UserDefaults(suiteName: UUID().uuidString))
    let first = AiServicesModel(door: door, preferences: preferences, account: nil, clock: SimClock(wallMs: 5_000), telemetry: NoopTelemetry())
    first.accountChanged(to: "account-A")
    await first.settle()
    first.accountChanged(to: nil)

    door.reachable = false
    let launched = AiServicesModel(door: door, preferences: preferences, account: "account-A", clock: SimClock(wallMs: 5_000), telemetry: NoopTelemetry())
    await launched.settle()
    let offlineLaunch = Self.line(launched.copy)

    launched.accountChanged(to: nil)
    launched.accountChanged(to: "account-A")
    await launched.settle()
    let signedInAgain = Self.line(launched.copy)

    door.reachable = true
    for _ in 0..<200 where door.requests.count < 2 || launched.readInFlight { await Task.yield() }

    #expect(offlineLaunch == "coach=on@1000 talk=unasked echoes=off@1000")
    #expect(signedInAgain == "coach=unasked talk=unasked echoes=unasked")
    #expect(Self.line(launched.copy) == "coach=on@1000 talk=unasked echoes=off@1000")
    #expect(door.requests == ["GET account-A", "GET account-A"])
  }

  // A write the account refuses is passed over for the next; it waits in the copy, unsent again in this launch.
  @Test func aRefusedWriteIsPassedOverAndNotSentAgainInThisLaunch() async throws {
    let door = PlayedAiServicesDoor()
    door.refuses = [.coach]
    let services = AiServicesModel(door: door, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: nil, clock: SimClock(wallMs: 5_000),
                                   telemetry: NoopTelemetry())
    services.change(.coach, to: .on, from: .settings)
    services.change(.talk, to: .on, from: .settings)

    services.accountChanged(to: "account-A")
    await services.settle()
    await services.read()

    #expect(Self.line(services.copy) == "coach=on@5000 talk=on@5000 echoes=unasked pending account-A: coach")
    #expect(door.requests == ["GET account-A", "PUT account-A coach on 5000", "PUT account-A talk on 5000", "GET account-A"])
  }

  // A phone signed in that launched offline reads the account's answers once the door can be reached again.
  @Test func theDoorReachedAgainReadsTheAccountsAnswers() async throws {
    let door = PlayedAiServicesDoor()
    door.held["account-A"] = AiServiceAnswers(coach: .answered(.on, at: 1_000), talk: .unasked, echoes: .unasked)
    door.reachable = false
    let services = AiServicesModel(door: door, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: "account-A",
                                   clock: SimClock(wallMs: 5_000), telemetry: NoopTelemetry())
    await services.settle()
    let offline = Self.line(services.copy)

    door.reachable = true
    for _ in 0..<200 where door.requests.isEmpty || services.readInFlight { await Task.yield() }

    #expect(offline == "coach=unasked talk=unasked echoes=unasked")
    #expect(Self.line(services.copy) == "coach=on@1000 talk=unasked echoes=unasked")
    #expect(door.requests == ["GET account-A"])
  }

  @Test func youNamesTheFeaturesThatMayUseAnAiService() {
    let summaries = [[.coach, .talk, .echoes], [.echoes, .coach], []].map { AiServicesModel.answered(on: $0).answers.summary }
    #expect(summaries == ["Coach, Talk, Echoes", "Coach, Echoes", "Off"])
  }

  @Test func eachAskAndSwitchTellsItsAnswerByLabelAlone() throws {
    let telemetry = TelemetryLog()
    let services = AiServicesModel(door: UnreachableAiServicesDoor(), preferences: try #require(UserDefaults(suiteName: UUID().uuidString)),
                                   account: nil, clock: SimClock(wallMs: 5_000), telemetry: telemetry)
    let coach = try #require(services.ask(at: .sendToCoach))
    let echoes = try #require(services.ask(at: .openJournal))

    services.shown(coach)
    let putOff = services.answer(coach, with: .dismissed)
    services.shown(echoes)
    let left = services.answer(echoes, with: .leaveOff)
    services.change(.echoes, to: .on, from: .settings)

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
    let services = AiServicesModel(door: door, preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: nil, clock: SimClock(wallMs: 5_000),
                                   telemetry: NoopTelemetry())
    door.reading = {
      door.reading = nil
      services.accountChanged(to: "account-B")
    }

    services.accountChanged(to: "account-A")
    await services.settle()

    #expect(Self.line(services.copy) == "coach=unasked talk=unasked echoes=unasked")
    #expect(door.requests == ["GET account-A", "GET account-B"])
  }
}

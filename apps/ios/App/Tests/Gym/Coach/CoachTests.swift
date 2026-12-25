import Foundation
import Observation
import Testing
import UIKit
import SwiftUI
import Synchronization
import DomainKit
import DomainKitTesting
import GymDomain
import SyncCore
import SyncAPI
import SyncSchema
import SyncEngine
import enum SyncEngine.Reply
import SyncModelServer
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct CoachTests {
  @Test func dynamicPaletteResolvesOnAccessibilityBackgroundThread() async {
    let colours = [GymPalette.canvas, GymPalette.card, GymPalette.onAccent, GymPalette.accent].map { UIColor($0) }
    let result = await Task.detached { @Sendable in
      let onMain = ({ @Sendable in Thread.isMainThread })()
      let values = colours.map { colour -> UInt32? in
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        guard colour.resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark)).getRed(&red, green: &green, blue: &blue, alpha: &alpha), alpha == 1 else { return nil }
        return UInt32((red * 255).rounded()) << 16 | UInt32((green * 255).rounded()) << 8 | UInt32((blue * 255).rounded())
      }
      return (onMain, values)
    }.value
    #expect(!result.0)
    #expect(result.1 == [0x0b1111, 0x161c1d, 0x1b1408, 0x5fcdb4])
  }

  func fixture() -> (Harness, GymModel) {
    let h = Harness(holdRemovals: false, registry: Gym.registry, start: Instant(ms: 1_790_424_000_000), account: "coach-owner",
                    rules: GymServerRules(), deviceHooks: AppRuntime.deviceHooks)
    let gym = GymModel(runner: h.runner, aiServices: .answered(on: []), coachArchives: store()); gym.seat.account = "coach-owner"
    return (h, gym)
  }
  func store() -> CoachArchives { CoachArchives(directory: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)) }
  // The gym of the next launch: it holds nothing in memory of what this one did.
  func relaunched(_ gym: GymModel) -> GymModel {
    GymModel(runner: gym.runner, aiServices: gym.aiServices, runtime: gym.runtime, telemetry: gym.telemetry,
             coachArchives: CoachArchives(directory: gym.coachArchives.directory))
  }
  func authed(_ reply: CoachTestProtocol.Reply, timeout: TimeInterval = 60,
              connectivity: SwitchedConnectivity = SwitchedConnectivity()) async throws -> (GymModel, GymRESTClient, TelemetryRecorder) {
    let telemetry = TelemetryRecorder(), transport = ModelBackend()
    let runtime = try GymModelTests().runtime(telemetry: telemetry, transport: transport, connectivity: connectivity)
    let identity = transport.identity(email: "coach-test@example.com")
    _ = try await runtime.replicas.signIn(account: identity.account, token: identity.token)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry, coachArchives: store())
    let config = URLSessionConfiguration.ephemeral; config.protocolClasses = [CoachTestProtocol.self]
    config.timeoutIntervalForRequest = timeout
    CoachTestProtocol.state.withLock { $0 = .init(reply: reply) }
    return (gym, GymRESTClient(runtime: runtime, telemetry: telemetry, session: URLSession(configuration: config)), telemetry)
  }

  // The doors are the account's, so a failure is told as the account's, whichever screen of gym's asked.
  @Test func transportTimeoutOfflineAndHTTPRefusalReportAsTheAccountsWithoutContent() async throws {
    let refused = CoachTestProtocol.Reply.http(429, #"{"code":"ask-image-busy","error":"private server refusal"}"#)
    let failures: [(path: String, reply: CoachTestProtocol.Reply, told: [String: String])] = [
      ("/v1/oauth/grants", .failure(.timedOut), ["route": "/v1/oauth", "failure_kind": "timeout"]),
      ("/v1/mcp-keys", .failure(.notConnectedToInternet), ["route": "/v1/mcp-keys", "failure_kind": "offline"]),
      ("/v1/oauth/grants", refused, ["route": "/v1/oauth", "failure_kind": "http", "status": "429"]),
    ]
    for (path, reply, told) in failures {
      let (_, rest, telemetry) = try await authed(reply)
      do { _ = try await rest.coachRequest(path); Issue.record("Expected transport failure") }
      catch { if let failure = error as? GymRESTFailure { #expect(failure.message == "private server refusal") } }
      let entries = telemetry.entries.withLock { $0 }
      let failed = entries.filter { $0.name == "api_request_failed" }.map(\.properties)
      #expect(failed == [told.merging(["operation": "account_connections", "method": "GET"]) { $1 }])
      #expect(TelemetryPrivacy.properties(failed[0]).count == failed[0].count, "every label is one that may leave the phone")
      #expect(!entries.flatMap { $0.properties.values }.contains { $0.contains("private") })
      #expect(rest.tasks.isEmpty)
    }
  }

  @Test func retiredServerConversationRequestsNeverReachTransport() async throws {
    let (_, rest, _) = try await authed(.stalled)
    for path in ["/gym/v1/ask", "/gym/v1/threads/fixture/attachments/fixture", "/gym/v1/coach/turns", "/gym/v1/coach/turns/fixture/results"] {
      await #expect(throws: AppFailure.self) { _ = try await rest.coachRequest(path, method: "POST") }
    }
    #expect(CoachTestProtocol.state.withLock { $0.requests.isEmpty } && rest.tasks.isEmpty)
  }

  // What Coach read lists one step per call, in order, from its catalog phrase (08.36), the reads an app made by itself as
  // an older turn opened (`context-…`) included: a read that served workouts says how many over which weeks and days, by
  // identity, a write names what it made, and a refused call is no step at all; the step line under a running answer is the
  // same phrases in order (08.35).
  @Test func whatCoachReadListsOneStepPerCallInOrder() throws {
    let (h, gym) = fixture()
    #expect(gym.run(CreateExercise(Exercise(id: ID("source-other"), name: "Other", pattern: "press", equipment: "other", stepKg: 2.5)))?.receipt != nil)
    var served = ReadServed()
    for (index, daysAgo) in [2, 9].enumerated() {
      let id = ID<Session>(RecordID("source-" + String(index)))
      let start = Instant(ms: 1_790_423_900_000 - Int64(daysAgo) * 86_400_000)
      #expect(gym.run(ImportSession(id: id, startedAt: start, finishedAt: Instant(ms: start.ms + 100), sets: [
        ImportedSet(id: ID(RecordID("source-set-" + String(index))), exerciseId: ID("source-other"), weightKg: 80, reps: 2, completedAt: Instant(ms: start.ms + 1)),
      ]))?.receipt != nil)
      h.sync(); gym.refresh()
      served.saw(session: try #require(gym.sessions.first { $0.id == id }))
    }
    let calls = [
      AbilityCall(callId: "context-list_notes", name: "list_notes", input: nil, outcome: .ok),
      AbilityCall(callId: "context-list_sessions", name: "list_sessions", input: nil, outcome: .ok, read: .ids(served)),
      AbilityCall(callId: "c3", name: "get_session", input: nil, outcome: .ok, read: .ids(.none)),
      AbilityCall(callId: "c4", name: "save_note", input: nil, outcome: .refused(.seatRequired)),
      AbilityCall(callId: "c5", name: "create_exercise", input: nil, outcome: .ok, created: [RecordRef(type: Exercise.type, id: "source-other")]),
    ]
    let reading = CoachReading(calls: calls, gym: gym)
    let days = [9, 2].map { gym.dates.draw(LocalDay(Instant(ms: 1_790_423_900_000 - Int64($0) * 86_400_000), in: gym.dates.moment.zone), .dateTime.month(.abbreviated).day()) }
    #expect(reading.steps == [
      CoachReading.Step(title: "Read your notes", detail: nil),
      CoachReading.Step(title: "Read 2 workouts", detail: "2 weeks · " + days[0] + " – " + days[1]),
      CoachReading.Step(title: "Read one workout", detail: nil),
      CoachReading.Step(title: "Created a movement", detail: "Other"),
    ])
    #expect(reading.line == "Read 2 workouts · 2 weeks")
    #expect(reading.latestStep == "Created a movement")
  }

  // A step takes the app's words for its ability, in the app's language: what a language writes as English does shows here.
  @Test func everyAbilityReadsInTheAppsLanguage() {
    let leftInEnglish = ["de", "es", "fr", "pt-BR", "ru", "bn", "id"].flatMap { language in
      GymAbilityName.allCases.filter { $0.words.text(in: Locale(identifier: language)) == $0.words.text(in: Locale(identifier: "en")) }.map { "\(language) \($0.rawValue)" }
    }
    #expect(leftInEnglish == [])
  }

  // The receipt row says the workouts Coach read, or its movement history, or that it made something from no read at all. A
  // read those words do not name leaves no row, the opening reads of an older turn over an empty log included, and so do
  // words alone (08T.4).
  @Test func theReceiptSaysNothingWasReadOnlyWhereCoachMadeSomethingAndNoReadRan() {
    let (_, gym) = fixture()
    func call(_ name: String, outcome: AbilityCall.Outcome = .ok, created: [RecordRef] = [], weeks: Int = 0) -> AbilityCall {
      AbilityCall(callId: "call-" + name, name: name, input: nil, outcome: outcome, created: created, read: .counts(ReadTally(sets: 0, sessions: 0, weeks: weeks)))
    }
    let routine = call("create_routine", created: [RecordRef(type: Routine.type, id: "routine-a")])
    let turns: [(calls: [AbilityCall], line: String?)] = [
      ([call("list_notes"), call("get_stats", weeks: 2)], "Read your movement history"),
      ([routine], "Read nothing from your log"),
      ([call("list_notes", outcome: .refused(.refused)), routine], "Read nothing from your log"),
      ([call("list_notes"), call("list_routines")], nil),
      ([call("list_notes"), routine], nil),
      ([call("list_sessions"), call("list_notes"), call("list_exercises"), call("list_routines")], nil),
      ([], nil),
    ]
    #expect(turns.map { CoachReading(calls: $0.calls, gym: gym).line } == turns.map(\.line))
    #expect(CoachReading(calls: [call("an_ability_of_a_newer_app"), call("list_notes")], gym: gym).steps == [CoachReading.Step(title: "Read your notes", detail: nil)])
  }

  func settle(_ condition: () -> Bool) async throws {
    for _ in 0..<200 { if condition() { return }; try await Task.sleep(for: .milliseconds(10)) }
    Issue.record("Asynchronous Coach work did not settle")
  }
  func expectProposal(_ actual: Proposal?, equals expected: Proposal) throws {
    let actual = try #require(actual)
    #expect(actual.id == expected.id && actual.fields == expected.fields)
    #expect(actual.state == expected.state && actual.settledAt == expected.settledAt)
    #expect(actual.supersededBy == expected.supersededBy && actual.baseRevision == expected.baseRevision)
    #expect(actual.baseName == expected.baseName && actual.changeCount == expected.changeCount && actual.threadId == expected.threadId)
  }

  @Test func connectionsRequireBothSuccessfulReadsAndAccountOwner() async throws {
    let (gym, rest, _) = try await authed(.failure(.notConnectedToInternet))
    let connections = CoachConnections(gym: gym, rest: rest); await connections.load()
    #expect(connections.failed && connections.rows == nil && !connections.reading)
    gym.seat.isAnonymous = true; gym.seat.account = nil; await connections.load()
    #expect(connections.rows == nil)
  }

  // The failed read cancels the other, so whether the keys request goes out at all is the scheduler's call.
  @Test func connectedLogFailsWhenOnlyOneOfItsTwoReadsAnswers() async throws {
    let (gym, rest, _) = try await authed(.http(200, #"{"keys":[]}"#))
    CoachTestProtocol.state.withLock { $0.replies["/v1/oauth/grants"] = .http(503, #"{"error":"Read unavailable"}"#) }
    let connections = CoachConnections(gym: gym, rest: rest); await connections.load()
    #expect(connections.failed && connections.rows == nil && !connections.reading && !connections.connectionRequired)
  }

  // You's row and the page it opens share the connections: leaving the page before its read ends leaves the read to the row.
  @Test func leavingConnectedToolsBeforeItsReadEndsStillFillsTheRowOfYou() async throws {
    let (gym, rest, _) = try await authed(.stalled)
    let connections = CoachConnections(gym: gym, rest: rest)
    let row = Task { await connections.load() }
    try await settle { CoachTestProtocol.state.withLock { $0.requests.count } == 2 }
    let page = Task { await connections.load() }
    try await settle { CoachTestProtocol.state.withLock { $0.requests.count } == 4 }

    page.cancel()
    try await Task.sleep(for: .milliseconds(50))
    let reads = CoachTestProtocol.state.withLock { $0.activeByPath }
    reads["/v1/oauth/grants"]?.respond(200, #"{"grants":[{"clientId":"a","name":"Claude","grantedMs":1790448120000,"scope":"gym:read","products":["gym"]}]}"#)
    reads["/v1/mcp-keys"]?.respond(200, #"{"keys":[]}"#)
    try await settle { connections.rows != nil }
    #expect(connections.summary == ["Claude", "1"] && !connections.reading && !connections.failed)

    rest.cancel()
    await row.value; await page.value
    #expect(connections.summary == ["Claude", "1"])
  }

  @Test func connectedLogReadsGrantsAndKeysAsAuthenticatedGetsAndListsBoth() async throws {
    let (gym, rest, _) = try await authed(.http(200, #"{"keys":[{"id":"k","createdMs":1758888000000,"name":"Laptop"}]}"#))
    CoachTestProtocol.state.withLock { $0.replies["/v1/oauth/grants"] = .http(200, #"{"grants":[{"clientId":"a","name":"Claude","grantedMs":1790448120000,"scope":"gym:read","products":["gym"]}]}"#) }
    let runtime = try #require(rest.runtime), owner = try #require(try runtime.account()), token = try #require(runtime.replicas.tokens.token(for: owner))
    let connections = CoachConnections(gym: gym, rest: rest); await connections.load()
    #expect(!connections.failed && !connections.reading && connections.owner == owner)
    #expect(connections.rows == [CoachConnection(id: "grant:a", name: "Claude", created: 1_790_448_120_000, opens: ["Gym", "read"], key: false),
                                 CoachConnection(id: "key:k", name: "Laptop", created: 1_758_888_000_000, opens: ["Roadmap and Gym"], key: true)])
    #expect(connections.summary == ["Claude, Laptop", "2"], "You names the tools, or counts them where the names do not fit")
    let bearer = "Bearer " + token.value
    #expect(CoachTestProtocol.state.withLock { $0.requests }.sorted { $0.path < $1.path } == [
      .init(path: "/v1/mcp-keys", method: "GET", authorization: bearer, mediaType: nil, body: nil),
      .init(path: "/v1/oauth/grants", method: "GET", authorization: bearer, mediaType: nil, body: nil)])
  }

  // Each refusal offers the one door that exists (boards 08.38–08.45, 08.58): sign-in where the phone's own AI access is
  // spent or belongs to an account, or where the server asks for one; the lifter's own agent where Coach's shared capacity
  // is paused; and nothing where no door helps. The AI service's codes say the boards' words; no code is the connection
  // gone before the turn began.
  @Test func eachRefusalOffersTheOneDoorThatExists() {
    for code in ["device_bound", "invalid_installation"] {
      let refusal = CoachTurnRefusal(code: code, allowance: nil, anonymous: true)
      #expect(refusal == .installation(code))
      #expect([refusal.recovery(anonymous: true), refusal.recovery(anonymous: false)] == [.signIn, nil])
    }
    for shortfall in [AiAllowance.Shortfall.spent, .held, .tooLarge, nil] {
      #expect(CoachTurnRefusal.shortfall(shortfall).recovery(anonymous: true) == .signIn)
      #expect(CoachTurnRefusal.shortfall(shortfall).recovery(anonymous: false) == nil, "Signed in, an allowance that refused the send offers nothing while paid plans are closed")
    }
    for code in ["free_day_exhausted", "concurrency_exhausted"] {
      let refusal = CoachTurnRefusal(code: code, allowance: nil, anonymous: true)
      #expect(refusal == .allowance(code))
      #expect([refusal.recovery(anonymous: true), refusal.recovery(anonymous: false)] == [nil, nil])
    }
    #expect([CoachTurnRefusal(code: "unauthenticated", allowance: nil, anonymous: false), CoachTurnRefusal(code: "anonymous_ai_unavailable", allowance: nil, anonymous: true),
             CoachTurnRefusal(code: "anonymous_ai_unavailable", allowance: nil, anonymous: false)] == [.sessionLapsed, .anonymousUnavailable, .absent],
            "Signed in, Coach signed out switched off is no refusal of this seat's")
    #expect([CoachTurnRefusal.sessionLapsed, .anonymousUnavailable].map { [$0.recovery(anonymous: false), $0.recovery(anonymous: true)] } == [[.signIn, .signIn], [.signIn, .signIn]])
    #expect([CoachTurnRefusal.sessionLapsed, .anonymousUnavailable].map(\.sentence) == ["Coach needs your workout log. Please sign in.", "Coach needs your workout log. Please sign in."])
    let paused = AiAllowance(code: "free_month_exhausted", currency: "USD", period: "calendar_month_utc", tier: "free", configured: true, limit: "0.5",
                             used: "0", reserved: "0", remaining: "0.5", resetsAtMs: 1_801_440_000_000, budgetResetsAtMs: 1_793_491_200_000)
    #expect(CoachTurnRefusal(code: "free_month_exhausted", allowance: paused, anonymous: false) == .freeMonthExhausted(resetsAtMs: 1_793_491_200_000))
    #expect(CoachTurnRefusal(code: "free_day_exhausted", allowance: paused, anonymous: false) == .allowance("free_day_exhausted", endsAtMs: 1_793_491_200_000))
    #expect([CoachTurnRefusal.freeMonthExhausted(resetsAtMs: nil), .rateLimited].map { $0.recovery(anonymous: false) } == [.ownAgent, .ownAgent])
    #expect([CoachTurnRefusal.offline, .logArriving, .updateRequired].map { $0.recovery(anonymous: true) } == [.tryAgain, nil, .update])
    let codes: [String?] = [nil, "subject_exhausted", "rate_limited", "busy", "paused", "client-update-required", "not-found", "provider_failed",
                            "funding_required", "unauthenticated", "anonymous_ai_unavailable"]
    #expect(codes.map { CoachTurnRefusal(code: $0, allowance: nil, anonymous: true) } == [
      .offline, .shortfall(nil), .rateLimited, .rateLimited, .rateLimited, .updateRequired, .absent, .said("provider_failed"),
      .said("funding_required"), .sessionLapsed, .anonymousUnavailable,
    ], "funding_required is Talk's refusal, never Coach's")
    #expect([CoachTurnRefusal.offline, .logArriving, .installation("invalid_installation"), .installation("device_bound"), .updateRequired,
             .allowance("concurrency_exhausted")].map(\.sentence) == [
      "No connection. Your question is kept here.",
      "Your log is still arriving on this phone. Ask again in a moment.", "This phone can’t ask Coach signed out any more. Sign in to continue.",
      "This phone is linked to an account. Sign in to ask Coach.", "This version can’t ask Coach any more. Update Windmill to continue.",
      "Your earlier AI requests hold every slot you have. Each frees when its cost is confirmed, at most 10 minutes after it began.",
    ])
  }

  // The composer stays closed only on a cap whose allowance names the moment it lifts, until that moment, and on a
  // deployment without Coach: a refusal that passes in moments — busy, paused, a rate or a slot — or one with no moment
  // named is said once, and the next send asks again.
  @Test func onlyALastingCapClosesTheComposerAndOnlyUntilItLifts() {
    let now: Int64 = 1_800_000_000_000
    let lasting: [CoachTurnRefusal] = [.shortfall(.spent, endsAtMs: now + 1), .allowance("free_day_exhausted", endsAtMs: now + 1),
                                       .freeMonthExhausted(resetsAtMs: now + 1), .absent]
    #expect(lasting.map { $0.closes(at: now) } == [true, true, true, true])
    let lifted: [CoachTurnRefusal] = [.shortfall(.spent, endsAtMs: now), .allowance("free_day_exhausted", endsAtMs: now), .freeMonthExhausted(resetsAtMs: now)]
    #expect(lifted.map { $0.closes(at: now) } == [false, false, false])
    let passing: [CoachTurnRefusal] = [.shortfall(.spent), .allowance("free_day_exhausted"), .freeMonthExhausted(resetsAtMs: nil), .shortfall(.held),
                                       .shortfall(.tooLarge), .shortfall(nil), .allowance("concurrency_exhausted"), .rateLimited, .offline,
                                       .logArriving, .updateRequired, .installation("device_bound"), .sessionLapsed, .anonymousUnavailable,
                                       .said("provider_failed")]
    #expect(passing.filter { $0.closes(at: now) } == [])
  }

  // Each refusal says only what is true of it: a `subject_exhausted` request what its allowance shows holds it, whatever the
  // allowance's own read code, and only what is always true without one; the reset line where a reset brings Coach back.
  @Test func anAllowanceSaysWhatHoldsARequestAndWhenCoachAnswersAgainOnlyWhereAResetBringsItBack() throws {
    let dates = GymDate(Moment(now: Instant(ms: 1_792_152_000_000), zone: FixedZone(offsetSeconds: 0)), locale: Locale(identifier: "en_US"))
    func allowance(_ code: String, remaining: String, reserved: String) throws -> AiAllowance {
      try JSONDecoder().decode(AiAllowance.self, from: Data(#"{"code":"\#(code)","currency":"USD","period":"calendar_month_utc","tier":"logged_in","configured":true,"limit":"0.50","used":"0.45","reserved":"\#(reserved)","remaining":"\#(remaining)","resetsAtMs":1793491200000,"budgetResetsAtMs":1792540800000}"#.utf8))
    }
    func refused(_ code: String, remaining: String, reserved: String) throws -> [String?] {
      let allowance = try allowance(code, remaining: remaining, reserved: reserved)
      return [CoachTurnRefusal(code: "subject_exhausted", allowance: allowance, anonymous: false).sentence, allowance.detail(dates)]
    }
    func said(_ code: String, remaining: String, reserved: String) throws -> [String?] {
      let allowance = try allowance(code, remaining: remaining, reserved: reserved)
      return [AiAllowance.sentence(code), allowance.detail(dates)]
    }
    let reset = "You can use Coach again on Nov 1 at 12:00\u{202F}AM.", pool = "You can use Coach again on Oct 21 at 12:00\u{202F}AM."
    let held = "Your earlier AI requests hold the rest of your AI allowance until their cost is confirmed, at most 10 minutes after each began."
    let tooLarge = "This request needs more AI capacity than your remaining allowance."
    #expect(try refused("subject_exhausted", remaining: "0.000000000", reserved: "0") == ["You have used all of your AI allowance.", reset])
    #expect(try refused("subject_exhausted", remaining: "0", reserved: "0.05") == [held, nil])
    #expect(try refused("subject_exhausted", remaining: "0.01", reserved: "0") == [tooLarge, nil])
    #expect(try refused("subject_exhausted", remaining: "0.01", reserved: "0.04") == [tooLarge, nil])
    #expect(try refused("ok", remaining: "0.05", reserved: "0") == [tooLarge, nil], "A round too large for a positive balance, as an error frame's allowance reads it")
    #expect(CoachTurnRefusal(code: "subject_exhausted", allowance: nil, anonymous: false).sentence == "Your AI allowance has no room for this request.")
    #expect(try said("free_day_exhausted", remaining: "0.05", reserved: "0") == ["Coach’s shared free AI capacity is unavailable for today. Signing in does not bypass this limit.", pool])
    #expect(try said("free_month_exhausted", remaining: "0.05", reserved: "0") == ["Coach’s shared free AI capacity is unavailable for this month. Signing in does not bypass this limit.", pool])
    #expect(try said("concurrency_exhausted", remaining: "0.04", reserved: "0.01") == ["Your earlier AI requests hold every slot you have. Each frees when its cost is confirmed, at most 10 minutes after it began.", nil])
    #expect(try said("funding_required", remaining: "0", reserved: "0") == ["Coach’s AI allowance is unavailable right now.", nil])
    #expect(try said("debt_outstanding", remaining: "0", reserved: "0") == ["Coach’s AI allowance is unavailable right now.", nil])
    #expect(try said("device_bound", remaining: "0.05", reserved: "0") == ["This phone’s AI access belongs to an account.", nil])
    let tokyo = GymDate(Moment(now: Instant(ms: 1_792_152_000_000), zone: FixedZone(offsetSeconds: 9 * 3_600)), locale: Locale(identifier: "en_US"))
    let spent = try JSONDecoder().decode(AiAllowance.self, from: Data(#"{"code":"subject_exhausted","currency":"USD","period":"calendar_month_utc","tier":"logged_in","configured":true,"limit":"0.50","used":"0.50","reserved":"0","remaining":"0","resetsAtMs":1793491200000}"#.utf8))
    #expect(spent.detail(tokyo) == "You can use Coach again on Nov 1 at 9:00\u{202F}AM.")
  }

  @Test func textAndPhotoAdmissionUsesUTF8Bound() {
    #expect(!CoachCopy.sendable("  ", photo: false))
    #expect(CoachCopy.sendable("", photo: true))
    #expect(CoachCopy.sendable(String(repeating: "é", count: 4000), photo: false))
    #expect(!CoachCopy.sendable(String(repeating: "é", count: 4001), photo: true))
  }
  @Test func corruptDraftBlocksSendAndWriteFailurePreservesDraft() async throws {
    let (_, gym) = fixture(), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    try FileManager.default.createDirectory(at: cache.directory, withIntermediateDirectories: true)
    try Data("corrupt".utf8).write(to: cache.words("coach-owner"))
    let coach = CoachConversation(gym: gym); coach.activate()
    #expect(!coach.draftReadable && !coach.canCompose && coach.error == "Your draft couldn’t be read.")
    try FileManager.default.removeItem(at: cache.words("coach-owner")); coach.reloadDraft()
    #expect(coach.draftReadable && coach.canCompose)
    try FileManager.default.removeItem(at: cache.directory)
    try Data("blocked directory".utf8).write(to: cache.directory)
    coach.edit("Unsaved draft")
    #expect(coach.saved.text == "Unsaved draft" && !coach.asking && coach.error == "Your draft couldn’t be saved. Try again.")
  }
  @Test func photoPreparationNormalizesSizeAndRejectsUnsupportedData() throws {
    let format = UIGraphicsImageRendererFormat(); format.scale = 1
    let data = try #require(UIGraphicsImageRenderer(size: CGSize(width: 4500, height: 100), format: format).image { context in
      UIColor.blue.setFill(); context.fill(CGRect(x: 0, y: 0, width: 4500, height: 100))
    }.pngData())
    let (attachment, bytes) = try CoachPhotoPreparation.prepare(data)
    #expect(attachment.width <= 4096 && attachment.height <= 4096 && attachment.mediaType == "image/png")
    #expect(bytes.count == attachment.bytes && bytes.count <= 5 * 1024 * 1024 && UIImage(data: bytes) != nil)
    #expect(throws: AppFailure.self) { try CoachPhotoPreparation.prepare(Data("not an image".utf8)) }
  }
  @Test func notesCreateEditReorderCeilingAndDeleteUseEngine() throws {
    let (_, gym) = fixture()
    var first = Draft(new: Note(id: ID("first"), title: "First", body: "Original"), placed: .bottom)
    var second = Draft(new: Note(id: ID("second"), title: "Second"), placed: .bottom)
    #expect({ if case .saved = gym.save(&first) { return true }; return false }())
    _ = gym.save(&second)
    first.current.body = "Edited"; _ = gym.save(&first)
    #expect(gym.notes.map(\.body) == ["Edited", ""])
    #expect(gym.coachMoveNote(gym.notes[1], to: 0) && gym.notes.map(\.id) == [second.id, first.id])
    for n in 2..<10 { gym.run(SaveNoteCall(Note(id: gym.runner.mint(Note.self), title: "Note \(n)"))) }
    #expect(gym.notes.count == 10)
    #expect(gym.run(SaveNoteCall(Note(id: ID("overflow"), title: "Overflow")))?.refusal != nil)
    let receipt = try #require(gym.run(DeleteNote(first.id))?.receipt)
    #expect(!gym.notes.contains { $0.id == first.id })
    #expect(receipt.releaseAt == nil && gym.notes.count == 9)
    first.current.title = String(repeating: "x", count: 61); #expect({ if case .refused = gym.save(&first) { return true }; return false }())
    first.current.title = "First"; first.current.body = String(repeating: "é", count: 251)
    #expect({ if case .refused = gym.save(&first) { return true }; return false }())
  }
  // A routine proposal applies during a workout and changes the routine for next time; the running workout keeps the plan
  // it started from.
  @Test func aProposalAppliedMidWorkoutChangesTheRoutineAndNeverTheRunningWorkout() throws {
    let (h, gym) = fixture()
    gym.run(CreateExercise(Exercise(id: ID("custom-squat"), name: "Squat", pattern: "squat", equipment: "barbell", stepKg: 2.5)))
    gym.run(CreateExercise(Exercise(id: ID("custom-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))
    var routine = Draft(new: Routine(id: ID("routine-one"), name: "Before", entries: [RoutineEntry(exerciseId: ID("custom-squat"), sets: [SetTarget(reps: 5, weightKg: 100)])]))
    _ = gym.save(&routine); h.sync(); gym.refresh()
    let proposed = try h.runner.run(ProposeRoutine(id: ID("proposal-one"), routineId: routine.id, name: "After", entries: [RoutineEntry(exerciseId: ID("custom-bench"))], summary: "Change"))
    #expect(proposed.receipt != nil)
    h.sync(); gym.refresh()
    let proposal = try #require(gym.proposals.first)
    let card = ProposalCard(gym: gym, id: proposal.id.record.string!, in: .conversation(TranscriptReader()))
    #expect([card.title, card.subtitle] == ["Before", "3 suggested changes"] && card.symbol.name == "list.bullet.rectangle")
    #expect(card.changesHeader == "3 changes")
    #expect(gym.run(StartSession(id: ID("session-one"), routineId: routine.id))?.refusal == nil)
    h.sync(); gym.refresh()
    let started = try #require(gym.openSession), before = try #require(gym.routines.first)
    #expect(started.plan == SessionPlan(before) && before.entries.map(\.exerciseId) == [ID<Exercise>("custom-squat")])
    #expect([card.title, card.subtitle] == ["Before", "3 suggested changes · next time"] && card.symbol.tint == GymPalette.inkDim)
    #expect(card.changesHeader == "3 changes · next time", "The sheet says the routine waits for next time, as the card does")
    #expect(gym.coachDecideProposal(proposal, apply: true) && gym.error == nil)
    #expect(card.decision(stalled: false).title == "Applying…")
    h.sync(); gym.refresh()
    #expect(gym.proposals.first?.state == "applied" && gym.routines.first?.name == "After")
    #expect(gym.proposals.first.map(gym.coachProposalOutOfDate) == false)
    #expect([card.title, card.subtitle, card.settled] == ["Applied · Before", "3 changes", "Applied"] && card.symbol.name == "checkmark.circle.fill")
    #expect(card.changesHeader == "3 changes")
    #expect(gym.routines.first?.entries.map(\.exerciseId) == [ID<Exercise>("custom-bench")])
    #expect(gym.openSession == started && gym.openSession?.plan == SessionPlan(before))
    #expect(!gym.coachDecideProposal(proposal, apply: false))
  }
  @Test(arguments: [false, true])
  func removalReceiptObserversCanReadTheEngine(settled: Bool) throws {
    let (h, gym) = fixture(), runner = h.runner
    #expect(gym.run(CreateExercise(Exercise(id: ID("removal-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    var routine = Draft(new: Routine(id: ID("removal-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("removal-bench"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    #expect(gym.run(ProposeRoutine(id: ID("removal-proposal"), routineId: routine.id, name: "", entries: [], summary: "Remove", removing: true))?.receipt != nil)
    h.sync(); gym.refresh()
    let proposal = try #require(gym.proposals.first)
    #expect(try runner.run(ApplyProposalKeepingReceipt(proposal.id)).receipt != nil)
    if settled { h.sync() }
    let expected = try runner.read(Gym.scope) { try $0.device(RoutineRemovalReceipt.key) }
    let observed = Mutex<[JSON?]>([])
    withObservationTracking { _ = gym.coachRemovalReceipts } onChange: {
      do {
        let receipt = try runner.read(Gym.scope) { try $0.device(RoutineRemovalReceipt.key) }
        observed.withLock { $0.append(receipt) }
      } catch { Issue.record(error) }
    }
    gym.refresh()
    #expect(observed.withLock { $0 } == [expected])
    #expect(gym.coachRemovalReceipts.map(\.outcome) == [settled ? .applied : .pending])
    #expect(gym.proposals.map(\.state) == [settled ? "applied" : "pending"])
  }
  @Test(arguments: [false, true])
  func removalReceiptWaitsForDeliveryAndAcknowledgesOnlyWhenShown(refused: Bool) async throws {
    let transport = RemovalDeliveryTransport(), telemetry = TelemetryRecorder(), fault = GymStoreFault()
    let runtime = try GymModelTests().runtime(failing: fault, telemetry: telemetry, transport: transport, drivesLoops: true)
    let owner = transport.base.identity(email: "removal-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    let exercise = ID<Exercise>("bench-press")
    var draft = Draft(new: Routine(id: ID("removal-routine"), name: "Push A",
      entries: [RoutineEntry(exerciseId: exercise, sets: [SetTarget(reps: 5, weightKg: 60)])]))
    #expect({ if case .saved = gym.save(&draft) { return true }; return false }())
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    let routine = try #require(gym.routines.first)
    let start = Instant(ms: 1_790_423_000_000), end = Instant(ms: 1_790_424_000_000)
    let sets = [ImportedSet(id: ID("removal-first"), exerciseId: exercise, weightKg: 20, reps: 8, completedAt: start),
                ImportedSet(id: ID("removal-working"), exerciseId: exercise, weightKg: 60, reps: 5, completedAt: end)]
    #expect(gym.run(ImportSession(id: ID("removal-session"), startedAt: start, finishedAt: end, sets: sets, routineId: routine.id))?.receipt != nil)
    #expect(gym.run(ProposeRoutine(id: ID("removal-proposal"), routineId: routine.id, name: "", entries: [], summary: "Remove this routine.", removing: true))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    let proposal = try #require(gym.proposals.first), logged = gym.sets
    let card = ProposalCard(gym: gym, id: proposal.id.description, in: .conversation(TranscriptReader()))
    #expect(card.decision(stalled: false).title == "Remove routine" && proposal.state == "pending" && proposal.settledAt == nil)
    await transport.delivery.hold()
    defer { Task { await transport.delivery.release() } }
    if refused { transport.base.state.withLock { $0.gym.refuse(code: .invalid) } }
    #expect(gym.coachDecideProposal(proposal, apply: true))
    #expect(gym.routines.isEmpty && gym.sets == logged)
    try expectProposal(card.proposal, equals: proposal)
    #expect(gym.proposals.count == 1 && card.pending && !card.decidable && card.decision(stalled: false).title == "Removing…")
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.confirmed(Proposal.self, proposal.id).map { try Proposal(Fields($0)).state } } == "pending")
    fault.point.withLock { $0 = .beforeCommit(.results) }
    await transport.delivery.release()
    try await settle { runtime.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
    gym.refresh()
    #expect(gym.coachRemovalReceipts.first?.outcome == .pending && card.pending)
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.commands().count } == 1)
    fault.point.withLock { $0 = nil }
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return !card.pending && (refused ? !gym.notices.isEmpty : card.proposal?.state == "applied") }
    let answer = try #require(card.proposal)
    #expect(gym.sets == logged && gym.sessions.map(\.id) == [ID<Session>("removal-session")])
    #expect(gym.sessions.first?.plan == SessionPlan(routine))
    if refused {
      try expectProposal(answer, equals: proposal)
      #expect(gym.routines == [routine] && card.decidable)
      #expect(answer.settledAt == nil && !gym.notices.isEmpty)
      #expect(card.failure == "Not applied." && card.decision(stalled: false).title == "Try again")
    } else {
      #expect(answer.state == "applied" && answer.intent == "remove" && answer.settledAt == nil)
      #expect(answer.summary == proposal.summary && answer.changes == proposal.changes && answer.baseName == routine.name)
      #expect(gym.routines.isEmpty && gym.routineProposals.isEmpty && !card.decidable)
      #expect(try runtime.gymRunner.read(Gym.scope) { try $0.confirmed(Proposal.self, proposal.id) } == nil)
      gym.refresh()
      try expectProposal(gym.proposals.first, equals: answer)
      #expect(gym.proposals.count == 1)
      let cold = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
      #expect(cold.proposals.first?.state == "applied" && cold.sets == logged && cold.routines.isEmpty)
      #expect(cold.coachRemovalReceipts.count == 1)
    }
    let window = UIWindow(frame: UIScreen.main.bounds)
    gym.sceneActive = false
    let host = RemovalReceiptHost(rootView: card)
    window.rootViewController = host; window.makeKeyAndVisible()
    defer { window.isHidden = true }
    try await settle { host.appeared }
    #expect(try runtime.gymRunner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).count } == 1)
    fault.point.withLock { $0 = .beforeCommit(.commit) }
    gym.sceneActive = true
    try await settle { telemetry.entries.withLock { $0.contains { $0.name == "client_error" && $0.properties["operation"] == "gym_action" } } }
    #expect(try runtime.gymRunner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).count } == 1)
    fault.point.withLock { $0 = nil }
    window.rootViewController = nil
    window.rootViewController = RemovalReceiptHost(rootView: card)
    try await settle { (try? runtime.gymRunner.read(Gym.scope) { try RoutineRemovalReceipt.read($0).isEmpty }) == true }
    #expect(card.proposal?.state == (refused ? "pending" : "applied"))
    let shownCold = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    #expect(shownCold.proposals.count == (refused ? 1 : 0) && shownCold.coachRemovalReceipts.isEmpty)
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map { $0.properties["outcome"] } } == [refused ? "failed" : "decided"])
  }
  @Test(arguments: [false, true], [false, true])
  func removalReceiptSurvivesAStoreRelaunch(resolvedBeforeRelaunch: Bool, refused: Bool) async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    let service = "works.windmill.test-removal." + UUID().uuidString
    let transport = WorkoutFaultTransport()
    let settings = AppSettings(arguments: ["app", "-server", "https://gym.invalid"], bundle: .tests)
    let owner = transport.base.identity(email: "durable-removal@example.com")
    var runtime: AppRuntime? = try AppRuntime(settings: settings, directory: directory, service: service, transports: transport)
    #expect(try await runtime!.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime!.gymEngine.start()
    var warm: GymModel? = GymModel(runner: runtime!.gymRunner, aiServices: .answered(on: []), runtime: runtime!)
    var draft = Draft(new: Routine(id: ID("durable-routine"), name: "Retained plan", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(warm!.save(&draft)))
    await runtime!.gymEngine.flushOnLeave(); runtime!.gymEngine.foreground()
    try await settle { warm!.refresh(); return warm!.routines.first?.revision != nil }
    #expect(warm!.run(ProposeRoutine(id: ID("durable-proposal"), routineId: draft.id, name: "", entries: [], summary: "Remove", removing: true))?.receipt != nil)
    await runtime!.gymEngine.flushOnLeave(); runtime!.gymEngine.foreground()
    try await settle { warm!.refresh(); return warm!.proposals.first?.baseRevision != nil }
    let proposal = try #require(warm!.proposals.first)
    transport.failure.withLock { $0 = 503 }
    #expect(warm!.coachDecideProposal(proposal, apply: true))
    try await settle { runtime!.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
    await runtime!.gymEngine.flushOnLeave()
    if refused { transport.base.state.withLock { $0.gym.refuse(code: .invalid) } }
    if resolvedBeforeRelaunch {
      transport.failure.withLock { $0 = nil }
      await runtime!.gymEngine.flushOnLeave(); runtime!.gymEngine.foreground()
      try await settle { warm!.refresh(); return warm!.coachRemovalReceipts.first?.outcome == (refused ? .refused : .applied) && (try? runtime!.gymRunner.read(Gym.scope) { try $0.commands().isEmpty }) == true }
      #expect(warm!.proposals.first?.state == (refused ? "pending" : "applied"))
    }
    let closed = { [weak oldRuntime = runtime, weak oldEngine = runtime!.gymEngine, weak oldStore = runtime!.gymEngine.store] in
      oldRuntime == nil && oldEngine == nil && oldStore == nil
    }
    warm!.stop(); warm = nil; runtime = nil
    try await settle { closed() }
    try #require(closed())
    let closedReopened: () -> Bool
    do {
      let reopened = try AppRuntime(settings: settings, directory: directory, service: service, transports: transport)
      await reopened.gymEngine.start()
      let gym = GymModel(runner: reopened.gymRunner, aiServices: .answered(on: []), runtime: reopened)
      gym.start()
      closedReopened = { [weak gym, weak runtime = reopened, weak engine = reopened.gymEngine, weak store = reopened.gymEngine.store] in
        gym == nil && runtime == nil && engine == nil && store == nil
      }
      defer { gym.stop(); try? reopened.replicas.tokens.delete(for: owner.account) }
      let card = ProposalCard(gym: gym, id: proposal.id.description, in: .conversation(TranscriptReader()))
      if !resolvedBeforeRelaunch {
        #expect(card.proposal?.state == "pending" && card.pending)
        #expect(gym.coachDecideProposal(proposal, apply: true))
        #expect(try reopened.gymRunner.read(Gym.scope) { try $0.commands().count } == 1)
        transport.failure.withLock { $0 = nil }
        await reopened.gymEngine.flushOnLeave(); reopened.gymEngine.foreground()
      }
      try await settle {
        gym.refresh()
        return gym.coachRemovalReceipts.first?.outcome == (refused ? .refused : .applied) &&
          (try? reopened.gymRunner.read(Gym.scope) { try $0.commands().isEmpty }) == true
      }
      #expect(gym.routines.count == (refused ? 1 : 0))
      #expect(card.proposal?.state == (refused ? "pending" : "applied") && !card.pending)
      #expect(gym.coachRemovalReceipts.first?.outcome == (refused ? .refused : .applied))
      #expect(card.proposal?.summary == proposal.summary && card.proposal?.baseName == proposal.baseName)
    }
    try await settle { closedReopened() }
    try #require(closedReopened())
    try FileManager.default.removeItem(at: directory)
  }
  @Test func failedRemovalDeliveryWaitsForReceiptAndAccountSwitchClearsIt() async throws {
    let transport = WorkoutFaultTransport(), runtime = try WorkoutStateTests.faultRuntime(transport, drivesLoops: true)
    let owner = transport.base.identity(email: "removal-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    defer { gym.stop() }
    var routine = Draft(new: Routine(id: ID("removal-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect({ if case .saved = gym.save(&routine) { return true }; return false }())
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    #expect(gym.run(ProposeRoutine(id: ID("removal-proposal"), routineId: routine.id, name: "", entries: [], summary: "Remove this routine.", removing: true))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    let pending = try #require(gym.proposals.first)
    let card = ProposalCard(gym: gym, id: pending.id.description, in: .conversation(TranscriptReader()))
    transport.failure.withLock { $0 = 503 }
    #expect(gym.coachDecideProposal(pending, apply: true))
    try await settle { runtime.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
    gym.refresh()
    try expectProposal(card.proposal, equals: pending)
    #expect(gym.proposals.count == 1 && card.pending && !card.decidable)
    #expect(card.proposal?.settledAt == nil && gym.routines.isEmpty)

    transport.failure.withLock { $0 = nil }
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.state == "applied" && !card.pending }
    #expect(gym.proposals.first?.state == "applied" && gym.proposals.first?.settledAt == nil && !card.decidable)
    _ = try await runtime.replicas.signOut().finish(.keep)
    gym.refresh()
    #expect(gym.proposals.isEmpty && gym.account == nil)
    let other = transport.base.identity(email: "removal-other@example.com")
    #expect(try await runtime.replicas.signIn(account: other.account, token: other.token).isComplete)
    gym.refresh()
    #expect(gym.proposals.isEmpty && gym.account == other.account && card.proposal == nil)
    _ = try await runtime.replicas.signOut().finish(.keep)
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    gym.refresh()
    #expect(gym.proposals.first?.state == "applied" && gym.account == owner.account && gym.routines.isEmpty)
    #expect(gym.coachRemovalReceipts.count == 1)
  }
  @Test(arguments: [false, true])
  func routineDeletionDoesNotInventARemovalReceipt(dismissed: Bool) throws {
    let (h, gym) = fixture()
    #expect(gym.run(CreateExercise(Exercise(id: ID("removal-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))?.receipt != nil)
    var routine = Draft(new: Routine(id: ID("removal-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("removal-bench"))]))
    #expect({ if case .saved = gym.save(&routine) { return true }; return false }())
    h.sync(); gym.refresh()
    #expect(gym.run(ProposeRoutine(id: ID("removal-proposal"), routineId: routine.id, name: "", entries: [], summary: "Remove this routine.", removing: true))?.receipt != nil)
    h.sync(); gym.refresh()
    let pending = try #require(gym.proposals.first)
    if dismissed {
      #expect(gym.coachDecideProposal(pending, apply: false))
      try expectProposal(gym.proposals.first, equals: pending)
      #expect(gym.proposals.count == 1 && gym.coachProposalAwaitingReceipt(pending.id))
      #expect(ProposalCard(gym: gym, id: pending.id.description, in: .conversation(TranscriptReader())).stance == .rejected, "A rejection settles its card at once")
      h.sync(); gym.refresh()
      #expect(gym.proposals.first?.state == "dismissed")
    }
    #expect(gym.run(DeleteRoutine(routine.id))?.receipt != nil)
    h.leave(); h.sync(); gym.refresh()
    #expect(gym.routines.isEmpty && gym.proposals.isEmpty)
  }
  @Test func aConnectionsRowSaysWhatTheToolMayDoAndNoMore() throws {
    let grants = Data(#"""
      {"grants":[
        {"clientId":"a","name":" Both ","grantedMs":1790448120000,"scope":"roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete","products":["roadmap","gym"]},
        {"clientId":"b","name":"Roadmap alone","grantedMs":1790448120000,"scope":"roadmap:read roadmap:write roadmap:delete","products":["roadmap"]},
        {"clientId":"c","name":"Gym, to read","grantedMs":1790448120000,"scope":"gym:read","products":["gym"]},
        {"clientId":"d","name":"Both, to read","grantedMs":1790448120000,"scope":"gym:read roadmap:read","products":["gym","roadmap"]},
        {"clientId":"e","name":"More in one","grantedMs":1790448120000,"scope":"roadmap:read roadmap:write gym:read","products":["roadmap","gym"]},
        {"clientId":"f","name":"Closed","grantedMs":1790448120000,"scope":"roadmap:read gym:read","products":[]},
        {"clientId":"g","name":"With a new product","grantedMs":1790448120000,"scope":"gym:read gym:write gym:delete garden:read","products":["gym","garden"]},
        {"clientId":"h","name":"A new product alone","grantedMs":1790448120000,"scope":"garden:read","products":["garden"]},
        {"clientId":"i","grantedMs":1792152000000,"scope":"gym:read gym:delete","products":["gym"]}]}
      """#.utf8)
    let rows = try CoachConnection.decode(grants: grants, keys: Data(#"{"keys":[{"id":"k","createdMs":1790448120000,"name":"Laptop"},{"id":"l","createdMs":1758888000000,"name":""}]}"#.utf8))
    let dates = GymDate(Moment(now: Instant(ms: 1_792_152_000_000), zone: FixedZone(offsetSeconds: 0)), locale: Locale(identifier: "en_US"))
    #expect(rows.map { $0.name + " | " + $0.meta(dates) } == [
      "Both | Roadmap and Gym · since Sep 26",
      "Roadmap alone | Roadmap · since Sep 26",
      "Gym, to read | Gym · read · since Sep 26",
      "Both, to read | Roadmap and Gym · read · since Sep 26",
      "More in one | Roadmap: read, write · Gym: read · since Sep 26",
      "Closed | No longer has access to anything. Connect it again to use it.",
      "With a new product | Gym · since Sep 26",
      "A new product alone | since Sep 26",
      "A connected tool | Gym · read · delete · since today",
      "Laptop | API key · Roadmap and Gym · since Sep 26",
      "A static key | API key · Roadmap and Gym · since Sep 26, 2025",
    ])
    #expect(throws: DecodingError.self) { try CoachConnection.decode(grants: grants, keys: Data("{}".utf8)) }
  }
  // An out-of-date proposal has no Apply and no Reject: the card says once why nothing was applied — a newer one
  // took its place, the log set it aside when its routine changed there, or its routine moved here and the log has not
  // confirmed it yet. Each routine is its own case, in one store.
  @Test func anOutOfDateProposalSaysWhyWhereApplyStood() throws {
    let (h, gym) = fixture()
    for (id, name) in [("stale-bench", "Bench"), ("stale-squat", "Squat")] {
      gym.run(CreateExercise(Exercise(id: ID(RecordID(id)), name: name, pattern: "press", equipment: "barbell", stepKg: 2.5)))
    }
    let routines = ["current", "replaced", "outrun", "unsent", "applied", "dismissed"].map { name in
      Routine(id: ID(RecordID("stale-" + name)), name: "Push " + name, entries: [RoutineEntry(exerciseId: ID("stale-bench"))])
    }
    for routine in routines { var draft = Draft(new: routine); #expect(saved(gym.save(&draft))) }
    h.sync(); gym.refresh()
    let proposed = zip(routines + [routines[1]], ["current", "replaced", "outrun", "unsent", "applied", "dismissed", "replacement"]).map { routine, id in
      gym.run(ProposeRoutine(id: ID(RecordID("proposal-" + id)), routineId: routine.id, name: routine.name + " 2", entries: routine.entries, summary: "Rename"))?.receipt != nil
    }
    #expect(proposed == Array(repeating: true, count: 7))
    h.sync(); gym.refresh()
    var outrun = try #require(try h.runner.open(routines[2].id)); outrun.current.name = "Push outrun B"
    #expect(saved(gym.save(&outrun)))
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first { $0.id == ID("proposal-applied") }), apply: true))
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first { $0.id == ID("proposal-dismissed") }), apply: false))
    h.sync(); gym.refresh()
    var unsent = try #require(try h.runner.open(routines[3].id)); unsent.current.entries.append(RoutineEntry(exerciseId: ID("stale-squat")))
    #expect(saved(gym.save(&unsent)))
    gym.refresh()
    let ids = ["current", "replaced", "outrun", "unsent", "applied", "dismissed"]
    let proposals = try ids.map { id in try #require(gym.proposals.first { $0.id == ID(RecordID("proposal-" + id)) }) }
    let cards = ids.map { ProposalCard(gym: gym, id: "proposal-" + $0, in: .conversation(TranscriptReader())) }
    #expect(proposals.map(\.state) == ["pending", "superseded", "superseded", "pending", "applied", "dismissed"])
    #expect(proposals.map(gym.coachProposalOutOfDate) == [false, true, true, true, false, false])
    #expect(cards.map { $0.outOfDate ?? "-" } == ["-", "A newer suggestion replaced this one. Nothing was applied.",
      "Push outrun changed after this suggestion. Nothing was applied.", "Push unsent changed after this suggestion. Nothing was applied.", "-", "-"])
    #expect(cards.map(\.stance) == [.open, .outOfDate(.replaced), .outOfDate(.routineChanged), .outOfDate(.routineChanged), .applied, .rejected])
    #expect(cards.map(\.decidable) == [true, false, false, false, false, false])
    #expect(Set(gym.routineProposals.map(\.id)) == [ID("proposal-current"), ID("proposal-replacement")])
  }
  @Test func aProposalBecomesUnavailableWhenItsRoutineDeletionIsConfirmed() throws {
    let (h, gym) = fixture()
    for (id, name) in [("deleted-bench", "Bench"), ("deleted-squat", "Squat"), ("deleted-deadlift", "Deadlift")] {
      gym.run(CreateExercise(Exercise(id: ID(RecordID(id)), name: name, pattern: "press", equipment: "barbell", stepKg: 2.5)))
    }
    var routine = Draft(new: Routine(id: ID("deleted-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("deleted-bench"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    #expect(try h.runner.run(ProposeRoutine(id: ID("deleted-proposal"), routineId: routine.id, name: "Push B", entries: [RoutineEntry(exerciseId: ID("deleted-squat"))], summary: "Change")).receipt != nil)
    h.sync(); gym.refresh()
    let proposal = try #require(gym.proposals.first)
    let card = ProposalCard(gym: gym, id: proposal.id.description, in: .conversation(TranscriptReader()))
    #expect(gym.routineProposals.map(\.id) == [proposal.id] && card.decidable)
    let deleted = try #require(gym.run(DeleteRoutine(routine.id))?.receipt)
    gym.refresh()
    #expect(gym.routines.isEmpty && gym.routineProposals.isEmpty && gym.coachProposalOutOfDate(proposal))
    #expect(!card.decidable)
    #expect(card.outOfDate == "Push A changed after this suggestion. Nothing was applied.")
    #expect(!gym.coachDecideProposal(proposal, apply: true) && gym.proposals.first?.state == "pending")
    #expect(deleted.releaseAt == nil)
    h.sync(); gym.refresh()
    #expect(gym.routineProposals.isEmpty)
    #expect(gym.proposals.isEmpty)
    #expect(card.proposal == nil)
    #expect(card.outOfDate == nil)
    #expect(!card.decidable)
  }
  // An Apply the load floor refuses says the routine editor's line: here the movement became a barbell after the proposal
  // asked an assisted load of it, so nothing is applied and the proposal still waits.
  @Test func anApplyTheLoadFloorRefusesSaysTheEditorsLine() throws {
    let (h, _) = fixture(), telemetry = TelemetryRecorder()
    let gym = GymModel(runner: h.runner, aiServices: .answered(on: []), telemetry: telemetry); gym.seat.account = "coach-owner"
    #expect(gym.run(CreateExercise(Exercise(id: ID("floor-press"), name: "Press", pattern: "press", equipment: "machine", stepKg: 2.5)))?.receipt != nil)
    var routine = Draft(new: Routine(id: ID("floor-routine"), name: "Push", entries: [RoutineEntry(exerciseId: ID("floor-press"), sets: [SetTarget(reps: 5, weightKg: 40)])]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    let assisted = RoutineEntry(exerciseId: ID("floor-press"), sets: [SetTarget(reps: 5, weightKg: -10)])
    #expect(try h.runner.run(ProposeRoutine(id: ID("floor-proposal"), routineId: routine.id, name: "Push", entries: [assisted], summary: "Assist")).receipt != nil)
    #expect(gym.run(UpdateExercise(ID("floor-press"), equipment: "barbell"))?.receipt != nil)
    h.sync(); gym.refresh()
    let proposal = try #require(gym.proposals.first)
    #expect(!gym.coachDecideProposal(proposal, apply: true))
    #expect(gym.error == "Load, 0 or more." && gym.proposals.first?.state == "pending")
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) }
            == [["screen": "coach", "target": "routine", "action": "apply", "outcome": "refused"]])
  }
  // An edit the log has not confirmed moves the routine under a waiting proposal: it is out of date at once, Apply is not
  // offered, and the lifter's edit stands after the log answers.
  @Test func aProposalOverAnEditTheLogHasNotConfirmedIsOutOfDate() throws {
    let (h, gym) = fixture()
    for (id, name) in [("edited-bench", "Bench"), ("edited-squat", "Squat"), ("edited-deadlift", "Deadlift")] {
      gym.run(CreateExercise(Exercise(id: ID(RecordID(id)), name: name, pattern: "press", equipment: "barbell", stepKg: 2.5)))
    }
    var routine = Draft(new: Routine(id: ID("edited-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("edited-bench"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    #expect(try h.runner.run(ProposeRoutine(id: ID("edited-proposal"), routineId: routine.id, name: "Push B", entries: [RoutineEntry(exerciseId: ID("edited-squat"))], summary: "Change")).receipt != nil)
    h.sync(); gym.refresh()
    let proposal = try #require(gym.proposals.first)
    var edit = try #require(try h.runner.open(routine.id)); edit.current.entries.append(RoutineEntry(exerciseId: ID("edited-deadlift")))
    #expect(saved(gym.save(&edit)))
    gym.refresh()
    let card = ProposalCard(gym: gym, id: proposal.id.description, in: .conversation(TranscriptReader()))
    #expect(gym.routines.first?.revision == proposal.baseRevision && gym.coachProposalOutOfDate(proposal))
    #expect(gym.routineProposals.isEmpty && !card.decidable)
    #expect(card.outOfDate == "Push A changed after this suggestion. Nothing was applied.")
    #expect(!gym.coachDecideProposal(proposal, apply: true))
    h.sync(); gym.refresh()
    #expect(gym.routines.first?.entries.map(\.exerciseId) == [ID("edited-bench"), ID("edited-deadlift")] && gym.notices.isEmpty)
    #expect(gym.proposals.first?.state == "superseded" && gym.coachProposalOutOfDate(proposal))
  }
  // A removal's answer is recorded once: a launch after it lands, before the lifter sees its card, records nothing more.
  @Test(arguments: [false, true])
  func aSettledRemovalIsRecordedOnceAcrossLaunches(refused: Bool) throws {
    let (h, _) = fixture(), first = TelemetryRecorder()
    let gym = GymModel(runner: h.runner, aiServices: .answered(on: []), telemetry: first); gym.seat.account = "coach-owner"
    gym.run(CreateExercise(Exercise(id: ID("recorded-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))
    var routine = Draft(new: Routine(id: ID("recorded-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("recorded-bench"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    #expect(try h.runner.run(ProposeRoutine(id: ID("recorded-removal"), routineId: routine.id, name: "", entries: [], summary: "Remove", removing: true)).receipt != nil)
    h.sync(); gym.refresh()
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    if refused { h.server.refuse(code: .invalid) }
    h.sync(); gym.refresh(); gym.refresh()
    let outcomes = { (recorder: TelemetryRecorder) in
      recorder.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map { $0.properties["outcome"] ?? "-" } }
    }
    #expect(gym.coachRemovalReceipts.map(\.outcome) == [refused ? .refused : .applied])
    #expect(outcomes(first) == [refused ? "failed" : "decided"])
    for _ in 0..<2 {
      let relaunch = TelemetryRecorder(), cold = GymModel(runner: h.runner, aiServices: .answered(on: []), telemetry: relaunch)
      cold.refresh()
      #expect(cold.coachRemovalReceipts.count == 1 && outcomes(relaunch).isEmpty)
    }
  }
  // Retry records what its push met, not the phone's network: no answer at all is offline, a failure the log answered is
  // failed.
  @Test(arguments: [(0, "offline"), (503, "failed")])
  func aRetryRecordsWhatItsPushMet(status: Int, outcome: String) async throws {
    let transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder(), runtime = try WorkoutStateTests.faultRuntime(transport, drivesLoops: true)
    let owner = transport.base.identity(email: "retry-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    var routine = Draft(new: Routine(id: ID("retry-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    #expect(gym.run(ProposeRoutine(id: ID("retry-change"), routineId: routine.id, name: "Push B", entries: [RoutineEntry(exerciseId: ID("bench-press"))], summary: "Rename it."))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    transport.failure.withLock { $0 = status }
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    try await settle { runtime.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
    #expect(runtime.gymEngine.status.online)
    // Only a push that got no answer says *No connection*; the log's own failure states no cause.
    #expect(ProposalCard(gym: gym, id: try #require(gym.proposals.first).id.description, in: .conversation(TranscriptReader())).failure == (outcome == "offline" ? "No connection. Not applied." : nil))
    let retries = { telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" && $0.properties["action"] == "retry" }.map(\.properties) } }
    gym.coachResendDecision(try #require(gym.proposals.first).id)
    try await settle { !retries().isEmpty }
    #expect(retries() == [["screen": "coach", "target": "routine", "action": "retry", "outcome": outcome]])
  }
  // A move reads its places against the routine while the proposal waits; once applied the routine holds the new order, so
  // the applied card keeps the blocks the phone read while it waited.
  @Test func aMoveReadsItsPlacesWhileTheProposalWaits() throws {
    let (h, gym) = fixture()
    for (id, name) in [("order-squat", "Squat"), ("order-row", "Row")] {
      gym.run(CreateExercise(Exercise(id: ID(RecordID(id)), name: name, pattern: "squat", equipment: "barbell", stepKg: 2.5)))
    }
    var routine = Draft(new: Routine(id: ID("order-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("order-squat")), RoutineEntry(exerciseId: ID("order-row"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    gym.run(ProposeRoutine(id: ID("order-proposal"), routineId: routine.id, name: "Push A",
                           entries: [RoutineEntry(exerciseId: ID("order-row")), RoutineEntry(exerciseId: ID("order-squat"))], summary: "Row first"))
    h.sync(); gym.refresh()
    let lines = { (proposal: Proposal) in
      gym.coachDiff(proposal).blocks.map { block in
        ([block.kind.rawValue] + block.fields.map { ChangeField($0) }.map { "\($0.label) \($0.sides.before ?? "-") → \($0.sides.after ?? "-")" }).joined(separator: " | ")
      }
    }
    let pending = try #require(gym.proposals.first)
    #expect(lines(pending) == ["moved | Order 2nd → 1st"] && pending.changeCount == 1)
    #expect(gym.coachDecideProposal(pending, apply: true))
    h.sync(); gym.refresh()
    let applied = try #require(gym.proposals.first)
    #expect(applied.state == "applied" && gym.routines.first?.entries.map(\.exerciseId) == [ID<Exercise>("order-row"), ID<Exercise>("order-squat")])
    #expect(lines(applied) == ["moved | Order 2nd → 1st"] && gym.coachChangeCount(applied) == 1)
    #expect(ProposalDiff(applied, routine: gym.coachRoutine(applied)).blocks.isEmpty, "The routine no longer holds the order it replaced")
  }
  // A connected tool's removal asks on its sheet before it applies, in the name the tool gave, as it gave it, else *A
  // connected tool*, never the connection's opaque id (02L.11P); Coach's removal and a tool's change apply at once.
  @Test func aConnectedToolsRemovalAsksBeforeItApplies() {
    let (_, gym) = fixture()
    func removal(_ id: String, door: String = "mcp", agent: String = "") -> Proposal {
      Proposal(id: ID(RecordID(id)), routineId: ID("arms"), intent: "remove", proposedName: "", summary: "", changes: [], door: door,
               connection: door == "ask" ? "" : "eO4duDroOGDrZom5uTyYSeAm1_Z2pk5dMrq02EDf7uU", agent: agent, baseName: "Arms")
    }
    gym.proposals = [
      removal("coach-removal", door: "ask"), removal("claude-removal", agent: "Claude"), removal("lowercase-removal", agent: "claude.ai"),
      removal("unnamed-removal"),
      Proposal(id: ID("claude-change"), routineId: ID("arms"), intent: "revise", proposedName: "Arms B", summary: "", changes: [], door: "mcp",
               connection: "eO4duDroOGDrZom5uTyYSeAm1_Z2pk5dMrq02EDf7uU", agent: "Claude", baseName: "Arms"),
    ]
    #expect(["coach-removal", "claude-removal", "lowercase-removal", "unnamed-removal", "claude-change"].map { id in
      ProposalCard(gym: gym, id: id, in: .sheet).removalQuestion.map { $0.title + " | " + $0.message } ?? "applies at once"
    } == ["applies at once",
          "Remove Arms? | Claude suggested this. Your past Arms workouts stay in the log.",
          "Remove Arms? | claude.ai suggested this. Your past Arms workouts stay in the log.",
          "Remove Arms? | A connected tool suggested this. Your past Arms workouts stay in the log.",
          "applies at once"])
  }
  // The card reads the domain's blocks, named from the catalogue: the new name, the changed movements, removals, then
  // additions, with the movements it keeps folded into one count.
  @Test func aProposalsCardReadsItsChangesAsBlocks() throws {
    let (h, gym) = fixture()
    for (id, name) in [("card-squat", "Squat"), ("card-row", "Row"), ("card-curl", "Curl"), ("card-dips", "Dips"), ("card-bench", "Bench")] {
      gym.run(CreateExercise(Exercise(id: ID(RecordID(id)), name: name, pattern: "squat", equipment: "barbell", stepKg: 2.5)))
    }
    let plan = { (id: String, sets: [SetTarget]?, rest: Int?) in RoutineEntry(exerciseId: ID(RecordID(id)), sets: sets, restSeconds: rest) }
    var routine = Draft(new: Routine(id: ID("card-routine"), name: "Push A", entries: [
      plan("card-squat", [SetTarget(reps: 5, weightKg: 80)], 90), plan("card-row", [SetTarget(reps: 8, weightKg: 60), SetTarget(reps: 8, weightKg: 60)], nil),
      plan("card-curl", [SetTarget(reps: 10, weightKg: 20), SetTarget(reps: 10, weightKg: 20)], nil),
      plan("card-dips", Array(repeating: SetTarget(reps: 8, weightKg: 40), count: 3), nil)]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    _ = try h.runner.run(ProposeRoutine(id: ID("card-proposal"), routineId: routine.id, name: "Push A2", entries: [
      plan("card-squat", [SetTarget(reps: 3, weightKg: 90)], 120), plan("card-row", [SetTarget(reps: 8, weightKg: 60), SetTarget(reps: 6, weightKg: 65)], 90),
      plan("card-curl", [SetTarget(reps: 10, weightKg: 20), SetTarget(reps: 10, weightKg: 20)], nil), plan("card-bench", nil, nil)], summary: "Triples"))
    _ = try h.runner.run(ProposeRoutine(id: ID("card-removal"), routineId: routine.id, name: "", entries: [], summary: "Remove", removing: true))
    h.sync(); gym.refresh()
    let revision = try #require(gym.proposals.first { $0.id == ID("card-proposal") })
    let card = ProposalCard(gym: gym, id: revision.id.record.string!, in: .conversation(TranscriptReader()))
    #expect(gym.coachDiff(revision).blocks.map { block in
      ([block.kind.rawValue, gym.coachTitle(block) ?? "-"] + block.fields.map { ChangeField($0) }.map { "\($0.label) \($0.sides.before ?? "-") → \($0.sides.after ?? "-")" })
        .joined(separator: " | ")
    } == ["renamed | - | Name Push A → Push A2",
          "changed | Squat | Sets 1 → 1 | Reps 5 → 3 | Load 80 kg → 90 kg | Rest 90 s → 2 min",
          "changed | Row | Set 1 8 × 60 kg → 8 × 60 kg | Set 2 8 × 60 kg → 6 × 65 kg | Rest Default → 90 s",
          "removed | Dips | Sets 3 → - | Reps 8 → - | Load 40 kg → -", "added | Bench | Target - → None"])
    #expect(gym.coachDiff(revision).unchanged == 1)
    #expect(gym.coachChangeCount(revision) == 5 && revision.changeCount == 5)
    let counted = Proposal(id: ID("counted"), routineId: routine.id, intent: "revise", proposedName: "Push A", summary: "", changes: [], changeCount: 7)
    let uncounted = Proposal(id: ID("uncounted"), routineId: routine.id, intent: "revise", proposedName: "Push A2", summary: "", changes: [])
    #expect(gym.coachChangeCount(counted) == 7 && gym.coachChangeCount(uncounted) == 1)
    #expect(card.decision(stalled: false).title == "Apply")
    let removal = try #require(gym.proposals.first { $0.id == ID("card-removal") })
    #expect(gym.coachDiff(removal).blocks.isEmpty)
    #expect(ProposalCard(gym: gym, id: removal.id.record.string!, in: .conversation(TranscriptReader())).decision(stalled: false).title == "Remove routine")
  }
  // A decision's stall is recorded once, however many waits run out on it — a Retry's own, or its card drawn again; a
  // decision made again after the log refused the first stalls afresh.
  @Test func aDecisionRecordsItsStallOnceHoweverManyWaitsRunOut() throws {
    let (h, _) = fixture(), telemetry = TelemetryRecorder()
    let gym = GymModel(runner: h.runner, aiServices: .answered(on: []), telemetry: telemetry); gym.seat.account = "coach-owner"
    gym.run(CreateExercise(Exercise(id: ID("stall-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))
    var routine = Draft(new: Routine(id: ID("stall-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("stall-bench"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    #expect(gym.run(ProposeRoutine(id: ID("stall-proposal"), routineId: routine.id, name: "Push B", entries: routine.current.entries, summary: "Rename"))?.receipt != nil)
    h.sync(); gym.refresh()
    let proposal = try #require(gym.proposals.first)
    h.server.refuse(code: Gym.Codes.proposalSuperseded, detail: ["reason": "routine-changed"])
    #expect(gym.coachDecideProposal(proposal, apply: true))
    #expect((0..<3).map { _ in gym.coachDecisionStalled(proposal.id) } == [true, true, true])
    h.sync(); gym.refresh()
    #expect(gym.proposals.first?.state == "pending" && !gym.coachDecisionStalled(proposal.id))
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    #expect((0..<2).map { _ in gym.coachDecisionStalled(proposal.id) } == [true, true])
    h.sync(); gym.refresh()
    #expect(gym.proposals.first?.state == "applied")
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) }
            == ["stalled", "failed", "stalled", "decided"].map { ["screen": "coach", "target": "routine", "action": "apply", "outcome": $0] })
  }
  // An Apply the log refused leaves the card on the lifter again: one line over its buttons says nothing was applied, and
  // Apply reads Try again, which decides afresh.
  @Test func aRefusedApplySaysSoOverItsButtonsAndTryAgainDecidesAfresh() throws {
    let (h, gym) = fixture()
    gym.run(CreateExercise(Exercise(id: ID("refused-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))
    var routine = Draft(new: Routine(id: ID("refused-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("refused-bench"))]))
    #expect(saved(gym.save(&routine)))
    h.sync(); gym.refresh()
    #expect(gym.run(ProposeRoutine(id: ID("refused-proposal"), routineId: routine.id, name: "Push B", entries: routine.current.entries, summary: "Rename"))?.receipt != nil)
    h.sync(); gym.refresh()
    let card = ProposalCard(gym: gym, id: "refused-proposal", in: .conversation(TranscriptReader()))
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    #expect(card.pending && card.failure == nil && card.decision(stalled: false).title == "Applying…")
    h.server.refuse(code: .invalid)
    h.sync(); gym.refresh()
    #expect(card.stance == .open && !card.pending && card.decidable)
    #expect(card.failure == "Not applied." && card.decision(stalled: false).title == "Try again")
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    #expect(card.pending && card.failure == nil && card.decision(stalled: false).title == "Applying…")
    h.sync(); gym.refresh()
    #expect(card.stance == .applied && card.failure == nil && gym.routines.first?.name == "Push B")
  }
  // Only an Apply this phone sent that the log took lands, with the bounce and the haptic: one refused before it was sent,
  // one the log refused and one applied elsewhere settle without them.
  @Test func onlyAnApplyThisPhoneSentAndTheLogTookLands() throws {
    let (h, gym) = fixture(), elsewhere = GymModel(runner: h.runner, aiServices: .answered(on: []))
    elsewhere.seat.account = "coach-owner"
    gym.run(CreateExercise(Exercise(id: ID("landed-bench"), name: "Bench", pattern: "press", equipment: "barbell", stepKg: 2.5)))
    var routines = ["push", "pull"].map { Draft(new: Routine(id: ID(RecordID("landed-" + $0)), name: $0.capitalized, entries: [RoutineEntry(exerciseId: ID("landed-bench"))])) }
    for index in routines.indices { #expect(saved(gym.save(&routines[index]))) }
    h.sync(); gym.refresh()
    #expect(gym.run(ProposeRoutine(id: ID("landed-here"), routineId: routines[0].id, name: "Push B", entries: routines[0].current.entries, summary: "Rename"))?.receipt != nil)
    #expect(gym.run(ProposeRoutine(id: ID("landed-elsewhere"), routineId: routines[1].id, name: "Pull B", entries: routines[1].current.entries, summary: "Rename"))?.receipt != nil)
    h.sync(); gym.refresh(); elsewhere.refresh()
    let here = ProposalCard(gym: gym, id: "landed-here", in: .conversation(TranscriptReader())), applied = ProposalCard(gym: gym, id: "landed-elsewhere", in: .conversation(TranscriptReader()))
    let proposal = { (id: String) in try #require(gym.proposals.first { $0.id == ID(RecordID(id)) }) }
    #expect(!here.pending && !here.landed && here.failure == nil)
    #expect(gym.coachDecideProposal(try proposal("landed-here"), apply: true))
    h.server.refuse(code: .invalid)
    h.sync(); gym.refresh()
    #expect(here.stance == .open && !here.landed && here.failure == "Not applied.")
    #expect(elsewhere.coachDecideProposal(try #require(elsewhere.proposals.first { $0.id == ID("landed-elsewhere") }), apply: true))
    h.sync(); gym.refresh()
    #expect(applied.stance == .applied && !applied.landed)
    #expect(gym.coachDecideProposal(try proposal("landed-here"), apply: true))
    #expect(here.pending && !here.landed)
    h.sync(); gym.refresh()
    #expect(here.stance == .applied && here.landed && gym.landedCoachApplies == [ID("landed-here")])
  }
  // The refusal the engine keeps as a notice names its cause, and the card says that cause over its buttons.
  @Test func aRefusedApplySaysTheCauseItsNoticeNames() async throws {
    let transport = WorkoutFaultTransport(), runtime = try WorkoutStateTests.faultRuntime(transport, drivesLoops: true)
    let owner = transport.base.identity(email: "refused-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime)
    defer { gym.stop() }
    var routine = Draft(new: Routine(id: ID("noticed-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    #expect(gym.run(ProposeRoutine(id: ID("noticed-change"), routineId: routine.id, name: "Push B", entries: [RoutineEntry(exerciseId: ID("bench-press"))], summary: "Rename it."))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    let card = ProposalCard(gym: gym, id: "noticed-change", in: .conversation(TranscriptReader()))
    transport.base.state.withLock { $0.gym.refuse(code: Gym.Codes.proposalSuperseded, detail: ["reason": "routine-changed"]) }
    #expect(gym.coachDecideProposal(try #require(gym.proposals.first), apply: true))
    try await settle { gym.refresh(); return !card.pending && !gym.notices.isEmpty }
    #expect(card.stance == .open && card.decidable)
    #expect(card.failure == "Push A changed after this suggestion. Not applied." && card.decision(stalled: false).title == "Try again")
  }
  // A refused Apply says only the cause its refusal names, then that nothing was applied.
  @Test func aRefusedApplyNamesOnlyTheCauseItsRefusalKnows() {
    let refusal = { (code: RefusalCode, subject: RecordRef?, detail: JSON?) in GymRefusal(Refused(code, subject: subject, detail: detail, path: .notice)) }
    let proposal = ID<Proposal>("refused").ref, routine = ID<Routine>("refused").ref
    let refusals: [GymRefusal?] = [
      refusal(Gym.Codes.proposalSuperseded, proposal, ["reason": "routine-changed"]), refusal(Gym.Codes.proposalSuperseded, proposal, ["reason": "replaced"]),
      refusal(Gym.Codes.proposalSuperseded, proposal, ["reason": "superseded"]), refusal(Gym.Codes.proposalSettled, proposal, ["state": "applied"]),
      refusal(.unknownRecord, routine, nil), refusal(.unknownRecord, proposal, nil),
      refusal(.invalid, proposal, nil), nil]
    #expect(refusals.map { CoachCopy.notApplied($0, routine: "Push A") } == [
      "Push A changed after this suggestion. Not applied.", "A newer suggestion replaced this one. Not applied.",
      "This suggestion is out of date. Not applied.", "This suggestion was already answered. Not applied.",
      "Push A is no longer in your program. Not applied.", "Not applied.",
      "Not applied.", "Not applied."])
  }
  @Test func waitingDecisionSaysSoAfterItsWaitAndRetryPushesTheSameCommand() async throws {
    let transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder(), runtime = try WorkoutStateTests.faultRuntime(transport, drivesLoops: true)
    let owner = transport.base.identity(email: "removal-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    var routine = Draft(new: Routine(id: ID("waiting-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    #expect(gym.run(ProposeRoutine(id: ID("waiting-removal"), routineId: routine.id, name: "", entries: [], summary: "Remove this routine.", removing: true))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    let proposal = try #require(gym.proposals.first)
    transport.failure.withLock { $0 = 503 }
    #expect(gym.coachDecideProposal(proposal, apply: true))
    try await settle { runtime.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
    let card = ProposalCard(gym: gym, id: proposal.id.description, in: .conversation(TranscriptReader()), stallAfter: .milliseconds(200))
    #expect(card.pending && gym.coachQueuedDecision(proposal.id) == .apply)
    let window = UIWindow(frame: UIScreen.main.bounds)
    window.rootViewController = RemovalReceiptHost(rootView: card); window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }
    let outcomes = { telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) } }
    #expect(card.decision(stalled: false) == .init(title: "Removing…", retries: false, applies: false, rejects: false))
    try await settle { outcomes().contains(["screen": "coach", "target": "routine", "action": "apply", "outcome": "stalled"]) }
    #expect(card.decision(stalled: gym.coachDecisionStalled(proposal.id)) == .init(title: "Try again", retries: true, applies: true, rejects: false))
    #expect(card.failure == nil, "A wait the log answered with a failure, online, states no cause")
    transport.failure.withLock { $0 = nil }
    gym.coachResendDecision(proposal.id)
    try await settle { gym.refresh(); return !card.pending && outcomes().count == 3 }
    #expect(gym.proposals.first?.state == "applied" && gym.routines.isEmpty)
    #expect(try runtime.gymRunner.read(Gym.scope) { try $0.commands().isEmpty })
    #expect(outcomes().first == ["screen": "coach", "target": "routine", "action": "apply", "outcome": "stalled"])
    #expect(Set(outcomes().dropFirst()) == [["screen": "coach", "target": "routine", "action": "retry", "outcome": "ok"], ["screen": "coach", "target": "routine", "action": "apply", "outcome": "decided"]])
  }
  @Test(arguments: [true, false])
  func aDecisionIsRecordedWhenTheLogsAnswerArrivesNotWhenItsPushEnds(apply: Bool) async throws {
    let transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder()
    let runtime = try WorkoutStateTests.faultRuntime(transport, drivesLoops: true)
    let owner = transport.base.identity(email: "decided-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    var routine = Draft(new: Routine(id: ID("decided-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    #expect(gym.run(ProposeRoutine(id: ID("decided-change"), routineId: routine.id, name: "Push B", entries: [RoutineEntry(exerciseId: ID("bench-press"))], summary: "Rename it."))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    let proposal = try #require(gym.proposals.first)
    transport.pullDelay.withLock { $0 = .milliseconds(600) }
    let outcomes = { telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) } }
    #expect(gym.coachDecideProposal(proposal, apply: apply))
    try await settle { gym.refresh(); return gym.proposals.first?.state == (apply ? "applied" : "dismissed") && !outcomes().isEmpty }
    try await Task.sleep(for: .milliseconds(300)); gym.refresh()
    #expect(outcomes() == [["screen": "coach", "target": "routine", "action": apply ? "apply" : "reject", "outcome": "decided"]])
  }
  // A change to this workout rewrites the running plan and no routine, its outcome recorded once the log answers; a later
  // change goes out of date once a set lands on a movement it changes, and its card names the movement.
  @Test func aWorkoutProposalRewritesTheRunningPlanAndNoRoutine() async throws {
    let transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder()
    let runtime = try WorkoutStateTests.faultRuntime(transport, drivesLoops: true)
    let owner = transport.base.identity(email: "workout-proposal-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    let bench = RoutineEntry(exerciseId: ID("dumbbell-bench-press"), sets: [SetTarget(reps: 8, weightKg: 16)], restSeconds: 120)
    let row = RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 10, weightKg: 50)])
    var routine = Draft(new: Routine(id: ID("upper-routine"), name: "Upper A", entries: [bench, row]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    let session = gym.runner.mint(Session.self)
    #expect(gym.run(StartSession(id: session, routineId: routine.id))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.openSession?.plan != nil && gym.openSession?.routineRevision != nil }
    let lighter = [bench, RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 12, weightKg: 40)], restSeconds: 120)]
    #expect(gym.run(ProposeWorkout(id: ID("lighter-row-change"), sessionId: session, entries: lighter, summary: ""))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.workoutProposals.first?.baseRevision == 1 }
    let proposal = try #require(gym.workoutProposals.first)
    #expect(gym.coachWorkoutProposalStance(proposal) == .open && gym.coachWorkoutChangeCount(proposal) == 1)
    let diff = gym.coachWorkoutDiff(proposal)
    #expect(diff.blocks.map(\.kind) == [.changed] && diff.unchanged == 1)
    #expect(diff.blocks.first?.fields.map { ChangeField($0) } == [
      ChangeField("Sets", .same("1")), ChangeField("Reps", .changed(from: "10", to: "12")), ChangeField("Load", .changed(from: "50 kg", to: "40 kg")),
      ChangeField("Rest", .changed(from: "Default", to: "2 min")),
    ])
    let outcomes = { telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) } }
    #expect(gym.coachDecideWorkoutProposal(proposal, apply: true))
    #expect(gym.openSession?.plan?.entries == lighter, "Apply rewrites the running plan at once")
    try await settle { gym.refresh(); return !outcomes().isEmpty }
    #expect(outcomes() == [["screen": "coach", "target": "workout", "action": "apply", "outcome": "decided"]])
    #expect(gym.workoutProposals.first.map(gym.coachWorkoutProposalStance) == .applied)
    #expect(gym.openSession?.plan?.entries == lighter && gym.openSession?.planRevision == 2)
    #expect(gym.routines.first?.entries == [bench, row], "No routine changes")
    let again = [bench, RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 12, weightKg: 35)], restSeconds: 120)]
    #expect(gym.run(ProposeWorkout(id: ID("lighter-again"), sessionId: session, entries: again, summary: ""))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.workoutProposals.first { $0.id == ID("lighter-again") }?.baseRevision == 2 }
    #expect(gym.run(AppendSet(TrainingSet(id: gym.runner.mint(TrainingSet.self), sessionId: session, exerciseId: ID("seated-cable-row"), weightKg: 40, reps: 12,
                                          completedAt: gym.dates.moment.now)))?.receipt != nil)
    gym.refresh()
    let stale = try #require(gym.workoutProposals.first { $0.id == ID("lighter-again") })
    #expect(gym.coachWorkoutProposalStance(stale) == .outOfDate(.workoutMoved(ID("seated-cable-row"))))
    #expect(CoachCopy.outOfDateReason(.workoutMoved(ID("seated-cable-row")), routine: "Upper A", catalogue: gym.catalogue)
            == "You logged Seated Cable Row since this suggestion. Nothing was applied.")
    #expect(!gym.coachDecideWorkoutProposal(stale, apply: true) && gym.openSession?.plan?.entries == lighter)
    #expect(gym.message(.proposalSuperseded(Refused(Gym.Codes.proposalSuperseded, subject: stale.id.ref, detail: ["reason": .string("workout-moved")], path: .notice)))
            == "You logged Seated Cable Row since this suggestion. Nothing was applied.")
  }

  // A workout decision queued on one replica waits there for the log's answer: a read of another replica between, as an
  // account switch makes, neither records it nor forgets it.
  @Test func aQueuedWorkoutDecisionOutlivesAReadOfAnotherReplica() async throws {
    let connectivity = SwitchedConnectivity(), transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder()
    let runtime = try WorkoutStateTests.faultRuntime(transport, connectivity: connectivity, drivesLoops: true)
    let owner = transport.base.identity(email: "workout-queued-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    let row = RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 10, weightKg: 50)])
    var routine = Draft(new: Routine(id: ID("queued-routine"), name: "Upper A", entries: [row]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    let session = gym.runner.mint(Session.self)
    #expect(gym.run(StartSession(id: session, routineId: routine.id))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.openSession?.plan != nil && gym.openSession?.routineRevision != nil }
    let lighter = [RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 12, weightKg: 40)])]
    #expect(gym.run(ProposeWorkout(id: ID("queued-change"), sessionId: session, entries: lighter, summary: ""))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.workoutProposals.first?.baseRevision == 1 }
    connectivity.set(online: false)
    try await settle { runtime.gymEngine.status.online == false }
    let outcomes = { telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) } }
    #expect(gym.coachDecideWorkoutProposal(try #require(gym.workoutProposals.first), apply: true))
    gym.updateCoachProposals(CoachProposalsRead(replica: "another-replica", receipts: [], proposals: [], stamps: [:], queued: [:], outOfDate: [:],
                                                workoutProposals: [], workoutQueued: [:], workoutOutOfDate: [:]))
    #expect(outcomes().isEmpty)
    #expect(gym.workout.walk.startedPlan?.entries == [row], "The receipt reads the change from the plan the workout started with")
    connectivity.set(online: true)
    try await settle { runtime.gymEngine.foreground(); gym.refresh(); return !outcomes().isEmpty }
    #expect(outcomes() == [["screen": "coach", "target": "workout", "action": "apply", "outcome": "decided"]])
    #expect(gym.openSession?.plan?.entries == lighter)
  }

  // An Apply the log refuses as out of date says the refusal's own reason, in its card's sentence.
  @Test func aRefusedApplySaysWhyTheProposalIsOutOfDate() throws {
    let gym = GymModel(runner: Harness(registry: Gym.registry, start: Instant(ms: 1_790_424_000_000)).runner, aiServices: .answered(on: []))
    let said = { (reason: String) in
      gym.message(.proposalSuperseded(Refused(Gym.Codes.proposalSuperseded, subject: ID<WorkoutProposal>("unseen").ref, detail: ["reason": .string(reason)], path: .notice)))
    }
    #expect(["replaced", "workout-changed", "workout-finished", "workout-moved", "routine-changed", "unheard-of"].map(said) == [
      "A newer suggestion replaced this one. Nothing was applied.", "This workout changed after this suggestion. Nothing was applied.",
      "This workout has finished. Nothing was applied.", "This workout changed after this suggestion. Nothing was applied.",
      "The routine changed after this suggestion. Nothing was applied.", "This suggestion is out of date. Nothing was applied.",
    ])
  }

  // The lifter edits the plan offline, then applies a change Coach made before the edit: the card reads out of date at
  // once, the Apply is refused on the phone, and the room says the workout changed; the log keeps the lifter's edit.
  @Test func anApplyOverTheLiftersOwnUnsentEditIsRefusedForTheWorkoutChanging() async throws {
    let connectivity = SwitchedConnectivity(), transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder()
    let runtime = try WorkoutStateTests.faultRuntime(transport, connectivity: connectivity, drivesLoops: true)
    let owner = transport.base.identity(email: "workout-edited-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    let bench = RoutineEntry(exerciseId: ID("dumbbell-bench-press"), sets: [SetTarget(reps: 8, weightKg: 16)], restSeconds: 120)
    let row = RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 10, weightKg: 50)])
    var routine = Draft(new: Routine(id: ID("edited-routine"), name: "Upper A", entries: [bench, row]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    let session = gym.runner.mint(Session.self)
    #expect(gym.run(StartSession(id: session, routineId: routine.id))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.openSession?.plan != nil && gym.openSession?.routineRevision != nil }
    let lighter = [bench, RoutineEntry(exerciseId: ID("seated-cable-row"), sets: [SetTarget(reps: 12, weightKg: 40)], restSeconds: 120)]
    #expect(gym.run(ProposeWorkout(id: ID("before-the-edit"), sessionId: session, entries: lighter, summary: ""))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.workoutProposals.first?.baseRevision == 1 }
    connectivity.set(online: false)
    try await settle { runtime.gymEngine.status.online == false }
    let edited = [RoutineEntry(exerciseId: ID("dumbbell-bench-press"), sets: [SetTarget(reps: 6, weightKg: 20)], restSeconds: 120), row]
    #expect(gym.run(ReviseWorkoutPlan(sessionId: session, base: gym.openSession?.plan, operations: [.retarget(index: 0, set: 0, target: SetTarget(reps: 6, weightKg: 20))]))?.refusal == nil)
    gym.refresh()
    let proposal = try #require(gym.workoutProposals.first)
    #expect(gym.coachWorkoutProposalStance(proposal) == .outOfDate(.workoutChanged))
    #expect(!gym.coachDecideWorkoutProposal(proposal, apply: true))
    #expect(gym.error == "This workout changed after this suggestion. Nothing was applied.")
    #expect(gym.openSession?.plan?.entries == edited)
    connectivity.set(online: true)
    try await settle { runtime.gymEngine.foreground(); gym.refresh(); return gym.openSession?.planRevision == 2 }
    #expect(gym.openSession?.plan?.entries == edited)
    #expect(gym.workoutProposals.first.map(gym.coachWorkoutProposalStance) == .outOfDate(.workoutChanged))
    #expect(telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" }.map(\.properties) }
            == [["screen": "coach", "target": "workout", "action": "apply", "outcome": "failed"]])
  }

  @Test(arguments: [false, true])
  func retryRecordsWhetherTheLogTookTheDecision(offline: Bool) async throws {
    let connectivity = SwitchedConnectivity(), transport = WorkoutFaultTransport(), telemetry = TelemetryRecorder()
    let runtime = try WorkoutStateTests.faultRuntime(transport, connectivity: connectivity, drivesLoops: true)
    let owner = transport.base.identity(email: "retry-owner@example.com")
    #expect(try await runtime.replicas.signIn(account: owner.account, token: owner.token).isComplete)
    await runtime.gymEngine.start()
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, telemetry: telemetry)
    defer { gym.stop() }
    var routine = Draft(new: Routine(id: ID("retry-routine"), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    #expect(saved(gym.save(&routine)))
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.routines.first?.revision != nil }
    #expect(gym.run(ProposeRoutine(id: ID("retry-removal"), routineId: routine.id, name: "", entries: [], summary: "Remove this routine.", removing: true))?.receipt != nil)
    await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground()
    try await settle { gym.refresh(); return gym.proposals.first?.baseRevision != nil }
    let proposal = try #require(gym.proposals.first)
    transport.failure.withLock { $0 = 503 }
    #expect(gym.coachDecideProposal(proposal, apply: true))
    try await settle { runtime.gymEngine.status.failedPushes[Gym.scope]?.isEmpty == false }
    if offline {
      transport.failure.withLock { $0 = 0 }
      connectivity.set(online: false)
      try await settle { runtime.gymEngine.status.online == false }
    }
    #expect(try runtime.gymRunner.read(Gym.scope) { try GymModel.queuedDecision(proposal.id, in: $0)?.isAdmitted } == false)
    let retries = { telemetry.entries.withLock { $0.filter { $0.name == "gym_proposal_outcome" && $0.properties["action"] == "retry" }.map(\.properties) } }
    gym.coachResendDecision(proposal.id)
    try await settle { !retries().isEmpty }
    try await Task.sleep(for: .milliseconds(200))
    #expect(retries() == [["screen": "coach", "target": "routine", "action": "retry", "outcome": offline ? "offline" : "failed"]])
    #expect(gym.coachProposalAwaitingReceipt(proposal.id))
  }
  @Test func anUnreadableQueueReportsOnceAndCountsAsWaiting() throws {
    let fault = GymStoreFault(), telemetry = TelemetryRecorder()
    let gym = GymModel(runner: try GymModelTests().runtime(failing: fault, telemetry: telemetry).gymRunner, aiServices: .answered(on: []), telemetry: telemetry)
    fault.point.withLock { $0 = .read }
    gym.refresh()
    #expect(gym.coachProposalAwaitingReceipt(ID("unreadable-proposal")) && gym.coachProposalAwaitingReceipt(ID("unreadable-proposal")))
    #expect(gym.coachQueuedDecision(ID("unreadable-proposal")) == .unreadable && gym.coachDecisionStalled(ID("unreadable-proposal")))
    #expect(telemetry.entries.withLock { $0.filter { ["client_error", "gym_proposal_outcome"].contains($0.name) }.map { [$0.name: $0.properties] } } == [
      ["client_error": ["operation": "gym_read", "failure_kind": "unexpected"]], ["gym_proposal_outcome": ["screen": "coach", "target": "routine", "outcome": "stalled"]]
    ])
    gym.proposals = [Proposal(id: ID("unreadable-proposal"), routineId: ID("unreadable-routine"), intent: "revise", proposedName: "Push A", summary: "", changes: [])]
    #expect(ProposalCard(gym: gym, id: "unreadable-proposal", in: .conversation(TranscriptReader())).decision(stalled: false).title == "Sending…")
  }
}

nonisolated final class CoachCountingTokenStore: TokenStore {
  let base: any TokenStore
  let reads = Mutex(0)
  init(_ base: any TokenStore) { self.base = base }
  func token(for account: String) -> SessionToken? {
    reads.withLock { $0 += 1 }
    return base.token(for: account)
  }
  func save(_ token: SessionToken, for account: String) throws { try base.save(token, for: account) }
  func delete(for account: String) throws { try base.delete(for: account) }
  func accounts() -> [String] { base.accounts() }
}

nonisolated final class CoachTestProtocol: URLProtocol, @unchecked Sendable {
  enum Reply: Sendable { case http(Int, String, String = "application/json"), partial(String), failure(URLError.Code), stalled }
  struct Request: Sendable, Equatable { let path: String; let method: String; let authorization: String?; let mediaType: String?; let body: Data?; var schema: String? = nil }
  struct State: Sendable { var reply: Reply; var replies: [String: Reply] = [:]; var requests: [Request] = []; var active: CoachTestProtocol?; var activeByPath: [String: CoachTestProtocol] = [:] }
  static let state = Mutex(State(reply: .stalled))
  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
  override func startLoading() {
    var body = request.httpBody
    if let stream = request.httpBodyStream {
      stream.open(); defer { stream.close() }; var data = Data(), buffer = [UInt8](repeating: 0, count: 4096)
      while stream.hasBytesAvailable { let count = stream.read(&buffer, maxLength: buffer.count); if count <= 0 { break }; data.append(contentsOf: buffer.prefix(count)) }; body = data
    }
    let reply = Self.state.withLock { state in
      state.requests.append(Request(path: request.url!.path, method: request.httpMethod!, authorization: request.value(forHTTPHeaderField: "Authorization"), mediaType: request.value(forHTTPHeaderField: "Content-Type"), body: body, schema: request.value(forHTTPHeaderField: "Sync-Schema")))
      state.active = self; state.activeByPath[request.url!.path] = self; return state.replies[request.url!.path] ?? state.reply
    }
    switch reply {
    case .http(let status, let body, let type): respond(status, body, type: type)
    case .partial(let body):
      client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": "text/event-stream"])!, cacheStoragePolicy: .notAllowed)
      if !body.isEmpty { client?.urlProtocol(self, didLoad: Data(body.utf8)) }
    case .failure(let code): client?.urlProtocol(self, didFailWithError: URLError(code))
    case .stalled: break
    }
  }
  func respond(_ status: Int, _ body: String, type: String = "application/json") {
    client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil, headerFields: ["Content-Type": type])!, cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: Data(body.utf8)); client?.urlProtocolDidFinishLoading(self)
  }
  override func stopLoading() { Self.state.withLock { if $0.active === self { $0.active = nil }; if $0.activeByPath[request.url!.path] === self { $0.activeByPath[request.url!.path] = nil } } }
}

nonisolated final class RemovalDeliveryTransport: StagedServices {
  let base = ModelBackend()
  let delivery = RemovalDeliveryGate()
  func push(_ product: String, _ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
    if product == "gym" { await delivery.wait() }
    return await base.service(product).push(request, token: token)
  }
}

actor RemovalDeliveryGate {
  var held = false
  var waiting: [CheckedContinuation<Void, Never>] = []
  func hold() { held = true }
  func wait() async {
    guard held else { return }
    await withCheckedContinuation { waiting.append($0) }
  }
  func release() {
    held = false
    let resumed = waiting; waiting = []
    for continuation in resumed { continuation.resume() }
  }
}

// Coach's offline line, as CoachTab notes the connection going and coming back: it comes down only while it still stands.
extension CoachTests {
  func connected() async throws -> (CoachConversation, SwitchedConnectivity) {
    let connectivity = SwitchedConnectivity(), runtime = try GymModelTests().runtime(connectivity: connectivity)
    let coach = CoachConversation(gym: GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, coachArchives: store()))
    coach.activate()
    return (coach, connectivity)
  }
  func connection(_ online: Bool, _ coach: CoachConversation, _ connectivity: SwitchedConnectivity) async throws {
    connectivity.set(online: online)
    for _ in 0..<500 where coach.offline == online { try await Task.sleep(for: .milliseconds(10)) }
    #expect(coach.offline == !online)
  }

  @Test func theOfflineLineComesDownWhenCoachIsBackOnline() async throws {
    let (coach, connectivity) = try await connected()
    try await connection(false, coach, connectivity); coach.noteOffline()
    #expect(coach.error == "Coach needs a connection.")
    try await connection(true, coach, connectivity); coach.noteOnline()
    #expect(coach.error == nil)
  }

  @Test func anErrorThatReplacedTheOfflineLineStaysWhenCoachIsBackOnline() async throws {
    let (coach, connectivity) = try await connected()
    try await connection(false, coach, connectivity); coach.noteOffline(); coach.error = "Your draft couldn’t be saved. Try again."
    try await connection(true, coach, connectivity); coach.noteOnline()
    #expect(coach.error == "Your draft couldn’t be saved. Try again.")
  }

  @Test func anErrorThatStoodBeforeTheConnectionWentStays() async throws {
    let (coach, connectivity) = try await connected()
    coach.error = "Choose a supported photo."
    try await connection(false, coach, connectivity); coach.noteOffline()
    #expect(coach.error == "Choose a supported photo.")
    try await connection(true, coach, connectivity); coach.noteOnline()
    #expect(coach.error == "Choose a supported photo.")
  }

  @Test func aDismissedOfflineLineReturnsWhileOfflineAndComesDownOnline() async throws {
    let (coach, connectivity) = try await connected()
    try await connection(false, coach, connectivity); coach.noteOffline(); coach.error = nil; coach.noteOffline()
    #expect(coach.error == "Coach needs a connection.")
    try await connection(true, coach, connectivity); coach.noteOnline()
    #expect(coach.error == nil)
  }

  @Test func anOfflineLineNotedTwiceComesDownOnce() async throws {
    let (coach, connectivity) = try await connected()
    try await connection(false, coach, connectivity); coach.noteOffline(); coach.noteOffline()
    try await connection(true, coach, connectivity); coach.noteOnline()
    #expect(coach.error == nil)
  }
}

@MainActor final class RemovalReceiptHost<Content: View>: UIHostingController<Content> {
  var appeared = false
  override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); appeared = true }
}

// The Coach room follows the one seat the gym holds, with nothing else of the gym changed: the phone's own while signed out,
// then the account's.
extension CoachTests {
  @Test func theRoomTakesTheSeatTheGymHolds() async throws {
    let (_, gym) = fixture(), coach = CoachConversation(gym: gym)
    gym.seat = GymSeat(replica: "phone")
    coach.owner = "earlier-account"

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: NavigationStack { CoachTab(gym: gym, coach: coach) })
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }
    try await settle { coach.allowed }
    #expect(coach.owner == "anonymous:phone")

    gym.seat = GymSeat(replica: "phone", isAnonymous: false, account: "coach-owner")
    try await settle { coach.allowed && coach.owner == "coach-owner" }
    #expect(coach.allowed && coach.owner == "coach-owner")
  }
}

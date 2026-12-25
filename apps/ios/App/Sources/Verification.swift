import Foundation
import DomainKit
import JournalDomain
import GymDomain
import SyncSchema
import SyncEngine
#if DEBUG && targetEnvironment(simulator)
import SwiftUI
import UIKit
import SyncCore
import struct SyncModelServer.ScopeKey
import struct SyncModelServer.ModelServer
import struct SyncModelServer.ServerLimits
import struct SyncModelServer.GymServerRules
import struct SyncModelServer.JournalServerRules
#endif

// Launch fixtures use the same actions, persistence and sign-in door as the app.
enum BoardFixture {
  static let prose = "Long day. The walk home was the best part — the rain had just stopped and the street smelled of it.\nI want more evenings like that."
  static let shortProse = "Long day. The walk home was the best part — the rain had just stopped and the street smelled of it."
  static func prepare(_ board: String, model: AppModel) async {
    #if DEBUG && targetEnvironment(simulator)
    if await JournalEchoFixture.prepare(board, model: model) { return }
    if await TalkFixture.prepare(board, model: model) { return }
    if ProcessInfo.processInfo.arguments.contains("-routines-proposal-fixture"),
       let server = model.runtime?.auth.fake {
      do { try await model.signIn(server.identity(email: "routines-proposal-fixture@example.com")) }
      catch {
        let reason = CoachFixture.failureReason(error)
        NSLog("Gym Proposal fixture failed: %@", reason)
        model.gym.error = "Proposal fixture could not be prepared (\(reason))."; return
      }
      guard model.gym.coachAccountAvailable else {
        NSLog("Gym Proposal fixture failed: account_unavailable")
        model.gym.error = "Proposal fixture account is unavailable."; return
      }
    }
    if await WorkoutFixture.prepare(board, model: model) { return }
    if await RecoveryFixture.prepare(board, model: model) { return }
    if await RoadmapFixture.prepare(board, model: model) { return }
    if await ThreeRoomsFixture.prepare(board, model: model) { return }
    model.keepDismissed = false
    if board.hasPrefix("shell-") {
      if board == "shell-anonymous" { model.welcome = true; return }
      model.openJournal()
      model.journal.type("A page on this phone."); model.journal.done()
      return
    }
    model.welcome = board.hasPrefix("02")
    if board.hasPrefix("02-returning") { await ReturningFixture.prepare(model, held: board == "02-returning-held") }
    guard !model.welcome else { return }
    model.preferences.set(true, forKey: "journalOpened")
    if board.hasPrefix("23") || board.hasPrefix("24") || board == "16e", let runtime = model.runtime, let server = runtime.auth.fake {
      let identity = server.identity(email: "sam@example.com")
      try? await model.signIn(identity)
      model.journal.type("An earlier page in Sam's account."); model.journal.save(); model.journal.done()
      if AdoptionFixture.workouts > 0 { AdoptionFixture.accountTraining(model) }
      await runtime.replicas.start(); try? await AppScenario.backedUp(model)
      if let index = ProcessInfo.processInfo.arguments.firstIndex(of: "-delete-fixture"), index + 1 < ProcessInfo.processInfo.arguments.count {
        let mode = ProcessInfo.processInfo.arguments[index + 1]
        server.state.withLock { state in
          if mode == "held" { state.closeHeldSeconds = 3_600 }
          if mode == "offline" { state.closeOffline = true }
        }
      }
      if board.hasPrefix("24") {
        model.sheet = .you; await model.loadSignInMethods()
        if board == "24b" { await model.authenticateApple { token in try runtime.auth.authorizeFakeApple(token: token) } }
        if board == "24d" {
          server.state.withLock { state in
            state.appleDoors[state.appleSubject] = "model-other@example.com"
            state.dataAccounts.insert("model-other@example.com")
          }
          await model.authenticateApple { token in try runtime.auth.authorizeFakeApple(token: token) }
        }
        return
      }
      if board == "16e" { await AdoptionFixture.unconfirmed(model, runtime: runtime, server: server); return }
      await model.beginSignOut(); await model.finishSignOut(.discard)
      model.welcome = false; model.preferences.set(true, forKey: "journalOpened")
      AdoptionFixture.phone(model)
    }
    if board.hasPrefix("05") { return }
    if board.hasPrefix("journal-empty-later") || board.hasPrefix("journal-history") {
      guard let runtime = model.runtime else { return }
      let count = board.hasPrefix("journal-history-long") ? 90 : board.hasPrefix("journal-history") ? 12 : 1
      for offset in 1...count {
        let save = SavePage(day: model.journal.today.adding(days: -offset), document: PageDocument(body: Array(repeating: shortProse, count: board.hasPrefix("journal-history-long") ? 1 + offset % 7 : 1).joined(separator: " ")), typedOver: PageDocument())
        guard let saved = try? runtime.journalRunner(daysAgo: offset).run(save), saved.refusal == nil else {
          model.error = "Couldn't prepare the journal board."; return
        }
      }
      model.keepDismissed = true
      model.refresh()
      if board.hasPrefix("journal-history") {
        let tall = board.hasPrefix("journal-history-tall")
        model.journal.type(tall ? Array(repeating: prose, count: 150).joined(separator: "\n\n") : "Short walk, then an early night.")
        model.journal.save(); model.journal.done()
      }
      // Journal · iOS 01.5P: a page the log's rules refuse, here by a pasted U+0000 the words keep, so every save is refused.
      if board.hasPrefix("journal-history-refused") {
        model.journal.type("Short walk, then an early night. A line for the review.\u{0}")
        model.journal.save()
      }
      return
    }
    if AdoptionFixture.pages > 0 {
      model.journal.type(prose)
      model.journal.save(); model.journal.done()
    }
    if board.hasPrefix("14") { model.keep() }
    if board.hasPrefix("23"), let runtime = model.runtime {
      model.keep()
      if board != "23-start" {
        await model.authenticateApple { token in try runtime.auth.authorizeFakeApple(token: token) }
        if board == "23b" || board == "23c" || board == "23d" {
          model.useAppleAccount(); model.email = "sam@example.com"
          if board == "23c", let ticket = model.appleTicket {
            try? await runtime.auth.requestCode(email: model.email)
            if let identity = try? await runtime.auth.verifyCode(email: model.email, code: "482913", appleTicket: ticket) {
              model.appleTicket = nil; model.appleReceiptEmail = identity.email; model.code = "482913"
              model.appleLinkedReceipt = true; model.sheet = .appleAdded
            }
          }
          if board == "23d" { await model.sendCode(); model.code = "482913"; await model.verifyCode() }
        }
      }
    }
    #endif
  }
}

#if DEBUG && targetEnvironment(simulator)
extension AppRuntime {
  // Every change on this phone sent to its service, as leaving the app sends it, and again until each is answered.
  func sendAll() async throws {
    replicas.leave()
    for _ in 0..<40 {
      let waits = try replicas.engines.contains { engine in
        try engine.store.read { try $0.device().activeReplica.outbox.contains { $0.state != .acked } }
      }
      guard waits else { return }
      await replicas.flushOnLeave()
    }
  }

  // The journal as it was written on an earlier day of a board: a page saved over it is its writer's today, so the
  // journal's past-day guard stays intact.
  func journalRunner(daysAgo days: Int) -> ActionRunner {
    let today = DeviceZone().offsetSeconds(at: Instant(ms: BoardClock().nowMs()))
    return ActionRunner(replica: journalEngine, registry: Journal.registry, zone: FixedZone(offsetSeconds: today - days * 86_400), holdRemovals: false)
  }
}

// The sign-in question's boards (23d–23j) and sign-out's (16e): `-adoption-workouts N` finished workouts and
// `-adoption-pages N` written days left on the phone before sign-in, the account holding training when workouts are due.
enum AdoptionFixture {
  static func count(_ name: String) -> Int? {
    let arguments = ProcessInfo.processInfo.arguments
    guard let index = arguments.firstIndex(of: "-adoption-" + name), index + 1 < arguments.count else { return nil }
    return Int(arguments[index + 1])
  }
  static var workouts: Int { count("workouts") ?? 0 }
  static var pages: Int { count("pages") ?? 1 }

  static func accountTraining(_ model: AppModel) {
    var routine = Draft(new: Routine(id: model.gym.runner.mint(Routine.self), name: "Push A", entries: [RoutineEntry(exerciseId: ID("bench-press"))]))
    _ = model.gym.save(&routine)
  }

  // Finished workouts of one set each on the days before today, and every page but today's on the days before that.
  static func phone(_ model: AppModel) {
    let now = BoardClock().nowMs(), day: Int64 = 86_400_000
    for offset in 0..<Int64(workouts) {
      let id = model.gym.runner.mint(Session.self), start = now - (offset + 1) * day
      let set = TrainingSet(id: model.gym.runner.mint(TrainingSet.self), sessionId: id, exerciseId: ID("bench-press"),
                            weightKg: 60, reps: 8, completedAt: Instant(ms: start + 60_000))
      _ = try? model.gym.runner.run(StartSession(id: id, startedAt: Instant(ms: start)))
      _ = try? model.gym.runner.run(AppendSet(set))
      _ = try? model.gym.runner.run(FinishSession(id: id, finishedAt: Instant(ms: start + 120_000)))
    }
    guard let runtime = model.runtime, pages > 1 else { return }
    for offset in 1..<pages {
      let document = PageDocument(body: BoardFixture.shortProse)
      _ = try? runtime.journalRunner(daysAgo: offset).run(SavePage(day: model.journal.today.adding(days: -offset), document: document, typedOver: PageDocument()))
    }
  }

  // 16e: an account with Apple beside its email whose next three changes the server never confirms, on You.
  static func unconfirmed(_ model: AppModel, runtime: AppRuntime, server: ModelBackend) async {
    await model.authenticateApple { token in try runtime.auth.authorizeFakeApple(token: token) }
    server.state.withLock { $0.pushesUnansweredAfter = 3_600 }
    for line in ["A first line.", "A second line.", "A third line."] {
      model.journal.type(line); model.journal.save(); model.journal.done()
    }
    model.sheet = .you; await model.loadSignInMethods()
  }
}

// `three-rooms`, the account's journey: another phone of sam@example.com wrote a routine, yesterday's page and a roadmap, and
// this phone, signed out, holds a routine and a roadmap of its own and opens the journal on a blank page.
enum ThreeRoomsFixture {
  static func prepare(_ board: String, model: AppModel) async -> Bool {
    guard board == "three-rooms" else { return false }
    guard let runtime = model.runtime, let server = runtime.auth.fake else { return true }

    let yesterday = model.journal.today.adding(days: -1)
    let elsewhere: [(AppRuntime) throws -> Void] = [
      { _ = try $0.journalRunner(daysAgo: 1).run(SavePage(day: yesterday, document: PageDocument(body: BoardFixture.shortProse), typedOver: PageDocument())) },
      { save("Push A", by: $0.gymRunner) },
      { _ = try RoadmapFixture.plantLearnToSail($0.roadmapRunner) },
    ]
    do {
      try await ReturningFixture.send(elsewhere[...], as: server.identity(email: "sam@example.com"), to: server, board: board)
      _ = try RoadmapFixture.plantLearnToSail(runtime.roadmapRunner, titled: "Learn to cook", done: [])
    } catch {
      NSLog("Three rooms fixture failed: %@", String(describing: error))
      model.error = "Couldn't prepare the three rooms."
    }
    save("Legs", by: runtime.gymRunner)

    model.openJournal()
    return true
  }

  static func save(_ name: String, by runner: ActionRunner) {
    var routine = Draft(new: Routine(id: runner.mint(Routine.self), name: name, entries: [RoutineEntry(exerciseId: ID("back-squat"))]))
    _ = runner.save(&routine, SaveRoutine.self)
  }
}

// 02b–02c: 142 journal pages and 38 workouts, the gym last written to; `held` lands two small pulls of each a second apart, then holds.
enum ReturningFixture {
  // Every write reads a phone's whole outbox, which keeps each sent entry until the phone pulls, so the account is written
  // by one short-lived phone per `perPhone` actions rather than by one phone for all 218.
  static let perPhone = 24

  static func prepare(_ model: AppModel, held: Bool) async {
    guard let server = model.runtime?.auth.fake, let board = model.runtime?.settings.board else { return }
    let identity = server.identity(email: "apple@example.com")
    let now = BoardClock().nowMs()
    let pages: [(AppRuntime) throws -> Void] = (0..<142).map { offset in { remote in
      let runner = remote.journalRunner(daysAgo: offset)
      _ = try runner.run(SavePage(day: runner.moment().today, document: PageDocument(body: BoardFixture.shortProse), typedOver: PageDocument()))
    } }
    let workouts: [(AppRuntime) throws -> Void] = (1...38).map { offset in { remote in
      let id = remote.gymRunner.mint(Session.self), start = now - Int64(offset) * 86_400_000
      _ = try remote.gymRunner.run(StartSession(id: id, startedAt: Instant(ms: start)))
      _ = try remote.gymRunner.run(FinishSession(id: id, finishedAt: Instant(ms: start + 3_600_000)))
    } }
    let writes = pages + workouts
    do {
      for first in stride(from: 0, to: writes.count, by: perPhone) {
        try await send(writes[first..<min(first + perPhone, writes.count)], as: identity, to: server, board: board)
      }
      server.state.withLock { state in
        var landed = state.gym.state
        let gym = ScopeKey(.product(account: identity.account, name: "gym"))
        for (key, row) in landed.rows[gym] ?? [:] { landed.rows[gym]?[key]?.ru = (row.ru ?? now) + 60_000 }
        var limits = ServerLimits()
        if held { limits.pullPageBytes = 2_000; state.pullsAnsweredBeforeHold = 2; state.pullDelaySeconds = 1 }
        state.gym = ModelServer(registry: Gym.registry, rules: GymServerRules(), state: landed, limits: limits)
        state.journal = ModelServer(registry: Journal.registry, rules: JournalServerRules(), state: state.journal.state, limits: limits)
      }
    } catch { model.error = "Couldn't prepare the returning account." }
  }

  // A phone on the board's clock, as the model server is, signs in, writes, and sends until the server holds every write.
  static func send(_ writes: ArraySlice<(AppRuntime) throws -> Void>, as identity: AuthIdentity, to server: ModelBackend,
                   board: String) async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let remote = try AppRuntime(settings: AppSettings(arguments: ["fixture", "-model-server", "-board", board], bundle: .main),
      directory: directory, service: UUID().uuidString, transports: server)
    defer { try? remote.replicas.tokens.delete(for: identity.account) }
    _ = try await remote.replicas.signIn(account: identity.account, token: identity.token)
    for write in writes { try write(remote) }
    try await remote.sendAll()
  }
}
#endif

enum AppScenario {
  // The gym end-to-end scenarios open the gym and sign in as the verify skill's account; a scenario with `-report` walks the
  // journal and sign-in journey and writes what it reached there; other scenarios only isolate storage.
  static func run(model: AppModel) async {
    #if DEBUG && targetEnvironment(simulator)
    guard let runtime = model.runtime else { return }
    if runtime.settings.scenario?.hasPrefix("gym-e2e") == true {
      await gym(model, runtime: runtime)
    } else if let report = runtime.settings.report {
      await journey(model, runtime: runtime, report: report)
    }
    #endif
  }

  #if DEBUG && targetEnvironment(simulator)
  static func gym(_ model: AppModel, runtime: AppRuntime) async {
    model.openRoom(.gym)
    if runtime.settings.restoreBoard {
      if ProcessInfo.processInfo.arguments.contains("-sign-in-link-fixture") { model.sheet = .code }
      return
    }
    guard runtime.settings.scenario?.hasPrefix("gym-e2e-anonymous") != true else { return }
    do {
      if runtime.settings.scenario == "gym-e2e-conflict" {
        try await GymConflictFixture.prepare(model: model)
        return
      }
      let identity: AuthIdentity
      if let path = runtime.settings.codeFile {
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        guard let values = try JSONSerialization.jsonObject(with: data) as? [String: String],
              let account = values["account"], let token = values["token"], let email = values["email"] else {
          throw AppFailure(message: "The Gym verification session is unreadable.")
        }
        identity = AuthIdentity(account: account, token: SessionToken(token), name: "Gym QA", email: email)
      } else if let fake = runtime.auth.fake { identity = fake.identity(email: "gym-e2e@example.com") }
      else { throw AppFailure(message: "The Gym verification session is unavailable.") }
      try await model.signIn(identity)
    } catch { model.error = error.localizedDescription }
  }

  // Anonymous writing, Keep, email sign-in, backup, a revoked session, same-account reauthentication, sign-out Keep and a
  // second sign-in, each step named in the report as it lands. Against a local server, `-code-file` holds the development
  // code and the report pauses at `revoke-session` and `signed-out` for the verifier's server step.
  static func journey(_ model: AppModel, runtime: AppRuntime, report: String) async {
    var steps: [String] = []
    func code() throws -> String {
      try runtime.settings.codeFile.map { try String(contentsOfFile: $0, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines) } ?? "482913"
    }
    do {
      model.openJournal(); model.journal.type("A page written before signing in."); guard model.journal.save() else { throw AppFailure(message: "anonymous save failed") }
      model.journal.done(); guard model.journal.keepDue else { throw AppFailure(message: "Keep not due") }; steps.append("anonymous-writing")
      model.keep(); steps.append("keep"); model.email = "journal-e2e@example.com"
      if runtime.settings.codeFile == nil { await model.sendCode() } else { model.sheet = .code }
      model.code = try code()
      await model.verifyCode(); if model.sheet == .adoption { await model.adopt(.add, asked: model.pendingAdoptions) }
      try await backedUp(model); let expectedPage = model.journal.document.body; steps.append("email-sign-in-backed-up")
      let account = try runtime.account() ?? ""
      let replica = try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica }
      if runtime.settings.codeFile != nil {
        try await checkpoint(report, pending: "revoke-session", values: ["account": account], steps: steps)
      } else if let token = runtime.replicas.tokens.token(for: account) {
        try await runtime.auth.logout(token: token)
      }
      await runtime.replicas.start()
      for _ in 0..<200 {
        if model.authPaused { break }
        try await Task.sleep(for: .milliseconds(100))
      }
      guard model.authPaused else { throw AppFailure(message: "revoked session did not pause backup") }
      steps.append("session-revoked-backup-paused")
      model.sheet = .you
      if runtime.settings.codeFile == nil { model.codeSentAt = nil; await model.sendCode() }
      else { model.sheet = .code }
      model.code = try code()
      await model.verifyCode(); try await backedUp(model)
      guard !model.authPaused, try runtime.replicas.primary.store.read({ try $0.device().activeReplica.meta.replica }) == replica else {
        throw AppFailure(message: "reauthentication changed replica lineage")
      }
      steps.append("same-account-reauthenticated-backed-up")
      let signingOutToken = runtime.replicas.tokens.token(for: account)?.value ?? ""
      await model.beginSignOut(); await model.finishSignOut(.keep)
      guard model.account == nil else { throw AppFailure(message: "sign-out failed") }; steps.append("sign-out-keep")
      model.email = "journal-e2e@example.com"
      if runtime.settings.codeFile != nil {
        try await checkpoint(report, pending: "signed-out", values: ["account": account, "revokedToken": signingOutToken], steps: steps)
        model.sheet = .code
      } else { model.codeSentAt = nil; await model.sendCode() }
      model.code = try code()
      await model.verifyCode(); try await backedUp(model); steps.append("sign-in-again-backed-up")
      guard !expectedPage.isEmpty && model.journal.document.body == expectedPage else { throw AppFailure(message: "restored page differs from the backed-up page") }
      if runtime.settings.scenario == "telemetry-first-run" {
        model.codeSentAt = nil
        await model.sendCode()
        if model.error != nil { steps.append("forced-handled-auth-failure") }
      }
      try JSONSerialization.data(withJSONObject: ["ok": true, "steps": steps]).write(to: URL(fileURLWithPath: report))
    } catch {
      try? JSONSerialization.data(withJSONObject: ["ok": false, "steps": steps, "error": error.localizedDescription]).write(to: URL(fileURLWithPath: report))
    }
  }

  // Writes the pending step beside `values`, then waits up to a minute for the verifier to write that name to `<report>.ready`.
  static func checkpoint(_ report: String, pending: String, values: [String: String], steps: [String]) async throws {
    var payload: [String: Any] = values
    payload["ok"] = false; payload["pending"] = pending; payload["steps"] = steps
    try JSONSerialization.data(withJSONObject: payload).write(to: URL(fileURLWithPath: report), options: .atomic)
    for _ in 0..<600 {
      if (try? String(contentsOfFile: report + ".ready", encoding: .utf8)) == pending { return }
      try await Task.sleep(for: .milliseconds(100))
    }
    throw AppFailure(message: "local server checkpoint timed out: \(pending)")
  }
  #endif

  static func backedUp(_ model: AppModel) async throws {
    for _ in 0..<200 {
      model.refresh(); if model.journal.room?.days.first(where: { $0.day == model.journal.editorDay })?.backup == .backedUp { return }
      try await Task.sleep(for: .milliseconds(100))
    }
    throw AppFailure(message: "backup did not confirm: \(model.error ?? "not backed up yet")")
  }
}

#if DEBUG && targetEnvironment(simulator)
enum GymConflictFixture {
  static let email = "gym-conflict@example.com"
  static let workout = ID<Session>("ci-conflict-account-workout")
  static let set = ID<TrainingSet>("ci-conflict-account-set")
  static var prepared = false

  static func prepare(model: AppModel) async throws {
    prepared = false
    guard let server = model.runtime?.auth.fake else { throw AppFailure(message: "The conflict model server is missing.") }
    let now = server.now, startedAt = Instant(ms: now - 60_000), completedAt = Instant(ms: now - 30_000)
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let remote = try AppRuntime(settings: AppSettings(arguments: ["fixture", "-model-server"], bundle: .main),
      directory: directory, service: UUID().uuidString, transports: server)
    let identity = server.identity(email: email)
    defer { try? remote.replicas.tokens.delete(for: identity.account) }
    _ = try await remote.replicas.signIn(account: identity.account, token: identity.token)
    guard try remote.gymRunner.run(StartSession(id: workout, startedAt: startedAt)).refusal == nil,
          try remote.gymRunner.run(AppendSet(TrainingSet(id: set, sessionId: workout, exerciseId: ID("barbell-row"),
            weightKg: 35, reps: 11, completedAt: completedAt))).refusal == nil else {
      throw AppFailure(message: "The account workout could not be prepared.")
    }
    try await remote.sendAll()
    let confirmed = server.state.withLock { state in
      let rows = state.gym.state.rows[ScopeKey(.product(account: identity.account, name: "gym"))] ?? [:]
      return !state.persistenceFailed && rows[RecordKey(Session.type, workout.record)]?.lattice.fields["startedAt"]?.value == .of(startedAt)
        && rows[RecordKey(TrainingSet.type, set.record)]?.lattice.fields["completedAt"]?.value == .of(completedAt)
    }
    guard confirmed else { throw AppFailure(message: "The account workout did not reach its persistent model server.") }
    prepared = true
  }

  static func snapshot(model: AppModel) -> JSON {
    guard let server = model.runtime?.auth.fake else { return ["error": "The conflict model server is missing."] }
    return server.state.withLock { state in
      if state.persistenceFailed { return ["error": "The conflict model server could not save its snapshot."] }
      if let error = model.error { return ["error": .string(error)] }
      let accountRows = state.gym.state.rows[ScopeKey(.product(account: "model-" + email, name: "gym"))] ?? [:]
      guard prepared || model.runtime?.settings.restoreBoard == true,
            let startedAt = try? accountRows[RecordKey(Session.type, workout.record)]?.lattice.fields["startedAt"]?.value.asInteger(),
            let completedAt = try? accountRows[RecordKey(TrainingSet.type, set.record)]?.lattice.fields["completedAt"]?.value.asInteger() else {
        return ["ready": false]
      }
      let rows = accountRows.values.filter(\.isAlive)
      func fields(_ row: Row) -> JSON {
        var values = JSON.Object(uniqueKeysWithValues: row.lattice.fields.filter { !$0.value.value.isNull }.map { ($0.key, $0.value.value) })
        values["id"] = row.key.id.json
        return .object(values)
      }
      let sessions = rows.filter { $0.key.type == Session.type }.sorted { $0.key.id < $1.key.id }.map { session -> JSON in
        let sets = rows.filter { $0.key.type == TrainingSet.type && $0.lattice.fields["sessionId"]?.value == session.key.id.json }
        return ["session": fields(session), "sets": .array(sets.sorted { $0.key.id < $1.key.id }.map(fields))]
      }
      return ["ready": true,
        "identity": ["email": .string(email), "openSession": workout.json, "openSet": set.json,
        "openStartedAt": .string(String(startedAt)), "openCompletedAt": .string(String(completedAt))], "sessions": .array(sessions)]
    }
  }
}

struct GymConflictFixtureStatus: UIViewRepresentable {
  let model: AppModel
  func makeUIView(context: Context) -> StatusView {
    let view = StatusView()
    view.isAccessibilityElement = true
    view.accessibilityIdentifier = "gym-conflict-server"
    view.accessibilityLabel = "Confirmed conflict workouts"
    view.model = model
    return view
  }
  func updateUIView(_ view: StatusView, context: Context) { view.model = model }
  final class StatusView: UIView {
    weak var model: AppModel?
    override var accessibilityValue: String? {
      get { model.map { GymConflictFixture.snapshot(model: $0).jcsText } }
      set { super.accessibilityValue = newValue }
    }
  }
}
#endif

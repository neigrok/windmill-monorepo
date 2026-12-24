#if DEBUG
import Foundation
import CryptoKit
import GymDomain
import Synchronization
import SyncCore
import SyncEngine
import enum SyncEngine.Reply
import struct SyncModelServer.ModelServer
import struct SyncModelServer.ServerState
import struct SyncModelServer.AccountKey
import struct SyncModelServer.GymServerRules
import struct SyncModelServer.JournalServerRules
import struct SyncModelServer.RoadmapServerRules
import enum SyncModelServer.Credential
import SyncSchema

// Windmill's backend played inside the app: the platform's sign-in doors, and the service of each product, one model
// server over its registry, which its store syncs with as it would over HTTP. They share the sessions, the clock and the
// faults a fixture or a test sets.
nonisolated final class ModelBackend: ServiceTransports, Sendable {
  struct State: Sendable {
    var roadmap = ModelServer(registry: Roadmap.registry, rules: RoadmapServerRules(), state: ServerState(epoch: "model-roadmap-1"))
    var gym: ModelServer = {
      var tables = ServerState(epoch: "model-gym-1")
      var seeds = JSON.Object()
      for seed in SeedExercises.all {
        var fields = JSON.Object()
        for (name, value) in seed.fields { fields[name] = value }
        seeds[seed.id.description] = .object(fields)
      }
      tables.product["seeds"] = .object(seeds)
      return ModelServer(registry: Gym.registry, rules: GymServerRules(), state: tables)
    }()
    var journal = ModelServer(registry: Journal.registry, rules: JournalServerRules(), state: ServerState(epoch: "model-journal-1"))
    var sessions: [String: String] = [:]
    var logoutOnline = true
    var authOnline = true
    // The products whose services answer nothing.
    var unreachable: Set<String> = []
    var helloOnline = true
    var failHelloAfterApple = false
    var helloFailuresRemaining = 0
    var loseRemovalResponse = false
    var offlineAfterApple = false
    var emails: [String: String] = [:]
    var appleDoors: [String: String] = [:]
    var appleEmails: [String: String] = [:]
    var tickets: [String: Ticket] = [:]
    var codes: Set<String> = []
    var appleEmail = "apple@example.com"
    var appleSubject = "fake-apple"
    var ticketLifetime: TimeInterval = 900
    var dataAccounts: Set<String> = []
    var persistenceFailed = false
    // Requests made as an account meet a 426, as from a server that needs a newer app.
    var upgradeRequired = false
    // Every push gets no answer, after this many seconds in flight.
    var pushesUnansweredAfter: Double?
    // Delete account: the closed accounts and when each closes for good, a close held this long, or refused as offline.
    var closedAccounts: [String: Int64] = [:]
    var closeHeldSeconds: Double?
    var closeOffline = false
    // Each service holds its signed-in pulls past this many without an answer, so a restore stops part-way; each answered
    // one waits first.
    var pullsAnsweredBeforeHold: Int?
    var pullsAnswered: [String: Int] = [:]
    var pullDelaySeconds: Double?
    // The server's clock reads this long after the phone's. A fixture under the board's still clock steps it with its other
    // phone's, so both read the same time in every answer, by which that phone corrects its own clock, and what it writes
    // stands in the order it was written. The server's time never goes back.
    var laterMs: Int64 = 0
  }
  struct Ticket: Sendable {
    let subject: String
    let email: String
    let expires: Date
  }
  static let services: [(product: String, tables: WritableKeyPath<State, ModelServer> & Sendable)] =
    [("roadmap", \.roadmap), ("gym", \.gym), ("journal", \.journal)]
  let state = Mutex(State())
  // The server's clock, the phone's own: a board's stands still, as the phone's does.
  let wall: any WallClock
  let snapshotURL: URL?
  init(wall: any WallClock = SystemClock(), snapshotURL: URL? = nil) { self.wall = wall; self.snapshotURL = snapshotURL }
  func restore() throws {
    guard let snapshotURL else { throw AppFailure(message: "The model snapshot location is missing.") }
    let saved = try JSON(parsing: Array(Data(contentsOf: snapshotURL)))
    let tables = try saved.member("services").asArray().map(ServerState.init(json:))
    let sessions = try saved.member("sessions").asObject().members.map { (key: $0.key, value: try $0.value.asString()) }
    let emails = try saved.member("emails").asObject().members.map { (key: $0.key, value: try $0.value.asString()) }
    state.withLock { state in
      for (service, tables) in zip(Self.services, tables) { state[keyPath: service.tables].restore(tables) }
      state.sessions = Dictionary(uniqueKeysWithValues: sessions); state.emails = Dictionary(uniqueKeysWithValues: emails)
    }
  }
  func persist(_ state: inout State) -> Bool {
    guard let snapshotURL else { return true }
    guard !state.persistenceFailed else { return false }
    let saved: JSON = ["services": .array(Self.services.map { state[keyPath: $0.tables].state.json }),
      "sessions": .object(JSON.Object(uniqueKeysWithValues: state.sessions.map { ($0.key, .string($0.value)) })),
      "emails": .object(JSON.Object(uniqueKeysWithValues: state.emails.map { ($0.key, .string($0.value)) }))]
    do { try Data(saved.jcs).write(to: snapshotURL, options: .atomic); return true }
    catch { state.persistenceFailed = true; return false }
  }
  var now: Int64 { wall.nowMs() }
  func identity(email: String) -> AuthIdentity {
    let account = "model-" + email.lowercased()
    let token = UUID().uuidString
    state.withLock { $0.sessions[token] = account; $0.emails[email.lowercased()] = account }
    return AuthIdentity(account: account, token: SessionToken(token), name: "Sam", email: email)
  }

  func requestCode(email: String) throws {
    try state.withLock { state in
      guard state.authOnline else { throw AuthRefusal.offline }
      state.codes.insert(email.lowercased())
    }
  }

  func verifyCode(email: String, code: String, ticket: AppleTicket?) throws -> AuthIdentity {
    let address = email.lowercased()
    return try state.withLock { state in
      guard state.authOnline else { throw AuthRefusal.offline }
      let pending = try ticket.map { try liveTicket($0, state: state) }
      guard code == "482913", pending == nil || state.codes.contains(address) else { throw AuthRefusal.wrongCode }
      state.codes.remove(address)
      if let pending {
        guard let account = state.emails[address] else { throw AuthRefusal(code: "no-account", message: "No account at this email") }
        if let owner = state.appleDoors[pending.subject], owner != account { throw AuthRefusal.identityTaken }
        state.appleDoors[pending.subject] = account; state.appleEmails[pending.subject] = pending.email
        if let ticket { state.tickets[digest(ticket.secret)] = nil }
        return mint(account: account, email: address, attached: true, state: &state)
      }
      let account = state.emails[address] ?? "model-" + address
      state.emails[address] = account
      return mint(account: account, email: address, state: &state)
    }
  }

  func apple(token: SessionToken?) throws -> AppleAuthResponse {
    try state.withLock { state in
      guard state.authOnline else { throw AuthRefusal.offline }
      let subject = state.appleSubject, email = state.appleEmail
      if let token {
        guard let caller = state.sessions[token.value] else { throw AuthRefusal(code: "unauthorized", message: "Sign in again to resume backup.") }
        if let owner = state.appleDoors[subject], owner != caller {
          let hasData = state.dataAccounts.contains(owner) || Self.services.map { state[keyPath: $0.tables].state }.contains { tables in
            tables.replicas.values.contains { $0.account == owner } || tables.scopes.values.contains { $0.owner == owner }
          }
          guard !hasData else { throw AuthRefusal.identityTaken }
          state.sessions = state.sessions.filter { $0.value != owner }
          state.emails = state.emails.filter { $0.value != owner }
          let subjects = state.appleDoors.filter { $0.value == owner }.map(\.key)
          for subject in subjects { state.appleDoors[subject] = nil; state.appleEmails[subject] = nil }
          for service in Self.services {
            var emptied = state[keyPath: service.tables].state
            emptied.accounts[AccountKey(owner)] = nil
            state[keyPath: service.tables].restore(emptied)
          }
        }
        state.appleDoors[subject] = caller; state.appleEmails[subject] = email
        return .attached
      }
      if let account = state.appleDoors[subject] ?? state.emails[email.lowercased()] {
        state.appleDoors[subject] = account; state.appleEmails[subject] = email
        let address = state.emails.first { $0.value == account }?.key ?? email
        return .signedIn(mint(account: account, email: address, state: &state))
      }
      guard !email.isEmpty else { throw AuthRefusal(code: "unverified-email", message: "Apple didn't share a verified email. Use email instead.") }
      let secret = UUID().uuidString + UUID().uuidString
      let expiry = Date().addingTimeInterval(state.ticketLifetime)
      state.tickets[digest(secret)] = Ticket(subject: subject, email: email, expires: expiry)
      if state.failHelloAfterApple { state.helloFailuresRemaining = 1 }
      if state.offlineAfterApple { state.authOnline = false }
      return .ticket(AppleTicket(secret: secret, expiresAt: expiry))
    }
  }

  func createApple(ticket: AppleTicket) throws -> AuthIdentity {
    try state.withLock { state in
      guard state.authOnline else { throw AuthRefusal.offline }
      let pending = try liveTicket(ticket, state: state)
      guard state.appleDoors[pending.subject] == nil else { throw AuthRefusal.identityTaken }
      let account = state.emails[pending.email.lowercased()] ?? "model-" + pending.email.lowercased()
      state.emails[pending.email.lowercased()] = account
      state.appleDoors[pending.subject] = account; state.appleEmails[pending.subject] = pending.email
      state.tickets[digest(ticket.secret)] = nil
      return mint(account: account, email: pending.email, state: &state)
    }
  }

  func liveTicket(_ ticket: AppleTicket, state: State) throws -> Ticket {
    guard let pending = state.tickets[digest(ticket.secret)], pending.expires > Date() else { throw AuthRefusal.expired }
    return pending
  }

  func digest(_ secret: String) -> String { SHA256.hash(data: Data(secret.utf8)).map { String(format: "%02x", $0) }.joined() }

  func mint(account: String, email: String, attached: Bool = false, state: inout State) -> AuthIdentity {
    let token = UUID().uuidString; state.sessions[token] = account
    return AuthIdentity(account: account, token: SessionToken(token), name: "Sam", email: email, appleAttached: attached)
  }

  func signInMethods(token: SessionToken) throws -> [SignInMethod] {
    try state.withLock { state in
      guard state.authOnline else { throw AuthRefusal.offline }
      guard let account = state.sessions[token.value], let email = state.emails.first(where: { $0.value == account })?.key else {
        throw AuthRefusal(code: "unauthorized", message: "Sign in again to resume backup.")
      }
      let apple = state.appleDoors.filter { $0.value == account }.map { subject, _ in
        let email = state.appleEmails[subject] ?? ""
        return SignInMethod(kind: "apple", email: email, relay: email.hasSuffix("privaterelay.appleid.com"))
      }
      return [SignInMethod(kind: "email", email: email)] + apple
    }
  }

  func removeApple(token: SessionToken) throws {
    try state.withLock { state in
      guard state.authOnline else { throw AuthRefusal.offline }
      guard let account = state.sessions[token.value] else { throw AuthRefusal(code: "unauthorized", message: "Sign in again to resume backup.") }
      guard let subject = state.appleDoors.first(where: { $0.value == account })?.key else { throw AuthRefusal(code: "not-found", message: "Apple isn't added to this account.") }
      state.appleDoors[subject] = nil; state.appleEmails[subject] = nil
      if state.loseRemovalResponse { state.loseRemovalResponse = false; throw AuthRefusal.offline }
    }
  }
  // DELETE /v1/me: the signed-in account closes 30 days from now, and every one of its sessions ends at once.
  func closeAccount(_ account: String, token: SessionToken) throws -> Date {
    try state.withLock { state in
      guard state.authOnline, !state.closeOffline else { throw AuthRefusal.offline }
      guard let caller = state.sessions[token.value] else { throw AuthRefusal(code: "unauthorized", message: "Sign in again to delete your account.") }
      guard caller == account else { throw AuthRefusal(code: "account-mismatch", message: "the signed-in account changed; no account was closed") }
      let closes = now + 30 * 86_400_000
      state.closedAccounts[caller] = closes
      state.sessions = state.sessions.filter { $0.value != caller }
      return Date(timeIntervalSince1970: Double(closes) / 1000)
    }
  }
  func revoke(_ token: SessionToken) throws {
    try state.withLock { state in
      guard state.logoutOnline else { throw AppFailure(message: "Offline") }
      state.sessions[token.value] = nil
    }
  }
  func credential(_ token: SessionToken?, _ state: State) -> Credential {
    guard let token else { return .absent }
    return state.sessions[token.value].map(Credential.account) ?? .unresolved
  }

  func transport(for registry: Registry, telemetry: any Telemetry) -> any SyncTransport {
    service(registry.name)
  }

  func service(_ product: String) -> Service {
    guard let service = Self.services.first(where: { $0.product == product }) else { preconditionFailure("the model backend serves no \(product)") }
    return Service(backend: self, product: product, tables: service.tables)
  }

  // One product's service, as its store's transport.
  struct Service: SyncTransport {
    let backend: ModelBackend
    let product: String
    let tables: WritableKeyPath<State, ModelServer> & Sendable

    func hello(token: SessionToken?) async -> Reply<HelloResponse> {
      backend.state.withLock { state in
        if state.unreachable.contains(product) || token != nil && !state.helloOnline { return .unreachable }
        if token != nil && state.helloFailuresRemaining > 0 { state.helloFailuresRemaining -= 1; return .unreachable }
        if token != nil && state.upgradeRequired { return Reply(status: 426, body: ["error": "upgrade-required"]) }
        let credential = backend.credential(token, state)
        let reply = state[keyPath: tables].hello(credential: credential, at: backend.now + state.laterMs)
        guard backend.persist(&state) else { return .unreachable }
        return Reply(status: reply.status, body: reply.body)
      }
    }

    func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> {
      if let seconds = backend.state.withLock({ $0.pushesUnansweredAfter }) {
        try? await Task.sleep(for: .seconds(seconds))
        return .unreachable
      }
      return backend.state.withLock { state in
        if state.unreachable.contains(product) { return .unreachable }
        if state.upgradeRequired { return Reply(status: 426, body: ["error": "upgrade-required"]) }
        let credential = backend.credential(token, state)
        let reply = state[keyPath: tables].push(request.json, credential: credential, at: backend.now + state.laterMs)
        guard backend.persist(&state) else { return .unreachable }
        return Reply(status: reply.status, body: reply.body)
      }
    }

    func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
      let (held, delay) = backend.state.withLock { state in
        guard token != nil, let answered = state.pullsAnsweredBeforeHold else { return (false, nil as Double?) }
        state.pullsAnswered[product, default: 0] += 1
        return (state.pullsAnswered[product, default: 0] > answered, state.pullDelaySeconds)
      }
      if held {
        try? await Task.sleep(for: .seconds(3_600))
        return .unreachable
      }
      if let delay { try? await Task.sleep(for: .seconds(delay)) }
      return backend.state.withLock { state in
        if state.unreachable.contains(product) { return .unreachable }
        if token != nil && state.upgradeRequired { return Reply(status: 426, body: ["error": "upgrade-required"]) }
        let credential = backend.credential(token, state)
        let reply = state[keyPath: tables].pull(request.json, credential: credential, at: backend.now + state.laterMs)
        guard backend.persist(&state) else { return .unreachable }
        return Reply(status: reply.status, body: reply.body)
      }
    }

    func openLive(token: SessionToken) async -> Reply<any LiveConnection> { .unreachable }
  }
}
#endif

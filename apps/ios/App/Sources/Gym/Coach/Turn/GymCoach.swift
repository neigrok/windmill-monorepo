import Foundation
import Observation
import Agent
import DomainKit
import GymDomain
import SyncCore
import SyncEngine
import SyncSchema
import WindmillPlatform

// gym Coach on the phone (gym Coach on the AI service §4): it admits a question, records it, and runs the turn on the Coach
// engine's `Turn` with gym's host and profile, each model round a call to the AI service. It recovers the turn a process
// death left in its last round, ends the one a seat change cuts off, and says why a send could not go. The room reads it.

// Why a send could not go: the phone's own admission (§4.1), or the AI service's refusal by code (AI service §6.5). Each is
// said once, as a notice at the conversation's end with the one door that exists (boards 08.38–08.45, 08.8, 01.10, 01.11,
// 08.7).
nonisolated enum CoachTurnRefusal: Equatable, Sendable {
  case offline
  case logArriving
  // `subject_exhausted`, by what holds the request where the refusal carried the allowance.
  case shortfall(AiAllowance.Shortfall?)
  case allowance(String)
  case freeMonthExhausted(resetsAtMs: Int64?)
  case rateLimited
  case updateRequired
  case absent
  case installation(String)
  case said(String)

  // A turn's code as the boards say it, with the allowance the service answered beside it: no code is the connection lost
  // before the turn began.
  init(code: String?, allowance: AiAllowance?) {
    switch code {
    case nil, "offline": self = .offline
    case "subject_exhausted": self = .shortfall(allowance?.shortfall)
    case "free_month_exhausted": self = .freeMonthExhausted(resetsAtMs: allowance?.budgetResetsAtMs)
    case "free_day_exhausted", "concurrency_exhausted": self = .allowance(code!)
    case "rate_limited", "busy", "paused": self = .rateLimited
    case "invalid_installation", "device_bound": self = .installation(code!)
    case "client-update-required": self = .updateRequired
    case "not-found": self = .absent
    default: self = .said(code!)
    }
  }

  var sentence: String {
    switch self {
    case .offline: String(localized: "No connection. Your question is kept here.")
    case .logArriving: String(localized: "Your log is still arriving on this phone. Ask again in a moment.")
    case .shortfall(let shortfall): AiAllowance.sentence(shortfall)
    case .allowance(let code): AiAllowance.sentence(code)
    case .freeMonthExhausted: String(localized: "Coach is paused for everyone this month.")
    case .rateLimited: CoachCopy.later
    case .updateRequired: String(localized: "This version can’t ask Coach any more. Update Windmill to continue.")
    case .absent: CoachCopy.absent
    case .installation("invalid_installation"): String(localized: "This phone can’t ask Coach signed out any more. Sign in to continue.")
    case .installation: String(localized: "This phone is linked to an account. Sign in to ask Coach.")
    case .said: CoachCopy.noAnswer
    }
  }

  // The one door the notice offers: sign-in where the phone's own AI allowance refused the send or its AI access belongs to
  // an account, Windmill One when signed in and the App Store line is open for this account, the lifter's own agent where
  // Coach's shared capacity is paused, the update, or Try again.
  func recovery(anonymous: Bool, canBuyWindmillOne: Bool = false) -> CoachRecovery? {
    switch self {
    case .offline: .tryAgain
    case .logArriving, .absent, .said, .allowance: nil
    case .shortfall: anonymous ? .signIn : (canBuyWindmillOne ? .windmillOne : nil)
    case .freeMonthExhausted, .rateLimited: .ownAgent
    case .updateRequired: .update
    case .installation: anonymous ? .signIn : nil
    }
  }

  // The composer stays closed on a cap and on a deployment without Coach, until the allowance reads open again;
  // everything else asks again.
  var capped: Bool {
    switch self {
    case .shortfall, .allowance, .freeMonthExhausted, .rateLimited, .absent: true
    case .offline, .logArriving, .updateRequired, .installation, .said: false
    }
  }

  // The `gym_ask_outcome` a refused send ends with, and the cap it names.
  var askOutcome: (outcome: String, cap: String?) {
    switch self {
    case .offline: ("offline", nil)
    case .shortfall, .allowance, .freeMonthExhausted: ("capped", "allowance")
    case .rateLimited: ("capped", "daily")
    case .absent: ("absent", nil)
    case .logArriving, .updateRequired, .installation, .said: ("refused", nil)
    }
  }
}

nonisolated enum CoachRecovery: Equatable, Sendable {
  case tryAgain, signIn, windmillOne, ownAgent, update

  var title: String {
    switch self {
    case .tryAgain: String(localized: "Try again")
    case .signIn: String(localized: "Sign in")
    case .windmillOne: String(localized: "Get Windmill One")
    case .ownAgent: String(localized: "Use your own AI agent")
    case .update: String(localized: "Update")
    }
  }
}

nonisolated extension AiAllowance {
  // The allowance as the AI service answers it (AI service §7), in the shape the room's words read; none where it holds no
  // code.
  init?(service json: JSON?) {
    guard let json, let code = try? json.member("code").asString() else { return nil }
    let amount = { (key: String) in (try? json.member(key).asString()) ?? "0" }
    self.init(code: code, currency: "USD", period: (try? json.member("period").asString()) ?? "", tier: (try? json.member("tier").asString()) ?? "",
              configured: true, limit: try? json.member("limit").asString(), used: amount("used"), reserved: amount("reserved"),
              remaining: amount("remaining"), resetsAtMs: try? json.member("resetsAt").asInteger(),
              budgetResetsAtMs: try? json.member("budgetResetsAt").asInteger())
  }
}

@Observable @MainActor final class GymCoach {
  // The turn this phone runs, while it runs: one it sent, or one it recovered after the process ended.
  struct Running: Equatable {
    let turn: GymDomain.OpenTurn.Turn
  }

  struct Engine {
    let turn: Turn
    let client: ServiceAiClient
    let host: GymTurnHost
  }

  let runner: ActionRunner
  let engine: Engine
  let profile: GymProfile
  let telemetry: any EventTelemetry
  let seat: @MainActor () throws -> Agent.Seat
  let installation: @MainActor () async throws -> Void
  let online: @MainActor () -> Bool
  var running: Running?
  var stopping = false
  // A round whose stream broke before its end, until the service answers again (08.52).
  var reconnecting = false
  // How the last send was refused, said once at the conversation's end; and a fault of this phone's own, said in the band.
  var refusal: CoachTurnRefusal?
  var error: String?
  @ObservationIgnored var started = false
  @ObservationIgnored var recovering = false
  @ObservationIgnored var seatChanges = 0
  @ObservationIgnored var played: (any AiTransport)?

  init(runner: ActionRunner, engine: Engine, profile: GymProfile, telemetry: any EventTelemetry, seat: @escaping @MainActor () throws -> Agent.Seat,
       installation: @escaping @MainActor () async throws -> Void, online: @escaping @MainActor () -> Bool) {
    self.runner = runner; self.engine = engine; self.profile = profile; self.telemetry = telemetry; self.seat = seat
    self.installation = installation; self.online = online
  }

  var offline: Bool { CoachFixture.offline || !online() }
  var logArriving: Bool {
    get throws { try CoachFixture.logArriving || !runner.read(Gym.scope) { try $0.firstPullComplete() } }
  }
  // Coach holds while a turn this replica marked is read back, or the seat changes.
  var holds: Bool { recovering || seatChanges > 0 }

  // MARK: - Asking

  // §4.1: admitted locally, recorded, and run; the turn it opened, or nil with the refusal said at the conversation's end,
  // the draft kept. A question past the bound never reaches here: the composer refuses it as it is typed. A turn the engine
  // withdraws gives its question back through `withdrawn`.
  func send(_ question: String, picture: CoachPictureRow?, thread: ID<CoachThread>?,
            withdrawn: @escaping @MainActor (GymDomain.OpenTurn.Turn) -> Void) async -> GymDomain.OpenTurn.Turn? {
    guard running == nil, !holds else { error = String(localized: "Coach is answering another message. Try again when it finishes."); return nil }
    guard question.utf8.count <= CoachRules.maxQuestionBytes else { return nil }
    if offline { refuse(.offline); return nil }
    let seat: Agent.Seat
    let profile: Profile
    do {
      seat = try self.seat()
      profile = try self.profile.profile(seat: seat.kind == .bound ? .bound : .anon)
    } catch {
      self.error = CoachCopy.accountChanging
      telemetry.failure("gym_coach_turn", kind: "unexpected")
      return nil
    }
    // The installation credential (§8.2), minted on first use and never replaced once invalid, which the pass is asked with.
    if seat.kind == .anon {
      do { try await installation() } catch {
        if let refused = Self.refusal(for: error) { refuse(refused) } else { self.error = (error as? AppFailure)?.message ?? CoachCopy.noAnswer; outcome("refused") }
        return nil
      }
    }
    guard running == nil, !holds, (try? self.seat()) == seat else { error = String(localized: "Coach is answering another message. Try again when it finishes."); return nil }
    let turn: GymDomain.OpenTurn.Turn
    do {
      if try logArriving { refuse(.logArriving); return nil }
      if let picture, try runner.run(KeepPicture(picture: picture)).refusal != nil { error = String(localized: "Your message couldn’t be saved. Try again."); return nil }
      let pictures = picture.map { [GymDomain.Picture(id: $0.id, mediaType: "image/jpeg", localOnly: true)] } ?? []
      guard let opened = try runner.run(OpenTurn(thread: thread, question: question, pictures: pictures)).value else {
        error = String(localized: "Your message couldn’t be saved. Try again.")
        return nil
      }
      turn = opened
    } catch {
      self.error = String(localized: "Your message couldn’t be saved. Try again.")
      telemetry.failure("gym_coach_turn", kind: "storage")
      return nil
    }
    running = Running(turn: turn); refusal = nil; error = nil; stopping = false; reconnecting = false
    telemetry.event("gym_ask_started", properties: ["screen": "coach"])
    engine.host.next = GymTurnHost.Opened(turn: turn)
    let asked = ContinuousClock.now
    let input = TurnInput(turnId: turn.coach.description, seat: seat, question: TextSpec.isBlank(question) ? "" : question)
    Task {
      let end = await engine.turn.run(input: input, profile: profile)
      finished(turn, end: end, asked: asked, withdrawn: withdrawn)
    }
    return turn
  }

  // A turn ended. One the engine withdrew never began: its records are gone, its question goes back to the field and its
  // refusal is said. One that ended failed says its refusal where it names a cap or a door; how any other ended is the
  // message's own line. A run that never took its records, since another held the engine, withdraws them itself; one that
  // the seat's change ended, or whose conversation went on another device, says nothing.
  func finished(_ turn: GymDomain.OpenTurn.Turn, end: TurnEnd?, asked: ContinuousClock.Instant, withdrawn: @MainActor (GymDomain.OpenTurn.Turn) -> Void) {
    let duration = Int64(asked.duration(to: .now).components.seconds * 1_000)
    let untaken = end == nil && engine.host.next?.turn == turn
    if untaken {
      engine.host.next = nil
      do { _ = try runner.run(WithdrawTurn(turn: turn)) } catch { telemetry.failure("gym_coach_turn", kind: "storage") }
    }
    let current = running?.turn == turn
    if current { running = nil; stopping = false; reconnecting = false }
    guard let end, current else {
      telemetry.event("gym_ask_outcome", properties: ["screen": "coach", "outcome": "failed"], durationMs: duration)
      if untaken, current {
        error = String(localized: "Coach is answering another message. Try again when it finishes.")
        withdrawn(turn)
      }
      return
    }
    let refused = CoachTurnRefusal(code: end.code, allowance: AiAllowance(service: engine.client.lastAllowance))
    let stands = (try? runner.read(Gym.scope) { try $0.repository(CoachMessage.self).find(turn.coach, in: .drawn) != nil }) ?? false
    error = nil
    var ended = ["screen": "coach", "outcome": Self.outcome(of: end.state)]
    switch (stands, end.state, refused) {
    case (false, _, _):
      refusal = refused
      ended["outcome"] = refused.askOutcome.outcome
      ended["cap"] = refused.askOutcome.cap
    case (true, .failed, .said):
      refusal = nil
    case (true, .failed, _):
      refusal = refused
      if refused.askOutcome.cap == "allowance" { ended["outcome"] = "capped"; ended["cap"] = "allowance" }
    case (true, _, _):
      refusal = nil
    }
    telemetry.event("gym_ask_outcome", properties: ended, durationMs: duration)
    if !stands { withdrawn(turn) }
  }

  static func outcome(of state: TurnEnd.State) -> String {
    switch state {
    case .completed: "answered"
    case .stopped: "cancelled"
    case .declined: "refused"
    case .failed, .interrupted: "failed"
    }
  }

  // A seat the phone could not take: no connection, a deployment with no installation door, or the installation the server
  // refused by code; a keychain or account fault is this phone's own and stays a band message.
  static func refusal(for error: any Error) -> CoachTurnRefusal? {
    if GymRESTClient.needsConnection(error) { return .offline }
    guard let failure = error as? AiRequestFailure else { return nil }
    if failure.status == 404 { return .absent }
    return CoachTurnRefusal(code: (try? JSONDecoder().decode(InstallationFailure.self, from: failure.body))?.code ?? "unavailable", allowance: nil)
  }

  // A send refused before any record: said once at the conversation's end, the draft kept.
  func refuse(_ refused: CoachTurnRefusal) {
    refusal = refused; error = nil
    var ended = ["screen": "coach", "outcome": refused.askOutcome.outcome]
    if let cap = refused.askOutcome.cap { ended["cap"] = cap }
    telemetry.event("gym_ask_outcome", properties: ended)
  }

  func outcome(_ outcome: String) {
    telemetry.event("gym_ask_outcome", properties: ["screen": "coach", "outcome": outcome])
  }

  // Stop: the turn ends stopped before its next round or call; the round in flight finishes on the service.
  func stop() {
    guard running != nil, !stopping else { return }
    stopping = true
    engine.turn.stop()
    #if DEBUG && targetEnvironment(simulator)
    (played as? PlayedCoachService)?.stopped()
    #endif
  }

  // MARK: - The process and the seat

  // Coach engine §5, as the room starts: the turn this replica's mark names, while its writer has not ended it, is read back
  // from its last round's answer, or ended `interrupted` where that cannot be read; a mark naming a message that ended, or
  // one gone from a replica that holds its whole log, lets go of it.
  func start() {
    guard !started else { return }
    started = true
    Task { await recover() }
  }

  func recover() async {
    guard running == nil, !holds, let seat = try? seat(), let profile = try? profile.profile(seat: seat.kind == .bound ? .bound : .anon) else { return }
    recovering = true
    defer { recovering = false }
    do {
      guard let mark = try runner.run(RecoverMark()).value, let turnId = mark.turnId else { return }
      let found = try runner.read(Gym.scope) { read in
        try read.repository(CoachMessage.self).find(turnId, in: .drawn).map { (message: $0, own: $0.writersOwn(replica: read.replica, mark: mark)) }
      }
      guard let found, found.own else {
        if try found != nil || runner.read(Gym.scope, { try $0.firstPullComplete() }) { _ = try runner.run(ForgetRunningTurn(message: turnId)) }
        return
      }
      let turn = GymDomain.OpenTurn.Turn(thread: found.message.threadId, lifter: found.message.id, coach: found.message.id)
      running = Running(turn: turn); stopping = false
      _ = await engine.turn.recover(input: TurnInput(turnId: turnId.description, seat: seat, question: ""), profile: profile)
      if running?.turn == turn { running = nil; stopping = false; reconnecting = false }
    } catch {
      telemetry.failure("gym_coach_turn", kind: "storage")
    }
  }

  // Coach engine §5, the seat changes: a sign-in that rebinds, one that waits on its decision, or a sign-out ends the running
  // turn `interrupted` and drops its pass before the seat is replaced; Coach holds until the change has finished, and
  // nothing of the seat that left stays said.
  func seatWillChange() async {
    seatChanges += 1
    await engine.turn.seatWillChange()
    engine.host.seatDidChange()
    running = nil; stopping = false; reconnecting = false; refusal = nil; error = nil
  }

  func seatChangeFinished() {
    seatChanges = max(0, seatChanges - 1)
  }
}

// The engine's telemetry port and the AI client's diagnostics on the room's telemetry: an event for each call and each turn,
// with no word of the person's or the model's, and each failure under its static name.
@MainActor final class GymCoachTelemetry: Agent.Telemetry, AiDiagnostics {
  let telemetry: any EventTelemetry

  init(telemetry: any EventTelemetry) { self.telemetry = telemetry }

  func hostFailure() { failure("host") }

  func failure(_ kind: String) { telemetry.failure("gym_coach_turn", kind: kind) }

  func failure(operation: String, kind: String) { telemetry.failure(operation, kind: kind) }

  func ability(name: String, code: String?) {
    telemetry.event("coach_ability", properties: ["name": name, "outcome": code ?? "ok"])
  }

  func turn(state: TurnEnd.State, seat: Agent.Seat.Kind, code: String?, rounds: Int, abilityCalls: Int, refusals: Int, answerBytes: Int, durationMs: Int64) {
    var properties = ["state": state.rawValue, "seat": seat.rawValue, "ability_calls": String(abilityCalls), "refusals": String(refusals),
                      "answer_bytes": String(answerBytes)]
    if let code { properties["code"] = code }
    telemetry.event("coach_turn", properties: properties, durationMs: durationMs)
  }
}

// The AI service's transport as the room watches it (08.52): a round whose stream broke before its end is reconnecting until
// the service answers again.
@MainActor final class WatchedAiTransport: AiTransport {
  let base: any AiTransport
  let reconnecting: @MainActor (Bool) -> Void

  init(_ base: any AiTransport, reconnecting: @escaping @MainActor (Bool) -> Void) {
    self.base = base; self.reconnecting = reconnecting
  }

  func send(_ request: AiRequest) async throws -> AiResponse {
    let round = request.path.hasPrefix("/v1/calls/")
    let response: AiResponse
    do { response = try await base.send(request) } catch {
      if round { reconnecting(true) }
      throw error
    }
    guard round, response.status == 200, response.contentType.hasPrefix("text/event-stream") else { return response }
    reconnecting(false)
    return AiResponse(status: response.status, contentType: response.contentType, bytes: watched(response.bytes))
  }

  func upgrade(_ request: AiRequest, subprotocol: String) async throws -> AiUpgrade { try await base.upgrade(request, subprotocol: subprotocol) }

  func cancel() {
    base.cancel()
    reconnecting(false)
  }

  // The stream as it arrives, told broken when it closes or fails before its `ended` or `failed` event.
  func watched(_ bytes: AsyncThrowingStream<[UInt8], Error>) -> AsyncThrowingStream<[UInt8], Error> {
    AsyncThrowingStream { continuation in
      let task = Task { @MainActor [reconnecting] in
        var seen = "", ended = false
        do {
          for try await chunk in bytes {
            seen = String(seen.suffix(16)) + String(decoding: chunk, as: UTF8.self)
            ended = ended || ["event: ended", "event:ended", "event: failed", "event:failed"].contains { seen.contains($0) }
            continuation.yield(chunk)
          }
          if !ended, !Task.isCancelled { reconnecting(true) }
          continuation.finish()
        } catch {
          if !ended, !Task.isCancelled { reconnecting(true) }
          continuation.finish(throwing: error)
        }
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }
}

extension GymCoach {
  // Coach as the app composes it on the room's runner: the engine's turn over gym's host, the AI client on the transport a
  // test gives, the service a Debug launch plays, or the server's origin, under the account signed in or this phone's
  // installation.
  static func make(gym: GymModel, runtime: AppRuntime, transport given: (any AiTransport)? = nil) throws -> GymCoach {
    let profile = try GymProfile()
    let seat = { @MainActor () throws -> Agent.Seat in
      guard let account = try runtime.account() else { return Agent.Seat(kind: .anon, key: "installation") }
      return Agent.Seat(kind: .bound, key: account)
    }
    let ports = GymCoachTelemetry(telemetry: gym.telemetry)
    let appBaseUrl = runtime.settings.baseURL?.absoluteString ?? "https://windmill.works"
    let callIDs = CoachRuntime(clock: AiSystemClock(), lease: CoachBackgroundLease(), expired: {})
    let host = GymTurnHost(runner: gym.runner, profile: profile, shares: CoachFixture.rest(gym), appBaseUrl: appBaseUrl, telemetry: ports,
                           seat: seat, pictureId: { try callIDs.callID() })
    #if DEBUG && targetEnvironment(simulator)
    let played: (any AiTransport)? = PlayedCoachService.asked(runner: gym.runner)
    #else
    let played: (any AiTransport)? = nil
    #endif
    weak var owner: GymCoach?
    // The server's origin, plain HTTP on this Mac's own address alone, as a local stack serves it.
    let origin = runtime.settings.baseURL ?? URL(string: "https://windmill.works")!
    let network = { try AiURLSessionTransport(origin: origin, allowLoopbackHTTP: ["127.0.0.1", "localhost"].contains(origin.host ?? "")) }
    let transport = WatchedAiTransport(try given ?? played ?? network()) { owner?.reconnecting = $0 && owner?.stopping != true }
    let engine = runtime.engine
    let credentials = { @MainActor (seat: Agent.Seat) throws -> AiCredentials in
      let installation = try runtime.installation.credentials.read()
      guard seat.kind == .bound else { return AiCredentials(installation: installation) }
      return AiCredentials(session: runtime.tokens.token(for: seat.key)?.value, installation: installation)
    }
    let online = { @MainActor in engine.status.online && !CoachFixture.offline }
    let client = ServiceAiClient(transport: transport, clock: AiSystemClock(), diagnostics: ports, credentials: credentials, connection: online)
    let turn = Turn(host: host, client: client, telemetry: ports, runtime: callIDs)
    let coach = GymCoach(runner: gym.runner, engine: Engine(turn: turn, client: client, host: host), profile: profile, telemetry: gym.telemetry,
                         seat: seat, installation: { _ = try await runtime.installation.credential() }, online: online)
    coach.played = played
    owner = coach
    runtime.gymBinding.coach = coach
    return coach
  }
}

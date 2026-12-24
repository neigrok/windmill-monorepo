import Foundation
import Observation
import Agent
import DomainKit
import GymDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncSchema
import WindmillPlatform

// gym Coach on the phone (gym Coach on the AI service §4): it admits a question, records it, and runs the turn on the Coach
// engine's `Turn` with gym's host and profile, each model round a call to the AI service. It recovers the turn a process
// death left in its last round, ends the one a seat change cuts off and the one nobody ends, and says why a send could not
// go. The room reads it.

// Why a send could not go: the phone's own admission (§4.1), or the AI service's refusal by code (AI service §6.5). Each is
// said once, as a notice at the conversation's end with the one door that exists (boards 08.38–08.45, 08.8, 08.58, 01.10,
// 01.11, 08.7).
nonisolated enum CoachTurnRefusal: Equatable, Sendable {
  case offline
  case logArriving
  // `subject_exhausted`, by what holds the request where the refusal carried the allowance, the moment a spent allowance
  // comes back where the allowance named it, and whether it is Windmill One's own.
  case shortfall(AiAllowance.Shortfall?, endsAtMs: Int64? = nil, ofWindmillOne: Bool = false)
  // `free_day_exhausted`, with the moment the shared pool comes back where the allowance named it, or `concurrency_exhausted`.
  case allowance(String, endsAtMs: Int64? = nil)
  case freeMonthExhausted(resetsAtMs: Int64?)
  case rateLimited
  case updateRequired
  case absent
  case installation(String)
  // A session the server no longer takes, or Coach signed out switched off on this server: either asks for the account.
  case sessionLapsed
  case anonymousUnavailable
  case said(String)

  // A turn's code as the boards say it, with the allowance the refusal itself carried: no code is the connection lost
  // before the turn began.
  init(code: String?, allowance: AiAllowance?, anonymous: Bool) {
    switch code {
    case nil, "offline": self = .offline
    case "subject_exhausted": self = .shortfall(allowance?.shortfall, endsAtMs: allowance?.liftsAtMs(refused: "subject_exhausted"),
                                                ofWindmillOne: allowance?.tier == "one")
    case "free_month_exhausted": self = .freeMonthExhausted(resetsAtMs: allowance?.liftsAtMs(refused: "free_month_exhausted"))
    case "free_day_exhausted": self = .allowance("free_day_exhausted", endsAtMs: allowance?.liftsAtMs(refused: "free_day_exhausted"))
    case "concurrency_exhausted": self = .allowance("concurrency_exhausted")
    case "rate_limited", "busy", "paused": self = .rateLimited
    case "invalid_installation", "device_bound": self = .installation(code!)
    case "unauthenticated": self = .sessionLapsed
    case "anonymous_ai_unavailable": self = anonymous ? .anonymousUnavailable : .absent
    case "client-update-required": self = .updateRequired
    case "not-found": self = .absent
    default: self = .said(code!)
    }
  }

  var sentence: String {
    switch self {
    case .offline: String(localized: "No connection. Your question is kept here.")
    case .logArriving: String(localized: "Your log is still arriving on this phone. Ask again in a moment.")
    case .shortfall(let shortfall, _, _): AiAllowance.sentence(shortfall)
    case .allowance(let code, _): AiAllowance.sentence(code)
    case .freeMonthExhausted: String(localized: "Coach is paused for everyone this month.")
    case .rateLimited: CoachCopy.later
    case .updateRequired: String(localized: "This version can’t ask Coach any more. Update Windmill to continue.")
    case .absent: CoachCopy.absent
    case .installation("invalid_installation"): String(localized: "This phone can’t ask Coach signed out any more. Sign in to continue.")
    case .installation: String(localized: "This phone is linked to an account. Sign in to ask Coach.")
    case .sessionLapsed, .anonymousUnavailable: String(localized: "Coach needs your workout log. Please sign in.")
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
    case .sessionLapsed, .anonymousUnavailable: .signIn
    }
  }

  // Whether the composer stays closed at `nowMs`: on a cap whose allowance names the moment it lifts, until that moment,
  // and on a deployment without Coach. Every other refusal is said once, and the next send asks again.
  func closes(at nowMs: Int64) -> Bool {
    switch self {
    case .absent: true
    case .shortfall(.spent, let lifts?, _), .allowance("free_day_exhausted", let lifts?), .freeMonthExhausted(let lifts?): nowMs < lifts
    default: false
    }
  }

  // Whether an account that comes to Windmill One leaves this refusal behind: a cap of any allowance but Windmill One's own.
  var endsWithWindmillOne: Bool {
    switch self {
    case .shortfall(_, _, let ofWindmillOne): !ofWindmillOne
    case .allowance, .freeMonthExhausted: true
    case .offline, .logArriving, .rateLimited, .updateRequired, .absent, .installation, .sessionLapsed, .anonymousUnavailable, .said: false
    }
  }

  // The `gym_ask_outcome` a refused send ends with, and the cap it names.
  var askOutcome: (outcome: String, cap: String?) {
    switch self {
    case .offline: ("offline", nil)
    case .shortfall, .allowance, .freeMonthExhausted: ("capped", "allowance")
    case .rateLimited: ("capped", "daily")
    case .absent: ("absent", nil)
    case .logArriving, .updateRequired, .installation, .sessionLapsed, .anonymousUnavailable, .said: ("refused", nil)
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

@Observable @MainActor final class GymCoach: GymTurnHost.Listener {
  // The turn this phone runs, from its admission until it ends: one it sent, or one it recovered after the process ended,
  // under a seat signed in or signed out.
  struct Running: Equatable {
    let turn: GymDomain.OpenTurn.Turn
    let anonymous: Bool
  }

  struct Engine {
    let turn: Turn
    let client: WitnessedAiClient
    let host: GymTurnHost
  }

  static let busy = String(localized: "Coach is answering another message. Try again when it finishes.")
  static let unsaved = String(localized: "Your message couldn’t be saved. Try again.")

  let runner: ActionRunner
  let engine: Engine
  let profile: GymProfile
  let telemetry: any EventTelemetry
  let seat: @MainActor () throws -> Agent.Seat
  // What a seat needs before its pass is asked: a session held for an account, which a seat changing lacks
  // (`HostFailure.staleSeat`), and this phone's installation credential (§8.2), minted on first use and never replaced
  // once invalid.
  let prepare: @MainActor (Agent.Seat) async throws -> Void
  let online: @MainActor () -> Bool
  // Whether Coach is turned on: nothing of a send leaves the phone while it is not, the installation's credential included.
  let services: AiServicesModel
  // The server's clock as the live sync connection measures it, which a turn nobody ends is judged by.
  let freshness: @MainActor () -> SyncFreshness
  // How far the account has come to Windmill One, which a cap is judged by.
  let reach: @MainActor () -> WindmillOneReach
  var running: Running?
  // The last answer's words as the engine handed them over, ahead of its record until the record ends.
  var live: (message: ID<CoachMessage>, text: String)?
  var stopping = false
  // A round whose stream broke before its end, until the service answers again (08.52).
  var reconnecting = false
  // How the last send was refused, said once at the conversation's end, with how far the account had come to Windmill One
  // by then; and a fault of this phone's own, said in the band.
  var refused: (refusal: CoachTurnRefusal, reach: WindmillOneReach)?
  var refusal: CoachTurnRefusal? {
    get { refused?.refusal }
    set { refused = newValue.map { ($0, reach()) } }
  }
  var error: String?
  @ObservationIgnored var sweep: Task<Void, Never>?
  @ObservationIgnored var recovering = false
  @ObservationIgnored var seatChanges = 0
  @ObservationIgnored var played: (any AiTransport)?
  // What the sweep reports once a process: each message whose calls or receipt this build could not read, each stale
  // turn whose end its record refused, and a fault of the store.
  @ObservationIgnored var unreadable: Set<ID<CoachMessage>> = []
  @ObservationIgnored var unended: Set<ID<CoachMessage>> = []
  @ObservationIgnored var sweepFailed = false

  init(runner: ActionRunner, engine: Engine, profile: GymProfile, telemetry: any EventTelemetry, seat: @escaping @MainActor () throws -> Agent.Seat,
       prepare: @escaping @MainActor (Agent.Seat) async throws -> Void, online: @escaping @MainActor () -> Bool, services: AiServicesModel,
       freshness: @escaping @MainActor () -> SyncFreshness, reach: @escaping @MainActor () -> WindmillOneReach) {
    self.runner = runner
    self.engine = engine
    self.profile = profile
    self.telemetry = telemetry
    self.seat = seat
    self.prepare = prepare
    self.online = online
    self.services = services
    self.freshness = freshness
    self.reach = reach
    engine.host.listener = self
    followReach()
  }

  // A cap stands as long as the allowance that named it: once the account has come further to Windmill One than it had as the
  // cap was said, the notice goes, the composer opens and the next send asks the service.
  func followReach() {
    let come = withObservationTracking { reach() } onChange: { [weak self] in
      Task { @MainActor [weak self] in self?.followReach() }
    }
    guard let refused, refused.refusal.endsWithWindmillOne, come > refused.reach else { return }

    refusal = nil
  }

  // Whether the last refusal keeps the composer closed at `nowMs`. A cap of an allowance the account had already left for
  // Windmill One keeps nothing closed: the service gives the new one a moment later, and each send asks it again.
  func closed(at nowMs: Int64) -> Bool {
    guard let refused, refused.refusal.closes(at: nowMs) else { return false }

    return !refused.refusal.endsWithWindmillOne || refused.reach == .without
  }

  func answering(_ message: ID<CoachMessage>, text: String) { live = (message, text) }

  var offline: Bool { CoachFixture.offline || !online() }
  var logArriving: Bool {
    get throws { try CoachFixture.logArriving || !runner.read(Gym.scope) { try $0.firstPullComplete() } }
  }
  // Coach holds while a turn this replica marked is read back, or the seat changes.
  var holds: Bool { recovering || seatChanges > 0 }

  // MARK: - Asking

  // §4.1: admitted locally, recorded, and run; the turn it opened, or nil with the refusal said at the conversation's end,
  // the draft kept. A question past the bound never reaches here: the composer refuses it as it is typed, and while Coach is
  // not turned on the conversation asks to turn it on first, so a send here then is refused before anything leaves the
  // phone. A send clears what the last one was refused, and a turn the engine withdraws gives its question back through
  // `withdrawn`.
  func send(_ question: String, picture: CoachPictureRow?, thread: ID<CoachThread>?,
            withdrawn: @escaping @MainActor (GymDomain.OpenTurn.Turn) -> Void) async -> GymDomain.OpenTurn.Turn? {
    guard services.ask(at: .sendToCoach) == nil else {
      telemetry.failure("gym_coach_turn", kind: "unexpected", properties: ["cause": "not_turned_on"])
      return nil
    }
    guard running == nil, !holds else { error = Self.busy; return nil }
    guard question.utf8.count <= CoachRules.maxQuestionBytes else { return nil }
    refusal = nil; error = nil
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
    do { try await prepare(seat) } catch {
      if error is HostFailure { self.error = CoachCopy.accountChanging; outcome("refused") }
      else if let refused = Self.refusal(for: error) { refuse(refused) }
      else { self.error = (error as? AppFailure)?.message ?? CoachCopy.noAnswer; outcome("refused") }
      return nil
    }
    // Coach turned off while the installation was taken: nothing is written, and the question stays in the field.
    guard services.ask(at: .sendToCoach) == nil else { return nil }
    guard running == nil, !holds, (try? self.seat()) == seat else { error = Self.busy; return nil }
    let turn: GymDomain.OpenTurn.Turn
    do {
      if try logArriving { refuse(.logArriving); return nil }
      if let picture, try runner.run(KeepPicture(picture: picture)).refusal != nil { error = Self.unsaved; return nil }
      let pictures = picture.map { [GymDomain.Picture(id: $0.id, mediaType: "image/jpeg", localOnly: true)] } ?? []
      guard let admitted = try engine.host.admit(OpenTurn(thread: thread, question: question, pictures: pictures), seat: seat).value else {
        error = Self.unsaved
        return nil
      }
      turn = admitted
    } catch is HostFailure {
      error = Self.busy
      return nil
    } catch {
      self.error = Self.unsaved
      telemetry.failure("gym_coach_turn", kind: "storage")
      return nil
    }
    running = Running(turn: turn, anonymous: seat.kind == .anon); stopping = false; reconnecting = false
    engine.client.failure = nil
    telemetry.event("gym_ask_started", properties: ["screen": "coach"])
    let asked = ContinuousClock.now
    let input = TurnInput(turnId: turn.coach.description, seat: seat, question: TextSpec.isBlank(question) ? "" : question)
    Task {
      let end = await engine.turn.run(input: input, profile: profile)
      finished(turn, end: end, asked: asked, withdrawn: withdrawn)
    }
    return turn
  }

  // A turn ended. A run that never took its records, since another turn held the engine or their open failed, gives them
  // back: they go, and the question returns to the field. One the engine withdrew never began: its records are gone, its
  // question goes back and its refusal is said, with the allowance that refusal carried. One that ended failed says its
  // refusal where it names a cap or a door; how any other ended is the message's own line. One the seat's change ended, or
  // whose conversation went on another device, says nothing.
  func finished(_ turn: GymDomain.OpenTurn.Turn, end: TurnEnd?, asked: ContinuousClock.Instant, withdrawn: @MainActor (GymDomain.OpenTurn.Turn) -> Void) {
    let duration = Int64(asked.duration(to: .now).components.seconds * 1_000)
    let ran = running?.turn == turn ? running : nil
    if ran != nil { running = nil; stopping = false; reconnecting = false }
    let untaken: Bool
    do { untaken = try engine.host.withdrawUntaken(turn) } catch {
      untaken = false
      if !(error is HostFailure) { telemetry.failure("gym_coach_turn", kind: "storage") }
    }
    guard let end, let ran, !untaken else {
      telemetry.event("gym_ask_outcome", properties: ["screen": "coach", "outcome": "failed"], durationMs: duration)
      if untaken, ran != nil {
        if let end { refusal = .said(end.code ?? "invalid-answer") } else { error = Self.busy }
        withdrawn(turn)
      }
      return
    }
    let failure = engine.client.failure.flatMap { $0.code == end.code ? $0 : nil }
    let refused = CoachTurnRefusal(code: end.code, allowance: AiAllowance(service: failure?.allowance), anonymous: ran.anonymous)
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
    return CoachTurnRefusal(code: (try? JSONDecoder().decode(InstallationFailure.self, from: failure.body))?.code ?? "unavailable", allowance: nil,
                            anonymous: true)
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
  // one gone from a replica that holds its whole log, lets go of it. Then, each minute, the messages are swept.
  func start() {
    guard sweep == nil else { return }
    sweep = Task { [weak self] in
      await self?.recover()
      while !Task.isCancelled, self != nil {
        self?.sweepMessages()
        try? await Task.sleep(for: .seconds(60))
      }
    }
  }

  // The messages this phone holds. One whose calls or receipt this build cannot read, as another device's may land, is drawn
  // with its text alone and reported once, with nothing of it. Coach engine §5, a turn nobody ends: a running Coach message
  // no write has reached for thirty minutes by the server's clock, as the live sync connection measures it, ends
  // `interrupted`, and one whose record refuses that end is reported once. A phone whose sync is not live ends none, and the
  // turn this phone runs is its own to end. A fault of the store is reported once, however many minutes it lasts.
  func sweepMessages() {
    do {
      let messages = try runner.read(Gym.scope) { try $0.repository(CoachMessage.self).all(in: .drawn) }
      for message in messages where message.malformed && unreadable.insert(message.id).inserted {
        telemetry.failure("gym_coach_turn", kind: "decode")
      }
      let fresh = freshness()
      guard fresh.live, let serverNow = fresh.serverNow else { return }
      for message in messages where message.role == .coach && message.state == .running && message.id != running?.turn.coach {
        if try runner.run(InterruptStaleTurn(message.id, serverNow: serverNow)).refusal != nil, unended.insert(message.id).inserted {
          telemetry.failure("gym_coach_turn", kind: "refusal")
        }
      }
    } catch {
      if !sweepFailed { telemetry.failure("gym_coach_turn", kind: "storage") }
      sweepFailed = true
    }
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
      running = Running(turn: turn, anonymous: seat.kind == .anon); stopping = false
      _ = await engine.turn.recover(input: TurnInput(turnId: turnId.description, seat: seat, question: ""), profile: profile)
      if running?.turn == turn { running = nil; stopping = false; reconnecting = false }
    } catch {
      telemetry.failure("gym_coach_turn", kind: "storage")
    }
  }

  // Coach engine §5, the seat changes: a sign-in that rebinds, one that waits on its decision, or a sign-out ends the running
  // turn `interrupted` and drops its pass before the seat is replaced, whether the engine had opened it or the host still
  // held its records; Coach holds until the change has finished, and nothing of the seat that left stays said.
  func seatWillChange() async {
    seatChanges += 1
    await engine.turn.seatWillChange()
    engine.host.seatDidChange()
    running = nil; live = nil; stopping = false; reconnecting = false; refusal = nil; error = nil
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

  func hostFailure() { telemetry.failure("agent-host", kind: "host") }

  func failure(_ kind: String) { telemetry.failure("gym_coach_turn", kind: kind) }

  func failure(operation: String, kind: String) { telemetry.failure(operation, kind: kind) }

  // An answer of the Share door this phone cannot read, told as the Share sheet tells it.
  func shareUnreadable() {
    telemetry.event("api_request_failed", properties: ["method": "POST", "route": "/v1/gym", "operation": "gym_rest", "failure_kind": "decode"])
    telemetry.failure("gym_rest", kind: "decode")
  }

  func ability(name: String, code: String?) {
    telemetry.event("coach_ability", properties: ["name": name, "outcome": code ?? "ok"])
  }

  func turn(state: TurnEnd.State, seat: Agent.Seat.Kind, code: String?, rounds: Int, abilityCalls: Int, refusals: Int, answerBytes: Int, durationMs: Int64) {
    var properties = ["state": state.rawValue, "seat": seat.rawValue, "rounds": String(rounds), "ability_calls": String(abilityCalls),
                      "refusals": String(refusals), "answer_bytes": String(answerBytes)]
    if let code { properties["code"] = code }
    telemetry.event("coach_turn", properties: properties, durationMs: durationMs)
  }
}

// The AI client as the turn uses it, keeping the failure a request last ended in, with the allowance that came beside it,
// so a refused turn is said with its own refusal's allowance and never one an earlier turn read.
@MainActor final class WitnessedAiClient: Agent.AiClient {
  let base: ServiceAiClient
  var failure: AiFailure?

  init(_ base: ServiceAiClient) { self.base = base }

  var connected: Bool { base.connected }

  func allowance(profile: Profile, seat: Agent.Seat) async throws -> JSON {
    try await witnessed { try await base.allowance(profile: profile, seat: seat) }
  }

  func upload(_ pictures: [Agent.Picture], profile: Profile, seat: Agent.Seat) async throws {
    try await witnessed { try await base.upload(pictures, profile: profile, seat: seat) }
  }

  func call(id: String, request: JSON, profile: Profile, seat: Agent.Seat, pictures: [Agent.Picture],
            receive: @escaping @MainActor (AiEvent) async throws -> Void) async throws {
    try await witnessed { try await base.call(id: id, request: request, profile: profile, seat: seat, pictures: pictures, receive: receive) }
  }

  func recover(id: String, profile: Profile, seat: Agent.Seat, receive: @escaping @MainActor (AiEvent) async throws -> Void) async throws {
    try await witnessed { try await base.recover(id: id, profile: profile, seat: seat, receive: receive) }
  }

  func invalidAnswer() { base.invalidAnswer() }
  func stopAskingAgain() { base.stopAskingAgain() }
  func seatWillChange() { failure = nil; base.seatWillChange() }

  func witnessed<Value>(_ request: () async throws -> Value) async throws -> Value {
    do { return try await request() } catch let ended as AiFailure {
      failure = ended
      throw ended
    }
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
  // installation, its caps judged by how far that account has come to Windmill One.
  static func make(gym: GymModel, runtime: AppRuntime, transport given: (any AiTransport)? = nil,
                   reach: @escaping @MainActor () -> WindmillOneReach = { .without }) throws -> GymCoach {
    let profile = try GymProfile()
    let seat = { @MainActor () throws -> Agent.Seat in
      guard let account = try runtime.account() else { return Agent.Seat(kind: .anon, key: "installation") }
      return Agent.Seat(kind: .bound, key: account)
    }
    let ports = GymCoachTelemetry(telemetry: gym.telemetry)
    let appBaseUrl = runtime.settings.baseURL?.absoluteString ?? "https://windmill.works"
    let callIDs = CoachRuntime(clock: AiSystemClock(), lease: CoachBackgroundLease(), answers: gym.aiServices, expired: {})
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
    let engine = runtime.gymEngine
    // Signed in, the session asks the pass, with the installation beside it where this phone can read one; a session gone
    // is a seat changing. Signed out, the installation alone, which the played service never needs minted.
    let credentials: @MainActor @Sendable (Agent.Seat) throws -> AiCredentials = { seat in
      guard seat.kind == .bound else { return AiCredentials(installation: try runtime.installation.credentials.read()) }
      guard let session = runtime.gymEngine.tokens.token(for: seat.key)?.value else { throw HostFailure.staleSeat }
      return AiCredentials(session: session, installation: try? runtime.installation.credentials.read())
    }
    let mints = played == nil
    let online = { @MainActor in engine.status.online && !CoachFixture.offline }
    let service = ServiceAiClient(transport: transport, clock: AiSystemClock(), diagnostics: ports, credentials: credentials, connection: online)
    let client = WitnessedAiClient(service)
    let turn = Turn(host: host, client: client, telemetry: ports, runtime: callIDs)
    let coach = GymCoach(runner: gym.runner, engine: Engine(turn: turn, client: client, host: host), profile: profile, telemetry: gym.telemetry,
                         seat: seat, prepare: { seat in
                           if seat.kind == .bound { _ = try credentials(seat) } else if mints { _ = try await runtime.installation.credential() }
                         }, online: online, services: gym.aiServices,
                         freshness: { (try? engine.read(Gym.scope) { try $0.freshness() }) ?? SyncFreshness() }, reach: reach)
    coach.played = played
    owner = coach
    runtime.gymBinding.coach = coach
    return coach
  }
}

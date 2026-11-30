import Foundation
import Observation
import DomainKit
import GymDomain
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema

// The turn driver (Coach §4): the phone side of one turn. It admits a question locally, records the turn on the replica,
// gathers the context reads, history and pictures, opens the stream, streams the answer's text onto the Coach message, runs
// each batch of ability calls through the replica executor and posts their results, ends the turn with its terminal state,
// and handles Stop, a dropped connection, the background and the turns a process death or a seat change left running.

// Why a send could not go: the phone's own admission (Coach §4.1), or the server's refusal by §6.5 code. Each is said once,
// as a notice at the conversation's end with the one door that exists (boards 08.38–08.45, 08.8, 01.10, 01.11, 08.7).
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

  init(code: String, status: Int? = nil, resetsAtMs: Int64? = nil, allowance: AiAllowance? = nil) {
    switch code {
    case "subject_exhausted": self = .shortfall(allowance?.shortfall)
    case "free_month_exhausted": self = .freeMonthExhausted(resetsAtMs: resetsAtMs)
    case "invalid_installation", "installation_bound", "device_bound": self = .installation(code)
    case _ where TurnRefusal.allowanceCodes.contains(code): self = .allowance(code)
    case "coach-rate-limited": self = .rateLimited
    case "coach-update-required", "client-update-required": self = .updateRequired
    case _ where status == 404: self = .absent
    default: self = .said(code)
    }
  }

  var code: String {
    switch self {
    case .allowance(let code), .installation(let code), .said(let code): code
    case .offline: "offline"
    case .logArriving: "coach-replica-syncing"
    case .shortfall: "subject_exhausted"
    case .freeMonthExhausted: "free_month_exhausted"
    case .rateLimited: "coach-rate-limited"
    case .updateRequired: "coach-update-required"
    case .absent: "absent"
    }
  }

  var sentence: String {
    switch self {
    case .offline: String(localized: "No connection. Your question is kept here.")
    case .logArriving: String(localized: "Your log is still arriving on this phone. Ask again in a moment.")
    case .shortfall(let shortfall): AiAllowance.sentence(shortfall)
    case .allowance(let code): AiAllowance.sentence(code)
    case .freeMonthExhausted: String(localized: "Coach is paused for everyone this month.")
    case .rateLimited: CoachCopy.daily(waitMs: nil)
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

  // The composer stays closed on a cap the server refills and on a deployment without Coach; everything else asks again.
  var capped: Bool {
    switch self {
    case .shortfall, .allowance, .freeMonthExhausted, .rateLimited, .absent: true
    case .offline, .logArriving, .updateRequired, .installation, .said: false
    }
  }

  // Whether the server, not this phone, refused: the `gym_ask_outcome` it ends with and the cap it names.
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

// What the turn counted for its `coach_turn` event; never a word of it.
nonisolated struct CoachTurnTally: Sendable {
  var calls = 0
  var refusals = 0
  var answerBytes = 0
}

// Why a turn ended `interrupted` on this phone, in the word the `coach_turn` event's `code` carries: a §6.5 code the
// server refused a turn request with, or the phone's own cause.
nonisolated struct TurnInterrupted: Error {
  static let transport = "transport"
  static let decode = "decode"
  static let storage = "storage"
  static let refusal = "refusal"
  static let clientCauses: Set<String> = [transport, decode, storage, refusal]

  let code: String

  init(_ code: String) {
    self.code = TurnRefusal.codes.contains(code) || Self.clientCauses.contains(code) ? code : "other"
  }

  init(refusal: TurnRefusal) {
    self.init(refusal.code)
  }
}

@Observable @MainActor final class CoachTurnDriver {
  struct Running: Equatable, Sendable {
    let turn: OpenTurn.Turn
    let seat: TurnSeat
    var turnId: String { turn.coach.description }
  }

  let runner: ActionRunner
  let runtime: AppRuntime
  let wire: CoachTurnWire
  let executor: AbilityExecutor
  let telemetry: any Telemetry
  let beat: Duration
  // The turn this phone is driving, while it runs.
  var running: Running?
  var stopping = false
  var reconnecting = false
  // How the last send was refused, said once at the conversation's end; and a fault of this phone's own, said in the band.
  var refusal: CoachTurnRefusal?
  var error: String?
  @ObservationIgnored var work: Task<Void, Never>?
  @ObservationIgnored var lease: Task<Void, Never>?
  @ObservationIgnored var observation: Task<Void, Never>?
  @ObservationIgnored var textFlush: Task<Void, Never>?
  // The answer's text so far, committed in coalesced chunks.
  @ObservationIgnored var streamed = ""

  init(runner: ActionRunner, runtime: AppRuntime, wire: CoachTurnWire? = nil, telemetry: any Telemetry, beat: Duration = .seconds(1)) {
    self.runner = runner; self.runtime = runtime; self.telemetry = telemetry; self.beat = beat
    self.wire = wire ?? CoachTurnWire(baseURL: runtime.settings.baseURL)
    executor = AbilityExecutor(runner: runner, appBaseUrl: runtime.settings.baseURL?.absoluteString ?? "https://windmill.works")
  }

  var offline: Bool { CoachFixture.offline || !runtime.engine.status.online }
  var logArriving: Bool {
    get throws { try CoachFixture.logArriving || !runner.read(Gym.scope) { try $0.firstPullComplete() } }
  }

  // Coach §4.5: at engine start a running Coach message the device row names ended with the process, and every change of
  // the active replica ends the turn that ran under the replica it replaced.
  func start() {
    guard observation == nil else { return }
    interruptAbandonedTurn()
    let events = runtime.engine.events()
    observation = Task { [weak self] in
      for await event in events {
        guard let self, !Task.isCancelled else { return }
        if case .activeReplicaChanged(let previous, _) = event { self.seatChanged(from: previous) }
      }
    }
  }

  func stop() {
    observation?.cancel(); observation = nil
  }

  func interruptAbandonedTurn() {
    guard running == nil else { return }
    do {
      guard let turnId = try runner.read(Gym.scope, Mark.init).turnId else { return }
      let message = try runner.read(Gym.scope) { try $0.repository(CoachMessage.self).find(turnId, in: .drawn) }
      guard let message, message.state == .running else { return }
      _ = try runner.run(EndTurn(message.id, state: .interrupted))
    } catch { report(TurnInterrupted.storage, error) }
  }

  // The active replica changed under the turn: its stream ended with its identity, and this is the one write of an
  // `interrupted` the replica that opened it does not make itself. The server is told to stop once, so its slot is not
  // held for `CALL_RESULT_TIMEOUT`; whether that lands changes nothing here.
  func seatChanged(from previous: String) {
    guard let running else { return }
    let message = try? runner.read(Gym.scope) { try $0.repository(CoachMessage.self).find(running.turn.coach, in: .drawn) }
    work?.cancel(); work = nil; textFlush?.cancel(); textFlush = nil
    self.running = nil; stopping = false; reconnecting = false
    Task { [wire] in _ = try? await wire.stop(running.turnId, seat: running.seat) }
    guard message?.replica == previous, message?.state == .running else { return }
    do { _ = try runner.run(EndTurn(running.turn.coach, state: .interrupted)) } catch { report(TurnInterrupted.storage, error) }
  }

  // MARK: - Open

  // Coach §4.1: admitted locally, recorded, and sent; the turn it opened, or nil with the refusal said at the conversation's
  // end, the draft kept. A question past the bound never reaches here: the composer refuses it as it is typed.
  func send(_ question: String, picture: CoachPictureRow?, thread: ID<CoachThread>?, anonymous: Bool,
            withdrawn: @escaping @MainActor (OpenTurn.Turn) -> Void) async -> OpenTurn.Turn? {
    guard running == nil else { error = String(localized: "Coach is answering another message. Try again when it finishes."); return nil }
    guard question.utf8.count <= CoachRules.maxQuestionBytes else { return nil }
    if offline { refuse(.offline); return nil }
    let seat: TurnSeat
    do { seat = try await self.seat(anonymous: anonymous) } catch {
      if let refused = Self.refusal(for: error) { refuse(refused) } else { self.error = (error as? AppFailure)?.message ?? CoachCopy.noAnswer; outcome("refused") }
      return nil
    }
    guard running == nil else { error = String(localized: "Coach is answering another message. Try again when it finishes."); return nil }
    do {
      if try logArriving { refuse(.logArriving); return nil }
      if let picture, try runner.run(KeepPicture(picture: picture)).refusal != nil { error = String(localized: "Your message couldn’t be saved. Try again."); return nil }
      let pictures = picture.map { [Picture(id: $0.id, mediaType: "image/jpeg", localOnly: true)] } ?? []
      let outcome = try runner.run(OpenTurn(thread: thread, question: question, pictures: pictures))
      guard let turn = outcome.value else { error = String(localized: "Your message couldn’t be saved. Try again."); return nil }
      let running = Running(turn: turn, seat: seat)
      self.running = running; refusal = nil; error = nil; stopping = false; reconnecting = false
      telemetry.event("gym_ask_started", properties: ["screen": "coach"])
      work = Task { [weak self] in await self?.drive(running, question: question, picture: picture, withdrawn: withdrawn) }
      lease = runtime.background.run(named: "windmill.coach.turn") { [work] in await work?.value }
      return turn
    } catch {
      self.error = String(localized: "Your message couldn’t be saved. Try again.")
      report(TurnInterrupted.storage, error)
      return nil
    }
  }

  // The seat the turn runs under: the account's session token, or the installation credential (§8.2), minted on first use
  // and never replaced once invalid.
  func seat(anonymous: Bool) async throws -> TurnSeat {
    guard anonymous else {
      guard let account = try runtime.account(), let token = runtime.tokens.token(for: account) else { throw AppFailure(message: CoachCopy.accountChanging) }
      return .bound(token: token.value)
    }
    return .anon(credential: try await runtime.installation.credential())
  }

  // A seat the phone could not take: no connection, or the installation the server refused by code; a keychain or
  // account fault is this phone's own and stays a band message.
  static func refusal(for error: any Error) -> CoachTurnRefusal? {
    if GymRESTClient.needsConnection(error) { return .offline }
    guard let failure = error as? AiRequestFailure else { return nil }
    let code = (try? JSONDecoder().decode(InstallationFailure.self, from: failure.body))?.code ?? "unavailable"
    return CoachTurnRefusal(code: code, status: failure.status)
  }

  // A send refused before any record: said once at the conversation's end, the draft kept.
  func refuse(_ refused: CoachTurnRefusal) {
    refusal = refused; error = nil
    var ended = ["screen": "coach", "outcome": refused.askOutcome.outcome]
    if let cap = refused.askOutcome.cap { ended["cap"] = cap }
    telemetry.event("gym_ask_outcome", properties: ended)
  }

  // MARK: - The turn

  func drive(_ running: Running, question: String, picture: CoachPictureRow?, withdrawn: @escaping @MainActor (OpenTurn.Turn) -> Void) async {
    let started = ContinuousClock.now
    var tally = CoachTurnTally()
    streamed = ""
    do {
      let open = try prepare(running, question: question, picture: picture, tally: &tally)
      var stream = try wire.open(open, seat: running.seat)
      var opened = false, reconnects = 0
      while true {
        do {
          for try await event in stream {
            opened = true; reconnecting = false
            switch event {
            case .text(let delta):
              streamed += delta
              scheduleTextCommit(running)
            case .snapshot(let snapshot, let state, let batch):
              streamed = snapshot
              try commitText(running)
              if state.isTerminal { end(running, state: state, truncated: false, code: nil, tally: tally, started: started); return }
              if let batch { try await answer(batch, running, tally: &tally) }
            case .calls(let batch):
              try commitText(running)
              try await answer(batch, running, tally: &tally)
            case .done(let state, let truncated):
              end(running, state: state, truncated: truncated, code: nil, tally: tally, started: started); return
            case .error(let code, _, _) where code == TurnRefusal.streamReplaced:
              throw TurnWireFault.streamReplaced
            case .error(let code, let budgetResetsAtMs, let allowance):
              end(running, state: .failed, truncated: false, code: code, budgetResetsAtMs: budgetResetsAtMs, allowance: allowance, tally: tally,
                  started: started); return
            }
          }
          throw TurnWireFault.endedWithoutTerminal
        } catch let refusal as TurnRefusal where !opened && reconnects == 0 {
          withdraw(running, refusal: refusal, started: started); withdrawn(running.turn); return
        } catch let refusal as TurnRefusal {
          if refusal.status >= 500 { report("http", refusal) }
          throw TurnInterrupted(refusal: refusal)
        } catch let interrupted as TurnInterrupted {
          throw interrupted
        } catch is CancellationError {
          throw CancellationError()
        } catch {
          // Coach §4.5: a dropped stream, or one another stream of this turn replaced, resumes after 1, 2, 4 and 8 beats; a
          // fifth loss ends the turn interrupted.
          let dropped = [.endedWithoutTerminal, .streamReplaced].contains(error as? TurnWireFault) || !(error is TurnWireFault)
          guard reconnects < 4, dropped else {
            report(dropped ? TurnInterrupted.transport : TurnInterrupted.decode, error)
            throw TurnInterrupted(dropped ? TurnInterrupted.transport : TurnInterrupted.decode)
          }
          reconnects += 1
          reconnecting = true
          try await Task.sleep(for: beat * (1 << (reconnects - 1)))
          guard self.running == running else { throw CancellationError() }
          stream = try wire.resume(running.turnId, seat: running.seat)
        }
      }
    } catch is CancellationError {
      return
    } catch {
      guard self.running == running else { return }
      if !(error is TurnInterrupted) { report(TurnInterrupted.storage, error) }
      end(running, state: .interrupted, truncated: false, code: (error as? TurnInterrupted)?.code ?? TurnInterrupted.storage, tally: tally, started: started)
    }
  }

  // Coach §4.1 steps 3 to 5: the four context reads and, while a workout is open, `get_session` of it, recorded on the
  // Coach message and within their byte bound together; the newest completed turns and the model copies of the current
  // and previous pictures.
  func prepare(_ running: Running, question: String, picture: CoachPictureRow?, tally: inout CoachTurnTally) throws -> TurnOpenRequest {
    let open = try runner.read(Gym.scope) { try TrainingLog($0).open?.id }
    var reads: [(name: String, input: JSON)] = CoachTurnBounds.contextReads.map { ($0, [:]) }
    if let open { reads.append(("get_session", ["sessionId": open.json])) }
    var context: [TurnOpenRequest.ContextRead] = []
    var bytes = 0
    for (name, input) in reads {
      let request = AbilityRequest(callId: "context-" + name, name: name, input: input)
      guard case .result(let jcs, _) = try run(request, running, tally: &tally), bytes + jcs.count <= CoachTurnBounds.contextReadBytes else { continue }
      bytes += jcs.count
      context.append(TurnOpenRequest.ContextRead(name: name, input: input, result: try JSON(parsing: jcs)))
    }
    let messages = try runner.read(Gym.scope) { try $0.repository(CoachMessage.self).children(of: running.turn.thread, via: "threadId", in: .drawn) }
    let rows = try runner.read(Gym.scope) { read in
      try messages.contextPictures(sending: running.turn.lifter).compactMap { picture in
        CoachPictureRow(id: picture.id, json: try read.device(Picture.rowKey(picture.id)))
      }
    }
    return TurnOpenRequest(turnId: running.turnId, question: question,
                           pictures: rows.map { TurnOpenRequest.Picture(id: $0.id, mediaType: "image/jpeg", data: $0.model) },
                           history: messages.history(before: running.turn.coach), context: context)
  }

  // Coach §4.3: every call of the batch, in order, through the replica executor, then the batch's results in one request,
  // asked again after a lost answer, since the same body answers 204.
  func answer(_ batch: TurnBatch, _ running: Running, tally: inout CoachTurnTally) async throws {
    var results: [TurnResult] = []
    for call in batch.calls {
      switch try run(call, running, tally: &tally) {
      case .result(let jcs, _):
        results.append(TurnResult(callId: call.callId, outcome: .ok(try JSON(parsing: jcs))))
      case .refused(let code):
        tally.refusals += 1
        results.append(TurnResult(callId: call.callId, outcome: .refused(code.rawValue)))
      }
    }
    var attempts = 0
    while true {
      do {
        _ = try await wire.answer(running.turnId, batch: batch.batch, results: results, seat: running.seat)
        return
      } catch let refusal as TurnRefusal {
        if refusal.status >= 500 { report("http", refusal) }
        throw TurnInterrupted(refusal: refusal)
      } catch is CancellationError {
        throw CancellationError()
      } catch {
        guard attempts < 3 else { report(TurnInterrupted.transport, error); throw TurnInterrupted(TurnInterrupted.transport) }
        attempts += 1
        try await Task.sleep(for: beat * (1 << (attempts - 1)))
        guard self.running == running else { throw CancellationError() }
      }
    }
  }

  // One call on the replica: its result or refusal, recorded on the Coach message by the executor; a refusal of the
  // message itself (gone, ended, full) is a defect of this phone's turn and ends it.
  func run(_ call: AbilityRequest, _ running: Running, tally: inout CoachTurnTally) throws -> AbilityOutcome {
    let outcome: Outcome<AbilityOutcome, GymRefusal>
    do { outcome = try executor.run(call, on: running.turn.coach, seat: running.seat.seat) } catch {
      report(TurnInterrupted.storage, error)
      throw TurnInterrupted(TurnInterrupted.storage)
    }
    guard let answered = outcome.value else {
      report(TurnInterrupted.refusal)
      throw TurnInterrupted(TurnInterrupted.refusal)
    }
    tally.calls += 1
    let said = switch answered {
    case .result: "ok"
    case .refused(let code): code.rawValue
    }
    telemetry.event("coach_ability", properties: ["name": call.name, "outcome": said])
    return answered
  }

  // The answer's text lands on the Coach message in coalesced chunks, never a commit per token.
  func scheduleTextCommit(_ running: Running) {
    guard textFlush == nil else { return }
    textFlush = Task { [weak self] in
      try? await Task.sleep(for: CoachTurnBounds.textCoalescing)
      guard let self, !Task.isCancelled else { return }
      textFlush = nil
      guard self.running == running else { return }
      try? commitText(running)
    }
  }

  func commitText(_ running: Running) throws {
    textFlush?.cancel(); textFlush = nil
    do { _ = try runner.run(StreamTurnText(message: running.turn.coach, text: streamed)) } catch {
      report(TurnInterrupted.storage, error)
      throw TurnInterrupted(TurnInterrupted.storage)
    }
  }

  // MARK: - End

  // Coach §4.4: the terminal state, the text and the receipt its calls derive, in one transaction; then what the events say
  // of it. How the turn ended is the message's own line in the room; a failed turn's §6.5 code, read with the moment and the
  // allowance its frame carried, becomes the refusal said at the conversation's end when it names a cap or a door, and the
  // cause of an interrupted one only the `coach_turn` event carries.
  func end(_ running: Running, state: MessageState, truncated: Bool, code: String?, budgetResetsAtMs: Int64? = nil, allowance: AiAllowance? = nil,
           tally: CoachTurnTally, started: ContinuousClock.Instant) {
    textFlush?.cancel(); textFlush = nil
    let text = streamed
    do { _ = try runner.run(EndTurn(running.turn.coach, state: state, text: text, truncated: truncated)) } catch { report(TurnInterrupted.storage, error) }
    guard self.running == running else { return }
    self.running = nil; stopping = false; reconnecting = false; work = nil
    let refused = state == .failed ? code.map { CoachTurnRefusal(code: $0, resetsAtMs: budgetResetsAtMs, allowance: allowance) } : nil
    refusal = refused.flatMap { if case .said = $0 { nil } else { $0 } }
    error = nil
    var ended = ["screen": "coach", "outcome": Self.outcome(of: state)]
    if let cap = refused?.askOutcome.cap, cap == "allowance" { ended["outcome"] = "capped"; ended["cap"] = cap }
    let duration = Int64(started.duration(to: .now).components.seconds * 1_000)
    telemetry.event("gym_ask_outcome", properties: ended, durationMs: duration)
    var turn = ["state": state.rawValue, "seat": running.seat.seat == .anon ? "anon" : "bound",
                "ability_calls": String(tally.calls), "refusals": String(tally.refusals), "answer_bytes": String(text.utf8.count)]
    if let code { turn["code"] = code }
    telemetry.event("coach_turn", properties: turn, durationMs: duration)
  }

  // A refusal before the stream started never reached Coach: the turn's records go and the question returns to the field.
  // A cap the notice says is a refusal this phone expects, told by its capped outcome alone; every other one is a failed
  // request too.
  func withdraw(_ running: Running, refusal: TurnRefusal, started: ContinuousClock.Instant) {
    do { _ = try runner.run(WithdrawTurn(turn: running.turn)) } catch { report(TurnInterrupted.storage, error) }
    guard self.running == running else { return }
    self.running = nil; stopping = false; reconnecting = false; work = nil
    let refused = CoachTurnRefusal(code: refusal.code, status: refusal.status, resetsAtMs: refusal.budgetResetsAtMs, allowance: refusal.allowance)
    self.refusal = refused; error = nil
    var ended = ["screen": "coach", "outcome": refused.askOutcome.outcome]
    if let cap = refused.askOutcome.cap { ended["cap"] = cap }
    if ended["outcome"] == "refused", refusal.status >= 500 { ended["outcome"] = "failed"; report("http", refusal) }
    if refused.askOutcome.outcome != "capped" {
      telemetry.event("api_request_failed", properties: ["operation": "gym_coach_turn", "route": "/v1/gym", "method": "POST", "failure_kind": "http", "status": String(refusal.status)])
    }
    telemetry.event("gym_ask_outcome", properties: ended, durationMs: Int64(started.duration(to: .now).components.seconds * 1_000))
  }

  static func outcome(of state: MessageState) -> String {
    switch state {
    case .completed: "answered"
    case .stopped: "cancelled"
    case .declined: "refused"
    case .failed, .interrupted, .running: "failed"
    }
  }

  // Coach §4.5 Stop: asked of the server, whose stream then ends the turn stopped; with no connection the turn stops on
  // this phone alone, as the band says.
  func requestStop() {
    guard let running, !stopping else { return }
    stopping = true
    Task { [weak self] in
      guard let self else { return }
      do {
        _ = try await wire.stop(running.turnId, seat: running.seat)
      } catch {
        guard self.running == running else { return }
        work?.cancel(); work = nil
        end(running, state: .stopped, truncated: false, code: nil, tally: CoachTurnTally(), started: .now)
        self.error = GymRESTClient.needsConnection(error) ? String(localized: "Coach is stopped on this phone. Stopping it on the server needs a connection.")
          : String(localized: "The stop request didn’t reach Coach. Try again.")
      }
    }
  }

  func outcome(_ outcome: String) {
    telemetry.event("gym_ask_outcome", properties: ["screen": "coach", "outcome": outcome])
  }

  // A failure at the wire, the store or the replica's own refusal, under one static name; never a word of the turn.
  func report(_ kind: String, _ error: (any Error)? = nil) {
    guard !(error is CancellationError), (error as? URLError)?.code != .cancelled, !(error.map(GymRESTClient.needsConnection) ?? false) else { return }
    var properties = ["operation": "gym_coach_turn", "failure_kind": kind]
    if let refusal = error as? TurnRefusal { properties["status"] = String(refusal.status) }
    telemetry.failure("gym_coach_turn", kind: kind, properties: properties)
  }
}

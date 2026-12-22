import Foundation
import Agent
import DomainKit
import GymDomain
import SyncAPI
import SyncCore
import SyncSchema

// gym Coach on the AI service §4 on the phone: what gym gives the Coach engine's turn. It admits a send's records under a
// lease and hands them to the engine's open with the context reads, the history and the pictures; runs every call through
// the replica executor, or a share through the Share door; writes the text at its pace and the mark at each round; and
// ends, withdraws or recovers the turn. Each write is one act on the room's runner, run in the same synchronous span as the
// check of the turn's lease, so a write that comes after the seat changed or the record went lands nowhere (Coach engine
// §5, The seat changes). Records the engine never took are ended or withdrawn here, so none is left running.
@MainActor final class GymTurnHost: Agent.ToolHost {
  // Who reads the words as they come, ahead of their record.
  @MainActor protocol Listener: AnyObject {
    func answering(_ message: ID<CoachMessage>, text: String)
  }

  // A send's records, written under the lease the engine's open takes them with.
  struct Admitted {
    let turn: GymDomain.OpenTurn.Turn
    let lease: HostLease
  }

  // The turn being written: its records, and the text its message last took.
  final class Writing {
    let turn: GymDomain.OpenTurn.Turn
    var committedText = ""
    var committedAt: ContinuousClock.Instant?
    // The words the engine last handed over, which a commit waiting for its pace writes.
    var latest = ""
    var trailing: Task<Void, Never>?

    init(_ turn: GymDomain.OpenTurn.Turn) { self.turn = turn }
  }

  // Each context read as catalog/3 asks for it (§4.1): the newest page of the log, every note, movement and routine.
  static let contextReads: [(name: String, input: JSON)] = [
    ("list_sessions", ["before": .null, "beforeId": .null, "limit": JSON(LogRead.defaultPage)]),
    ("list_notes", [:]), ("list_exercises", [:]), ("list_routines", ["routineId": .null]),
  ]

  let runner: ActionRunner
  let profile: GymProfile
  let executor: AbilityExecutor
  let shares: GymRESTClient
  let appBaseUrl: String
  let telemetry: GymCoachTelemetry
  let seat: @MainActor () throws -> Agent.Seat
  // An id of the AI service's form, 22 random characters, for each picture a turn uploads.
  let pictureId: @MainActor () throws -> String
  let textEvery: Duration
  weak var listener: (any Listener)?
  var generation: UInt64 = 0
  var admitted: Admitted?
  var writing: Writing?
  // The turn whose record's refusal was reported: one report a turn, however many of its writes the record refuses.
  var refusalTold: String?

  init(runner: ActionRunner, profile: GymProfile, shares: GymRESTClient, appBaseUrl: String, telemetry: GymCoachTelemetry,
       seat: @escaping @MainActor () throws -> Agent.Seat, pictureId: @escaping @MainActor () throws -> String,
       textEvery: Duration = CoachTurnBounds.textCoalescing) {
    self.runner = runner; self.profile = profile; self.shares = shares; self.appBaseUrl = appBaseUrl; self.telemetry = telemetry
    self.seat = seat; self.pictureId = pictureId; self.textEvery = textEvery
    executor = AbilityExecutor(runner: runner, appBaseUrl: appBaseUrl)
  }

  // The seat is changing: records admitted and not yet opened end `interrupted` under the seat they were admitted under,
  // and a write under a lease the host gave out before lands nowhere.
  func seatDidChange() {
    if let admitted {
      self.admitted = nil
      do {
        try check(admitted.lease)
        _ = try settle(EndTurn(admitted.turn.coach, state: .interrupted), of: admitted.turn.coach, lease: admitted.lease)
      } catch {
        if !(error is HostFailure) { telemetry.failure("storage") }
      }
    }
    generation &+= 1
  }

  // MARK: - Admit, open and recover

  // §4.1 step 2: a send's records, written in the same synchronous span as the check of the seat they are written under,
  // and held, with the lease that check gave, for the engine's open.
  func admit(_ opening: GymDomain.OpenTurn, seat: Agent.Seat) throws -> Outcome<GymDomain.OpenTurn.Turn, GymRefusal> {
    guard admitted == nil, (try? self.seat()) == seat else { throw HostFailure.staleSeat }
    let replica = try runner.read(Gym.scope) { $0.replica }
    let outcome = try runner.run(opening)
    if let turn = outcome.value {
      admitted = Admitted(turn: turn, lease: HostLease(turnId: turn.coach.description, seat: seat, generation: generation, replica: replica))
    }
    return outcome
  }

  // Records the engine returned without taking, since another turn held it or their open failed, go with the picture they
  // kept, under the lease they were admitted with; answers whether this turn's were held.
  func withdrawUntaken(_ turn: GymDomain.OpenTurn.Turn) throws -> Bool {
    guard let admitted, admitted.turn == turn else { return false }
    self.admitted = nil
    try check(admitted.lease)
    _ = try runner.run(WithdrawTurn(turn: turn))
    return true
  }

  // §4.1: the four list reads and, while a workout is open, `get_session` of it, each recorded on the Coach message and
  // within their byte bound together; the newest completed turns; the model copies of this question's picture and the
  // previous one's, each under an id this turn mints, so each turn uploads its pictures once (R-12). The admitted records
  // pass to the engine only once all of it is read; until then they are the host's to give back.
  func open(_ input: TurnInput) async throws -> Agent.OpenTurn {
    guard let opened = admitted, opened.lease.turnId == input.turnId, opened.lease.seat == input.seat else { throw HostFailure.recordGone }
    let lease = opened.lease
    try check(lease)
    var reads = Self.contextReads
    if let workout = try runner.read(Gym.scope, { try TrainingLog($0).open?.id }) {
      reads.append(("get_session", ["sessionId": workout.json, "review": false]))
    }
    var context: [String] = []
    var bytes = 0
    for (name, input) in reads {
      let answered = try run(AbilityRequest.context(name, input: input), on: opened.turn, lease: lease)
      switch answered {
      case .refused(let code):
        telemetry.ability(name: name, code: code.rawValue)
      case .result(let jcs, _):
        telemetry.ability(name: name, code: nil)
        guard bytes + jcs.count <= CoachTurnBounds.contextReadBytes else { continue }
        bytes += jcs.count
        context.append(try profile.context(name, result: jcs))
      }
    }
    let messages = try runner.read(Gym.scope) { try $0.repository(CoachMessage.self).children(of: opened.turn.thread, via: "threadId", in: .drawn) }
    // A picture whose row this phone does not hold, or cannot read, goes unsent. This question's was kept with it, so its
    // row missing is the store's fault and is reported; an earlier question's may have been asked on another device,
    // whose rows never reach this phone.
    let asked = messages.contextPictures(sending: opened.turn.lifter)
    let rows = asked.map { picture in
      CoachPictureRow(id: picture.id, json: try? runner.read(Gym.scope) { try $0.device(Picture.rowKey(picture.id)) })
    }
    let kept = Set(messages.first { $0.id == opened.turn.lifter }?.pictures.map(\.id) ?? [])
    if zip(asked, rows).contains(where: { kept.contains($0.id) && $1 == nil }) { telemetry.failure("storage") }
    let pictures = try rows.compactMap { $0 }.map { Agent.Picture(pictureId: try pictureId(), mediaType: "image/jpeg", bytes: [UInt8]($0.model)) }
    let history = try profile.history(messages.history(before: opened.turn.coach))
    try check(lease)
    admitted = nil
    writing = Writing(opened.turn)
    return Agent.OpenTurn(lease: lease, history: history, context: context, pictures: pictures)
  }

  // Coach engine §5, the process ends: the turn the mark names, while its writer has not ended it, with the round the mark
  // holds. A stale or malformed round row is cleared on the way.
  func recover(_ input: TurnInput) async throws -> Recovery? {
    guard let mark = try runner.run(RecoverMark()).value, mark.turnId?.description == input.turnId, let turnId = mark.turnId else { return nil }
    let found = try runner.read(Gym.scope) { read in
      try read.repository(CoachMessage.self).find(turnId, in: .drawn).map { (message: $0, own: $0.writersOwn(replica: read.replica, mark: mark)) }
    }
    guard let found, found.own else { return nil }
    let lease = try leased(input)
    let recovered = Writing(GymDomain.OpenTurn.Turn(thread: found.message.threadId, lifter: found.message.id, coach: found.message.id))
    recovered.committedText = found.message.text
    writing = recovered
    return Recovery(lease: lease, mark: Agent.Mark(turnId: input.turnId, callId: mark.callId, textBytesBeforeRound: mark.textBytesBeforeRound),
                    text: found.message.text)
  }

  func leased(_ input: TurnInput) throws -> HostLease {
    let lease = HostLease(turnId: input.turnId, seat: input.seat, generation: generation, replica: try runner.read(Gym.scope) { $0.replica })
    try check(lease)
    return lease
  }

  // The engine's fence: a lease from before the seat changed, or under another seat or replica, writes nothing.
  func check(_ lease: HostLease) throws {
    guard lease.generation == generation, lease.seat == (try? seat()), lease.replica == (try runner.read(Gym.scope) { $0.replica }) else {
      throw HostFailure.staleSeat
    }
  }

  // MARK: - The record

  // The room draws the words as they come; the record takes them at its own pace, and the words a pause leaves once that
  // pace comes round.
  func text(_ text: String, lease: HostLease) async throws {
    try check(lease)
    guard let writing else { return }
    writing.latest = text
    listener?.answering(writing.turn.coach, text: text)
    if let at = writing.committedAt, at.duration(to: .now) < textEvery {
      guard writing.trailing == nil else { return }
      let message = writing.turn.coach
      writing.trailing = Task { [weak self, textEvery] in
        try? await Task.sleep(for: textEvery - at.duration(to: .now))
        guard let self, !Task.isCancelled, let writing = self.writing, writing.turn.coach == message else { return }
        writing.trailing = nil
        do { try self.commit(text: writing.latest, of: writing, lease: lease) } catch {
          if !(error is HostFailure) { self.telemetry.failure("storage") }
        }
      }
      return
    }
    try commit(text: text, of: writing, lease: lease)
  }

  func commit(text: String, of writing: Writing, lease: HostLease) throws {
    try check(lease)
    writing.committedAt = .now
    guard text != writing.committedText else { return }
    try recorded(runner.run(StreamTurnText(message: writing.turn.coach, text: text)), lease: lease)
    writing.committedText = text
  }

  // Coach engine D-6: the text so far, then `runningRound` names the round, its call and the bytes of text before it, which
  // an answer past the text's bound holds cut.
  func beginRound(_ mark: Agent.Mark, text: String, lease: HostLease) async throws {
    try check(lease)
    guard let writing, let callId = mark.callId else { return }
    writing.trailing?.cancel(); writing.trailing = nil
    try commit(text: text, of: writing, lease: lease)
    try recorded(runner.run(BeginRound(message: writing.turn.coach, callId: callId, bytesBefore: CoachRules.held(text).text.utf8.count)), lease: lease)
  }

  // The turn ends as its record holds it: the end asked, or `failed` `host-fault` where the record refused it. It answers
  // that end, with the text and `truncated` the record holds.
  func end(_ end: TurnEnd, lease: HostLease) async throws -> TurnEnd {
    let ended = writing
    writing?.trailing?.cancel()
    writing = nil
    try check(lease)
    let message = ended?.turn.coach ?? ID(RecordID(lease.turnId))
    let state: MessageState = switch end.state {
    case .completed: .completed
    case .declined: .declined
    case .failed: .failed
    case .stopped: .stopped
    case .interrupted: .interrupted
    }
    let took = try settle(EndTurn(message, state: state, text: end.text, truncated: end.truncated), of: message, lease: lease)
    guard let held = try runner.read(Gym.scope, { try $0.repository(CoachMessage.self).find(message, in: .drawn) }),
          let ended = TurnEnd.State(rawValue: held.state.rawValue) else { throw HostFailure.recordGone }
    return TurnEnd(state: ended, text: held.text, truncated: held.truncated, code: took ? end.code : "host-fault")
  }

  // An end the record refused still ends the turn: `FailTurn`, its state alone, with the mark cleared, so no turn stays
  // running because a write of its own was refused. Where the record refuses even that, the mark lets go of the turn, for
  // the sweep to end, and the turn is the host's no more. It answers whether the record took the end asked.
  func settle(_ end: EndTurn, of message: ID<CoachMessage>, lease: HostLease) throws -> Bool {
    do {
      try recorded(runner.run(end), lease: lease)
      return true
    } catch HostFailure.recordRefused {}
    do {
      try recorded(runner.run(FailTurn(message)), lease: lease)
      return false
    } catch HostFailure.recordRefused {
      _ = try runner.run(ForgetRunningTurn(message: message))
      throw HostFailure.recordGone
    }
  }

  // A turn refused before its first round never happened: its records go, with the picture it kept on this phone.
  func withdraw(lease: HostLease) async throws {
    let withdrawn = writing
    writing?.trailing?.cancel()
    writing = nil
    try check(lease)
    guard let turn = withdrawn?.turn else { return }
    _ = try recorded(runner.run(WithdrawTurn(turn: turn)), lease: lease)
  }

  // A refusal of the turn's own record is no outcome of any call: it ends the turn. Gone, a conversation deleted on another
  // phone took it, which is nobody's fault, and the mark lets go of it; final, its writer ended it already; anything else is
  // this phone's turn gone wrong, reported here once a turn, which the engine ends `failed` `host-fault`.
  @discardableResult func recorded<Value>(_ outcome: Outcome<Value, GymRefusal>, lease: HostLease) throws -> Value {
    switch outcome {
    case .committed(let value, _), .unchanged(let value): return value
    case .refused(.gone(let subject, _)) where subject == ID<CoachMessage>(RecordID(lease.turnId)).ref:
      _ = try runner.run(ForgetRunningTurn(message: ID(RecordID(lease.turnId))))
      throw HostFailure.recordGone
    case .refused(.other(let refused)) where refused.code == Gym.Codes.messageFinal:
      throw HostFailure.recordGone
    case .refused:
      if refusalTold != lease.turnId { telemetry.failure("refusal") }
      refusalTold = lease.turnId
      throw HostFailure.recordRefused
    }
  }

  // MARK: - The gate and the abilities

  func check(_ check: GateCheck, call: ToolCall, lease: HostLease) async throws -> String? {
    try self.check(lease)
    guard let ability = profile.catalog.ability(named: call.name) else { return AbilityRefusal.notOffered.rawValue }
    switch check {
    case .seat: return ability.admits(lease.seat.kind == .bound ? .bound : .anon) ? nil : AbilityRefusal.seatRequired.rawValue
    case .shape: return JSONSchema(ability.input).fault(in: call.input) == nil ? nil : AbilityRefusal.invalidInput.rawValue
    case .product: return nil
    }
  }

  // A call is the round that delivered it, by the AI service's `callId` of that round, and the model's id for it.
  func execute(_ call: ToolCall, callId: String, lease: HostLease) async throws -> ToolOutcome {
    try check(lease)
    guard let turn = writing?.turn else { throw HostFailure.recordGone }
    let request = AbilityRequest(round: callId, callId: call.id, name: call.name, input: call.input)
    let answered = AbilityExecutor.serverRun.contains(call.name) ? try await share(request, on: turn, lease: lease) : try run(request, on: turn, lease: lease)
    switch answered {
    case .result(let jcs, _): return .success(String(decoding: jcs, as: UTF8.self))
    case .refused(let code): return .refusal(code.rawValue)
    }
  }

  // One call on the replica, recorded on the Coach message by the executor, its new record named from the turn (G-7).
  func run(_ request: AbilityRequest, on turn: GymDomain.OpenTurn.Turn, lease: HostLease) throws -> AbilityOutcome {
    try check(lease)
    return try recorded(executor.run(request, on: turn.coach, seat: lease.seat.kind == .bound ? .bound : .anon), lease: lease)
  }

  // §4.3: a share is the server's record, made through the door the Share sheet calls. The door answers one refusal for a
  // workout it does not know and one with no share, and the model reads that one code; an id not of a workout's form, which
  // would name another door, a door this phone could not reach, or one the account's change cancelled, is the same refusal.
  // The door reports its own failures; an answer this phone cannot read is reported here, as the Share sheet reports it.
  func share(_ request: AbilityRequest, on turn: GymDomain.OpenTurn.Turn, lease: HostLease) async throws -> AbilityOutcome {
    let session = try request.input.member("sessionId").asString()
    var answered = AbilityOutcome.refused(.refused)
    if SyncSchema.registry.type(Session.type)?.isScalarID(.string(session)) == true {
      let path = "/v1/gym/sessions/\(session)/share"
      do {
        let result: JSON
        if request.name == "share_session" {
          let made = try JSONDecoder().decode(SessionPublicLink.self, from: try await shares.request(path, method: "POST"))
          result = ["url": .string(made.link(base: appBaseUrl)), "token": .string(made.token), "expiresAt": JSON(made.expiresAt)]
        } else {
          _ = try await shares.request(path, method: "DELETE")
          result = ["revoked": true, "sessionId": .string(session)]
        }
        answered = .result(jcs: result.jcs, sha256: SHA256Hex.of(result.jcs))
      } catch is DecodingError {
        telemetry.shareUnreadable()
      } catch {}
    }
    try check(lease)
    return try recorded(executor.record(share: request, answered: answered, on: turn.coach), lease: lease)
  }
}

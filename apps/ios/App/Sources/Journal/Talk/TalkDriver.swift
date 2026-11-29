import Foundation
import Observation
import UIKit
import Agent
import DomainKit
import JournalDomain
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import SyncStore
import WindmillPlatform

// A take of Talk, run (journal-talk.md §5). A press saves the room's typing and runs the check of §4; from then on each
// input goes to the journal domain's `Talk` with the page as the store holds it now, and the step it gives is carried out
// whole before the next input is read: its saves in order, then its frames, then its orders. A screen draws what it
// publishes. Nothing it holds or tells carries a word, a level, audio, a callId or a pass (INV-1, INV-4).
@MainActor @Observable final class TalkDriver {
  // A session's door: its opening while it waits for the first message, then its connection and the read of its messages.
  struct LiveDoor {
    var opening: Task<Void, Never>?
    var connection: AiLiveConnection?
    var reading: Task<Void, Never>?

    func close() {
      opening?.cancel()
      reading?.cancel()
      connection?.close()
    }
  }

  // What has been told of the take in memory: that it listened, that it ended, and what began each of its bridges.
  struct Told {
    var listened = false
    var ended = false
    var bridges: [String] = []
  }

  // LIVENESS (§11), the live connection's own check.
  nonisolated static let liveness: Int64 = 2_000
  // The frames held unsent at most: a bridge's wait of them (§5.5 step 1).
  nonisolated static let holds = Int(Take.bridgeWait / Take.frame)
  // `journal_talk_ended`'s words: how a take ended, its length in seconds from the press to its microphone's last close as
  // a bucket (each bucket's last second and its label), and what began a bridge: the kind of the loss, or the provider's
  // failure.
  nonisolated static let causes: [TakeEnd.Cause] = [.person, .limit, .dayEnd, .background, .microphone, .capture, .pageFull, .refused,
                                                     .service, .bridge, .defect]
  nonisolated static let lengths: [(upTo: Int64, label: String)] = [(10, "0-10"), (30, "11-30"), (60, "31-60"), (120, "61-120"),
                                                                     (300, "121-300"), (.max, "301-600")]
  nonisolated static let bridgeCauses: Set<String> = ["closed", "offline", "transport", "ping", "backlog", "provider_failed"]

  // What Talk shows, for a screen: the acting part's phase and page, why the last press opened no take or the door refused
  // one, how the last take ended, whether its Undo is offered, when it was pressed and must end by, and a check in flight.
  private(set) var phase: TakePhase?
  private(set) var page: ShownPage?
  private(set) var refusal: TalkRefusal?
  private(set) var ended: TakeEnd?
  private(set) var offersUndo = false
  private(set) var pressedAt: Int64?
  private(set) var mustEndBy: Int64?
  private(set) var checking = false

  let runner: ActionRunner
  let access: TalkAccess
  let capture: MicrophoneCapture
  let saveTyping: () -> Bool
  let backgroundTime: BackgroundActivity
  let keepAwake: (Bool) -> Void
  // Returns at the instant given, in the store's epoch milliseconds, or throws when its task is cancelled.
  let sleep: (Int64) async throws -> Void
  let mint: () -> String
  let zone: any Zone
  @ObservationIgnored var talk: Talk
  // The account a take runs under, read when its press passed the check.
  @ObservationIgnored var seat: Agent.Seat?
  // Each session's door by its callId while it opens or its connection is open, and the callId of the one opened last,
  // which frames are sent on.
  @ObservationIgnored var doors: [String: LiveDoor] = [:]
  @ObservationIgnored var current: String?
  // Captured frames not yet sent, by their number in the take, the oldest first: held until sent or the take ends.
  @ObservationIgnored var unsent: [(number: Int, bytes: [UInt8])] = []
  @ObservationIgnored var listening: Task<Void, Never>?
  @ObservationIgnored var reads: [String: Task<Void, Never>] = [:]
  @ObservationIgnored var timer: (at: Int64, task: Task<Void, Never>)?
  // The background time held while a take that left the foreground ends.
  @ObservationIgnored var lease: Task<Void, Never>?
  @ObservationIgnored var awake = false
  @ObservationIgnored var pressing: Task<Void, Never>?
  @ObservationIgnored var told = Told()
  // The allowance the door's last refusal carried: a spent allowance's return date.
  @ObservationIgnored var allowance: JSON?
  // How many inputs have been carried out.
  @ObservationIgnored var fed = 0

  init(runner: ActionRunner, access: TalkAccess, capture: MicrophoneCapture, saveTyping: @escaping () -> Bool,
       backgroundTime: BackgroundActivity, keepAwake: @escaping (Bool) -> Void, sleep: @escaping (Int64) async throws -> Void,
       mint: @escaping () -> String) throws {
    self.runner = runner; self.access = access; self.capture = capture; self.saveTyping = saveTyping
    self.backgroundTime = backgroundTime; self.keepAwake = keepAwake; self.sleep = sleep; self.mint = mint
    zone = try runner.moment().zone
    talk = Talk(zone: zone)
  }

  isolated deinit { letGo() }

  // A press of Talk: none while a take runs or still ends; otherwise the room's typing saved, the check, then the take. A
  // press made while another's check runs waits for that press.
  func press() async {
    if let pressing { return await pressing.value }
    if let take = talk.take, take.phase != .ended { return }
    let pressing = Task {
      defer {
        self.pressing = nil
        checking = false
      }
      guard saveTyping() else { return }
      checking = true
      let refused: TalkRefusal?
      do { refused = try await access.check() } catch { return }
      refusal = refused
      guard refused == nil, let session = access.session() else { return }
      seat = Agent.Seat(kind: .bound, key: session.account)
      told = Told()
      current = nil
      allowance = nil
      feed(.press)
    }
    self.pressing = pressing
    await pressing.value
  }

  func end() { feed(.end) }

  // Undo is told once its write committed: the one save of a step that a digest guards is Undo's.
  func undo() {
    guard feed(.undo).contains(where: { $0.whilePage != nil }) else { return }
    access.telemetry.event("journal_talk_undone")
  }

  // R-5, R-8: the take ends and sends no audio after; background time is held until it has ended, END_WAIT at most, so
  // its last words are saved.
  func background() {
    feed(.background)
    guard let take = talk.take, take.phase != .ended, lease == nil, let at = try? runner.moment().now.ms else { return }
    let lease = Task { [sleep] in _ = try? await sleep(at + Take.endWait) }
    self.lease = lease
    backgroundTime.run(named: "journal-talk") { await lease.value }
  }

  // The account changes or signs out: the take's end is saved, then everything it holds is let go at once and it is
  // forgotten. A mark left standing is that account's, for its recovery.
  func seatWillChange() {
    pressing?.cancel()
    if let take = talk.take, take.phase != .ended, let stored = stored() {
      for save in talk.step(.end, at: stored.at, held: stored.held, minting: mint).saves { _ = run(save) }
    }
    letGo()
    access.client.seatWillChange()
    talk = Talk(zone: zone)
    seat = nil
    told = Told()
    allowance = nil
    refusal = nil
    publish(nil)
  }

  // One input carried out whole; when a save did not commit, the clock is fed over the page as the store now holds it.
  // Answers the saves that committed.
  @discardableResult
  func feed(_ input: TakeInput, frame: AudioFrame? = nil, bridgedBy cause: String? = nil) -> [SaveSpoken] {
    guard let stored = stored() else { return [] }
    let numbered = talk.take?.captured
    let step = talk.step(input, at: stored.at, held: stored.held, minting: mint)
    fed += 1
    if let frame, let take = talk.take, take.captured != numbered {
      unsent.append((take.captured, frame.bytes))
      if unsent.count > Self.holds { unsent.removeFirst(unsent.count - Self.holds) }
    }
    var committed: [SaveSpoken] = []
    for save in step.saves where run(save) { committed.append(save) }
    for sending in step.send {
      guard let connection = current.flatMap({ doors[$0]?.connection }) else { continue }
      switch sending {
      case .audio(let numbers):
        let frames = unsent.filter { numbers.contains($0.number) }
        unsent.removeAll { numbers.contains($0.number) }
        if frames.count < numbers.count { access.telemetry.failure("journal-talk-send", kind: "overflow") }
        for frame in frames {
          do { try connection.send(audio: frame.bytes) } catch { access.telemetry.failure("journal-talk-send", kind: "malformed") }
        }
      case .commit: connection.commit()
      case .end: connection.end()
      }
    }
    for order in step.do {
      switch order {
      case .microphone(.open): listen()
      case .microphone(.closed):
        listening?.cancel()
        listening = nil
        capture.stop()
      case .close(let callId): doors.removeValue(forKey: callId)?.close()
      case .open(let callId): open(callId, bridgedBy: cause)
      case .read(let callId): read(callId)
      }
    }
    publish(step)
    if timer?.at != step.wakeAt {
      timer?.task.cancel()
      timer = step.wakeAt.map { wakeAt in
        (wakeAt, Task { [weak self, sleep] in
          do { try await sleep(wakeAt) } catch { return }
          guard !Task.isCancelled, let self else { return }
          self.timer = nil
          self.feed(.clock)
        })
      }
    }
    if committed.count < step.saves.count { self.feed(.clock) }
    return committed
  }

  // The runner's moment and the page and the mark as the store holds them now.
  func stored() -> (at: Int64, held: HeldPage)? {
    do {
      return try runner.read(Journal.scope) { read in (read.moment.now.ms, try HeldPage(read)) }
    } catch {
      if Store.failureKind(error) == nil { access.telemetry.failure("journal-talk-read", kind: "unexpected") }
      return nil
    }
  }

  // One save as the journal's action; one refused, guarded by a digest the page no longer has, or failed is reported.
  func run(_ save: SaveSpoken) -> Bool {
    do {
      switch try runner.run(save) {
      case .committed: return true
      case .unchanged: access.telemetry.failure("journal-talk-save", kind: "digest_mismatch")
      case .refused(let refusal): access.telemetry.failure("journal-talk-save", kind: "refusal", properties: ["reason": JournalModel.reason(refusal)])
      }
    } catch {
      if Store.failureKind(error) == nil { access.telemetry.failure("journal-talk-save", kind: "unexpected") }
    }
    return false
  }

  // The live door of a session under Talk's use (§5.1 step 2): what its opening comes to is one input, and once started,
  // each of its messages is one, until its last.
  func open(_ callId: String, bridgedBy cause: String?) {
    if let current, current != callId, let cause { told.bridges.append(cause) }
    current = callId
    doors.removeValue(forKey: callId)?.close()
    guard let seat else { return }
    let client = access.client
    doors[callId] = LiveDoor(opening: Task { [weak self] in
      let opening = try? await client.openLive(callId: callId, use: TalkAccess.use, seat: seat, livenessMs: Self.liveness)
      guard let opening, !Task.isCancelled, let self else {
        if case .started(let connection)? = opening { connection.close() }
        return
      }
      self.doors[callId] = nil
      switch opening {
      case .started(let connection):
        self.doors[callId] = LiveDoor(connection: connection, reading: Task { [weak self] in
          while let message = try? await connection.next() {
            guard !Task.isCancelled, let self, let input = TakeInput(message, of: callId) else { return }
            switch message {
            case .text, .turn: self.feed(input)
            // A last message bridges only as the provider's failure while listening.
            case .end:
              self.doors[callId] = nil
              self.feed(input, bridgedBy: "provider_failed")
              return
            case .lost(let loss):
              self.doors[callId] = nil
              self.feed(input, bridgedBy: loss.cause)
              return
            }
          }
        })
      case .failed(let end, _): self.allowance = end.allowance
      case .refused(let failure): self.allowance = failure.allowance
      case .lost(.refused(let status)):
        self.access.telemetry.event("api_request_failed", properties: ["operation": "ai-live", "route": "/v1/calls", "method": "GET",
                                                                       "status": String(status), "failure_kind": "http"])
      case .lost: break
      }
      guard let input = TakeInput(opening, of: callId) else { return }
      let cause: String? = switch opening {
      case .lost(let loss): loss.cause
      case .started, .failed, .refused: nil
      }
      self.feed(input, bridgedBy: cause)
    })
  }

  // A lost session's result (§5.5 step 5): its answer is one input; a read the seat change or the take let go is none.
  func read(_ callId: String) {
    guard let seat else { return }
    let client = access.client
    reads[callId]?.cancel()
    reads[callId] = Task { [weak self] in
      let answer: ResultAnswer
      do {
        answer = switch try await client.liveResult(callId: callId, use: TalkAccess.use, seat: seat) {
        case .answered(let end): .message(text: end.text)
        case .open: .conflict
        case .gone: .resultGone
        case .unknown: .callUnknown
        }
      } catch is CancellationError {
        return
      } catch HostFailure.staleSeat {
        return
      } catch {
        answer = .unread
      }
      guard !Task.isCancelled, let self else { return }
      self.reads[callId] = nil
      self.feed(.result(callId: callId, answer))
    }
  }

  // The microphone's frames, each with its one energy, and its stop; a stop the driver asked for is none.
  func listen() {
    let events = capture.start()
    listening = Task { [weak self] in
      for await event in events {
        guard !Task.isCancelled, let self else { return }
        switch event {
        case .frame(let frame): self.feed(.frames([PauseRule.energy(of: frame.samples)]), frame: frame)
        case .stopped(.stopped): return
        case .stopped(.interrupted), .stopped(.deviceGone): self.feed(.microphoneTaken)
        case .stopped(.backgrounded): self.background()
        case .stopped(.failed): self.feed(.captureFailed)
        }
      }
    }
  }

  // What a screen draws after a step, or with nothing in memory; the screen awake for exactly a running take (R-11); the
  // background time and the frames held let go once it has ended; and its start and its end told once each.
  func publish(_ step: TakeStep?) {
    let take = talk.take
    let running = take.map { $0.phase != .ended } ?? false
    phase = step?.phase
    page = step?.page
    offersUndo = talk.offersUndo
    ended = take?.end
    pressedAt = running ? take?.pressedAt : nil
    mustEndBy = running ? take?.mustEndBy : nil
    if running != awake {
      awake = running
      keepAwake(running)
    }
    if !running {
      lease?.cancel()
      lease = nil
      unsent = []
    }
    if take?.phase == .listening, !told.listened {
      told.listened = true
      access.telemetry.event("journal_talk_started")
    }
    guard let take, let end = take.end, !told.ended else { return }
    told.ended = true
    var properties = ["cause": end.cause.rawValue, "turns": String(end.turns), "commits": String(end.commits), "bridges": String(end.bridges)]
    properties["code"] = end.code.map(TalkRefusal.label)
    properties["seconds"] = take.microphoneClosedAt.flatMap { closed in Self.lengths.first { (closed - take.pressedAt) / 1_000 <= $0.upTo }?.label }
    for (index, cause) in told.bridges.enumerated() { properties["bridge_\(index + 1)"] = cause }
    access.telemetry.event("journal_talk_ended", properties: properties)
    guard end.cause == .refused else { return }
    let refused = TalkRefusal(takeRefused: end.code, allowance: allowance)
    refusal = refused
    access.telemetry.refused(refused, phase: .during, code: end.code)
  }

  // Every door, read, the microphone, the timer and the background time let go, and the frames held dropped.
  func letGo() {
    for door in doors.values { door.close() }
    for read in reads.values { read.cancel() }
    doors = [:]
    reads = [:]
    current = nil
    listening?.cancel()
    listening = nil
    capture.stop()
    unsent = []
    timer?.task.cancel()
    timer = nil
    lease?.cancel()
    lease = nil
  }
}

// A driver holds audio, callIds and the account a take runs under: printed, dumped or named in a failed test, it shows its
// phase and counts alone (INV-4).
extension TalkDriver: @MainActor CustomStringConvertible, @MainActor CustomDebugStringConvertible, @MainActor CustomReflectable {
  var description: String { "TalkDriver(\(phase?.rawValue ?? "none"),doors:\(doors.count),held:\(unsent.count))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }
}

extension TakeInput {
  // What a live door's opening comes to, as Talk reads it: a refusal with a code, that code; a refused upgrade, busy for a
  // 429 or a 5xx and an invalid answer for any other status; a door that found no connection, offline; a connection that
  // closed before its first message, lost. A cancellation the driver made is none.
  init?(_ opening: AiLiveOpening, of callId: String) {
    switch opening {
    case .started: self = .heard(callId: callId, .started)
    case .failed(let end, _): self = .heard(callId: callId, .failed(code: end.code ?? "", text: end.text))
    case .refused(let failure): self = .unopened(callId: callId, code: failure.code ?? "offline")
    case .lost(.refused(let status)): self = .unopened(callId: callId, code: status == 429 || (500...599).contains(status) ? "busy" : "invalid-answer")
    case .lost(.offline), .lost(.transport): self = .unopened(callId: callId, code: "offline")
    case .lost(.wire): self = .unreadable(callId: callId)
    case .lost(.cancelled): return nil
    case .lost(.closed), .lost(.ping), .lost(.backlog): self = .lost(callId: callId)
    }
  }

  // A message of an open session as Talk reads it: a wire defect is unreadable, and a loss the driver did not cause is
  // lost; one it caused is none.
  init?(_ message: AiLiveMessage, of callId: String) {
    switch message {
    case .text(let turn, let delta): self = .heard(callId: callId, .text(turn: turn, delta: delta))
    case .turn(let turn, let text): self = .heard(callId: callId, .turn(turn, text: text))
    case .end(let end) where end.stop == .failed: self = .heard(callId: callId, .failed(code: end.code ?? "", text: end.text))
    case .end(let end): self = .heard(callId: callId, .ended(code: end.code, text: end.text))
    case .lost(.wire): self = .unreadable(callId: callId)
    case .lost(.cancelled): return nil
    case .lost: self = .lost(callId: callId)
    }
  }
}

extension AiLiveLoss {
  // The loss as `journal_talk_ended` names what began a bridge.
  var cause: String {
    switch self {
    case .closed: "closed"
    case .offline: "offline"
    case .transport: "transport"
    case .wire: "wire"
    case .ping: "ping"
    case .backlog: "backlog"
    case .cancelled: "cancelled"
    case .refused: "refused"
    }
  }
}

extension TalkRefusal {
  // Why the door refused a take that had passed the check, by the code it ended with: no connection, the pass door's own
  // rows, a door that never said `started`, or the live door's first failure as §4's table reads it.
  init(takeRefused code: String?, allowance: JSON?) {
    switch code {
    case nil: self = .busy
    case "offline": self = .offline
    case "client-update-required": self = .updateRequired
    case "unauthenticated", "invalid_installation": self = .signedOut
    case "not-found", "unavailable": self = .off
    case let code?: self.init(firstFailure: code, allowance: allowance)
    }
  }
}

extension TalkDriver {
  // Talk as the app composes it: the check and the live door on the runtime's origin, or on `transport` where a played
  // service is given; the system's microphone in the foreground; the runtime's background time; the screen's idle timer,
  // put back as it was once the take has ended; the store's clock; and callIds of 128 random bits.
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, saveTyping: @escaping () -> Bool,
                   transport: (any AiTransport)? = nil) throws -> TalkDriver {
    let microphone = SystemMicrophone()
    let access = try TalkAccess.make(runtime: runtime, telemetry: telemetry, microphone: microphone, transport: transport)
    let runner = runtime.runner
    var idleTimerWasDisabled = false
    return try TalkDriver(
      runner: runner, access: access,
      capture: MicrophoneCapture(microphone: microphone, foreground: ApplicationForeground(), telemetry: access.telemetry),
      saveTyping: saveTyping, backgroundTime: runtime.background,
      keepAwake: { awake in
        if awake { idleTimerWasDisabled = UIApplication.shared.isIdleTimerDisabled }
        UIApplication.shared.isIdleTimerDisabled = awake || idleTimerWasDisabled
      },
      sleep: { instant in try await Task.sleep(for: .milliseconds(max(0, instant - ((try? runner.moment().now.ms) ?? instant)))) },
      mint: {
        Data((0..<16).map { _ in UInt8.random(in: .min ... .max) }).base64EncodedString()
          .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
      })
  }
}

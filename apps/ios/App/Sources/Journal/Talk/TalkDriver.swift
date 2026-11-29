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
// input goes to the journal domain's `Talk` with the page as the store holds it, and the step it gives is carried out
// whole before the next input is read: its saves in order, then its frames, then its orders. A take is timed on the
// store's clock read at its press and run on by a monotonic clock. A screen draws what it publishes. Nothing it holds or
// tells carries a word, a level, audio, a callId or a pass (INV-1, INV-4).
@MainActor @Observable final class TalkDriver {
  // How the last take ended, as a screen tells it: the logic's end, and whether that take ever opened its microphone.
  struct Ended: Equatable, Sendable {
    let end: TakeEnd
    let opened: Bool
  }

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

  // What the driver holds of each session by its callId: printed, dumped or named in a failed test, it shows how many.
  struct Sessions<Value>: LengthsOnly {
    var held: [String: Value] = [:]

    subscript(callId: String) -> Value? {
      get { held[callId] }
      set { held[callId] = newValue }
    }

    var count: Int { held.count }
    var isEmpty: Bool { held.isEmpty }
    var values: Dictionary<String, Value>.Values { held.values }

    mutating func removeValue(forKey callId: String) -> Value? { held.removeValue(forKey: callId) }

    var description: String { "HeldSessions(\(held.count))" }
  }

  // Captured frames not yet sent, by their number in the take, the oldest first, a bridge's wait of them at most (§5.5
  // step 1): printed, dumped or named in a failed test, they show how many they are (INV-1, INV-4).
  struct HeldFrames: LengthsOnly {
    var frames: [(number: Int, bytes: [UInt8])] = []

    var count: Int { frames.count }
    var isEmpty: Bool { frames.isEmpty }

    mutating func hold(_ bytes: [UInt8], as number: Int) {
      frames.append((number, bytes))
      if frames.count > TalkDriver.holds { frames.removeFirst(frames.count - TalkDriver.holds) }
    }

    // The frames a send names, taken out in order, and whether it named one no longer held.
    mutating func take(_ numbers: ClosedRange<Int>) -> (frames: [[UInt8]], missing: Bool) {
      let taken = frames.filter { numbers.contains($0.number) }.map(\.bytes)
      frames.removeAll { numbers.contains($0.number) }
      return (taken, taken.count < numbers.count)
    }

    var description: String { "HeldFrames(\(frames.count))" }
  }

  // What has been told of the take in memory: that it listened, that it ended, what began each bridge, the sessions fed
  // `started`, how many reads of the store failed, the capture's stop and the allowance the message with its code gave.
  struct Told {
    var listened = false
    var ended = false
    var bridges: [String] = []
    var started: Set<String> = []
    var unread = 0
    var stop: CaptureStop?
    var allowance: JSON?
  }

  // A press in flight: its number, the task that saves, checks and opens, and whether the app left while it ran.
  struct Press {
    let number: Int
    let task: Task<Void, Never>
    var left = false
  }

  // A take's clock: the store's clock read at its press, and the monotonic clock then; each instant after is the first
  // plus the time the second has run since.
  struct Timing {
    let store: Int64
    let monotonic: Int64
  }

  // LIVENESS (§11), the live connection's own check.
  nonisolated static let liveness: Int64 = 2_000
  // The frames held unsent at most: a bridge's wait of them (§5.5 step 1).
  nonisolated static let holds = Int(Take.bridgeWait / Take.frame)
  // `journal_talk_ended`'s words: a take's length in seconds from the press to its microphone's last close as a bucket
  // (each bucket's last second and its label), and what began a bridge, the kind of the loss or the provider's failure.
  nonisolated static let lengths: [(upTo: Int64, label: String)] = [(10, "0-10"), (30, "11-30"), (60, "31-60"), (120, "61-120"),
                                                                     (300, "121-300"), (.max, "301-600")]
  nonisolated static let bridgeCauses: Set<String> = ["closed", "offline", "transport", "ping", "backlog", "provider_failed"]
  nonisolated static let room = ["room": "journal"]

  // What Talk shows, for a screen: the acting part's phase and page; the last frame's energy while listening; why the last
  // press opened no take, or the door refused one; how the last take ended, the row of its code and the capture's stop
  // that ended it; whether its Undo is offered and what the last Undo did; when it was pressed and must end by; and a
  // check in flight.
  private(set) var phase: TakePhase?
  private(set) var page: ShownPage?
  private(set) var level: Int?
  private(set) var refusal: TalkRefusal?
  private(set) var ended: Ended?
  private(set) var endedWhy: TalkRefusal?
  private(set) var stop: CaptureStop?
  private(set) var offersUndo = false
  private(set) var undone: Bool?
  private(set) var pressedAt: Int64?
  private(set) var mustEndBy: Int64?
  private(set) var checking = false

  let runner: ActionRunner
  let access: TalkAccess
  let capture: MicrophoneCapture
  let saveTyping: () -> Bool
  let backgroundTime: BackgroundActivity
  let keepAwake: (Bool) -> Void
  // A monotonic clock, which times a take, its timer and its background time.
  let clock: any AiClock
  let mint: () -> String
  let zone: any Zone
  @ObservationIgnored private(set) var talk: Talk
  @ObservationIgnored private(set) var doors = Sessions<LiveDoor>()
  @ObservationIgnored private(set) var reads = Sessions<Task<Void, Never>>()
  @ObservationIgnored private(set) var unsent = HeldFrames()
  @ObservationIgnored private(set) var listening: Task<Void, Never>?
  @ObservationIgnored private(set) var timer: (at: Int64, task: Task<Void, Never>)?
  // The background time held while a take that left the foreground ends.
  @ObservationIgnored private(set) var lease: Task<Void, Never>?
  // The account a take runs under, read when its press passed the check.
  @ObservationIgnored private var seat: Agent.Seat?
  // The callId of the session opened last, which frames are sent on.
  @ObservationIgnored private var current: String?
  // The page and the mark as last read, which a step of a running take is given when a read fails.
  @ObservationIgnored private var held: HeldPage?
  @ObservationIgnored private var timing: Timing?
  @ObservationIgnored private var awake = false
  @ObservationIgnored private var pressing: Press?
  @ObservationIgnored private var presses = 0
  @ObservationIgnored private var told = Told()

  init(runner: ActionRunner, access: TalkAccess, capture: MicrophoneCapture, saveTyping: @escaping () -> Bool,
       backgroundTime: BackgroundActivity, keepAwake: @escaping (Bool) -> Void, clock: any AiClock, mint: @escaping () -> String) throws {
    self.runner = runner; self.access = access; self.capture = capture; self.saveTyping = saveTyping
    self.backgroundTime = backgroundTime; self.keepAwake = keepAwake; self.clock = clock; self.mint = mint
    zone = try runner.moment().zone
    talk = Talk(zone: zone)
  }

  isolated deinit { letGo() }

  // The take's clock while a take runs, for its elapsed time and its last minute; the store's clock otherwise.
  func now() -> Int64 {
    if let timing, running { return timing.store + clock.nowMs - timing.monotonic }
    return (try? runner.moment().now.ms) ?? timing.map { $0.store + clock.nowMs - $0.monotonic } ?? 0
  }

  // A press of Talk: none while a take runs or still ends; otherwise the room's typing saved, the check, then the take. A
  // press made while another's runs waits for it; one the app left during, or a change of seat let go, opens nothing.
  func press() async {
    if let pressing { return await pressing.task.value }
    guard !running else { return }
    presses += 1
    let number = presses
    let task = Task {
      defer {
        if pressing?.number == number {
          pressing = nil
          checking = false
        }
      }
      guard saveTyping() else { return }
      checking = true
      let refused: TalkRefusal?
      do { refused = try await access.check() } catch { return }
      guard let press = pressing, press.number == number, !press.left else { return }
      refusal = refused
      guard refused == nil else { return }
      guard let session = access.session() else {
        refusal = .signedOut
        access.telemetry.refused(.signedOut, phase: .before, code: nil)
        return
      }
      seat = Agent.Seat(kind: .bound, key: session.account)
      told = Told()
      current = nil
      feed(.press)
      if running { undone = nil }
    }
    pressing = Press(number: number, task: task)
    await task.value
  }

  func end() { feed(.end) }

  // Undo is told once its write committed: the one save of a step that a digest guards is Undo's.
  func undo() {
    let wrote = feed(.undo).contains { $0.whilePage != nil }
    undone = wrote
    if wrote { access.telemetry.event("journal_talk_undone") }
  }

  // R-5, R-8: the take ends and sends no audio after, and a press whose check runs opens nothing; background time is held
  // until the take has ended, END_WAIT at most, so its last words are saved.
  func background() {
    pressing?.left = true
    feed(.background)
    guard running, lease == nil else { return }
    let deadline = clock.nowMs + Take.endWait
    let lease = Task { [clock] in _ = try? await clock.waitUntil(deadline) }
    self.lease = lease
    backgroundTime.run(named: "journal-talk") { await lease.value }
  }

  // The account changes or signs out: a press in flight is let go, the take's end is saved and told, then everything it
  // holds is let go at once and it is forgotten. A mark left standing is that account's, for its recovery.
  func seatWillChange() {
    pressing?.task.cancel()
    pressing = nil
    checking = false
    if running, let page = stored()?.held ?? held {
      for save in talk.step(.end, at: takeNow(), held: page, minting: mint).saves { _ = run(save) }
      if let take = talk.take { access.telemetry.event("journal_talk_ended", properties: endedProperties("seat", of: take, end: take.end)) }
    }
    letGo()
    access.client.seatWillChange()
    talk = Talk(zone: zone)
    seat = nil
    held = nil
    timing = nil
    told = Told()
    refusal = nil
    undone = nil
    publish(nil)
  }

  private var running: Bool { talk.take.map { $0.phase != .ended } ?? false }

  // One input carried out whole; when a save did not commit, the clock is fed over the page as the store now holds it.
  // A press and an Undo read the page, so one whose read fails does nothing; any other input of a running take is
  // stepped over the page as last held. Answers the saves that committed.
  @discardableResult
  private func feed(_ input: TakeInput, frame: AudioFrame? = nil, bridgedBy cause: String? = nil) -> [SaveSpoken] {
    let readsThePage: Bool = switch input {
    case .press, .undo: true
    default: false
    }
    let timed = running
    let read = stored()
    let at: Int64, held: HeldPage
    switch read {
    case let read? where timed: (at, held) = (takeNow(), read.held)
    case let read?: (at, held) = (read.at, read.held)
    case nil where timed && !readsThePage:
      guard let last = self.held else { return [] }
      (at, held) = (takeNow(), last)
    case nil: return []
    }
    if case .press = input { timing = Timing(store: at, monotonic: clock.nowMs) }
    let numbered = talk.take?.captured
    let step = talk.step(input, at: at, held: held, minting: mint)
    if let frame, let take = talk.take, take.captured != numbered { unsent.hold(frame.bytes, as: take.captured) }
    var committed: [SaveSpoken] = []
    for save in step.saves where run(save) { committed.append(save) }
    for sending in step.send {
      guard let connection = current.flatMap({ doors[$0]?.connection }) else { continue }
      switch sending {
      case .audio(let numbers):
        let (frames, missing) = unsent.take(numbers)
        if missing { access.telemetry.failure("journal-talk-send", kind: "overflow", properties: Self.room) }
        for frame in frames {
          do { try connection.send(audio: frame) } catch { access.telemetry.failure("journal-talk-send", kind: "malformed", properties: Self.room) }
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
      case .read(let callId): readResult(callId)
      }
    }
    publish(step)
    if case .frames(let energies) = input, phase == .listening || phase == .bridging { level = energies.last }
    if timer?.at != step.wakeAt {
      timer?.task.cancel()
      timer = step.wakeAt.map { wakeAt in
        let deadline = clock.nowMs + wakeAt - at
        return (wakeAt, Task { [weak self, clock] in
          do { try await clock.waitUntil(deadline) } catch { return }
          guard !Task.isCancelled, let self else { return }
          self.timer = nil
          self.feed(.clock)
        })
      }
    }
    if committed.count < step.saves.count { feed(.clock) }
    return committed
  }

  private func takeNow() -> Int64 { timing.map { $0.store + clock.nowMs - $0.monotonic } ?? 0 }

  // The store's moment and the page and the mark as it holds them now, kept as the page last held. A read that fails is
  // counted for the take's end, and the first of a take is reported.
  private func stored() -> (at: Int64, held: HeldPage)? {
    do {
      let read = try runner.read(Journal.scope) { read in (at: read.moment.now.ms, held: try HeldPage(read)) }
      held = read.held
      return read
    } catch {
      told.unread += 1
      if told.unread == 1, Store.failureKind(error) == nil { access.telemetry.failure("journal-talk-read", kind: "unexpected", properties: Self.room) }
      return nil
    }
  }

  // One save as the journal's action. A refusal and a failure are reported; a write its digest guards that found the page
  // changed is the race §5.6 expects, told as a refused save.
  private func run(_ save: SaveSpoken) -> Bool {
    do {
      switch try runner.run(save) {
      case .committed: return true
      case .unchanged: access.telemetry.event("journal_save_refused", properties: ["reason": "page_changed"])
      case .refused(let refusal):
        access.telemetry.failure("journal-talk-save", kind: "refusal", properties: Self.room.merging(["reason": JournalModel.reason(refusal)]) { $1 })
      }
    } catch {
      if Store.failureKind(error) == nil { access.telemetry.failure("journal-talk-save", kind: "unexpected", properties: Self.room) }
    }
    return false
  }

  // The live door of a session under Talk's use (§5.1 step 2): what its opening comes to is one input, and once started,
  // each of its messages is one, until its last.
  private func open(_ callId: String, bridgedBy cause: String?) {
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
        self.told.started.insert(callId)
        self.doors[callId] = LiveDoor(connection: connection, reading: Task { [weak self] in
          while let message = try? await connection.next() {
            guard !Task.isCancelled, let self, let input = TakeInput(message, of: callId) else { return }
            switch message {
            case .text, .turn: self.feed(input)
            // A last message bridges only as the provider's failure while listening.
            case .end(let end):
              self.doors[callId] = nil
              self.told.allowance = end.allowance
              self.feed(input, bridgedBy: "provider_failed")
              return
            case .lost(let loss):
              self.doors[callId] = nil
              self.feed(input, bridgedBy: loss.cause)
              return
            }
          }
        })
      case .failed(let end, _): self.told.allowance = end.allowance
      case .refused(let failure): self.told.allowance = failure.allowance
      case .lost(.refused(let status)):
        self.access.telemetry.event("api_request_failed", properties: ["operation": "ai-live", "route": "/v1/calls", "method": "GET",
                                                                       "status": String(status), "failure_kind": "http"])
      case .lost, .dropped: break
      }
      guard let input = TakeInput(opening, of: callId) else { return }
      let cause: String? = switch opening {
      case .dropped(let loss): loss.cause
      case .started, .failed, .refused, .lost: nil
      }
      self.feed(input, bridgedBy: cause)
    })
  }

  // A lost session's result (§5.5 step 5): its answer is one input; a read the seat change or the take let go is none. A
  // session fed `started` whose result is unknown to the service was opened under another principal: a defect reported.
  private func readResult(_ callId: String) {
    guard let seat else { return }
    let client = access.client
    reads[callId]?.cancel()
    reads[callId] = Task { [weak self] in
      let answer: ResultAnswer
      do {
        answer = ResultAnswer(try await client.liveResult(callId: callId, use: TalkAccess.use, seat: seat))
      } catch is CancellationError {
        return
      } catch HostFailure.staleSeat {
        return
      } catch {
        answer = .unread
      }
      guard !Task.isCancelled, let self else { return }
      self.reads[callId] = nil
      if answer == .callUnknown, self.told.started.contains(callId) {
        self.access.telemetry.failure("journal-talk-recover", kind: "refusal", properties: Self.room.merging(["code": "call_unknown"]) { $1 })
      }
      self.feed(.result(callId: callId, answer))
    }
  }

  // The microphone's frames, each with its one energy, and its stop; a stop the driver asked for is none.
  private func listen() {
    let events = capture.start()
    listening = Task { [weak self] in
      for await event in events {
        guard !Task.isCancelled, let self else { return }
        switch event {
        case .frame(let frame): self.feed(.frames([PauseRule.energy(of: frame.samples)]), frame: frame)
        case .stopped(let stop):
          guard let input = TakeInput(stop) else { return }
          if case .background = input { return self.background() }
          self.told.stop = stop
          self.feed(input)
        }
      }
    }
  }

  // What a screen draws after a step, or with nothing in memory; the screen awake for exactly a running take (R-11); the
  // background time and the frames held let go once it has ended; and its start and its end told once each.
  private func publish(_ step: TakeStep?) {
    let take = talk.take
    phase = step?.phase
    page = step?.page
    if phase != .listening && phase != .bridging { level = nil }
    offersUndo = talk.offersUndo
    pressedAt = running ? take?.pressedAt : nil
    mustEndBy = running ? take?.mustEndBy : nil
    if running != awake {
      awake = running
      keepAwake(running)
    }
    if !running {
      lease?.cancel()
      lease = nil
      unsent = HeldFrames()
    }
    if take?.phase == .listening, !told.listened {
      told.listened = true
      access.telemetry.event("journal_talk_started")
    }
    guard let take, let end = take.end else {
      (ended, endedWhy, stop) = (nil, nil, nil)
      return
    }
    ended = Ended(end: end, opened: told.listened)
    endedWhy = end.code.flatMap { TalkRefusal(endCode: $0, allowance: told.allowance) }
    stop = end.cause == .microphone || end.cause == .capture ? told.stop : nil
    guard !told.ended else { return }
    told.ended = true
    access.telemetry.event("journal_talk_ended", properties: endedProperties(end.cause.rawValue, of: take, end: end))
    guard end.cause == .refused else { return }
    let refused = end.code.map { TalkRefusal(endCode: $0, allowance: told.allowance) ?? .defect } ?? .busy
    refusal = refused
    access.telemetry.refused(refused, phase: .during, code: end.code)
  }

  // `journal_talk_ended`'s properties: how the take ended, its length as a bucket, what began each bridge and how many
  // reads of the store failed; and the logic's code and counts where it has ended.
  private func endedProperties(_ cause: String, of take: Take, end: TakeEnd?) -> [String: String] {
    var properties = ["cause": cause, "bridges": String(told.bridges.count), "reads_failed": String(told.unread)]
    if let end {
      properties["turns"] = String(end.turns)
      properties["commits"] = String(end.commits)
      properties["bridges"] = String(end.bridges)
      properties["code"] = end.code.map(TalkRefusal.label)
    }
    properties["seconds"] = take.microphoneClosedAt.flatMap { closed in Self.lengths.first { (closed - take.pressedAt) / 1_000 <= $0.upTo }?.label }
    for (index, cause) in told.bridges.enumerated() { properties["bridge_\(index + 1)"] = cause }
    return properties
  }

  // Every door, read, the microphone, the timer and the background time let go, the frames held dropped and the screen
  // let sleep (R-11).
  private func letGo() {
    for door in doors.values { door.close() }
    for read in reads.values { read.cancel() }
    doors = Sessions()
    reads = Sessions()
    current = nil
    listening?.cancel()
    listening = nil
    capture.stop()
    unsent = HeldFrames()
    timer?.task.cancel()
    timer = nil
    lease?.cancel()
    lease = nil
    if awake {
      awake = false
      keepAwake(false)
    }
  }
}

// A driver holds audio, callIds and the account a take runs under: printed, dumped or named in a failed test, it shows its
// phase and counts alone (INV-4).
extension TalkDriver: @MainActor CustomStringConvertible, @MainActor CustomDebugStringConvertible, @MainActor CustomReflectable {
  var description: String { "TalkDriver(\(phase?.rawValue ?? "none"),doors:\(doors.count),held:\(unsent.count))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }
}

// What the kit and the capture answer, as Talk reads it: the one home of these mappings.
extension TakeInput {
  // A live door's opening: a refusal with a code, that code; a refused upgrade, busy for a 429 or a 5xx and an invalid
  // answer for any other status; a door that never opened, offline; one that opened and was lost before its first
  // message, lost, or unreadable where that message could not be read. A cancellation the driver made is none.
  init?(_ opening: AiLiveOpening, of callId: String) {
    switch opening {
    case .started: self = .heard(callId: callId, .started)
    case .failed(let end, _): self = .heard(callId: callId, .failed(code: end.code ?? "", text: end.text))
    case .refused(let failure): self = .unopened(callId: callId, code: failure.code ?? "offline")
    case .lost(.refused(let status)): self = .unopened(callId: callId, code: status == 429 || (500...599).contains(status) ? "busy" : "invalid-answer")
    case .lost(.cancelled), .dropped(.cancelled): return nil
    case .lost: self = .unopened(callId: callId, code: "offline")
    case .dropped(.wire): self = .unreadable(callId: callId)
    case .dropped: self = .lost(callId: callId)
    }
  }

  // A message of an open session: a wire defect is unreadable, and a loss the driver did not cause is lost; one it caused
  // is none.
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

  // The capture's stop: the microphone taken or its device gone, the app gone into the background, or a failure; one the
  // driver asked for is none.
  init?(_ stop: CaptureStop) {
    switch stop {
    case .stopped: return nil
    case .interrupted, .deviceGone: self = .microphoneTaken
    case .backgrounded: self = .background
    case .failed: self = .captureFailed
    }
  }
}

extension ResultAnswer {
  // A session's result as the service read it: its last message's words, still open, gone or unknown.
  init(_ result: AiLiveResult) {
    switch result {
    case .answered(let end): self = .message(text: end.text)
    case .open: self = .conflict
    case .gone: self = .resultGone
    case .unknown: self = .callUnknown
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
  // The row of the code a take ended with, the door's or the service's, with the date of the allowance that came with
  // it: no connection, the pass door's rows, or the live door's as §4 and §5.4 read them; none for a cut no row names
  // (`idle`, `went_away`, `session_limit`), which a screen tells by its code.
  init?(endCode code: String, allowance: JSON?) {
    switch code {
    case "idle", "went_away", "session_limit": return nil
    case "offline": self = .offline
    default: self = TalkRefusal(passDoor: code) ?? TalkRefusal(firstFailure: code, allowance: allowance)
    }
  }
}

extension TalkDriver {
  // Talk as the app composes it: the check and the live door on the runtime's origin, or on `transport` where a played
  // service is given; the system's microphone in the foreground; the runtime's background time; the screen's idle timer,
  // put back as it was once the take has ended; the system's monotonic clock; and callIds of 128 random bits.
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, saveTyping: @escaping () -> Bool,
                   transport: (any AiTransport)? = nil) throws -> TalkDriver {
    let microphone = SystemMicrophone()
    let access = try TalkAccess.make(runtime: runtime, telemetry: telemetry, microphone: microphone, transport: transport)
    var idleTimerWasDisabled = false
    return try TalkDriver(
      runner: runtime.runner, access: access,
      capture: MicrophoneCapture(microphone: microphone, foreground: ApplicationForeground(), telemetry: access.telemetry),
      saveTyping: saveTyping, backgroundTime: runtime.background,
      keepAwake: { awake in
        if awake { idleTimerWasDisabled = UIApplication.shared.isIdleTimerDisabled }
        UIApplication.shared.isIdleTimerDisabled = awake || idleTimerWasDisabled
      },
      clock: AiSystemClock(),
      mint: {
        Data((0..<16).map { _ in UInt8.random(in: .min ... .max) }).base64EncodedString()
          .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
      })
  }
}

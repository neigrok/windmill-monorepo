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

// The room a take runs in, as the driver asks it (journal-talk.md §5.3, §5.6, R-16): to hand today's page over at a
// press, its typing saved and the page held, false where that save failed; to save typing that waits unsaved before a
// recovery's answer is stepped, with no hold taken and the keyboard left alone, false where that save did not commit;
// to read the page into its editor at once, whatever the editor's focus, after a recovery's write committed; and told
// that a press began a take that goes on to connect, which a press refused, or one the take ends at once, never does.
@MainActor protocol TalkRoom: AnyObject {
  func handOverToTalk() -> Bool
  func takeBegan()
  func saveTypingBeforeTalk() -> Bool
  func readPageTalkWrote()
}

// A take of Talk, run (journal-talk.md §5). A press saves the room's typing and runs the check of §4; from then on each
// input goes to the journal domain's `Talk` with the page as the store holds it, and the step it gives is carried out
// whole before the next input is read: its saves in order until one does not commit, then its frames, then its orders,
// then the store's word on a save that did not commit. A take is timed on the store's clock read at its press, run on by
// a monotonic clock and moved on to the store's wherever that is later; each step reads the day by the offset of the
// store's zone at its instant. A screen draws what it publishes. Nothing it holds or tells carries a word, a level,
// audio, a callId or a pass (INV-1, INV-4).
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
  // `started`, those whose result was once answered gone during the take and those whose result stood unknown or gone
  // and was reported, how many reads of the store failed, the capture's stop and the allowance the message with its code
  // gave.
  struct Told {
    var listened = false
    var ended = false
    var bridges: [String] = []
    var started: Set<String> = []
    var goneOnce: Set<String> = []
    var gone: Set<String> = []
    var unread = 0
    var stop: CaptureStop?
    var allowance: JSON?
  }

  // A recovery as the driver counts it for its end (§10): the sessions its mark named, those that answered with their
  // words, those once answered gone and those whose result stood unknown or gone, its writes of the page that committed;
  // whether a save of the room's typing before an answer failed and was reported; and whether its end has been told.
  struct Recovering {
    var sessions = 0
    var answered: Set<String> = []
    var goneOnce: Set<String> = []
    var gone: Set<String> = []
    var written = 0
    var typingUnsaved = false
    var told = false

    func properties(_ cause: String) -> [String: String] {
      ["cause": cause, "sessions": String(sessions), "answered": String(answered.count), "gone": String(gone.count), "written": String(written)]
    }
  }

  // A press in flight: its number, and the task that checks and opens.
  struct Press {
    let number: Int
    let task: Task<Void, Never>
  }

  // A take's clock: the store's clock read at its press, and the monotonic clock then; each instant after is the first
  // plus the time the second has run since. A store's clock read later than it moves it on to that, so a clock stepped
  // back cannot stretch a take and one stepped on ends it inside the store's day.
  struct Timing {
    var store: Int64
    var monotonic: Int64

    func now(_ monotonic: Int64) -> Int64 { store + monotonic - self.monotonic }

    // The monotonic instant at which this clock reads `instant`.
    func monotonic(at instant: Int64) -> Int64 { monotonic + instant - store }

    mutating func reach(_ store: Int64, at monotonic: Int64) {
      guard store > now(monotonic) else { return }
      (self.store, self.monotonic) = (store, monotonic)
    }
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
  // that ended it; whether its Undo is offered and what the last Undo that was offered did; when it was pressed and must
  // end by; and a check in flight.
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
  var checking: Bool { pressing != nil }

  let runner: ActionRunner
  let access: TalkAccess
  let capture: MicrophoneCapture
  // The room Talk runs in, held weakly, as the room holds its driver.
  weak let room: (any TalkRoom)?
  let backgroundTime: BackgroundActivity
  let keepAwake: (Bool) -> Void
  // A monotonic clock, which times a take, its timer and its background time.
  let clock: any AiClock
  let mint: () -> String
  // The store's zone, which dates its saves: each step is given its offset at that step's instant, so a take keeps to
  // the day the journal writes it on.
  let zone: any Zone
  @ObservationIgnored private(set) var talk: Talk
  @ObservationIgnored private(set) var doors = Sessions<LiveDoor>()
  @ObservationIgnored private(set) var reads = Sessions<Task<Void, Never>>()
  @ObservationIgnored private(set) var unsent = HeldFrames()
  @ObservationIgnored private(set) var listening: Task<Void, Never>?
  // The one timer: the wake it stands for, the monotonic instant it waits for, and its wait.
  @ObservationIgnored private(set) var timer: (at: Int64, deadline: Int64, task: Task<Void, Never>)?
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
  private var pressing: Press?
  @ObservationIgnored private var presses = 0
  @ObservationIgnored private var told = Told()
  // The system's word that its zone or its clock changed, held for as long as the driver is.
  @ObservationIgnored private var timeChanges: [NotificationWatch] = []
  // The recovery begun last, as counted for its end; nothing to tell before one has begun.
  @ObservationIgnored private var counted = Recovering(told: true)
  // Why a mark stands unrecovered, told once a process a reason, and whether a recovery has begun in this process.
  @ObservationIgnored private var toldWaiting: Set<String> = []
  @ObservationIgnored private var recoveredOnce = false
  // From a change of seat until the app says the seat is settled: nothing begins, neither a press nor a recovery.
  @ObservationIgnored private(set) var seatChanging = false
  // Whether a take that ended with its mark standing is recovered at once by the driver itself; the shared stories feed
  // that `recover` as an input of their own.
  let recoversEndedTakes: Bool

  init(runner: ActionRunner, access: TalkAccess, capture: MicrophoneCapture, room: (any TalkRoom)?,
       backgroundTime: BackgroundActivity, keepAwake: @escaping (Bool) -> Void, clock: any AiClock, mint: @escaping () -> String,
       recoversEndedTakes: Bool = true) throws {
    self.runner = runner; self.access = access; self.capture = capture; self.room = room
    self.backgroundTime = backgroundTime; self.keepAwake = keepAwake; self.clock = clock; self.mint = mint
    self.recoversEndedTakes = recoversEndedTakes
    zone = try runner.moment().zone
    talk = Talk()
  }

  isolated deinit { letGo() }

  // The take's clock while a take runs, for its elapsed time and its last minute; the store's clock otherwise.
  func now() -> Int64 {
    if let timing, running { return timing.now(clock.nowMs) }
    return (try? runner.moment().now.ms) ?? timing?.now(clock.nowMs) ?? 0
  }

  // A press of Talk: none while a take runs or still ends, or where the room would not hand its page over; otherwise the
  // check, then the take. A press made while another's check runs joins it, and answers that press; the app leaving, a
  // change of seat and a driver let go each let a press go, and it opens nothing. The check holds no driver, so a screen
  // that taps and lets go keeps nothing alive. A press the store could not be read for is busy. A press that is stepped
  // forgets what the last Undo did, so its own end speaks for it. Answers the press in flight, for whoever waits on it.
  @discardableResult
  func press() -> Task<Void, Never>? {
    if let pressing { return pressing.task }
    guard !running, !seatChanging, room?.handOverToTalk() == true else { return nil }
    presses += 1
    let number = presses, access = access
    let task = Task { [weak self] in
      defer { if self?.pressing?.number == number { self?.pressing = nil } }
      let refused: TalkRefusal?
      do { refused = try await access.check() } catch { return }
      guard let self, pressing?.number == number else { return }
      refusal = refused
      guard refused == nil else { return }
      guard let session = access.session() else {
        refusal = .signedOut
        access.telemetry.refused(.signedOut, phase: .before, code: nil)
        return
      }
      seat = Agent.Seat(kind: .bound, key: session.account)
      guard feed(.press) != nil else {
        refusal = .busy
        access.telemetry.refused(.busy, phase: .before, code: nil)
        return
      }
      undone = nil
      if running { room?.takeBegan() }
    }
    pressing = Press(number: number, task: task)
    return task
  }

  func end() { feed(.end) }

  // The system's zone or its clock changed: a running take, an ended one whose Undo is offered, or a recovery under way is
  // stepped at once by the offset now, which ends a take that left its day, withdraws an Undo offered outside it and
  // clears a mark of a day gone by.
  func timeChanged() {
    guard running || talk.offersUndo || recovering else { return }
    feed(.clock)
  }

  // The room's word that today's page may hold a take's mark (§5.6): the room opened or came back, or the journal's scope
  // was pulled. Nothing begins while a press is being checked, a take runs or still ends, a recovery reads, or the seat
  // changes; a recovery begins only over the journal's scope pulled whole and a mark standing, and then only while
  // signed in with a session the server takes, under whose seat it reads. The session is asked for last, so a word with
  // no mark to recover reads nothing of the account.
  func recover() {
    guard pressing == nil, !running, !recovering, !seatChanging else { return }
    feed(.recover)
  }

  // The app's word that the seat a change began with has settled: the change finished, failed or was called off.
  func seatSettled() { seatChanging = false }

  // An Undo while one is offered, told with what it came to: its write committed, the one save of a step that a digest
  // guards being Undo's; the page had changed, so the offer went; or the store did not take it, so the offer stands. One
  // while none is offered is none, so `undone` keeps what the Undo before it did, until a press is stepped.
  func undo() {
    guard talk.offersUndo else { return }
    let wrote = feed(.undo)?.contains { $0.whilePage != nil } ?? false
    undone = wrote
    let outcome = wrote ? "removed" : talk.offersUndo ? "not_saved" : "page_changed"
    access.telemetry.event("journal_talk_undone", properties: ["outcome": outcome])
  }

  // R-5, R-8: the take ends and sends no audio after, and a press in flight is let go, so the next press runs its own
  // check; background time is held until the take has ended, END_WAIT at most, so its last words are saved.
  func background() {
    pressing?.task.cancel()
    pressing = nil
    feed(.background)
    guard running, lease == nil else { return }
    let deadline = clock.nowMs + Take.endWait
    let lease = Task { [clock] in _ = try? await clock.waitUntil(deadline) }
    self.lease = lease
    backgroundTime.run(named: "journal-talk") { await lease.value }
  }

  // The account changes or signs out: the take's end is saved and told, as one the change forgot before it ended, and a
  // recovery under way told as one the change forgot, with what it counted; then everything it holds, a press in flight
  // among them, is let go at once and it is forgotten, and nothing begins until the app says the seat is settled. A mark
  // left standing is that account's, for its recovery.
  func seatWillChange() {
    seatChanging = true
    if recovering, !counted.told {
      counted.told = true
      access.telemetry.event("journal_talk_recovered", properties: counted.properties("seat"))
    }
    if running, let page = stored()?.held ?? held {
      let at = takeNow()
      for save in talk.step(.end, at: at, offsetSeconds: zone.offsetSeconds(at: Instant(ms: at)), held: page, minting: mint).saves { _ = run(save) }
      if let take = talk.take { access.telemetry.event("journal_talk_ended", properties: endedProperties("seat", of: take, end: nil)) }
    }
    letGo()
    access.client.seatWillChange()
    talk = Talk()
    seat = nil
    held = nil
    timing = nil
    told = Told()
    refusal = nil
    undone = nil
    publish(nil)
  }

  private var running: Bool { talk.take.map { $0.phase != .ended } ?? false }

  private var recovering: Bool { talk.recovery?.phase == .recovering }

  // One input carried out whole. A press and an Undo read the page, so one whose read fails is not stepped; the store's
  // word on a save, any other input of a running take, and a recovery's answer or wake, are stepped over the page as last
  // held, which a step's one save that did not commit leaves the store as. A press's step begins what is told of its take. The saves run in order
  // until one does not commit, the rest being not taken, and then the store's word is fed: `unsaved`, over the page and
  // the mark as the store now holds them. The timer is armed again whenever the wake, or the monotonic instant the take's
  // clock reads it at, moved. Answers the saves that committed, or nil where the input was not stepped.
  @discardableResult
  private func feed(_ given: TakeInput, frame: AudioFrame? = nil, bridgedBy cause: String? = nil) -> [SaveSpoken]? {
    let timed = running, reading = recovering
    var input = given
    let overLastHeld: Bool = switch input {
    case .press, .undo: false
    case .unsaved: true
    case .result, .clock: timed || reading
    default: timed
    }
    // A recovery is begun only over the journal's scope pulled whole in this replica, its checkpoint clean as a claim's
    // reconciliation waits for, and a mark standing, and then under a session the server takes; a mark left standing by
    // the scope or the session is told once a process a reason, before any recovery has begun, and only signed in. The
    // session is asked for once a mark stands, so a word with no mark to recover reads nothing of the account.
    let begins = if case .recover = input { true } else { false }
    let read = stored(askingWhole: begins)
    if begins {
      guard let read, let mark = read.held.mark, let session = access.session() else { return nil }
      let waiting = { (reason: String) in
        guard !self.recoveredOnce, self.toldWaiting.insert(reason).inserted else { return }
        self.access.telemetry.event("journal_talk_recovery_waiting", properties: ["reason": reason])
      }
      guard read.whole else {
        waiting("scope")
        return nil
      }
      guard !session.paused else {
        waiting("session")
        return nil
      }
      seat = Agent.Seat(kind: .bound, key: session.account)
      counted = Recovering(sessions: mark.sessions.count)
      recoveredOnce = true
      told.unread = 0
    }
    let at: Int64, held: HeldPage
    switch read {
    case let read? where timed: (at, held) = (takeNow(), read.held)
    case let read?: (at, held) = (read.at, read.held)
    case nil where overLastHeld:
      guard let last = self.held else { return nil }
      (at, held) = (now(), last)
      // A recovery's answer whose read of the store failed is stepped as a read that failed: it writes nothing, so the
      // page last held serves, and the result is read again `RESULT_POLL` later.
      if reading, !timed, case .result(let callId, _) = input { input = .result(callId: callId, .unread) }
    case nil: return nil
    }
    if case .press = input {
      timing = Timing(store: at, monotonic: clock.nowMs)
      told = Told()
      current = nil
    }
    let numbered = talk.take?.captured
    let step = talk.step(input, at: at, offsetSeconds: zone.offsetSeconds(at: Instant(ms: at)), held: held, minting: mint)
    if reading, case .result(let callId, .message) = input { counted.answered.insert(callId) }
    if let frame, let take = talk.take, take.captured != numbered { unsent.hold(frame.bytes, as: take.captured) }
    var committed: [SaveSpoken] = []
    for save in step.saves {
      guard run(save) else { break }
      committed.append(save)
    }
    // A recovery's own write of the page, an Undo's being the Undo's.
    let rewrote = switch input {
    case .undo: false
    default: (step.phase == .recovering || step.phase == .recovered) && committed.contains { $0.body != nil }
    }
    if rewrote { counted.written += 1 }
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
    // The monotonic instant the wake falls at: where the take's clock reads it while the take runs, else as far from now
    // as it is from this step's instant.
    let deadline = step.wakeAt.map { wakeAt in
      guard running, let timing else { return clock.nowMs + wakeAt - at }
      return timing.monotonic(at: wakeAt)
    }
    if timer?.at != step.wakeAt || timer?.deadline != deadline {
      timer?.task.cancel()
      timer = nil
      if let wakeAt = step.wakeAt, let deadline {
        timer = (wakeAt, deadline, Task { [weak self, clock] in
          do { try await clock.waitUntil(deadline) } catch { return }
          guard !Task.isCancelled, let self else { return }
          self.timer = nil
          self.feed(.clock)
        })
      }
    }
    if committed.count < step.saves.count { feed(.unsaved) }
    // A recovery that ended here, by a press, an Undo or its own last answer and with the store's word on its write
    // heard, lets its reads go, a take a press began here having none yet, and its end is told: the end it came to. The
    // page a recovery wrote is read into the room's editor in this same turn. A take that ended here with its mark
    // standing is recovered at once.
    if reading, !recovering { letReadsGo() }
    if !counted.told, !recovering, let end = talk.recovery?.recovered {
      counted.told = true
      access.telemetry.event("journal_talk_recovered", properties: counted.properties(end.cause.rawValue))
    }
    if rewrote { room?.readPageTalkWrote() }
    if recoversEndedTakes, timed, !running, committed.last.map({ $0.mark != nil }) ?? (self.held?.mark != nil) { recover() }
    return committed
  }

  private func takeNow() -> Int64 { timing?.now(clock.nowMs) ?? 0 }

  // The store's moment and the page and the mark as it holds them now, kept as the page last held, and a running take's
  // clock moved on to that moment where it is later. A read that fails is counted for the take's end, and the first
  // since a take's press or a recovery's start is reported where it threw outside the store's own reports; one that would
  // begin a recovery is the room's to report, its own read made just before.
  private func stored(askingWhole asked: Bool = false) -> (at: Int64, held: HeldPage, whole: Bool)? {
    do {
      let read = try runner.read(Journal.scope) { read in
        (at: read.moment.now.ms, held: try HeldPage(read), whole: try asked && read.checkpoint().cleanSeq != nil)
      }
      held = read.held
      if running { timing?.reach(read.at, at: clock.nowMs) }
      return read
    } catch {
      guard !asked else { return nil }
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
            case .started, .text, .turn: self.feed(input)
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

  // Every result read let go.
  private func letReadsGo() {
    for read in reads.values { read.cancel() }
    reads = Sessions()
  }

  // A lost session's result (§5.5 step 5, §5.6): its answer is one input; a read the seat change, the take or the end of
  // a recovery let go is none. A result is gone once it is answered gone a second time, as the logic reads a first gone
  // once more. A session fed `started` in this process whose result stands unknown was opened under another principal,
  // and one whose result stands gone was lost before the service let it go: each a defect reported, once a session. A
  // recovery counts the sessions that answered with their words and those whose result stands unknown or gone; before it
  // steps an answer with words the room saves typing that waits unsaved (R-16), and where that save does not commit the
  // answer is fed as a read that failed, read again `RESULT_POLL` later, and the save reported once a recovery.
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
      // An unknown result stands at once; a gone one the second time it is answered so, within a take or a recovery, as
      // the logic reads it.
      let stands: Bool = switch answer {
      case .callUnknown: true
      case .resultGone where self.recovering: !self.counted.goneOnce.insert(callId).inserted
      case .resultGone: !self.told.goneOnce.insert(callId).inserted
      case .message, .conflict, .unread: false
      }
      if stands, self.told.started.contains(callId), self.told.gone.insert(callId).inserted {
        let code = answer == .callUnknown ? "call_unknown" : "result_gone"
        self.access.telemetry.failure("journal-talk-recover", kind: "refusal", properties: Self.room.merging(["code": code]) { $1 })
      }
      var stepped = answer
      if self.recovering {
        if stands { self.counted.gone.insert(callId) }
        if case .message = answer {
          if self.room?.saveTypingBeforeTalk() == false {
            stepped = .unread
            if !self.counted.typingUnsaved {
              self.counted.typingUnsaved = true
              self.access.telemetry.failure("journal-talk-recover", kind: "unsaved", properties: Self.room)
            }
          }
        }
      }
      self.feed(.result(callId: callId, stepped))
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
    // The row of the end's code; a take the door refused is told as a refusal, a defect where no row names its code.
    let row = end.code.flatMap { TalkRefusal(endCode: $0, allowance: told.allowance) }
    let why = end.cause == .refused ? row ?? (end.code == nil ? .busy : .defect) : row
    ended = Ended(end: end, opened: told.listened)
    endedWhy = why
    stop = end.cause == .microphone || end.cause == .capture ? told.stop : nil
    guard !told.ended else { return }
    told.ended = true
    access.telemetry.event("journal_talk_ended", properties: endedProperties(end.cause.rawValue, of: take, end: end))
    guard end.cause == .refused, let why else { return }
    refusal = why
    access.telemetry.refused(why, phase: .during, code: end.code)
  }

  // `journal_talk_ended`'s properties: how the take ended, its length as a bucket, what began each bridge and how many
  // reads of the store failed; and the logic's code and counts where the take ended, none for one a change of seat forgot.
  private func endedProperties(_ cause: String, of take: Take, end: TakeEnd?) -> [String: String] {
    var properties = ["cause": cause, "bridges": String(told.bridges.count), "reads_failed": String(told.unread)]
    if let end {
      properties["turns"] = String(end.turns)
      properties["commits"] = String(end.commits)
      properties["bridges"] = String(end.bridges)
      properties["code"] = end.code.map(TalkRefusal.label)
    }
    properties["seconds"] = take.microphoneClosedAt.flatMap { closed in Self.lengths.first { (closed - take.pressedAt) / 1_000 <= $0.upTo }?.label }
    if end?.cause == .microphone, let stop = told.stop { properties["microphone"] = stop == .deviceGone ? "gone" : "taken" }
    for (index, cause) in told.bridges.enumerated() { properties["bridge_\(index + 1)"] = cause }
    return properties
  }

  // The press in flight, every door, read, the microphone, the timer and the background time let go, the frames held
  // dropped and the screen let sleep (R-11).
  private func letGo() {
    pressing?.task.cancel()
    pressing = nil
    for door in doors.values { door.close() }
    doors = Sessions()
    letReadsGo()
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

  // A message of an open session, a second `started` among them: a wire defect is unreadable, and a loss the driver did
  // not cause is lost; one it caused is none.
  init?(_ message: AiLiveMessage, of callId: String) {
    switch message {
    case .started: self = .heard(callId: callId, .started)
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
  // it: no connection, the pass door's rows, or the live door's as §4 and §5.4 read them; none for a code no row names, a
  // cut's (`idle`, `went_away`, `session_limit`), which a screen tells by its code, or one the client does not know.
  init?(endCode code: String, allowance: JSON?) {
    switch code {
    case "idle", "went_away", "session_limit": return nil
    case "offline": self = .offline
    case _ where !Self.codes.contains(code): return nil
    default: self = TalkRefusal(passDoor: code) ?? TalkRefusal(firstFailure: code, allowance: allowance)
    }
  }
}

extension TalkDriver {
  // Talk as the app composes it in `room`: the check and the live door on the runtime's origin, or on `transport` where a
  // played service is given, or on the fixture's played one where the app runs on the model server; the system's
  // microphone, or the fixture's played one where the launch asks for it, in the foreground; the runtime's background
  // time; the app's one hold on the screen's sleep; the system's monotonic clock; callIds of 128 random bits; and the
  // system's word that its zone or its clock changed. The runtime's runner dates saves by the system's zone as it is now.
  static func make(runtime: AppRuntime, telemetry: any EventTelemetry, room: any TalkRoom,
                   transport: (any AiTransport)? = nil) throws -> TalkDriver {
    let microphone = TalkFixture.microphone() ?? SystemMicrophone()
    let access = try TalkAccess.make(runtime: runtime, telemetry: telemetry, microphone: microphone,
                                     transport: transport ?? TalkFixture.transport(for: runtime))
    let driver = try TalkDriver(
      runner: runtime.runner, access: access,
      capture: MicrophoneCapture(microphone: microphone, foreground: ApplicationForeground(), telemetry: access.telemetry),
      room: room, backgroundTime: runtime.background, keepAwake: { ScreenAwake.app.keep($0, for: .talk) },
      clock: AiSystemClock(),
      mint: {
        Data((0..<16).map { _ in UInt8.random(in: .min ... .max) }).base64EncodedString()
          .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
      })
    driver.timeChanges = [Notification.Name.NSSystemTimeZoneDidChange, UIApplication.significantTimeChangeNotification].map { name in
      NotificationWatch(name) { [weak driver] in driver?.timeChanged() }
    }
    return driver
  }
}

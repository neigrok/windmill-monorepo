import AVFAudio
import Foundation
import Testing
import Synchronization
import Agent
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncModelServer
import SyncSchema
import SyncTesting
import WindmillPlatform
@testable import Windmill

// A stepped engine's replica as the driver reads it, with one hand of the test's: the write it is given runs once, after the
// next read and before anything that follows it, as a change made elsewhere lands between a read of the page and a save of
// it. It counts its reads: the driver reads the store once for each input it carries out, the store's word on a save that
// did not commit among them, and once at a change of seat. Its next reads can be made to fail, as a store that cannot be
// read at that instant, and its commits refused while `refusing`, as a store that takes no write.
final class InterleavedReplica: Replica {
  struct Unreadable: Error {}
  struct Refused: Error {}
  let base: any Replica
  let hand = Mutex<(@Sendable () -> Void)?>(nil)
  let reads = Mutex(0)
  let failing = Mutex(0)
  let refusing = Mutex(false)

  init(_ base: any Replica) { self.base = base }

  func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (Gesture?, T)) throws
    -> (outcome: CommitOutcome?, value: T) {
    if refusing.withLock({ $0 }) { throw Refused() }
    return try base.commit(scope, planned: planned, body)
  }

  func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T),
                    segment: (T, Int, any CommitContext) throws -> Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    if refusing.withLock({ $0 }) { throw Refused() }
    return try base.commitAct(planned: planned, prepare, segment: segment)
  }

  func cancelHeld(_ gestureId: String) throws -> Bool { try base.cancelHeld(gestureId) }
  func requestInverse(_ actId: String, slots: [ActUndo.Segment]?) throws -> InverseResult { try base.requestInverse(actId, slots: slots) }
  func readInverseResult(_ requestId: String) throws -> InverseResult { try base.readInverseResult(requestId) }
  func releaseReversibleAct(_ actId: String) throws -> Bool { try base.releaseReversibleAct(actId) }
  func mintID(_ type: String) throws -> RecordID { try base.mintID(type) }
  func physNow() throws -> Int64 { try base.physNow() }
  func dismissNotice(_ id: String) throws -> Bool { try base.dismissNotice(id) }

  func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    reads.withLock { $0 += 1 }
    let fails = failing.withLock { count in
      guard count > 0 else { return false }
      count -= 1
      return true
    }
    if fails { throw Unreadable() }
    let value = try base.read(scope, body)
    if let hand = hand.withLock({ hand in defer { hand = nil }; return hand }) { hand() }
    return value
  }
}

// The monotonic clock, which times the driver's take, its timer, its background time's bound and the live connection's
// liveness: the stepped engine's, read from where the store's clock stood when it was made, so it agrees with the store's
// until that clock is stepped. A wait returns once the test moves the clock to its instant, or throws when its task is
// cancelled.
@MainActor final class PlayedTime: AiClock {
  let engine: SteppedEngine
  let origin: Int64
  var sleepers: [(sleep: Int, until: Int64, continuation: CheckedContinuation<Void, any Error>)] = []
  var sleeps = 0

  init(engine: SteppedEngine, runner: ActionRunner) {
    self.engine = engine
    origin = ((try? runner.moment().now.ms) ?? 0) - engine.clock.now.ms
  }

  var nowMs: Int64 { origin + engine.clock.now.ms }

  func wait(ms: Int64) async throws { try await sleep(until: nowMs + ms) }

  func waitUntil(_ deadline: Int64) async throws { try await sleep(until: deadline) }

  func sleep(until instant: Int64) async throws {
    guard instant > nowMs else { return }
    sleeps += 1
    let sleep = sleeps
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { sleepers.append((sleep, instant, $0)) }
    } onCancel: {
      Task { @MainActor in
        guard let index = self.sleepers.firstIndex(where: { $0.sleep == sleep }) else { return }
        self.sleepers.remove(at: index).continuation.resume(throwing: CancellationError())
      }
    }
  }

  // The clock moved on to `instant`, and every wait due by then returned.
  func move(to instant: Int64) {
    engine.advance(ms: max(0, instant - nowMs))
    let due = sleepers.filter { $0.until <= instant }
    sleepers.removeAll { $0.until <= instant }
    for sleeper in due { sleeper.continuation.resume() }
  }
}

// The phone's zone as a test plays it, which the store dates its saves by and the driver reads the day by: its offset,
// which the test moves as the system's zone or clock changes.
final class PlayedZone: Zone {
  let offset: Mutex<Int>

  init(_ seconds: Int) { offset = Mutex(seconds) }

  func offsetSeconds(at instant: Instant) -> Int { offset.withLock { $0 } }
}

// Background time the system lends, as a test plays it: each grant numbered from 1, each one handed back, and what the
// test looks at as a grant is asked for.
@MainActor final class PlayedBackgroundTime: BackgroundTime {
  var begun: [String] = []
  var ended: [Int] = []
  var asked: (@MainActor () -> Void)?

  func begin(named name: String, expired: @escaping @MainActor @Sendable () -> Void) -> Int? {
    asked?()
    begun.append(name)
    return begun.count
  }

  func end(_ identifier: Int) { ended.append(identifier) }
}

// Windmill One as the backend answers it, each read held until the test lets them go when `holding`.
@MainActor final class PlayedSubscription: SubscriptionReading {
  var windmillOne = true
  var holding = false
  var reads = 0
  var held: [CheckedContinuation<Void, Never>] = []

  func read() async throws -> Subscription {
    reads += 1
    if holding { await withCheckedContinuation { held.append($0) } }
    return Subscription(windmillOne: windmillOne)
  }

  func letGo() {
    holding = false
    for read in held { read.resume() }
    held = []
  }
}

// The room around Talk as a test plays it: how often it was asked to hand its page over and whether it did, told that a
// take began, asked to save its typing before a recovery's answer and whether that save committed, and to read the page a
// recovery wrote; each time the screen was kept awake or let sleep; the shell's session, signed in for as many reads of
// it as `signedInFor` allows, and refused by the server while `paused`; and the journal's scope pulled whole since launch
// while `pulled`, as the engine tells it; and whether it can open the store door for the account.
@MainActor final class PlayedRoom: TalkRoom {
  var canBuyWindmillOne = false
  var handOvers = 0
  var handsOver = true
  var takesBegun = 0
  var typingSaves = 0
  var savesTyping = true
  var pagesRead = 0
  var awake: [Bool] = []
  var signedInFor = Int.max
  var paused = false
  var sessionReads = 0
  var pulled = true

  var session: TalkAccess.Session? {
    sessionReads += 1
    return sessionReads <= signedInFor ? TalkAccess.Session(account: "acct-1", paused: paused) : nil
  }

  func handOverToTalk() -> Bool {
    handOvers += 1
    return handsOver
  }

  func takeBegan() { takesBegun += 1 }

  func saveTypingBeforeTalk() -> Bool {
    typingSaves += 1
    return savesTyping
  }

  func readPageTalkWrote() { pagesRead += 1 }
}

extension Contract {
  // The AI wire's live messages as the played service speaks them, each from its fixture: `started` for a callId, a
  // `text` delta and a `turn` with made-up words, a last message of `liveTerminals` with its words, a first failure.
  static func started(_ callId: String) throws -> JSON {
    var started = try wire().member("liveEvents").asArray()[0].asObject()
    started["callId"] = .string(callId)
    return .object(started)
  }

  static func text(_ turn: Int, _ delta: String) throws -> JSON {
    var text = try wire().member("liveEvents").asArray()[1].asObject()
    text["turn"] = JSON(turn)
    text["delta"] = .string(delta)
    return .object(text)
  }

  static func turn(_ number: Int, _ words: String) throws -> JSON {
    var turn = try wire().member("liveEvents").asArray()[2].asObject()
    turn["turn"] = JSON(number)
    turn["text"] = .string(words)
    return .object(turn)
  }

  static func last(_ key: String, _ words: String) throws -> JSON {
    var last = try wire().member("liveTerminals").member(key).asObject()
    last["text"] = .string(words)
    return .object(last)
  }

  static func firstFailure(_ code: String) throws -> JSON { try wire().member("liveFirstFailures").member(code) }

  static func resultRefused(_ code: String) throws -> PlayedTalkService.Reply {
    let refusal = try #require(try wire().member("refusals").asArray().first { try $0.member("body").member("code").asString() == code })
    return .json(try refusal.member("body"), status: Int(try refusal.member("status").asInteger()))
  }
}

@Suite(.timeLimit(.minutes(1))) @MainActor struct TalkDriverTests {
  @MainActor struct Rig {
    let driver: TalkDriver
    let engine: SteppedEngine
    let runner: ActionRunner
    // A runner over the engine's own replica, for the test's reads of the store.
    let inspect: ActionRunner
    let replica: InterleavedReplica
    let service: PlayedTalkService
    let microphone: TestMicrophone
    let foreground: PlayedForeground
    let time: PlayedTime
    let telemetry: TelemetryLog
    let lent: PlayedBackgroundTime
    let room: PlayedRoom
    let subscription: PlayedSubscription
    let zone: PlayedZone
    // The day the rig began on, whose page a take writes.
    let day: LocalDay

    var now: Int64 { time.nowMs }

    // How many inputs the driver has carried out, by its reads of the store.
    var fed: Int { replica.reads.withLock { $0 } }

    var today: LocalDay { (try? runner.moment().today) ?? LocalDay(Instant(ms: 0), in: FixedZone(offsetSeconds: 0)) }

    // Waits, within a bound, until the driver has carried out `count` more inputs than it had before `act`.
    func fed(_ count: Int = 1, _ act: () throws -> Void) async throws {
      let target = fed + count
      try act()
      try await TalkDriverTests.waitUntil { fed >= target }
    }

    // The clock moved on to `instant`, and the driver's timer carried out where it was due by then.
    func move(to instant: Int64) async throws {
      let due = driver.timer.map { $0.deadline <= instant } ?? false
      try await fed(due ? 1 : 0) { time.move(to: instant) }
    }

    func moveOn(_ ms: Int64) async throws { try await move(to: now + ms) }

    // The session's next opening answered on a new socket, and its `started` said.
    func started(_ callId: String) async throws -> PlayedLiveSocket {
      let socket = service.open(callId)
      try await fed { socket.say(try Contract.started(callId)) }
      return socket
    }

    func say(_ socket: PlayedLiveSocket, _ message: JSON) async throws { try await fed { socket.say(message) } }

    // Frames heard by the microphone, each carried out before the next.
    func speak(_ energies: [Int]) async throws {
      for energy in energies { try await fed { microphone.hear?(TalkDriverTests.frame(energy)) } }
    }

    func hear(_ values: ClosedRange<Int16>) async throws {
      for value in values { try await fed { microphone.hear?(TalkDriverTests.marked(value)) } }
    }

    // A take pressed, its first session started and a first sentence spoken: a second of quiet, ten frames of speech and
    // the pause after them, so one commit follows the 29th frame.
    func listening() async throws -> PlayedLiveSocket {
      await driver.press()?.value
      let socket = try await started("AAAAAAAAAAAAAAAAAAAAAA")
      try await speak(Array(repeating: 0, count: 10) + Array(repeating: 1_000_000, count: 12) + Array(repeating: 0, count: 7))
      return socket
    }

    // The journal's scope pulled whole: the engine synced, and the driver told so as the app's engine tells it.
    func pull() {
      engine.sync()
      room.pulled = true
    }

    // Today's page and the mark as the store holds them, and the page of the rig's day as drawn, one that holds no text
    // too.
    func stored() throws -> HeldPage { try inspect.read(Journal.scope) { try HeldPage($0) } }

    func page() throws -> PageDocument? {
      try inspect.read(Journal.scope) { read in try read.repository(Page.self).all(in: .drawn).first { $0.id.day == day }?.document }
    }

    func mark(before: Int, page: String, sessions: [(String, Int, Int64)]) -> JSON {
      TalkMark(day: today.text, bytesBefore: before, pageDigest: TalkMark.digest(of: page),
               sessions: sessions.map { TalkMark.Session(callId: $0.0, bytesSaved: $0.1, heardAt: $0.2) }).json
    }
  }

  func rig(at start: Int64 = 1_790_856_000_000, offsetSeconds: Int = 0, page: PageDocument? = PageDocument(body: "Up early.\n"),
           mark: TalkMark? = nil, callIds: [String] = ["AAAAAAAAAAAAAAAAAAAAAA", "BBBBBBBBBBBBBBBBBBBBBB", "CCCCCCCCCCCCCCCCCCCCCC",
                                                       "DDDDDDDDDDDDDDDDDDDDDD"], recoversEndedTakes: Bool = true,
           preferences: UserDefaults = UserDefaults(suiteName: UUID().uuidString)!, services: AiServicesModel = .answered(on: [.talk])) throws -> Rig {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: start, rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                               deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    // A phone that has read its journal: on a day it has not read, a page written is a claim (engine A.3).
    engine.sync()

    let replica = InterleavedReplica(engine.replica)
    let zone = PlayedZone(offsetSeconds)
    let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: zone)
    let inspect = ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: zone)
    if page != nil || mark != nil {
      _ = try runner.run(SaveSpoken(day: try runner.moment().today, body: page?.body, source: page?.source ?? "typed", mark: mark))
    }
    let time = PlayedTime(engine: engine, runner: runner)
    let telemetry = TelemetryLog(), talk = TalkTelemetry(telemetry)
    let service = PlayedTalkService(allowance: try Contract.wire().member("allowances").member("one_subscription"))
    let client = ServiceAiClient(transport: service, clock: time, diagnostics: talk, credentials: { _ in AiCredentials(session: "played-session") })
    let microphone = TestMicrophone(), foreground = PlayedForeground(), subscription = PlayedSubscription()
    let lent = PlayedBackgroundTime(), room = PlayedRoom()
    let access = TalkAccess(session: { room.session }, pulled: { room.pulled }, subscription: subscription, client: client,
                            microphone: microphone, telemetry: talk, standings: TalkStandingPreferences(preferences), services: services, clock: time)
    var minted = callIds[...]
    let driver = try TalkDriver(
      runner: runner, access: access,
      capture: MicrophoneCapture(microphone: microphone, foreground: foreground, telemetry: talk, sleep: PlayedTicks().sleep),
      room: room, backgroundTime: BackgroundActivity(time: lent), keepAwake: { room.awake.append($0) }, clock: time,
      mint: { minted.popFirst() ?? String(repeating: "Z", count: 22) }, recoversEndedTakes: recoversEndedTakes)
    return Rig(driver: driver, engine: engine, runner: runner, inspect: inspect, replica: replica, service: service, microphone: microphone,
               foreground: foreground, time: time, telemetry: telemetry, lent: lent, room: room, subscription: subscription, zone: zone,
               day: try runner.moment().today)
  }

  static func waitUntil(_ comment: Comment? = nil, _ condition: () -> Bool) async throws {
    try #require(await held(condition), comment)
  }

  // Whether the condition came to hold within the same bound.
  static func held(_ condition: () -> Bool) async -> Bool {
    for attempt in 0..<4_000 {
      if condition() { return true }
      if attempt < 200 { await Task.yield() } else { try? await Task.sleep(for: .milliseconds(2)) }
    }
    return condition()
  }

  // Whether two values that hold words, levels or callIds are equal, expected without printing either (INV-4): a failure
  // names only what was compared.
  static func same<Value: Equatable>(_ actual: Value, _ expected: Value, _ what: Comment, sourceLocation: SourceLocation = #_sourceLocation) {
    let equal = actual == expected
    #expect(equal, what, sourceLocation: sourceLocation)
  }

  // A frame of 2,400 samples at 24 kHz whose energy is `energy`: each sample the energy's square root or one more, so the
  // squares sum to the energy's share of every sample, rounded down.
  static func frame(_ energy: Int) -> AVAudioPCMBuffer {
    var root = Int(Double(energy).squareRoot())
    while root * root > energy { root -= 1 }
    while (root + 1) * (root + 1) <= energy { root += 1 }
    let raised = (AudioFrame.length * (energy - root * root) + 2 * root) / (2 * root + 1)
    let buffer = AVAudioPCMBuffer(pcmFormat: FrameConverter.format, frameCapacity: AVAudioFrameCount(AudioFrame.length))!
    buffer.frameLength = AVAudioFrameCount(AudioFrame.length)
    for index in 0..<AudioFrame.length { buffer.int16ChannelData![0][index] = Int16(index < raised ? root + 1 : root) }
    return buffer
  }

  // A frame whose every sample is `value`, quiet for any value under 104, so frames can be told apart by their bytes.
  static func marked(_ value: Int16) -> AVAudioPCMBuffer {
    let buffer = AVAudioPCMBuffer(pcmFormat: FrameConverter.format, frameCapacity: AVAudioFrameCount(AudioFrame.length))!
    buffer.frameLength = AVAudioFrameCount(AudioFrame.length)
    for index in 0..<AudioFrame.length { buffer.int16ChannelData![0][index] = value }
    return buffer
  }

  // What a socket received: each audio frame by its size, and each text frame whole.
  static func received(_ socket: PlayedLiveSocket) -> [String] {
    socket.sent.map { frame in
      switch frame {
      case .binary(let bytes): "audio \(bytes.count)"
      case .text(let text): text
      }
    }
  }

  // The first sample of each audio frame a socket received.
  static func firstSamples(_ socket: PlayedLiveSocket) -> [Int16] {
    socket.sent.compactMap { frame in
      guard case .binary(let bytes) = frame else { return nil }
      return Int16(bitPattern: UInt16(bytes[0]) | UInt16(bytes[1]) << 8)
    }
  }

  static func told(_ end: TakeEnd?) -> String? {
    end.map { "\($0.cause.rawValue) code:\($0.code ?? "none") heard:\($0.heard) turns:\($0.turns) commits:\($0.commits) bridges:\($0.bridges)" }
  }

  static func shown(_ page: ShownPage?) -> String? { page.map { "\($0.text)|\($0.unsettled.map { "\($0.lowerBound)-\($0.upperBound)" })" } }

  static func page(_ document: PageDocument?) -> String? { document.map { "\($0.source):\($0.body)" } }

  static func ended(_ cause: String, code: String? = nil, turns: Int = 0, commits: Int = 0, bridges: [String] = [],
                    seconds: String? = "0-10", readsFailed: Int = 0, microphone: String? = nil, pressed: String = "tap",
                    open: String = "slow") -> TelemetryLog.Entry {
    var properties = ["pressed": pressed, "open": open, "cause": cause, "turns": String(turns), "commits": String(commits),
                      "bridges": String(bridges.count), "reads_failed": String(readsFailed)]
    properties["code"] = code
    properties["seconds"] = seconds
    properties["microphone"] = microphone
    for (index, bridge) in bridges.enumerated() { properties["bridge_\(index + 1)"] = bridge }
    return .event("journal_talk_ended", properties)
  }

  static func refused(_ reason: String, phase: String = "during", code: String? = nil, open: String = "slow") -> TelemetryLog.Entry {
    var properties = ["reason": reason, "phase": phase, "open": open]
    properties["code"] = code
    return .event("journal_talk_refused", properties)
  }

  static func started(_ open: String = "slow", wait: String = "0-0.5") -> TelemetryLog.Entry {
    .event("journal_talk_started", ["open": open, "wait": wait])
  }

  static func live(_ kind: String) -> TelemetryLog.Entry { .failure("ai-live", kind: kind, ["room": "journal"]) }

  // Each entry as it leaves the app's privacy filter, and as it should leave it whole: an event's properties, a report's
  // tags with its operation and kind, its counts as numbers and the rest as labels; nil for an event the filter drops.
  static func filtered(_ entries: [TelemetryLog.Entry]) -> [[String: EventValue]?] {
    entries.map { entry in
      switch entry {
      case .event(let name, let properties): TelemetryPrivacy.events.contains(name) ? TelemetryPrivacy.properties(properties) : nil
      case .failure(let operation, let kind, let properties):
        TelemetryPrivacy.properties(properties.merging(["operation": operation, "failure_kind": kind]) { _, set in set })
      }
    }
  }

  static func whole(_ entries: [TelemetryLog.Entry]) -> [[String: EventValue]?] {
    entries.map { entry in
      let properties: [String: String] = switch entry {
      case .event(_, let properties): properties
      case .failure(let operation, let kind, let properties): properties.merging(["operation": operation, "failure_kind": kind]) { _, set in set }
      }
      return properties.reduce(into: [:]) { whole, property in
        whole[property.key] = TelemetryPrivacy.counts.contains(property.key) ? .number(Int64(property.value)!) : .label(property.value)
      }
    }
  }

  static func leavesWhole(_ rig: Rig, sourceLocation: SourceLocation = #_sourceLocation) {
    #expect(filtered(rig.telemetry.all) == whole(rig.telemetry.all), sourceLocation: sourceLocation)
  }

  // MARK: - A whole take

  @Test func aWholeTakeWritesTheWordsOnTodaysPageAndItsUndoTakesThemBack() async throws {
    let rig = try rig()
    let pressed = rig.now
    await rig.driver.press()?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    #expect(rig.driver.phase == .connecting && !rig.driver.checking && rig.driver.refusal == nil && rig.driver.ended == nil)
    Self.same(Self.shown(rig.driver.page), "Up early.\n|[]", "the page shown while connecting")
    #expect(rig.driver.listeningSince == nil && !rig.driver.microphoneOpen && rig.driver.mustEndBy == pressed + 600_000
            && rig.driver.timer?.at == pressed + 15_000)
    #expect(rig.room.handOvers == 1 && rig.room.takesBegun == 1 && rig.room.awake == [true])
    Self.same(rig.service.paths, ["POST /v1/ai/passes", "GET /v1/allowance", "GET /v1/calls/AAAAAAAAAAAAAAAAAAAAAA/transcription?label=talk"],
              "the requests of the press")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 9, page: "Up early.\n", sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 0, pressed)]),
              "the mark the press wrote")

    try await rig.moveOn(400)
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    #expect(rig.driver.phase == .listening && rig.microphone.opened == 1 && rig.driver.timer?.at == pressed + 600_000)
    #expect(rig.driver.microphoneOpen && rig.driver.listeningSince == pressed + 400)
    try await rig.speak(Array(repeating: 0, count: 10) + Array(repeating: 1_000_000, count: 12) + Array(repeating: 0, count: 7))
    #expect(Self.received(socket) == Array(repeating: "audio 4800", count: 29) + [#"{"type":"commit"}"#])

    try await rig.moveOn(3_000)
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to|[\"11-20\"]", "the unsettled words shown")
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the page the turn saved")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 9, page: "Up early.\n\nWalked to the river.",
                                                    sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 20, pressed + 3_400)]), "the mark the turn wrote")

    try await rig.moveOn(100)
    try await rig.fed { rig.driver.end() }
    #expect(rig.driver.phase == .ending && rig.microphone.closed == 1 && rig.driver.capture.take == nil)
    #expect(Self.received(socket).suffix(2) == [#"{"type":"commit"}"#, #"{"type":"end"}"#] && rig.driver.timer?.at == pressed + 18_500)

    try await rig.moveOn(500)
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    #expect(rig.driver.phase == .ended && rig.driver.offersUndo && rig.driver.listeningSince == nil && rig.driver.mustEndBy == nil)
    #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:true turns:1 commits:1 bridges:0")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the page the last message saved")
    #expect(try rig.stored().mark == nil && rig.driver.timer == nil && rig.room.awake == [true, false])
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[]", "the page shown once ended")
    #expect(socket.closed && rig.driver.doors.isEmpty)

    try await rig.fed { rig.driver.undo() }
    Self.same(Self.page(try rig.page()), "typed:Up early.\n", "the page Undo restored")
    #expect(try rig.stored().mark == nil && !rig.driver.offersUndo)
    Self.same(Self.shown(rig.driver.page), "Up early.\n|[]", "the page shown after Undo")
    #expect(rig.telemetry.all == [Self.started(), Self.ended("person", turns: 1, commits: 1), .event("journal_talk_undone", ["outcome": "removed"])])
    Self.leavesWhole(rig)
  }

  // MARK: - Each way a take ends

  @Test(arguments: ["person", "limit", "dayEnd", "background", "microphone", "capture", "service"])
  func eachWayATakeEndsSavesItsWordsAndTellsHow(_ cause: String) async throws {
    let rig = try rig(at: cause == "dayEnd" ? 1_790_899_140_000 : 1_790_856_000_000)
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    switch cause {
    case "person": try await rig.fed { rig.driver.end() }
    case "limit": try await rig.move(to: pressed + 600_000)
    case "dayEnd": try await rig.move(to: pressed + 45_000)
    case "background": try await rig.fed { rig.driver.background() }
    case "microphone": try await rig.fed { rig.microphone.lost?(.interrupted) }
    case "capture": try await rig.fed { rig.microphone.lost?(.failed(.reset)) }
    default: break
    }
    if cause == "service" {
      try await rig.say(socket, try Contract.last("idle", "Walked to the river."))
    } else {
      #expect(rig.driver.phase == .ending && rig.microphone.closed == 1 && Self.received(socket).last == #"{"type":"end"}"#)
      try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    }
    #expect(rig.driver.phase == .ended && rig.microphone.closed == 1 && rig.room.awake == [true, false])
    #expect(Self.told(rig.driver.ended?.end) == "\(cause) code:\(cause == "service" ? "idle" : "none") heard:true turns:1 commits:1 bridges:0")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the page the take saved")
    #expect(try rig.stored().mark == nil && rig.driver.offersUndo)
    if cause == "background" { try await Self.waitUntil { rig.lent.ended == [1] } }
    #expect(rig.lent.begun == (cause == "background" ? ["journal-talk"] : []) && rig.lent.ended == (cause == "background" ? [1] : []))
    let seconds = ["limit": "301-600", "dayEnd": "31-60"][cause] ?? "0-10"
    let captured: [TelemetryLog.Entry] = cause == "capture" ? [.failure("journal-talk-capture", kind: "reset", ["room": "journal"])] : []
    #expect(rig.telemetry.all == [Self.started()] + captured
              + [Self.ended(cause, code: cause == "service" ? "idle" : nil, turns: 1, commits: 1, seconds: seconds,
                            microphone: cause == "microphone" ? "taken" : nil)])
    Self.leavesWhole(rig)
  }

  @Test func aTurnPastThePagesSizeLimitEndsTheTakeWithThePageAsSaved() async throws {
    let head = String(repeating: "a", count: 131_000), long = String(repeating: "b", count: 80)
    let rig = try rig(page: PageDocument(body: head))
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, long))
    #expect(rig.driver.phase == .ending && rig.microphone.closed == 1 && Self.received(socket).last == #"{"type":"end"}"#)
    Self.same(Self.page(try rig.page()), "typed:" + head, "the page as saved before the turn")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 131_000, page: head, sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 0, pressed)]),
              "the mark as written before the turn")
    try await rig.say(socket, try Contract.last("completed", long))
    #expect(Self.told(rig.driver.ended?.end) == "pageFull code:none heard:true turns:1 commits:1 bridges:0")
    Self.same(Self.page(try rig.page()), "typed:" + head, "the page the full take left")
    #expect(try rig.stored().mark == nil && !rig.driver.offersUndo)
    #expect(rig.telemetry.all == [Self.started(), Self.ended("pageFull", turns: 1, commits: 1)])
  }

  // Each first failure §4's table names ends the take refused, says the row it reads as, and tells it during the take.
  @Test(arguments: [("funding_required", TalkRefusal.notFunded), ("subject_exhausted", .allowanceUsed(returnsAt: Instant(ms: 1_801_440_000_000))),
                    ("concurrency_exhausted", .anotherRequest), ("busy", .busy), ("rate_limited", .busy), ("accounting_unavailable", .busy),
                    ("provider_unavailable", .off), ("paused", .off), ("invalid_request", .defect), ("conflict", .defect)])
  func aFirstFailureOfTheDoorEndsTheTakeRefusedAndSaysWhy(_ code: String, _ refusal: TalkRefusal) async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    try await rig.fed { rig.service.open("AAAAAAAAAAAAAAAAAAAAAA").say(try Contract.firstFailure(code)) }
    #expect(rig.driver.phase == .ended && rig.driver.refusal == refusal && rig.microphone.opened == 0 && rig.room.awake == [true, false])
    #expect(Self.told(rig.driver.ended?.end) == "refused code:\(code) heard:false turns:0 commits:0 bridges:0")
    Self.same(Self.page(try rig.page()), "typed:Up early.\n", "the page a refused take left")
    #expect(try rig.stored().mark == nil && !rig.driver.offersUndo && rig.driver.doors.isEmpty)
    let defect: [TelemetryLog.Entry] = ["invalid_request", "conflict"].contains(code) ? [Self.live("refusal")] : []
    #expect(rig.telemetry.all == defect + [Self.ended("refused", code: code, seconds: nil), Self.refused(refusal.reason, code: code)])
    Self.leavesWhole(rig)
  }

  @Test func aBridgeThatDoesNotHoldEndsTheTakeWithItsWordsAndLeavesTheMarkForItsRecovery() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.moveOn(1_000)
    try await rig.fed { socket.hangUp() }
    #expect(rig.driver.phase == .bridging && rig.driver.timer?.at == pressed + 11_000)
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    try await rig.move(to: pressed + 11_000)
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 0 }
    #expect(rig.driver.phase == .ended && rig.room.awake == [true, false] && rig.driver.doors.isEmpty)
    #expect(Self.told(rig.driver.ended?.end) == "bridge code:none heard:false turns:1 commits:1 bridges:1")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the page the bridge left")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 9, page: "Up early.\n\nWalked to the river.",
                                                    sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 20, pressed), ("BBBBBBBBBBBBBBBBBBBBBB", 0, pressed + 1_000)]),
              "the mark left for the recovery")
    #expect(rig.telemetry.all == [Self.started(), Self.ended("bridge", turns: 1, commits: 1, bridges: ["closed"], seconds: "11-30")])
    Self.leavesWhole(rig)
  }

  // MARK: - A bridge

  @Test func aLostSessionBridgesToANewOneThatSendsWhatWasKeptInOrderAndTheLostWordsAreRead() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { socket.hangUp() }
    #expect(rig.driver.phase == .bridging)
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 && rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.hear(1...5)
    #expect(rig.driver.unsent.count == 5 && Self.received(socket).count == 30)
    let bridge = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    #expect(rig.driver.phase == .listening && rig.driver.unsent.isEmpty)
    try await rig.hear(6...8)
    Self.same(Self.firstSamples(bridge), Array(1...8), "the kept frames, then the live ones, in order")
    try await rig.fed {
      rig.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA")
    }
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the lost session's words, read")
    try await rig.say(bridge, try Contract.turn(1, "Tea first."))
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river. Tea first.", "both sessions' words")
    try await rig.fed { rig.driver.end() }
    try await rig.say(bridge, try Contract.last("completed", "Tea first."))
    #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:true turns:2 commits:1 bridges:1")
    #expect(Self.received(bridge) == Array(repeating: "audio 4800", count: 8) + [#"{"type":"end"}"#] && Self.received(socket).count == 30)
    #expect(try rig.stored().mark == nil)
    #expect(rig.telemetry.all == [Self.started(), Self.ended("person", turns: 2, commits: 1, bridges: ["closed"])])
    Self.leavesWhole(rig)
  }

  @Test func aNewSessionRefusedForAnotherRequestIsOpenedAgainUnderItsCallId() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let socket = try await rig.listening()
    try await rig.fed { socket.hangUp() }
    let lost = rig.now
    try await rig.fed { rig.service.open("BBBBBBBBBBBBBBBBBBBBBB").say(try Contract.firstFailure("concurrency_exhausted")) }
    #expect(rig.driver.phase == .bridging && rig.driver.timer?.at == lost + 2_000)
    try await rig.move(to: lost + 2_000)
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    let bridge = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    #expect(rig.driver.phase == .listening)
    let opened = rig.service.paths.filter { $0.hasSuffix("/transcription?label=talk") }
    Self.same(opened, ["GET /v1/calls/AAAAAAAAAAAAAAAAAAAAAA/transcription?label=talk", "GET /v1/calls/BBBBBBBBBBBBBBBBBBBBBB/transcription?label=talk",
                       "GET /v1/calls/BBBBBBBBBBBBBBBBBBBBBB/transcription?label=talk"], "each opening, the retry under the same callId")
    try await rig.fed { rig.driver.end() }
    try await rig.say(bridge, try Contract.last("completed", ""))
    #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:true turns:0 commits:1 bridges:1")
    #expect(try rig.stored().mark != nil)
    #expect(rig.telemetry.all == [Self.started(), Self.ended("person", commits: 1, bridges: ["closed"])])
  }

  @Test func framesHeldPastABridgesWaitDropTheOldestAndTheGapIsReported() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.fed { socket.hangUp() }
    try await rig.hear(1...120)
    #expect(rig.driver.unsent.count == 100)
    let bridge = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    Self.same(Self.firstSamples(bridge), Array(21...120), "the 100 frames held, the newest")
    #expect(rig.driver.unsent.isEmpty && Self.received(bridge) == Array(repeating: "audio 4800", count: 100))
    #expect(rig.telemetry.all == [Self.started(), .failure("journal-talk-send", kind: "overflow", ["room": "journal"])])
    Self.leavesWhole(rig)
  }

  // MARK: - Each mapping of a step's outputs and of what comes back

  // What an opening that never says `started` comes to: its code, the refusal said, which is also its end's row, and what
  // it tells.
  @Test(arguments: ["refused", "offline", "429", "503", "403", "unreadable", "closed"])
  func anOpeningThatNeverStartsIsTheInputItsAnswerNames(_ answer: String) async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    let callId = "AAAAAAAAAAAAAAAAAAAAAA"
    try await rig.fed {
      switch answer {
      case "refused": rig.service.upgrades.give(.refused(status: 400), to: callId)
      case "offline": rig.service.upgrades.give(.offline, to: callId)
      case "unreadable": rig.service.open(callId).garble()
      case "closed": rig.service.open(callId).hangUp()
      default: rig.service.upgrades.give(.refused(status: Int(answer)!), to: callId)
      }
    }
    // An unreadable first message is a defect of the door's, and refuses nothing.
    if answer == "unreadable" {
      #expect(try rig.stored().mark == nil && rig.driver.phase == .ended && rig.driver.refusal == nil && rig.driver.endedWhy == nil)
      #expect(Self.told(rig.driver.ended?.end) == "defect code:none heard:false turns:0 commits:0 bridges:0")
      #expect(rig.telemetry.all == [Self.live("wire"), Self.ended("defect", seconds: nil)])
      return
    }
    let code: String? = ["refused": "invalid_request", "offline": "offline", "429": "busy", "503": "busy", "403": "invalid-answer"][answer]
    let refusal: TalkRefusal = ["offline": .offline, "429": .busy, "503": .busy, "closed": .busy][answer] ?? .defect
    #expect(try rig.stored().mark == nil && rig.driver.phase == .ended && rig.driver.refusal == refusal && rig.driver.endedWhy == refusal)
    #expect(Self.told(rig.driver.ended?.end) == "refused code:\(code ?? "none") heard:false turns:0 commits:0 bridges:0")
    let before: [TelemetryLog.Entry] = switch answer {
    case "refused": [Self.live("wire")]
    case "429", "503", "403":
      [.event("api_request_failed", ["operation": "ai-live", "route": "/v1/calls", "method": "GET", "status": answer, "failure_kind": "http"])]
    default: []
    }
    let label = code.map(TalkRefusal.label)
    #expect(rig.telemetry.all == before + [Self.ended("refused", code: label, seconds: nil), Self.refused(refusal.reason, code: label)])
    Self.leavesWhole(rig)
  }

  @Test func anOpeningStillWaitingWhenItsWaitEndsIsCancelledAndComesToNothing() async throws {
    let rig = try rig()
    let pressed = rig.now
    await rig.driver.press()?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.move(to: pressed + 15_000)
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 }
    #expect(rig.driver.phase == .ended && rig.driver.refusal == .busy && rig.driver.doors.isEmpty)
    #expect(Self.told(rig.driver.ended?.end) == "refused code:none heard:false turns:0 commits:0 bridges:0")
    let late = rig.service.open("AAAAAAAAAAAAAAAAAAAAAA")
    late.say(try Contract.started("AAAAAAAAAAAAAAAAAAAAAA"))
    for _ in 0..<50 { await Task.yield() }
    // The press and the wait's end, and nothing of the opening they cancelled.
    #expect(rig.fed == 2 && rig.service.upgrades.given["AAAAAAAAAAAAAAAAAAAAAA"]?.count == 1 && late.reads == 0)
    #expect(rig.telemetry.all == [Self.ended("refused", seconds: nil), Self.refused("busy")])
  }

  @Test func aConnectionTheDriverClosesTellsNothingOfItsClose() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.fed { rig.driver.end() }
    try await rig.move(to: pressed + 15_000)
    let fed = rig.fed
    for _ in 0..<50 { await Task.yield() }
    #expect(rig.fed == fed && socket.closed && rig.driver.doors.isEmpty && rig.driver.phase == .ended)
    #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:false turns:0 commits:1 bridges:0")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 9, page: "Up early.\n", sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 0, pressed)]),
              "the mark left for the recovery")
  }

  // What each message of an open session comes to; a bridge it begins is told by what began it.
  @Test(arguments: ["text", "turn", "completed", "cut", "failed", "provider_failed", "wire", "closed", "offline", "transport", "ping"])
  func aMessageOfAnOpenSessionIsTheInputItNames(_ message: String) async throws {
    let rig = try rig(recoversEndedTakes: false)
    let pressed = rig.now
    await rig.driver.press()?.value
    let socket = rig.service.open("AAAAAAAAAAAAAAAAAAAAAA")
    socket.answersPings = message != "ping"
    try await rig.say(socket, try Contract.started("AAAAAAAAAAAAAAAAAAAAAA"))
    try await Self.waitUntil { rig.time.sleepers.contains { $0.until == pressed + 2_000 } }
    try await rig.fed {
      switch message {
      case "text": socket.say(try Contract.text(1, "Walked to"))
      case "turn": socket.say(try Contract.turn(1, "Walked to the river."))
      case "completed": socket.say(try Contract.last("completed", "Walked to the river."))
      case "cut": socket.say(try Contract.last("subject_exhausted", "Walked to the river."))
      case "failed": socket.say(try Contract.last("accounting_unavailable", "Walked to the river."))
      case "provider_failed": socket.say(try Contract.last("provider_failed", "Walked to the river."))
      case "wire": socket.garble()
      case "closed": socket.hangUp()
      case "offline": socket.fail(.offline)
      case "transport": socket.fail(.transport)
      default: rig.time.move(to: pressed + 2_000)
      }
    }
    let spoken = "spoken:Up early.\n\nWalked to the river."
    switch message {
    case "text":
      #expect(rig.driver.phase == .listening)
      Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to|[\"11-20\"]", "the delta shown")
    case "turn":
      #expect(rig.driver.phase == .listening)
      Self.same(Self.page(try rig.page()), spoken, "the turn saved")
    case "completed", "cut", "failed":
      let code = ["cut": "subject_exhausted", "failed": "accounting_unavailable"][message]
      #expect(Self.told(rig.driver.ended?.end) == "service code:\(code ?? "none") heard:true turns:0 commits:0 bridges:0")
      Self.same(Self.page(try rig.page()), spoken, "the last message's words saved")
      #expect(rig.telemetry.all == [Self.started(), Self.ended("service", code: code)])
    case "wire":
      #expect(Self.told(rig.driver.ended?.end) == "defect code:none heard:false turns:0 commits:0 bridges:0")
      #expect(try rig.stored().mark != nil)
      #expect(rig.telemetry.all == [Self.started(), Self.live("wire"), Self.ended("defect")])
    default:
      #expect(rig.driver.phase == .bridging)
      try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
      try await rig.fed { rig.driver.end() }
      try await rig.moveOn(10_000)
      #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:false turns:0 commits:0 bridges:1")
      let reported: [TelemetryLog.Entry] = message == "transport" ? [Self.live("transport")] : []
      // A session lost with its result still to come leaves the mark for its recovery; one whose last message gave its
      // words leaves none.
      #expect((try rig.stored().mark != nil) == (message != "provider_failed"))
      #expect(rig.telemetry.all == [Self.started()] + reported + [Self.ended("person", bridges: [message])])
    }
    Self.leavesWhole(rig)
  }

  // What each answer of a lost session's result comes to.
  @Test(arguments: ["answered", "open", "gone", "unknown", "unread"])
  func aResultReadIsTheInputItsAnswerNames(_ answer: String) async throws {
    let rig = try rig()
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { socket.hangUp() }
    let lost = rig.now
    _ = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    let reply: PlayedTalkService.Reply = switch answer {
    case "answered": .json(try Contract.last("completed", "Walked to the river."), status: 200)
    case "open": try Contract.resultRefused("conflict")
    case "gone": try Contract.resultRefused("result_gone")
    case "unknown": try Contract.resultRefused("call_unknown")
    default: .offline
    }
    try await rig.fed { rig.service.results.give(reply, to: "AAAAAAAAAAAAAAAAAAAAAA") }
    let reads = { rig.service.paths.filter { $0 == "GET /v1/calls/AAAAAAAAAAAAAAAAAAAAAA/result" }.count }
    switch answer {
    case "answered":
      Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the result's words in place")
      #expect(rig.driver.timer?.at == pressed + 600_000 && reads() == 1)
    case "unknown":
      Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the words as they arrived, kept")
      #expect(reads() == 1)
    default:
      #expect(rig.driver.timer?.at == lost + 5_000)
      Self.same(Self.page(try rig.page()), "typed:Up early.\n", "nothing written while the read goes on")
      try await rig.move(to: lost + 5_000)
      try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
      #expect(reads() == 2)
      guard answer == "gone" else { break }
      try await rig.fed { rig.service.results.give(reply, to: "AAAAAAAAAAAAAAAAAAAAAA") }
      Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "a second gone stands, the words as they arrived kept")
    }
    Self.leavesWhole(rig)
  }

  // What each stop of the capture comes to: the take's end by its cause, or none for a stop the driver asked for.
  @Test(arguments: [("interrupted", "microphone"), ("deviceGone", "microphone"), ("backgrounded", "background"), ("failed", "capture"),
                    ("stopped", "person")])
  func aStopOfTheCaptureIsTheInputItsReasonNames(_ stop: String, _ cause: String) async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.fed {
      switch stop {
      case "interrupted": rig.microphone.lost?(.interrupted)
      case "deviceGone": rig.microphone.lost?(.deviceGone)
      case "backgrounded": rig.foreground.left?()
      case "failed": rig.microphone.lost?(.failed(.reset))
      default: rig.driver.end()
      }
    }
    let fed = rig.fed
    for _ in 0..<50 { await Task.yield() }
    #expect(rig.fed == fed && rig.driver.phase == .ending && rig.driver.capture.take == nil)
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(Self.told(rig.driver.ended?.end) == "\(cause) code:none heard:true turns:0 commits:1 bridges:0")
    #expect(rig.lent.begun == (cause == "background" ? ["journal-talk"] : []))
  }

  @Test func eachStepsWakeReplacesTheTimerAndNoneCancelsIt() async throws {
    let rig = try rig()
    let pressed = rig.now
    await rig.driver.press()?.value
    #expect(rig.driver.timer?.at == pressed + 15_000)
    try await Self.waitUntil { rig.time.sleepers.map(\.until) == [pressed + 15_000] }
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    #expect(rig.driver.timer?.at == pressed + 600_000)
    try await Self.waitUntil { Set(rig.time.sleepers.map(\.until)) == [pressed + 600_000, pressed + 2_000] }
    try await rig.moveOn(1_000)
    try await rig.fed { rig.driver.end() }
    #expect(rig.driver.timer?.at == pressed + 16_000)
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(rig.driver.timer == nil)
    try await Self.waitUntil { rig.time.sleepers.isEmpty }
  }

  // MARK: - Presses

  @Test func aPressWhileATakeRunsOrStillEndsDoesNothingAtAll() async throws {
    let rig = try rig()
    _ = try await rig.listening()
    let (fed, requests) = (rig.fed, rig.service.requests.count)
    await rig.driver.press()?.value
    #expect(rig.room.handOvers == 1 && rig.subscription.reads == 1 && rig.fed == fed && rig.service.requests.count == requests)
    try await rig.fed { rig.driver.end() }
    await rig.driver.press()?.value
    #expect(rig.room.handOvers == 1 && rig.room.takesBegun == 1 && rig.subscription.reads == 1 && rig.fed == fed + 1 && rig.service.requests.count == requests)
    #expect(rig.driver.phase == .ending && !rig.driver.checking)
  }

  @Test func aSecondPressDuringTheCheckJoinsIt() async throws {
    let rig = try rig()
    rig.subscription.holding = true
    let first = rig.driver.press()
    try await Self.waitUntil { rig.driver.checking && rig.subscription.reads == 1 }
    let second = rig.driver.press()
    for _ in 0..<20 { await Task.yield() }
    #expect(rig.driver.checking && rig.room.handOvers == 1)
    rig.subscription.letGo()
    await first?.value
    await second?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    #expect(!rig.driver.checking && rig.driver.phase == .connecting && rig.room.handOvers == 1 && rig.room.takesBegun == 1 && rig.subscription.reads == 1 && rig.fed == 1)
    Self.same(rig.service.paths, ["POST /v1/ai/passes", "GET /v1/allowance", "GET /v1/calls/AAAAAAAAAAAAAAAAAAAAAA/transcription?label=talk"],
              "one check and one take for both presses")
  }

  // The live door a press opens right after its check uses the pass that check fetched: one pass for each press, none
  // for its door.
  @Test func theLiveDoorAfterACheckUsesThePressPass() async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.fed { rig.driver.end() }
    await rig.driver.press()?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    let doors = rig.service.requests.filter { $0.path.hasSuffix("/transcription?label=talk") }.map { $0.headers["Authorization"] ?? "none" }
    #expect(rig.service.passes == 2)
    Self.same(doors, ["Bearer played-pass-1", "Bearer played-pass-2"], "the pass each door was opened with")
  }

  // A press the take ends at once, by the day's end near or a page already full, opens no session: the room is not told
  // a take began.
  @Test(arguments: ["dayEnd", "pageFull"]) func aPressTheTakeEndsAtOnceTellsTheRoomNoTakeBegan(_ cause: String) async throws {
    let rig = cause == "dayEnd" ? try rig(at: 1_790_899_190_000)
      : try rig(page: PageDocument(body: String(repeating: "z", count: JournalRules.body.max - 1)))
    await rig.driver.press()?.value
    #expect(rig.driver.phase == .ended && rig.driver.ended?.started == false && rig.driver.ended?.end.cause.rawValue == cause)
    #expect(rig.room.handOvers == 1 && rig.room.takesBegun == 0 && rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
  }

  @Test func aPressTheRoomDoesNotHandItsPageOverForOpensNothing() async throws {
    let rig = try rig()
    rig.room.handsOver = false
    await rig.driver.press()?.value
    #expect(rig.room.handOvers == 1 && rig.room.takesBegun == 0 && rig.subscription.reads == 0 && rig.service.requests.isEmpty && rig.fed == 0)
    #expect(rig.driver.phase == nil && !rig.driver.checking && rig.room.awake == [] && rig.driver.refusal == nil && rig.telemetry.all.isEmpty)
    #expect(try rig.stored().mark == nil)
  }

  @Test func aRefusalOfTheCheckIsPublishedAndOpensNothing() async throws {
    let rig = try rig()
    rig.subscription.windmillOne = false
    await rig.driver.press()?.value
    #expect(rig.driver.refusal == .noWindmillOne && rig.driver.phase == nil && rig.fed == 0 && rig.room.awake == [])
    #expect(try rig.stored().mark == nil && rig.service.paths == ["POST /v1/ai/passes", "GET /v1/allowance"])
    #expect(rig.telemetry.all == [Self.refused("noWindmillOne", phase: "before")])
    rig.subscription.windmillOne = true
    await rig.driver.press()?.value
    #expect(rig.driver.refusal == nil && rig.driver.phase == .connecting)
    Self.leavesWhole(rig)
  }

  // MARK: - A quick open (D-7)

  // The rig with the last check this phone made for its account kept as one that opens quick.
  func quickRig() throws -> Rig {
    let rig = try rig()
    rig.driver.access.standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
    return rig
  }

  // A quick press opens the microphone at the touch, felt as open, before the check has read anything, and keeps what
  // it hears; the check passed, the door opens with its mark, and at `started` what it kept goes first, then the live
  // audio. The take's time runs from the touch, and its start tells how it opened.
  @Test func aQuickOpenKeepsWhatItHearsUntilStartedAndSendsItFirst() async throws {
    let rig = try quickRig()
    let pressed = rig.now
    let press = rig.driver.press()
    #expect(rig.driver.microphoneOpen && rig.driver.listeningSince == pressed && rig.driver.phase == .connecting && rig.driver.checking)
    #expect(rig.driver.felt?.feel == .microphoneOpened && rig.microphone.opened == 1 && rig.subscription.reads == 0)
    try await rig.hear(1...3)
    await press?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    let mark = try rig.stored().mark
    #expect(!rig.driver.checking && rig.room.takesBegun == 1 && mark != nil)
    try await rig.hear(4...5)
    try await rig.moveOn(300)
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    #expect(Self.firstSamples(socket) == [1, 2, 3, 4, 5])
    try await rig.hear(6...6)
    #expect(Self.firstSamples(socket) == [1, 2, 3, 4, 5, 6] && rig.driver.phase == .listening && rig.driver.listeningSince == pressed)
    #expect(rig.telemetry.all == [Self.started("quick")])
    Self.leavesWhole(rig)
  }

  // A quick press the check refuses closes the microphone and drops what it kept unsent: no door, no mark, nothing on
  // the page. The refusal is told once, by the check, as one whose microphone opened at the press, and felt as a refusal;
  // the standing now kept opens the next press slow.
  @Test func aQuickOpenTheCheckRefusesDropsWhatItKept() async throws {
    let rig = try quickRig()
    rig.subscription.windmillOne = false
    let press = rig.driver.press()
    try await rig.hear(1...3)
    await press?.value
    #expect(rig.driver.phase == .ended && !rig.driver.microphoneOpen && rig.driver.refusal == .noWindmillOne && rig.microphone.closed == 1)
    #expect(rig.driver.felt?.feel == .refused && rig.driver.ended?.started == false && rig.room.takesBegun == 0)
    let mark = try rig.stored().mark
    #expect(mark == nil && rig.service.paths == ["POST /v1/ai/passes", "GET /v1/allowance"])
    #expect(rig.telemetry.all == [Self.refused("noWindmillOne", phase: "before", open: "quick"), Self.ended("refused", open: "quick")])
    #expect(!rig.driver.access.opensQuick())
    Self.leavesWhole(rig)
  }

  // A quick press the person ends before its check answers, with no speech kept, opens no session: the check is let go
  // and tells nothing, and the take ends as one that wrote nothing.
  @Test func aQuickOpenEndedBeforeItsCheckWithoutSpeechOpensNothing() async throws {
    let rig = try quickRig()
    rig.subscription.holding = true
    let press = rig.driver.press()
    try await rig.hear(1...3)
    try await rig.fed { rig.driver.end() }
    rig.subscription.letGo()
    await press?.value
    #expect(rig.driver.phase == .ended && !rig.driver.checking && rig.driver.refusal == nil && rig.room.takesBegun == 0)
    #expect(rig.driver.felt?.feel == .personEnded && Self.told(rig.driver.ended?.end) == "person code:none heard:false turns:0 commits:0 bridges:0")
    let mark = try rig.stored().mark
    #expect(mark == nil && rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
    #expect(rig.telemetry.all == [Self.ended("person", open: "quick")])
  }

  // A quick press whose microphone will not open ends as capture failing ends a take, before any check is read: the
  // capture reports why, and the take's end tells no length, its microphone never having opened.
  @Test func aQuickOpenWhoseMicrophoneWillNotOpenEndsAsACaptureFailure() async throws {
    let rig = try quickRig()
    rig.microphone.refusal = .failed(CaptureFailure(kind: .engine))
    let press = rig.driver.press()
    try await Self.waitUntil { rig.driver.phase == .ended }
    await press?.value
    #expect(rig.driver.ended?.end.cause == .capture && rig.driver.refusal == nil && !rig.driver.checking && rig.driver.felt?.feel == .endedItself)
    let mark = try rig.stored().mark
    #expect(rig.subscription.reads == 0 && rig.service.paths == [] && mark == nil)
    #expect(rig.telemetry.all == [.failure("journal-talk-capture", kind: "engine", ["room": "journal"]),
                                  Self.ended("capture", seconds: nil, open: "quick")])
    Self.leavesWhole(rig)
  }

  // How a press was made is told at its take's end: a hold, and a hold locked, which is felt.
  @Test func aTakesEndTellsHowItWasPressed() async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    rig.driver.pressed(as: .hold)
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    rig.driver.pressed(as: .lock)
    #expect(rig.driver.felt?.feel == .locked)
    try await rig.fed { rig.driver.end() }
    #expect(rig.driver.felt?.feel == .personEnded)
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(rig.driver.phase == .ended)
    #expect(rig.telemetry.all == [Self.started(), Self.ended("person", pressed: "lock")])
    Self.leavesWhole(rig)
  }

  // A take's start counts its wait from the touch, a slow press's check among it.
  @Test func aTakesStartCountsItsWaitFromTheTouch() async throws {
    let rig = try rig()
    rig.subscription.holding = true
    let press = rig.driver.press()
    try await rig.moveOn(1_200)
    rig.subscription.letGo()
    await press?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.moveOn(300)
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(rig.telemetry.all == [Self.started(wait: "1-2"), Self.ended("person")])
    Self.leavesWhole(rig)
  }

  // A quick press whose check outlasts BRIDGE_WAIT ends refused before its take, no door having opened, and drops what it
  // kept: busy.
  @Test func aQuickOpenWhoseCheckOutlastsItsWaitIsRefusedBeforeTheTake() async throws {
    let rig = try quickRig()
    rig.subscription.holding = true
    let press = rig.driver.press()
    try await rig.hear(1...3)
    try await rig.moveOn(Take.bridgeWait)
    rig.subscription.letGo()
    await press?.value
    #expect(rig.driver.phase == .ended && rig.driver.refusal == .busy && !rig.driver.checking && rig.microphone.closed == 1)
    #expect(rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 && rig.room.takesBegun == 0)
    #expect(rig.telemetry.all == [Self.ended("refused", open: "quick"), Self.refused("busy", phase: "before", open: "quick")])
    Self.leavesWhole(rig)
  }

  // Talk not on: a press opens slow though it would open quick, no microphone opens, and its check answers with the ask.
  @Test func aPressWhileTalkIsNotOnOpensSlowAndAsksInPlaceOfTheMicrophone() async throws {
    let rig = try rig(services: .answered(on: []))
    rig.driver.access.standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))

    let quick = rig.driver.access.opensQuick()
    await rig.driver.press()?.value

    #expect(!quick && rig.driver.refusal == .notTurnedOn && rig.microphone.opened == 0 && rig.driver.felt?.feel == .pressed)
    #expect(rig.telemetry.all == [Self.refused("notTurnedOn", phase: "before", open: "slow")])
  }

  // A quick press its check finds signed out opens the sign-in door, felt as a slow press's is: by no one.
  @Test func aQuickPressTheCheckFindsSignedOutIsFeltByNoOne() async throws {
    let rig = try quickRig()
    rig.subscription.holding = true
    let press = rig.driver.press()
    #expect(rig.driver.felt?.feel == .microphoneOpened)
    rig.room.signedInFor = 0
    rig.subscription.letGo()
    await press?.value
    #expect(rig.driver.phase == .ended && rig.driver.refusal == .signedOut && rig.driver.felt?.feel == .microphoneOpened)
    #expect(rig.telemetry.all == [Self.refused("signedOut", phase: "before", open: "quick"), Self.ended("refused", open: "quick")])
  }

  // So is a quick press its check finds without Windmill One where the room can open the store door: the door answers it.
  @Test func aQuickPressTheCheckSendsToTheStoreDoorIsFeltByNoOne() async throws {
    let rig = try quickRig()
    rig.room.canBuyWindmillOne = true
    rig.subscription.windmillOne = false
    let press = rig.driver.press()
    #expect(rig.driver.felt?.feel == .microphoneOpened)
    await press?.value
    #expect(rig.driver.phase == .ended && rig.driver.refusal == .noWindmillOne && rig.driver.lift == .windmillOne)
    #expect(rig.driver.felt?.feel == .microphoneOpened)
    #expect(rig.telemetry.all == [Self.refused("noWindmillOne", phase: "before", open: "quick"), Self.ended("refused", open: "quick")])
  }

  // A slow press after a quick take that ended is its own: a step of the ended take, as for a change of the clock while an
  // earlier take's Undo is offered, does not let it go.
  @Test func aSlowPressAfterAQuickTakeIsNotLetGoByAStepOfThatTake() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    rig.driver.access.standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
    rig.subscription.windmillOne = false
    await rig.driver.press()?.value
    #expect(rig.driver.ended?.end.cause == .refused && rig.driver.refusal == .noWindmillOne && rig.driver.offersUndo)
    (rig.subscription.windmillOne, rig.subscription.holding) = (true, true)
    let press = rig.driver.press()
    #expect(rig.driver.checking && !rig.driver.microphoneOpen)
    rig.driver.timeChanged()
    #expect(rig.driver.checking)
    rig.subscription.letGo()
    await press?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    #expect(rig.driver.phase == .connecting && !rig.driver.checking)
  }

  // A take the door ended for want of funding or allowance keeps that for its account, as a check would: the next press
  // opens slow.
  @Test(arguments: ["funding_required", "subject_exhausted"])
  func aTakeTheDoorFoundUnfundedOpensTheNextPressSlow(_ code: String) async throws {
    let rig = try quickRig()
    await rig.driver.press()?.value
    #expect(rig.driver.access.opensQuick())
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.fed { rig.service.open("AAAAAAAAAAAAAAAAAAAAAA").say(try Contract.firstFailure(code)) }
    #expect(rig.driver.phase == .ended && rig.driver.access.standings.load() == TalkAccess.Standing(account: "acct-1", opensQuick: false))
    #expect(!rig.driver.access.opensQuick())
  }

  // A recovery's answer that writes the page while a quick press waits for its check is the recovery's write: the room
  // reads the page, and the recovery's end counts it.
  @Test func aRecoverysWriteWhileAQuickPressIsCheckedIsTheRecoverys() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    rig.driver.access.standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
    rig.subscription.holding = true
    let press = rig.driver.press()
    #expect(rig.driver.phase == .connecting && rig.driver.checking && rig.driver.microphoneOpen)
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the part the recovery replaced")
    #expect(rig.room.pagesRead == 1 && rig.driver.phase == .connecting)
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", answered: 1, written: 1)])
    rig.subscription.letGo()
    await press?.value
  }

  // Each press whose read of the page fails is reported, the second as the first.
  @Test func eachPressWhoseReadFailsIsReported() async throws {
    let rig = try rig()
    let read = TelemetryLog.Entry.failure("journal-talk-read", kind: "unexpected", ["room": "journal"])
    for _ in 0..<2 {
      rig.replica.failing.withLock { $0 = 1 }
      await rig.driver.press()?.value
      for _ in 0..<50 { await Task.yield() }
    }
    #expect(rig.driver.phase == nil && rig.driver.refusal == .busy)
    #expect(rig.telemetry.all == [read, Self.refused("busy", phase: "before"), read, Self.refused("busy", phase: "before")])
  }

  // INV-1: a quick take keeps nothing on the phone but its standing, an account and whether its next press opens quick.
  // The suite's own domain is asserted whole; its `dictionaryRepresentation()` also holds the system's global defaults.
  @Test func aQuickTakeKeepsOnlyItsStandingOnThePhone() async throws {
    let suite = UUID().uuidString
    let preferences = try #require(UserDefaults(suiteName: suite))
    let rig = try rig(preferences: preferences)
    rig.driver.access.standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
    let press = rig.driver.press()
    try await rig.hear(1...3)
    await press?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    #expect(rig.driver.phase == .ended && rig.telemetry.all.first == Self.started("quick"))
    let standing: [String: Any] = ["account": "acct-1", "quick": true]
    #expect(preferences.persistentDomain(forName: suite).map(NSDictionary.init(dictionary:)) == NSDictionary(dictionary: ["journalTalkStanding": standing]))
  }

  // MARK: - Waiting for the journal's pull (§5.1 step 1)

  // A slow press waits until the journal's scope is pulled whole since the app started, as connecting, with nothing read
  // or written; none within OPEN_WAIT is Offline, and opens nothing.
  @Test func aSlowPressWaitsForThePullAndIsOfflineAtOpenWait() async throws {
    let rig = try rig()
    rig.room.pulled = false
    let pressed = rig.now
    let press = rig.driver.press()
    try await Self.waitUntil { rig.time.sleepers.contains { $0.until == pressed + TalkAccess.pullLook } }
    #expect(rig.driver.checking && rig.driver.phase == nil && rig.subscription.reads == 0 && rig.service.requests.isEmpty && rig.fed == 0)

    try await rig.move(to: pressed + Take.openWait - 1)
    try await Self.waitUntil { rig.time.sleepers.contains { $0.until == pressed + Take.openWait } }
    #expect(rig.driver.checking && rig.subscription.reads == 0)

    try await rig.move(to: pressed + Take.openWait)
    await press?.value
    #expect(rig.driver.refusal == .offline && rig.driver.phase == nil && !rig.driver.checking && rig.fed == 0)
    #expect(try rig.stored().mark == nil && rig.subscription.reads == 0 && rig.service.requests.isEmpty)
    #expect(rig.telemetry.all == [Self.refused("offline", phase: "before")])
  }

  // A quick open listens at the touch while its check waits for the pull, keeping what it hears unsent and writing
  // nothing; the pull landed, the check reads, the take reads the page only then, writes its mark and opens its door, and
  // at `started` what it kept goes first.
  @Test func aQuickOpenListensWhileItsCheckWaitsForThePull() async throws {
    let rig = try quickRig()
    rig.room.pulled = false
    let pressed = rig.now
    let press = rig.driver.press()
    try await rig.hear(1...3)
    try await Self.waitUntil { rig.time.sleepers.contains { $0.until == pressed + TalkAccess.pullLook } }
    #expect(rig.driver.microphoneOpen && rig.driver.checking && rig.driver.unsent.count == 3)
    #expect(try rig.stored().mark == nil && rig.subscription.reads == 0 && rig.service.requests.isEmpty)

    rig.room.pulled = true
    try await rig.moveOn(TalkAccess.pullLook)
    await press?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    #expect(!rig.driver.checking && rig.subscription.reads == 1 && rig.room.takesBegun == 1)
    #expect(try rig.stored().mark != nil)

    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    #expect(Self.firstSamples(socket) == [1, 2, 3] && rig.driver.unsent.isEmpty && rig.driver.phase == .listening)
    Self.leavesWhole(rig)
  }

  // A quick open whose check still waits for the pull when BRIDGE_WAIT runs out ends refused before its take, no door
  // having opened, and drops what it kept: offline, as a press no pull reached in time is (§5.1 step 1).
  @Test func aQuickOpenWhoseCheckStillWaitsForThePullAtItsWaitIsOffline() async throws {
    let rig = try quickRig()
    rig.room.pulled = false
    let pressed = rig.now
    let press = rig.driver.press()
    try await rig.hear(1...3)
    try await Self.waitUntil { rig.time.sleepers.contains { $0.until == pressed + TalkAccess.pullLook } }

    try await rig.move(to: pressed + Take.bridgeWait)
    await press?.value

    #expect(rig.driver.phase == .ended && rig.driver.refusal == .offline && !rig.driver.checking && rig.microphone.closed == 1)
    #expect(try rig.stored().mark == nil && rig.subscription.reads == 0 && rig.service.requests.isEmpty && rig.room.takesBegun == 0)
    #expect(rig.telemetry.all == [Self.ended("refused", open: "quick"), Self.refused("offline", phase: "before", open: "quick")])
    Self.leavesWhole(rig)
  }

  // MARK: - A save that does not commit

  // The other hand's words survive and the refusal is told; the store's word on the Undo's write leaves the ended take
  // showing the page as the store holds it, and its offer spent, the page being no longer the one it guards on.
  @Test func anUndoThePageChangedUnderIsReportedAndKeepsTheOtherHandsWords() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    #expect(rig.driver.offersUndo)
    let typed = "Up early.\n\nWalked to the river.\nAnd typed after."
    let other = ActionRunner(replica: rig.engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let day = rig.today
    rig.replica.hand.withLock { $0 = { _ = try? other.run(SaveWords(day: day, body: typed)) } }
    try await rig.fed(2) { rig.driver.undo() }
    Self.same(Self.page(try rig.page()), "spoken:" + typed, "the other hand's page, whole")
    #expect(try rig.stored().mark == nil && !rig.driver.offersUndo && rig.driver.undone == false)
    Self.same(Self.shown(rig.driver.page), typed + "|[]", "the page the take shows, the store's")
    #expect(rig.driver.page?.passage == nil)
    #expect(rig.telemetry.all == [Self.started(), Self.ended("person", turns: 1, commits: 1),
                                  .event("journal_save_refused", ["reason": "page_changed"]), .event("journal_talk_undone", ["outcome": "page_changed"])])
    Self.leavesWhole(rig)
  }

  // A turn whose save failed is shown unsettled, as the store lacks it, after the store's word on it; the next save
  // writes the whole passage.
  @Test func aSaveThatFailsIsReportedAndTheNextSaveWritesTheWholePage() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    rig.engine.failNextCommit()
    try await rig.fed(2) { socket.say(try Contract.turn(1, "Walked to the river.")) }
    Self.same(Self.page(try rig.page()), "typed:Up early.\n", "the page the failed save left")
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[\"11-31\"]", "the turn shown unsettled")
    #expect(rig.driver.page?.passage == 11..<31)
    #expect(rig.telemetry.all == [Self.started(), .failure("journal-talk-save", kind: "unexpected", ["room": "journal"])])
    try await rig.say(socket, try Contract.turn(2, "Cold water."))
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river. Cold water.", "the next save, whole")
    Self.leavesWhole(rig)
  }

  // A save and the read of the store's word after it both failing, on a running take: the store's word is stepped over
  // the page as the step's own read found it, so the turn is shown unsettled until the next save writes the whole passage.
  @Test func aRunningTakesSaveAndTheReadAfterItBothFailing() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    rig.engine.failNextCommit()
    let replica = rig.replica
    rig.replica.hand.withLock { $0 = { replica.failing.withLock { $0 = 1 } } }
    try await rig.fed(2) { socket.say(try Contract.turn(1, "Walked to the river.")) }
    #expect(try rig.stored().text == "Up early.\n")
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[\"11-31\"]", "the turn shown unsettled")
    try await rig.say(socket, try Contract.turn(2, "Cold water."))
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river. Cold water.")
  }

  // The same on an ending take's last save: the ended take shows the page as stored, and its Undo, offered of that page,
  // writes.
  @Test func anEndingTakesLastSaveAndTheReadAfterItBothFailing() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    rig.engine.failNextCommit()
    let replica = rig.replica
    rig.replica.hand.withLock { $0 = { replica.failing.withLock { $0 = 1 } } }
    try await rig.fed(2) { socket.say(try Contract.last("completed", "Walked to the river. Cold water.")) }
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river." && rig.driver.phase == .ended && rig.driver.offersUndo)
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[]", "the page as stored")
    try await rig.fed { rig.driver.undo() }
    #expect(try rig.stored().text == "Up early.\n" && rig.driver.undone == true)
  }

  // The same on an Undo: the ended take shows the page the store kept, and the Undo is offered again.
  @Test func anUndoAndTheReadAfterItBothFailing() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    rig.engine.failNextCommit()
    let replica = rig.replica
    rig.replica.hand.withLock { $0 = { replica.failing.withLock { $0 = 1 } } }
    try await rig.fed(2) { rig.driver.undo() }
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river." && rig.driver.offersUndo && rig.driver.undone == false)
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[]", "the page the store kept")
  }

  // The same on a press's mark and a bridge's mark: nothing a person sees differs, and the next save writes the mark.
  @Test func aMarkSaveAndTheReadAfterItBothFailingShowNothingAmiss() async throws {
    let rig = try rig()
    rig.engine.failNextCommit()
    let replica = rig.replica
    rig.replica.hand.withLock { $0 = { replica.failing.withLock { $0 = 1 } } }
    await rig.driver.press()?.value
    #expect(try rig.stored().mark == nil && rig.driver.phase == .connecting)
    Self.same(Self.shown(rig.driver.page), "Up early.\n|[]", "the page while connecting")
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    rig.engine.failNextCommit()
    rig.replica.hand.withLock { $0 = { replica.failing.withLock { $0 = 1 } } }
    try await rig.fed(2) { socket.hangUp() }
    #expect(rig.driver.phase == .bridging)
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[]", "the page while bridging")
    let bridge = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    try await rig.say(bridge, try Contract.turn(1, "Tea first."))
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river. Tea first.")
    #expect(try rig.stored().mark?.sessions.map(\.callId) == ["AAAAAAAAAAAAAAAAAAAAAA", "BBBBBBBBBBBBBBBBBBBBBB"])
  }

  // MARK: - Leaving the foreground

  @Test func noAudioReachesTheDoorOnceTheAppLeavesAndTheLeaseHoldsUntilTheLastWords() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.background() }
    let sent = Array(repeating: "audio 4800", count: 29) + [#"{"type":"commit"}"#, #"{"type":"end"}"#]
    #expect(Self.received(socket) == sent && rig.microphone.closed == 1 && rig.driver.capture.take == nil && rig.foreground.left == nil)
    #expect(rig.lent.begun == ["journal-talk"] && rig.lent.ended == [])
    for _ in 0..<5 { rig.microphone.hear?(Self.frame(1_000_000)) }
    for _ in 0..<50 { await Task.yield() }
    #expect(Self.received(socket) == sent && rig.driver.unsent.isEmpty)
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    try await Self.waitUntil { rig.lent.ended == [1] }
    #expect(rig.driver.phase == .ended && Self.received(socket) == sent)
    #expect(Self.told(rig.driver.ended?.end) == "background code:none heard:true turns:1 commits:1 bridges:0")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the words saved after leaving")
  }

  // INV-3 whichever of the capture and the app hears first that the app has left: the frames the capture still holds, a
  // whole queue of 20 as when the main thread stalls the upload behind the microphone, are never sent, and the take's
  // background time is asked for before `end` is sent. The second to hear it changes nothing.
  @Test(arguments: ["capture", "app"])
  func framesStillHeldWhenTheAppLeavesAreNeverSent(_ first: String) async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    let before = Array(repeating: "audio 4800", count: 29) + [#"{"type":"commit"}"#]
    var sentAtGrant: [String]?
    rig.lent.asked = { sentAtGrant = Self.received(socket) }

    for value in Int16(1)...20 { rig.microphone.hear?(Self.marked(value)) }
    #expect(Self.received(socket) == before)

    if first == "capture" { rig.foreground.left?() } else { rig.driver.background() }
    for _ in 0..<50 { await Task.yield() }
    if first == "capture" { rig.driver.background() } else { rig.foreground.left?() }
    for _ in 0..<50 { await Task.yield() }
    #expect(sentAtGrant == before && rig.lent.begun == ["journal-talk"])
    #expect(Self.received(socket) == before + [#"{"type":"end"}"#])
    #expect(rig.driver.phase == .ending && rig.microphone.closed == 1 && rig.driver.capture.take == nil && rig.foreground.left == nil)

    try await rig.say(socket, try Contract.last("completed", ""))
    try await Self.waitUntil { rig.lent.ended == [1] }
    #expect(Self.received(socket) == before + [#"{"type":"end"}"#])
    #expect(Self.told(rig.driver.ended?.end) == "background code:none heard:true turns:0 commits:1 bridges:0")
  }

  @Test func aBridgeLeftInTheBackgroundDropsWhatItKeptAndSendsNothing() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { socket.hangUp() }
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    try await rig.hear(1...5)
    #expect(rig.driver.unsent.count == 5)
    try await rig.fed { rig.driver.background() }
    #expect(rig.driver.phase == .ended && rig.driver.unsent.isEmpty && rig.room.awake == [true, false])
    try await Self.waitUntil { rig.lent.ended == [1] }
    #expect(rig.lent.begun == ["journal-talk"])
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 0 }
    let late = rig.service.open("BBBBBBBBBBBBBBBBBBBBBB")
    late.say(try Contract.started("BBBBBBBBBBBBBBBBBBBBBB"))
    for _ in 0..<50 { await Task.yield() }
    #expect(late.sent.isEmpty && late.reads == 0 && Self.received(socket).count == 30)
    #expect(Self.told(rig.driver.ended?.end) == "background code:none heard:false turns:1 commits:1 bridges:1")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 9, page: "Up early.\n\nWalked to the river.",
                                                    sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 20, pressed), ("BBBBBBBBBBBBBBBBBBBBBB", 0, pressed)]),
              "both sessions kept for the recovery")
  }

  @Test func theLeaseEndsWithTheEndWaitWhenNoLastWordsCome() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let pressed = rig.now
    _ = try await rig.listening()
    try await rig.fed { rig.driver.background() }
    #expect(rig.lent.begun == ["journal-talk"] && rig.lent.ended == [])
    try await rig.move(to: pressed + 15_000)
    try await Self.waitUntil { rig.lent.ended == [1] }
    #expect(rig.driver.phase == .ended)
    #expect(Self.told(rig.driver.ended?.end) == "background code:none heard:false turns:0 commits:1 bridges:0")
  }

  // MARK: - The take's day

  // A zone that moves on during a listening take brings its day's end nearer: the time change steps it by the new
  // offset, the last minute is counted to the new end, and the take ends `dayEnd` there with its words saved on its day.
  @Test func aZoneThatMovesOnBringsTheDaysEndNearer() async throws {
    let rig = try rig(at: 1_790_898_600_000, recoversEndedTakes: false)
    await rig.driver.press()?.value
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    try await rig.say(socket, try Contract.text(1, "Late walk"))
    #expect(rig.driver.mustEndBy == 1_790_899_180_000)
    try await rig.moveOn(60_000)
    rig.zone.offset.withLock { $0 = 420 }
    try await rig.fed { rig.driver.timeChanged() }
    #expect(rig.driver.phase == .listening && rig.driver.mustEndBy == 1_790_898_760_000 && rig.driver.timer?.at == 1_790_898_760_000)
    try await rig.move(to: 1_790_898_760_000)
    #expect(rig.driver.phase == .ending && rig.driver.mustEndBy == 1_790_898_760_000)
    try await rig.move(to: 1_790_898_775_000)
    #expect(rig.driver.phase == .ended && Self.told(rig.driver.ended?.end) == "dayEnd code:none heard:false turns:1 commits:0 bridges:0")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nLate walk", "the words, on the take's day")
    #expect(!rig.telemetry.all.contains { if case .failure = $0 { true } else { false } })
  }

  // A zone that leaves the take's day, while it listens and while it ends: the time change ends it there, the door closes
  // and the screen sleeps; its page is not written, so nothing is refused, its mark is cleared and its end told once.
  @Test(arguments: ["listening", "ending"])
  func aZoneThatLeavesTheTakesDayEndsItThereWithNoPageWritten(_ phase: String) async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.say(socket, try Contract.text(2, "Cold"))
    if phase == "ending" { try await rig.fed { rig.driver.end() } }
    rig.zone.offset.withLock { $0 = 46_800 }
    try await rig.fed { rig.driver.timeChanged() }
    #expect(rig.driver.phase == .ended && rig.driver.ended?.end.cause == (phase == "ending" ? .person : .dayEnd))
    #expect(socket.closed && rig.room.awake == [true, false] && rig.driver.doors.isEmpty && rig.driver.timer == nil && rig.driver.mustEndBy == nil)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the take's day as last saved")
    Self.same(Self.shown(rig.driver.page), "|[]", "the page as the store holds it now, the new day's")
    #expect(try rig.stored().mark == nil && !rig.driver.offersUndo)
    let fed = rig.fed
    rig.driver.timeChanged()
    #expect(rig.fed == fed)
    #expect(rig.telemetry.all.filter { if case .event("journal_talk_ended", _) = $0 { true } else { false } }.count == 1)
    #expect(!rig.telemetry.all.contains { if case .failure = $0 { true } else { false } })
  }

  // An Undo offered, then a change into the next day, by the zone or by the clock passing midnight: the time change
  // withdraws the offer, and a tap writes nothing.
  @Test(arguments: ["zone", "midnight"])
  func anUndoOfferedIsWithdrawnByATimeChangeIntoTheNextDay(_ change: String) async throws {
    let rig = try rig(at: change == "zone" ? 1_790_856_000_000 : 1_790_899_135_000)
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    #expect(rig.driver.offersUndo)
    if change == "zone" { rig.zone.offset.withLock { $0 = 46_800 } } else { rig.time.move(to: 1_790_899_201_000) }
    try await rig.fed { rig.driver.timeChanged() }
    #expect(!rig.driver.offersUndo)
    let fed = rig.fed
    rig.driver.undo()
    #expect(rig.driver.undone == nil && rig.fed == fed)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the take's words, kept")
  }

  // The end wait's last instant is DAY_MARGIN before midnight: a wake four seconds late still saves inside the store's
  // day, which the journal's own day check takes; one past the margin writes no page and clears the mark.
  @Test(arguments: [(Int64(4_000), true), (5_000, false)])
  func aWakeLateAtTheEndWaitsLastInstant(_ late: Int64, _ saves: Bool) async throws {
    let rig = try rig(at: 1_790_899_135_000, recoversEndedTakes: false)
    await rig.driver.press()?.value
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    try await rig.say(socket, try Contract.text(1, "Late walk"))
    try await rig.move(to: 1_790_899_180_000)
    #expect(rig.driver.phase == .ending && rig.driver.timer?.at == 1_790_899_195_000)
    try await rig.move(to: 1_790_899_195_000 + late)
    #expect(rig.driver.phase == .ended && Self.told(rig.driver.ended?.end) == "dayEnd code:none heard:false turns:1 commits:0 bridges:0")
    Self.same(Self.page(try rig.page()), saves ? "spoken:Up early.\n\nLate walk" : "typed:Up early.\n", "the page of the take's day")
    #expect((try rig.stored().mark != nil) == saves)
    #expect(!rig.telemetry.all.contains { if case .failure = $0 { true } else { false } })
  }

  // MARK: - A change of account

  // The take's end is told as the seat's: the logic has not ended it, so its own code and counts are not known.
  @Test func aChangeOfAccountSavesTheTakesEndAndForgetsItAtOnce() async throws {
    let rig = try rig()
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.say(socket, try Contract.text(2, "Cold"))
    let fed = rig.fed
    rig.driver.seatWillChange()
    #expect(rig.driver.phase == nil && rig.driver.page == nil && rig.driver.ended == nil && !rig.driver.offersUndo && rig.driver.listeningSince == nil)
    #expect(rig.driver.mustEndBy == nil && rig.driver.timer == nil && rig.driver.doors.isEmpty && rig.driver.unsent.isEmpty && rig.driver.capture.take == nil)
    #expect(socket.closed && rig.room.awake == [true, false] && rig.microphone.closed == 1 && rig.fed == fed + 1)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the page as last saved")
    Self.same(try rig.stored().mark?.json, rig.mark(before: 9, page: "Up early.\n\nWalked to the river.",
                                                    sessions: [("AAAAAAAAAAAAAAAAAAAAAA", 20, pressed)]), "the mark left to that account")
    socket.say(try Contract.turn(2, "Cold water."))
    for _ in 0..<50 { await Task.yield() }
    #expect(rig.fed == fed + 1)
    #expect(rig.telemetry.all == [Self.started(),
                                  .event("journal_talk_ended", ["pressed": "tap", "open": "slow", "cause": "seat", "bridges": "0", "reads_failed": "0",
                                                                "seconds": "0-10"])])
    Self.leavesWhole(rig)
    rig.driver.seatSettled()
    await rig.driver.press()?.value
    #expect(rig.driver.phase == .connecting && rig.room.awake == [true, false, true])
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
  }

  // A take forgotten while it still connects carries what the driver counted alone, though its end has ended it, and the
  // mark its press wrote is cleared: nothing was recorded.
  @Test func aChangeOfAccountWhileATakeConnectsTellsItAsTheSeats() async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    #expect(try rig.stored().mark != nil)
    rig.driver.seatWillChange()
    #expect(try rig.stored().mark == nil && rig.driver.phase == nil && rig.driver.doors.isEmpty)
    #expect(rig.telemetry.all == [.event("journal_talk_ended", ["pressed": "tap", "open": "slow", "cause": "seat", "bridges": "0", "reads_failed": "0"])])
    Self.leavesWhole(rig)
  }

  // MARK: - The screen awake

  @Test func theScreenStaysAwakeFromThePressThatOpensATakeUntilItHasEndedAndNeverAfter() async throws {
    let late = try rig(at: 1_790_899_190_000)
    await late.driver.press()?.value
    #expect(late.driver.phase == .ended && late.room.awake == [] && late.driver.refusal == nil)
    #expect(Self.told(late.driver.ended?.end) == "dayEnd code:none heard:false turns:0 commits:0 bridges:0")
    #expect(late.telemetry.all == [Self.ended("dayEnd", seconds: nil)])
    let rig = try rig()
    await rig.driver.press()?.value
    #expect(rig.room.awake == [true])
    try await rig.fed { rig.service.open("AAAAAAAAAAAAAAAAAAAAAA").say(try Contract.firstFailure("busy")) }
    #expect(rig.room.awake == [true, false])
    await rig.driver.press()?.value
    let socket = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    #expect(rig.room.awake == [true, false, true])
    try await rig.fed { rig.driver.end() }
    #expect(rig.room.awake == [true, false, true])
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(rig.room.awake == [true, false, true, false])
  }

  // MARK: - What a take tells

  @Test func nothingTheDriverDescribesHoldsAWordACallIdOrTheAccount() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { socket.hangUp() }
    try await rig.hear(1...3)
    var dumped = ""
    dump(rig.driver, to: &dumped)
    let descriptions = [String(describing: rig.driver), String(reflecting: rig.driver), dumped]
    let leaks = descriptions.filter { $0.contains("Walked") || $0.contains("AAAAAAAAAA") || $0.contains("BBBBBBBBBB") || $0.contains("acct-1") }
    #expect(leaks.isEmpty)
    #expect(String(describing: rig.driver) == "TalkDriver(bridging,doors:1,held:3)")
    var held = "", doors = ""
    dump(rig.driver.unsent, to: &held)
    dump(rig.driver.doors, to: &doors)
    #expect(String(describing: rig.driver.unsent) == "HeldFrames(3)" && String(describing: rig.driver.doors) == "HeldSessions(1)")
    #expect(!held.contains("bytes") && !held.contains("number") && !doors.contains("BBBBBBBBBB"))
  }

  // The names, labels and counts a take sends, each as the app's privacy filter lets it leave: how each was pressed and
  // opened, each wait, a quick open refused before its take and a press let go while it was checked among them.
  @Test func whatATakeTellsLeavesThePrivacyFilterWhole() throws {
    let ended = Self.ended("bridge", code: "concurrency_exhausted", turns: 2, commits: 3, bridges: ["closed", "ping", "provider_failed"], seconds: "301-600")
    let entries: [TelemetryLog.Entry] = [
      Self.started(), ended, .event("journal_talk_undone", ["outcome": "removed"]), Self.refused("allowanceUsed", code: "subject_exhausted"),
      .event("api_request_failed", ["operation": "ai-live", "route": "/v1/calls", "method": "GET", "status": "429", "failure_kind": "http"]),
      Self.live("wire"), Self.live("transport"), Self.live("code"), Self.live("refusal"),
      .failure("journal-talk-save", kind: "refusal", ["room": "journal", "reason": "too_large"]), .event("journal_save_refused", ["reason": "page_changed"]),
      .failure("journal-talk-save", kind: "unexpected", ["room": "journal"]), .failure("journal-talk-read", kind: "unexpected", ["room": "journal"]),
      .failure("journal-talk-send", kind: "overflow", ["room": "journal"]), .failure("journal-talk-send", kind: "malformed", ["room": "journal"]),
      .failure("journal-talk-recover", kind: "refusal", ["room": "journal", "code": "call_unknown"]),
      Self.ended("seat", readsFailed: 3), Self.refused("offline", code: "offline"),
    ] + TakeEnd.Cause.allCases.map { Self.ended($0.rawValue) } + TalkDriver.lengths.map { Self.ended("person", seconds: $0.label) }
      + TalkDriver.bridgeCauses.sorted().map { Self.ended("bridge", bridges: [$0, $0, $0]) }
      + TalkDriver.waits.flatMap { [Self.started("slow", wait: $0.label), Self.started("quick", wait: $0.label)] }
      + TalkPress.allCases.map { Self.ended("person", pressed: $0.rawValue, open: "quick") }
      + [Self.ended("capture", seconds: nil, open: "quick"), Self.refused("busy", phase: "before", open: "quick"),
         .event("journal_talk_cancelled", ["step": "checking"])]
    #expect(Self.filtered(entries) == Self.whole(entries))
    #expect(TelemetryPrivacy.properties(["open": "instant", "wait": "0-1", "pressed": "swipe", "step": "private-marker"]) == [:])
    #expect(TelemetryPrivacy.properties(["cause": "bridge", "code": "concurrency_exhausted", "turns": "2", "commits": "3", "bridges": "3",
                                         "bridge_1": "closed", "bridge_2": "ping", "bridge_3": "provider_failed", "seconds": "301-600"])
              == ["cause": .label("bridge"), "code": .label("concurrency_exhausted"), "turns": .number(2), "commits": .number(3),
                  "bridges": .number(3), "bridge_1": .label("closed"), "bridge_2": .label("ping"), "bridge_3": .label("provider_failed"),
                  "seconds": .label("301-600")])
    #expect(TelemetryPrivacy.properties(["cause": "forgotten", "bridge_1": "wire", "seconds": "601+", "code": "offline"]) == ["code": .label("offline")])
  }

  // MARK: - What this pass holds: letting go, failed reads, presses, the doors' drops, the clock, what a screen draws

  // R-11: a driver let go while its take runs lets the screen sleep, gives back its background time and closes its door.
  @Test func aDriverLetGoMidTakeLetsTheScreenSleepAndGivesBackItsTime() async throws {
    let rig = try rig()
    let room = PlayedRoom()
    var minted = ["EEEEEEEEEEEEEEEEEEEEEE"][...]
    var driver: TalkDriver? = try TalkDriver(
      runner: rig.runner, access: rig.driver.access,
      capture: MicrophoneCapture(microphone: rig.microphone, foreground: rig.foreground, telemetry: rig.driver.access.telemetry,
                                 sleep: PlayedTicks().sleep),
      room: room, backgroundTime: BackgroundActivity(time: rig.lent), keepAwake: { room.awake.append($0) }, clock: rig.time,
      mint: { minted.popFirst() ?? String(repeating: "Y", count: 22) })
    weak let watched = driver
    await driver?.press()?.value
    let socket = rig.service.open("EEEEEEEEEEEEEEEEEEEEEE")
    socket.say(try Contract.started("EEEEEEEEEEEEEEEEEEEEEE"))
    try await Self.waitUntil { driver?.phase == .listening }
    driver?.background()
    #expect(rig.lent.begun == ["journal-talk"] && room.awake == [true])
    driver = nil
    try await Self.waitUntil { watched == nil && rig.lent.ended == [1] }
    #expect(socket.closed && rig.microphone.closed == 1 && room.awake == [true, false])
  }

  // A read of the store that fails during a take steps the input over the page as last held, so End, the app leaving and
  // a lost connection are each heard; the take's first failed read is reported, and its end counts them all.
  @Test(arguments: ["end", "background", "lost"])
  func aReadThatFailsMidTakeStepsOverThePageLastHeld(_ input: String) async throws {
    let rig = try rig(recoversEndedTakes: false)
    let socket = try await rig.listening()
    rig.replica.failing.withLock { $0 = 2 }
    switch input {
    case "end": try await rig.fed { rig.driver.end() }
    case "background": try await rig.fed { rig.driver.background() }
    default: try await rig.fed { socket.hangUp() }
    }
    let read = TelemetryLog.Entry.failure("journal-talk-read", kind: "unexpected", ["room": "journal"])
    guard input != "lost" else {
      try await rig.hear(1...1)
      #expect(rig.driver.phase == .bridging && rig.driver.unsent.count == 1)
      try await rig.fed { rig.driver.end() }
      try await rig.moveOn(10_000)
      #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:false turns:0 commits:1 bridges:1")
      #expect(try rig.stored().mark != nil)
      #expect(rig.telemetry.all == [Self.started(), read, Self.ended("person", commits: 1, bridges: ["closed"], readsFailed: 2)])
      return
    }
    #expect(rig.driver.phase == .ending && Self.received(socket).count == 31 && Self.received(socket).last == #"{"type":"end"}"#)
    for _ in 0..<3 { rig.microphone.hear?(Self.frame(1_000_000)) }
    for _ in 0..<50 { await Task.yield() }
    #expect(Self.received(socket).count == 31)
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(try rig.stored().mark == nil && rig.driver.phase == .ended)
    #expect(rig.lent.begun == (input == "background" ? ["journal-talk"] : []))
    let cause = input == "end" ? "person" : "background"
    #expect(Self.told(rig.driver.ended?.end) == "\(cause) code:none heard:true turns:0 commits:1 bridges:0")
    #expect(rig.telemetry.all == [Self.started(), read, Self.ended(cause, commits: 1, readsFailed: 2)])
    Self.leavesWhole(rig)
  }

  // A press and an Undo read the page: a press whose read fails opens nothing and is busy, an Undo whose read fails
  // writes nothing and stays offered, and each is reported.
  @Test func aPressOrAnUndoWhoseReadFailsDoesNothing() async throws {
    let rig = try rig()
    rig.replica.failing.withLock { $0 = 1 }
    await rig.driver.press()?.value
    for _ in 0..<50 { await Task.yield() }
    let read = TelemetryLog.Entry.failure("journal-talk-read", kind: "unexpected", ["room": "journal"])
    #expect(try rig.stored().mark == nil && rig.driver.phase == nil && rig.room.awake == [] && rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
    #expect(rig.driver.refusal == .busy && !rig.driver.checking && rig.telemetry.all == [read, Self.refused("busy", phase: "before")])
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    rig.replica.failing.withLock { $0 = 1 }
    try await rig.fed { rig.driver.undo() }
    #expect(rig.driver.offersUndo && rig.driver.undone == false)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the page an Undo that could not read left")
    try await rig.fed { rig.driver.undo() }
    #expect(!rig.driver.offersUndo && rig.driver.undone == true)
    Self.same(Self.page(try rig.page()), "typed:Up early.\n", "the page the Undo after it restored")
    #expect(rig.telemetry.all == [read, Self.refused("busy", phase: "before"), Self.started("quick"),
                                  Self.ended("person", turns: 1, commits: 1, open: "quick"), read, .event("journal_talk_undone", ["outcome": "not_saved"]),
                                  .event("journal_talk_undone", ["outcome": "removed"])])
  }

  // A press whose read fails leaves what was told of the take before it: that take's end is not told again, and it still
  // reads as one that opened its microphone.
  @Test func aPressWhoseReadFailsLeavesTheLastTakeAsTold() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    rig.replica.failing.withLock { $0 = 1 }
    await rig.driver.press()?.value
    try await rig.fed { rig.driver.undo() }
    #expect(rig.driver.ended?.started == true && rig.driver.undone == true && rig.driver.refusal == .busy)
    #expect(rig.telemetry.all == [Self.started(), Self.ended("person", turns: 1, commits: 1),
                                  .failure("journal-talk-read", kind: "unexpected", ["room": "journal"]), Self.refused("busy", phase: "before"),
                                  .event("journal_talk_undone", ["outcome": "removed"])])
  }

  // The app leaving while a press's check runs lets that press go: no take opens once the app has left.
  @Test func theAppLeavingDuringAPressCheckOpensNothing() async throws {
    let rig = try rig()
    rig.subscription.holding = true
    let press = rig.driver.press()
    try await Self.waitUntil { rig.driver.checking && rig.subscription.reads == 1 }
    rig.foreground.isActive = false
    rig.driver.background()
    rig.subscription.letGo()
    await press?.value
    for _ in 0..<50 { await Task.yield() }
    #expect(try rig.stored().mark == nil && rig.driver.phase == nil && !rig.driver.checking && rig.room.awake == [] && rig.lent.begun == [])
    #expect(rig.service.paths.filter { $0.hasSuffix("/transcription?label=talk") }.isEmpty && rig.driver.refusal == nil)
  }

  // Leaving during a press's check and coming back, then pressing again while that check still runs: the press made in
  // the foreground runs a check of its own and opens the take.
  @Test func aPressAfterComingBackDuringADroppedCheckOpensATake() async throws {
    let rig = try rig()
    rig.subscription.holding = true
    let first = rig.driver.press()
    try await Self.waitUntil { rig.driver.checking && rig.subscription.reads == 1 }
    rig.driver.background()
    #expect(!rig.driver.checking)
    let second = rig.driver.press()
    try await Self.waitUntil { rig.subscription.reads == 2 }
    rig.subscription.letGo()
    await first?.value
    await second?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    #expect(rig.driver.phase == .connecting && !rig.driver.checking && rig.room.handOvers == 2 && rig.room.awake == [true])
    #expect(rig.service.paths.filter { $0.hasSuffix("/transcription?label=talk") }.count == 1)
  }

  // A driver let go while its press's check runs: the check holds no driver, so it goes at once, the check is left, and
  // when its reads answer no door is asked for and the screen was never kept awake.
  @Test func aDriverLetGoDuringACheckOpensNoDoorAndLeavesNothing() async throws {
    let rig = try rig()
    rig.subscription.holding = true
    let room = PlayedRoom()
    var driver: TalkDriver? = try TalkDriver(
      runner: rig.runner, access: rig.driver.access,
      capture: MicrophoneCapture(microphone: rig.microphone, foreground: rig.foreground, telemetry: rig.driver.access.telemetry,
                                 sleep: PlayedTicks().sleep),
      room: room, backgroundTime: BackgroundActivity(time: rig.lent), keepAwake: { room.awake.append($0) }, clock: rig.time,
      mint: { "EEEEEEEEEEEEEEEEEEEEEE" })
    weak let watched = driver
    let press = driver?.press()
    try await Self.waitUntil { rig.subscription.reads == 1 }
    driver = nil
    try await Self.waitUntil { watched == nil && rig.driver.access.running == nil }
    rig.subscription.letGo()
    await press?.value
    for _ in 0..<100 { await Task.yield() }
    #expect(rig.service.paths.filter { $0.hasSuffix("/transcription?label=talk") }.isEmpty && room.awake == [] && rig.fed == 0)
  }

  // A change of seat lets the press in flight go, and the next account's press runs a check of its own and opens its take.
  @Test func aPressAfterASeatChangeDuringACheckRunsItsOwnCheck() async throws {
    let rig = try rig()
    rig.subscription.holding = true
    let first = rig.driver.press()
    try await Self.waitUntil { rig.driver.checking && rig.subscription.reads == 1 }
    rig.driver.seatWillChange()
    #expect(!rig.driver.checking)
    rig.driver.seatSettled()
    let second = rig.driver.press()
    try await Self.waitUntil { rig.subscription.reads == 2 }
    rig.subscription.letGo()
    await first?.value
    await second?.value
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    #expect(rig.driver.phase == .connecting && rig.room.handOvers == 2 && rig.room.awake == [true])
  }

  // A press whose check passed while its session went before the take could open is signed out: said, and told.
  @Test func aPressWhoseSessionIsGoneOnceItsCheckPassedIsSignedOut() async throws {
    let rig = try rig()
    rig.room.signedInFor = 3
    await rig.driver.press()?.value
    #expect(try rig.stored().mark == nil && rig.driver.refusal == .signedOut && rig.driver.phase == nil && rig.room.awake == [] && rig.fed == 0)
    #expect(rig.room.sessionReads == 4 && rig.room.takesBegun == 0 && rig.telemetry.all == [Self.refused("signedOut", phase: "before")])
    Self.leavesWhole(rig)
  }

  // §5.5 step 4: a bridge's new door that opened and was lost before its first message bridges again under the same wait.
  @Test(arguments: ["offline", "transport", "closed"])
  func aBridgesDoorThatOpensAndIsLostBeforeItsFirstMessageBridgesAgain(_ loss: String) async throws {
    let rig = try rig(recoversEndedTakes: false)
    let socket = try await rig.listening()
    try await rig.fed { socket.hangUp() }
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    try await rig.fed {
      let opened = rig.service.open("BBBBBBBBBBBBBBBBBBBBBB")
      switch loss {
      case "offline": opened.fail(.offline)
      case "transport": opened.fail(.transport)
      default: opened.hangUp()
      }
    }
    #expect(rig.driver.phase == .bridging)
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "CCCCCCCCCCCCCCCCCCCCCC") == 1 }
    let bridge = try await rig.started("CCCCCCCCCCCCCCCCCCCCCC")
    #expect(rig.driver.phase == .listening)
    try await rig.fed { rig.driver.end() }
    try await rig.say(bridge, try Contract.last("completed", ""))
    #expect(Self.told(rig.driver.ended?.end) == "person code:none heard:true turns:0 commits:1 bridges:2")
    #expect(try rig.stored().mark != nil)
    let reported: [TelemetryLog.Entry] = loss == "transport" ? [Self.live("transport")] : []
    #expect(rig.telemetry.all == [Self.started()] + reported + [Self.ended("person", commits: 1, bridges: ["closed", loss])])
  }

  // A take runs on its own clock, the store's at its press run on by the monotonic one: a store clock stepped back five
  // minutes still ends it at TAKE_MAX, and `now()` reads the take's clock while it runs and the store's once it has ended.
  @Test func aClockSteppedBackStillEndsTheTakeAtItsLimit() async throws {
    let rig = try rig()
    let pressed = rig.now
    let socket = try await rig.listening()
    rig.engine.clock.jump(ms: -300_000)
    let store = try rig.runner.moment().now.ms
    #expect(rig.driver.now() == pressed && store == pressed - 300_000)
    for _ in 0..<60 { try await rig.moveOn(10_000) }
    #expect(rig.driver.phase == .ending && rig.driver.now() == pressed + 600_000 && rig.driver.timer?.at == pressed + 615_000)
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(Self.told(rig.driver.ended?.end) == "limit code:none heard:true turns:0 commits:1 bridges:0")
    #expect(rig.driver.now() == pressed + 300_000)
  }

  // The store's clock stepped on, then back, mid-take: the take's clock moves on with it at the next read, shortening the
  // take by the step, and never back; the timer is armed again for the instant the take's clock now reads its limit at,
  // though the limit itself did not move.
  @Test func aWallClockSteppedEitherWayLeavesTheTakeOnItsOwnClock() async throws {
    let rig = try rig()
    let pressed = rig.now
    let socket = try await rig.listening()
    #expect(rig.driver.listeningSince == pressed && rig.driver.mustEndBy == pressed + 600_000 && rig.driver.now() == pressed)
    rig.engine.clock.jump(ms: 300_000)
    try await rig.moveOn(100_000)
    #expect(rig.driver.now() - pressed == 100_000)
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    #expect(rig.driver.now() - pressed == 400_000 && rig.driver.timer?.at == pressed + 600_000 && rig.driver.timer?.deadline == pressed + 300_000)
    rig.engine.clock.jump(ms: -600_000)
    try await rig.moveOn(100_000)
    #expect(rig.driver.now() - pressed == 500_000 && rig.driver.phase == .listening && rig.driver.mustEndBy == pressed + 600_000)
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river." && rig.stored().mark?.sessions.first?.heardAt == pressed + 400_000)
    try await rig.move(to: pressed + 299_999)
    #expect(rig.driver.phase == .listening && rig.driver.now() == pressed + 599_999)
    try await rig.move(to: pressed + 300_000)
    #expect(rig.driver.phase == .ending && Self.told(rig.driver.ended?.end) == nil)
  }

  // The store's clock stepping past midnight during the end wait: the last message, read after it, is a step outside the
  // take's day, which writes no page, so its last words are lost and nothing is refused; the mark is cleared, the end is
  // told once, and the take shows the page the device holds for the new day.
  @Test func aStoreClockSteppingPastMidnightDuringTheEndWaitEndsTheTakeWithNoWrite() async throws {
    let midnight: Int64 = 1_790_899_200_000
    let rig = try rig(at: midnight - 60_000)
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    rig.engine.clock.jump(ms: 60_000)
    try await rig.moveOn(5_000)
    try await rig.say(socket, try Contract.last("completed", "Walked to the river. Cold water."))
    #expect(try rig.stored().mark == nil && rig.driver.phase == .ended && rig.driver.ended?.end.cause == .person && !rig.driver.offersUndo)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the take's day as last saved")
    Self.same(Self.shown(rig.driver.page), "|[]", "the new day's page, as stored")
    #expect(rig.telemetry.all.filter { if case .event("journal_talk_ended", _) = $0 { true } else { false } }.count == 1)
    #expect(!rig.telemetry.all.contains { if case .failure = $0 { true } else { false } })
  }

  // A store's clock stepped on near midnight, as by a server offset learned at a pull: the next input, a frame as a
  // listening take hears ten a second, steps the take at the store's instant, so the day's end takes it inside the store's
  // day and its last words are saved there.
  @Test func aStoreClockSteppedOnNearMidnightKeepsTheLastWords() async throws {
    let midnight: Int64 = 1_790_899_200_000
    let rig = try rig(at: midnight - 120_000)
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.moveOn(60_000)
    rig.engine.clock.jump(ms: 30_000)
    try await rig.move(to: midnight - 50_000)
    try await rig.speak([0])
    #expect(rig.driver.phase == .ending && rig.driver.now() == midnight - 20_000 && rig.driver.timer?.at == midnight - 5_000)
    try await rig.moveOn(5_000)
    try await rig.say(socket, try Contract.last("completed", "Walked to the river. Cold water."))
    #expect(rig.driver.phase == .ended && TalkDriverTests.told(rig.driver.ended?.end) == "dayEnd code:none heard:true turns:1 commits:1 bridges:0")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river. Cold water.", "the last words, on the store's day")
  }

  // A wall clock jumped past midnight mid-take: the next input steps the take at the store's instant, outside its day, so
  // it ends there, `dayEnd`, and sends nothing more; it writes no page to the day the store has left, so nothing is
  // refused.
  @Test func aWallClockJumpPastMidnightEndsTheTakeAtItsNextStep() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    rig.engine.clock.jump(ms: 13 * 3_600_000)
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    #expect(rig.driver.phase == .ended && Self.told(rig.driver.ended?.end) == "dayEnd code:none heard:false turns:0 commits:1 bridges:0")
    #expect(!rig.telemetry.all.contains { if case .failure = $0 { true } else { false } })
    #expect(socket.closed && Self.received(socket).count == 31 && Self.received(socket).last == #"{"type":"end"}"#)
    #expect(rig.room.awake == [true, false] && rig.driver.timer == nil)
  }

  // The level traces the energies the open microphone heard, through a bridge too, and none once the microphone closes.
  @Test func theLevelTracesWhatTheOpenMicrophoneHeard() async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    let socket = try await rig.started("AAAAAAAAAAAAAAAAAAAAAA")
    Self.same(rig.driver.trace.energies, [], "the level before a frame")
    try await rig.speak([0, 1_000_000])
    Self.same(rig.driver.trace.energies, [0, 1_000_000], "the level of a quiet frame and one of speech")
    try await rig.fed { socket.hangUp() }
    try await rig.speak([40_000])
    Self.same(rig.driver.trace.energies, [0, 1_000_000, 40_000], "the level of a frame kept for the bridge")
    try await rig.fed { rig.driver.end() }
    Self.same(rig.driver.trace.energies, [], "the level once the microphone closed")
  }

  // The capture's stop is published beside an end it caused, so a screen tells the microphone taken from its device gone.
  @Test(arguments: [CaptureStop.interrupted, .deviceGone, .failed(.reset)])
  func theCapturesStopIsPublishedBesideTheEndItCaused(_ stop: CaptureStop) async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.fed { rig.microphone.lost?(stop) }
    #expect(rig.driver.phase == .ending && rig.driver.stop == nil)
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(rig.driver.stop == stop && rig.driver.ended?.end.cause == (stop == .failed(.reset) ? .capture : .microphone))
  }

  // An end's code is published as its row, with the date the allowance that came with it gives; a refused take's row is
  // also its refusal, a defect where no row names its code, and a cut whose code no row names has none.
  @Test func anEndsCodeIsPublishedAsItsRow() async throws {
    let refused = try rig()
    await refused.driver.press()?.value
    try await refused.fed { refused.service.open("AAAAAAAAAAAAAAAAAAAAAA").say(try Contract.firstFailure("subject_exhausted")) }
    #expect(refused.driver.endedWhy == .allowanceUsed(returnsAt: Instant(ms: 1_801_440_000_000)) && refused.driver.refusal == refused.driver.endedWhy)
    let unknown = try rig()
    await unknown.driver.press()?.value
    var failure = try Contract.firstFailure("busy").asObject()
    failure["code"] = .string("unknown_code")
    try await unknown.fed { unknown.service.open("AAAAAAAAAAAAAAAAAAAAAA").say(.object(failure)) }
    #expect(unknown.driver.ended?.end.cause == .refused && unknown.driver.endedWhy == .defect && unknown.driver.refusal == .defect)
    let ends: [(String, TalkRefusal?)] = [("subject_exhausted", .allowanceUsed(returnsAt: nil)), ("funding_required", .notFunded), ("paused", .off),
                                         ("restarting", .off), ("accounting_unavailable", .busy), ("invalid_request", .defect), ("idle", nil),
                                         ("went_away", nil), ("session_limit", nil), ("unknown_code", nil)]
    for (code, row) in ends {
      let rig = try rig()
      let socket = try await rig.listening()
      var last = try Contract.last(code == "unknown_code" ? "idle" : code, "").asObject()
      last["code"] = .string(code)
      try await rig.say(socket, .object(last))
      #expect(rig.driver.ended?.end.code == code && rig.driver.endedWhy == row && rig.driver.refusal == nil, "\(code)")
    }
  }

  // What the last Undo that was offered did: none until one, then whether it wrote; a second tap, which finds no offer,
  // leaves it standing; and none again once a press opens another take.
  @Test func whatTheLastUndoDidIsPublished() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    #expect(rig.driver.undone == nil)
    try await rig.fed { rig.driver.undo() }
    #expect(rig.driver.undone == true)
    let fed = rig.fed
    rig.driver.undo()
    #expect(rig.driver.undone == true && rig.fed == fed && rig.telemetry.all.filter { $0 == .event("journal_talk_undone", ["outcome": "removed"]) }.count == 1)
    await rig.driver.press()?.value
    #expect(rig.driver.phase == .connecting && rig.driver.undone == nil)
  }

  // A press that is stepped forgets what the last Undo did, one whose take the full page ends at once among them, so its
  // own end speaks; a press whose read failed was not stepped and keeps it.
  @Test func aSteppedPressForgetsTheLastUndoAlsoWhenItsTakeEndsAtOnce() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", "Walked to the river."))
    _ = try rig.inspect.run(SaveWords(day: rig.today, body: String(repeating: "z", count: JournalRules.body.max - 2), retiring: []))
    try await rig.fed { rig.driver.undo() }
    #expect(rig.driver.undone == false && !rig.driver.offersUndo)
    rig.replica.failing.withLock { $0 = 1 }
    await rig.driver.press()?.value
    #expect(rig.driver.refusal == .busy && rig.driver.undone == false)
    await rig.driver.press()?.value
    #expect(rig.driver.ended?.end.cause == .pageFull && rig.driver.ended?.started == false && rig.driver.refusal == nil && rig.driver.undone == nil)
    #expect(rig.telemetry.all.filter { if case .event("journal_talk_undone", _) = $0 { true } else { false } }
              == [.event("journal_talk_undone", ["outcome": "page_changed"])])
  }

  // An end says whether its take ever opened its microphone: one ended while connecting never did.
  @Test func anEndSaysWhetherItsTakeEverOpenedItsMicrophone() async throws {
    let rig = try rig()
    await rig.driver.press()?.value
    try await rig.fed { rig.driver.end() }
    #expect(rig.driver.ended?.started == false && rig.driver.ended?.end.cause == .person)
    await rig.driver.press()?.value
    let socket = try await rig.started("BBBBBBBBBBBBBBBBBBBBBB")
    try await rig.fed { rig.driver.end() }
    try await rig.say(socket, try Contract.last("completed", ""))
    #expect(rig.driver.ended?.started == true && rig.driver.ended?.end.cause == .person)
  }

  // A lost session that had said `started` and whose result the service does not know was opened under another principal:
  // a defect, reported. A lost session that never started is answered the same and reports nothing.
  @Test func anUnknownResultOfASessionThatStartedIsReported() async throws {
    let rig = try rig()
    let socket = try await rig.listening()
    try await rig.fed { socket.hangUp() }
    try await Self.waitUntil { rig.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    try await rig.fed { rig.service.open("BBBBBBBBBBBBBBBBBBBBBB").hangUp() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 && rig.service.results.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    try await rig.fed { rig.service.results.give(try Contract.resultRefused("call_unknown"), to: "BBBBBBBBBBBBBBBBBBBBBB") }
    #expect(rig.telemetry.all == [Self.started()])
    try await rig.fed { rig.service.results.give(try Contract.resultRefused("call_unknown"), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    #expect(rig.telemetry.all == [Self.started(),
                                  .failure("journal-talk-recover", kind: "refusal", ["room": "journal", "code": "call_unknown"])])
    Self.leavesWhole(rig)
  }

  // A step's sends go before its orders: one late wake past TAKE_MAX and END_WAIT sends `end` and closes the door in one
  // step, and the door hears `end` before it is closed.
  @Test func aLateWakeThatEndsAndClosesInOneStepSendsTheEndBeforeTheDoorCloses() async throws {
    let rig = try rig(recoversEndedTakes: false)
    let pressed = rig.now
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.move(to: pressed + 615_000)
    #expect(rig.driver.phase == .ended && socket.closed && rig.microphone.closed == 1)
    #expect(Array(Self.received(socket).suffix(2)) == [#"{"type":"commit"}"#, #"{"type":"end"}"#])
    #expect(Self.told(rig.driver.ended?.end) == "limit code:none heard:false turns:1 commits:1 bridges:0")
  }

  // MARK: - A recovery

  // A store as a process that ended during a take leaves it: today's page with the session's words as they arrived, the
  // take's mark naming that session as last heard at the rig's start, and the journal's scope pulled whole where `whole`.
  func marked(day: String = "2026-10-01", whole: Bool = true) throws -> Rig {
    let start: Int64 = 1_790_856_000_000, page = "Up early.\n\nWalked to"
    let mark = TalkMark(day: day, bytesBefore: 9, pageDigest: TalkMark.digest(of: page),
                        sessions: [TalkMark.Session(callId: "AAAAAAAAAAAAAAAAAAAAAA", bytesSaved: 9, heardAt: start)])
    let rig = try rig(at: start, page: PageDocument(body: page, source: "spoken"), mark: mark,
                      callIds: ["BBBBBBBBBBBBBBBBBBBBBB", "CCCCCCCCCCCCCCCCCCCCCC", "DDDDDDDDDDDDDDDDDDDDDD"])
    rig.room.pulled = false
    if whole { rig.pull() }
    return rig
  }

  static func answer(_ rig: Rig, _ words: String) async throws {
    try await waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.fed { rig.service.results.give(.json(try Contract.last("completed", words), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA") }
  }

  // `journal_talk_recovered` as the driver tells it: how the recovery ended and what it counted.
  static func recovered(_ cause: String, sessions: Int = 1, answered: Int = 0, gone: Int = 0, written: Int = 0) -> TelemetryLog.Entry {
    .event("journal_talk_recovered", ["cause": cause, "sessions": String(sessions), "answered": String(answered), "gone": String(gone),
                                      "written": String(written)])
  }

  static func waiting(_ reason: String) -> TelemetryLog.Entry { .event("journal_talk_recovery_waiting", ["reason": reason]) }

  static func recoveredEvents(_ log: TelemetryLog) -> [TelemetryLog.Entry] {
    log.all.filter { if case .event("journal_talk_recovered", _) = $0 { true } else { false } }
  }

  // A mark standing over a scope pulled whole is recovered at the room's word: the session's result is read and its part
  // replaced in one write, the mark cleared, and nothing a take does: no door, no microphone, no screen kept awake, no
  // background time. Its end is told once, with how many sessions answered.
  @Test func aMarkStandingIsRecoveredOnceTheScopeIsWhole() async throws {
    let rig = try marked(whole: false)
    try await rig.fed { rig.driver.recover() }
    #expect(rig.driver.phase == nil && rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 && rig.telemetry.all == [Self.waiting("scope")])
    rig.pull()
    try await rig.fed { rig.driver.recover() }
    #expect(rig.driver.phase == .recovering && rig.driver.timer?.at == 1_790_856_600_000)
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the part replaced by its result")
    #expect(try rig.stored().mark == nil && rig.driver.phase == .recovered && rig.room.pagesRead == 1 && rig.driver.timer == nil)
    #expect(rig.service.paths.filter { $0.hasSuffix("/transcription?label=talk") }.isEmpty && rig.microphone.opened == 0)
    #expect(rig.room.awake == [] && rig.lent.begun == [] && !rig.driver.offersUndo)
    #expect(rig.telemetry.all == [Self.waiting("scope"), Self.recovered("recovered", answered: 1, written: 1)])
    Self.leavesWhole(rig)
    await rig.driver.press()?.value
    let recovered = rig.telemetry.all.filter { if case .event("journal_talk_recovered", _) = $0 { true } else { false } }
    #expect(rig.driver.phase == .connecting && recovered.count == 1, "a recovery's end is told once, not at every step after")
  }

  // Signed out, or a session the server refused, a recovery begins nothing and reads no result: the mark is the
  // replica's, its seat's. With no mark standing the account is not asked for at all.
  @Test(arguments: [false, true]) func signedOutARecoveryDoesNothing(_ paused: Bool) async throws {
    let rig = try marked()
    if paused { rig.room.paused = true } else { rig.room.signedInFor = 0 }
    let asked = rig.room.sessionReads
    rig.driver.recover()
    #expect(try rig.stored().mark != nil && rig.driver.phase == nil && rig.room.sessionReads == asked + 1)
    #expect(rig.telemetry.all == (paused ? [Self.waiting("session")] : []), "a paused session tells why the mark waits; signed out, nothing")
    #expect(rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 && rig.service.paths.isEmpty)
    let unmarked = try self.rig()
    unmarked.pull()
    let before = unmarked.room.sessionReads
    unmarked.driver.recover()
    #expect(unmarked.room.sessionReads == before && unmarked.driver.phase == nil)
  }

  // A mark of another day is cleared and nothing is written; a recover with no mark standing does nothing and tells nothing.
  @Test func aMarkOfAnotherDayIsClearedAndNothingWritten() async throws {
    let rig = try marked(day: "2026-09-30")
    try await rig.fed { rig.driver.recover() }
    #expect(try rig.stored().mark == nil && rig.driver.phase == .recovered && rig.room.pagesRead == 0)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the page as it was")
    #expect(rig.telemetry.all == [Self.recovered("dropped")])
    try await rig.fed { rig.driver.recover() }
    #expect(rig.telemetry.all == [Self.recovered("dropped")])
  }

  // A press during a recovery ends it, its read let go, and the take's own mark replaces the one it read.
  @Test func aPressDuringARecoveryEndsItAndItsReadGoes() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    await rig.driver.press()?.value
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 }
    #expect(rig.driver.phase == .connecting && rig.driver.reads.isEmpty)
    #expect(try rig.stored().mark?.sessions.map(\.callId) == ["BBBBBBBBBBBBBBBBBBBBBB"])
    #expect(rig.telemetry.all == [Self.recovered("press")])
    let fed = rig.fed
    rig.driver.recover()
    #expect(rig.fed == fed && rig.driver.phase == .connecting, "a word to recover while a take runs steps nothing")
  }

  // A take that ends with its mark standing is recovered by the driver at once; an Undo offered for that take then ends
  // the recovery, its read let go, and removes the passage.
  @Test func anUndoDuringATakesOwnRecoveryEndsItAndRemovesThePassage() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.fed { socket.hangUp() }
    #expect(try rig.stored().mark != nil && rig.driver.phase == .recovering && rig.driver.offersUndo)
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.fed { rig.driver.undo() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 }
    Self.same(Self.page(try rig.page()), "typed:Up early.\n", "the page as the take found it")
    #expect(try rig.stored().mark == nil && rig.driver.phase == .recovered && rig.driver.undone == true && !rig.driver.offersUndo)
    #expect(rig.telemetry.all.suffix(2) == [Self.recovered("undo"), .event("journal_talk_undone", ["outcome": "removed"])])
  }

  // The app leaving changes nothing of a recovery: the read in flight answers on the return, and the room's word then is
  // one more step that changes nothing while it reads.
  @Test func aReadInFlightAcrossTheAppLeavingAnswersOnTheReturn() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    rig.driver.background()
    #expect(rig.driver.phase == .recovering && rig.lent.begun == [] && rig.driver.timer != nil)
    try await rig.moveOn(30_000)
    let fed = rig.fed
    rig.driver.recover()
    #expect(rig.driver.phase == .recovering && rig.fed == fed, "a word to recover while one reads steps nothing")
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the part replaced on the return")
  }

  // A read that fails, as one in flight when the app was suspended may on the return, is the logic's `unread`, read again
  // `RESULT_POLL` later.
  @Test func aReadThatFailsIsReadAgainAfterTheResultPoll() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.fed { rig.service.results.give(.offline, to: "AAAAAAAAAAAAAAAAAAAAAA") }
    #expect(rig.driver.phase == .recovering && rig.driver.timer?.at == rig.now + 5_000 && rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
    try await rig.moveOn(5_000)
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the part replaced by the second read")
  }

  // A return after `RECOVER_FOR`, or on another day: the late wake gives the session up and clears the mark, the words as
  // they arrived kept; on another day nothing is written.
  @Test(arguments: [600_000, 43_200_000]) func aReturnLateGivesTheSessionUp(_ late: Int64) async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    rig.driver.background()
    rig.time.move(to: rig.now + late)
    try await rig.fed { rig.driver.timeChanged() }
    #expect(try rig.stored().mark == nil && rig.driver.phase == .recovered && rig.room.pagesRead == 0)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the words as they arrived")
    #expect(rig.telemetry.all == [Self.recovered(late == 600_000 ? "recovered" : "dropped")])
  }

  // A change of seat during a recovery ends it, its read let go, and the mark stays the account's, for its next recovery.
  @Test func aChangeOfSeatEndsARecoveryAndKeepsTheMark() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.driver.seatWillChange()
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 }
    #expect(try rig.stored().mark != nil && rig.driver.phase == nil && rig.driver.reads.isEmpty && rig.driver.timer == nil)
    #expect(rig.telemetry.all == [Self.recovered("seat")])
    Self.leavesWhole(rig)
    // Until the app says the seat is settled the driver begins nothing: no recovery, no press.
    let fed = rig.fed
    rig.driver.recover()
    #expect(rig.driver.press() == nil && rig.fed == fed && rig.room.handOvers == 0 && rig.driver.phase == nil)
    rig.driver.seatSettled()
    try await rig.fed { rig.driver.recover() }
    #expect(rig.driver.phase == .recovering)
  }

  // The page changed by typing before the answer: the write its digest guards finds it changed, and nothing but the mark is
  // written.
  @Test func aPageTypedOnBeforeTheAnswerIsNotWritten() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    _ = try rig.inspect.run(SaveWords(day: rig.today, body: "Up early.\n\nWalked to the shop."))
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the shop.", "the typing, whole")
    #expect(try rig.stored().mark == nil && rig.room.pagesRead == 0)
  }

  // A recovery's write the store does not take, its read after failing too: the store's word is stepped over the page last
  // held, the recovery is as it was before the write and reads that session again `RESULT_POLL` later.
  @Test func aRecoverysWriteNotTakenIsReadAgain() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.engine.failNextCommit()
    let replica = rig.replica
    rig.replica.hand.withLock { $0 = { replica.failing.withLock { $0 = 1 } } }
    try await rig.fed(2) { rig.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the page the write did not reach")
    #expect(try rig.stored().mark != nil && rig.driver.phase == .recovering && rig.room.pagesRead == 0)
    #expect(Self.recoveredEvents(rig.telemetry).isEmpty, "no end is told before the store's word")
    try await rig.moveOn(5_000)
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the part replaced by the read after")
    #expect(try rig.stored().mark == nil && rig.room.pagesRead == 1)
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", answered: 1, written: 1)])
  }

  // A recovery's end is told once the store has said whether it took the step's saves, and it is the end the recovery came
  // to: a write the store did not take, then the day's end, a change of seat or a press.
  @Test(arguments: ["dayEnd", "seat", "press"]) func aWriteNotTakenThenAnotherEndTellsThatEnd(_ then: String) async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.engine.failNextCommit()
    try await rig.fed(2) { rig.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    #expect(rig.driver.phase == .recovering && Self.recoveredEvents(rig.telemetry).isEmpty)
    switch then {
    case "dayEnd":
      rig.time.move(to: rig.now + 43_200_000)
      try await rig.fed { rig.driver.timeChanged() }
    case "seat": rig.driver.seatWillChange()
    default: await rig.driver.press()?.value
    }
    let cause = ["dayEnd": "dropped", "seat": "seat", "press": "press"][then]!
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered(cause, answered: 1)])
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the words as they arrived")
  }

  // An Undo of a take's own recovery the store does not take gives the Undo and the recovery back: it reads on, writes
  // and ends, and only that end is told.
  @Test func anUndoTheStoreDidNotTakeTellsTheEndTheRecoveryCameTo() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    try await rig.fed { socket.hangUp() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.engine.failNextCommit()
    try await rig.fed(2) { rig.driver.undo() }
    #expect(rig.driver.phase == .recovering && rig.driver.offersUndo && Self.recoveredEvents(rig.telemetry).isEmpty)
    try await Self.answer(rig, "Walked to the river. Home.")
    #expect(rig.driver.phase == .recovered && rig.room.pagesRead == 1)
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", answered: 1, written: 1)])
  }

  // A take whose last save the store did not take still has its mark recovered at once: the store's word on that save
  // says the mark stands.
  @Test func aTakeWhoseLastSaveWasNotTakenIsRecoveredAtOnce() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.turn(1, "Walked to the river."))
    try await rig.fed { rig.driver.end() }
    rig.engine.failNextCommit()
    try await rig.fed(2) { socket.say(try Contract.last("completed", "Walked to the river. Cold water.")) }
    #expect(try rig.stored().mark != nil && rig.driver.phase == .recovering)
  }

  // A mark that waits tells why once a process a reason: a hundred words over a scope not yet whole tell one `scope`, and
  // a hundred more under a paused session one `session`.
  @Test func aMarkThatWaitsTellsWhyOnce() async throws {
    let rig = try marked(whole: false)
    for _ in 0..<100 { rig.driver.recover() }
    rig.pull()
    rig.room.paused = true
    for _ in 0..<100 { rig.driver.recover() }
    #expect(rig.telemetry.all == [Self.waiting("scope"), Self.waiting("session")])
    Self.leavesWhole(rig)
  }

  // Once a recovery has begun in the process, a mark that waits after it tells nothing.
  @Test func aMarkThatWaitsAfterARecoveryHasBegunTellsNothing() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.answer(rig, "Walked to the river.")
    let page = "Up early.\n\nWalked to the river.\n\nTea"
    _ = try rig.inspect.run(SaveSpoken(day: rig.today, body: page, source: "spoken", mark: TalkMark(
      day: "2026-10-01", bytesBefore: 31, pageDigest: TalkMark.digest(of: page),
      sessions: [TalkMark.Session(callId: "BBBBBBBBBBBBBBBBBBBBBB", bytesSaved: 3, heardAt: rig.now)])))
    rig.room.paused = true
    rig.driver.recover()
    #expect(rig.driver.phase == .recovered && !rig.telemetry.all.contains { if case .event("journal_talk_recovery_waiting", _) = $0 { true } else { false } })
  }

  // Signed out, a mark over a scope not yet whole tells nothing: the waiting event is told only with a session.
  @Test func aMarkWaitingSignedOutTellsNothing() async throws {
    let rig = try marked(whole: false)
    rig.room.signedInFor = 0
    for _ in 0..<3 { rig.driver.recover() }
    #expect(rig.telemetry.all.isEmpty && rig.driver.phase == nil)
  }

  // N3: an answer whose step finds the store unreadable is stepped as a read that failed: nothing is written, the mark
  // stands, nothing is told of the end, and the result is read again `RESULT_POLL` later, whose answer is written once.
  @Test func aStoreReadFailingAsTheAnswerArrivesIsReadAgain() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.replica.failing.withLock { $0 = 1 }
    try await rig.fed { rig.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    #expect(try rig.stored().mark != nil && rig.driver.phase == .recovering && rig.driver.timer?.at == rig.now + 5_000)
    #expect(Self.recoveredEvents(rig.telemetry).isEmpty && rig.room.pagesRead == 0)
    try await rig.moveOn(5_000)
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to the river.", "the part replaced by the read after")
    #expect(try rig.stored().mark == nil && rig.room.pagesRead == 1)
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", answered: 1, written: 1)])
  }

  // N3, §5.6: a store that cannot be read until `RECOVER_FOR` has passed: each wake is stepped over the page last held,
  // and the last gives the session up, clearing the mark with the words as they arrived; no answer was stepped.
  @Test func aStoreUnreadableUntilRecoverForGivesTheSessionUp() async throws {
    let rig = try marked()
    try await rig.fed { rig.driver.recover() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.replica.failing.withLock { $0 = 1_000 }
    try await rig.fed { rig.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    try await rig.moveOn(5_000)
    try await Self.waitUntil("the poll's read, asked over the page last held") { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    #expect(rig.driver.phase == .recovering)
    #expect(rig.driver.timer?.at == 1_790_856_600_000, "the wake left is the session's RECOVER_FOR, its read in flight")
    try await rig.move(to: 1_790_856_600_001)
    rig.replica.failing.withLock { $0 = 0 }
    #expect(try rig.stored().mark == nil && rig.driver.phase == .recovered && rig.room.pagesRead == 0)
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the words as they arrived")
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered")])
  }

  // A read of the store that fails at the word to recover, with nothing under way, is the room's to report, not a take's.
  @Test func aFailedReadAtTheWordToRecoverReportsNothingOfTalks() async throws {
    let rig = try marked()
    rig.replica.failing.withLock { $0 = 1 }
    rig.driver.recover()
    #expect(rig.telemetry.all.isEmpty && rig.driver.phase == nil)
  }

  // A read of the store that fails during a recovery under way is Talk's: the first since the recovery began is reported,
  // though the take it recovers had reported one of its own.
  @Test func aRecoverysFailedReadIsReportedThoughItsTakesWas() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    rig.replica.failing.withLock { $0 = 1 }
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { rig.driver.end() }
    try await rig.fed { socket.hangUp() }
    #expect(rig.driver.phase == .recovering)
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    rig.replica.failing.withLock { $0 = 1 }
    try await rig.fed { rig.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    let reads = rig.telemetry.all.filter { if case .failure("journal-talk-read", _, _) = $0 { true } else { false } }
    #expect(reads == Array(repeating: .failure("journal-talk-read", kind: "unexpected", ["room": "journal"]), count: 2))
  }

  // A first gone answer is read once more; where the second gives the words, nothing is reported and the session counts
  // as one that answered.
  @Test func aGoneResultThatAnswersOnTheSecondReadIsNoDefect() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { rig.driver.end() }
    try await rig.fed { socket.hangUp() }
    try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await rig.fed { rig.service.results.give(try Contract.resultRefused("result_gone"), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    try await rig.moveOn(5_000)
    try await Self.answer(rig, "Walked to the river.")
    #expect(!rig.telemetry.all.contains { if case .failure("journal-talk-recover", _, _) = $0 { true } else { false } })
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", answered: 1, written: 1)])
  }

  // R-16: the room's typing that does not save before a recovery's answer keeps the answer from being stepped: it is fed
  // as a read that failed, the mark stands, the result is read again `RESULT_POLL` later, and the failed save is reported
  // once a recovery, not at each retry.
  @Test func typingThatDoesNotSaveBeforeAnAnswerIsReadAgainAndReportedOnce() async throws {
    let rig = try marked()
    rig.room.savesTyping = false
    try await rig.fed { rig.driver.recover() }
    for _ in 0..<2 {
      try await Self.answer(rig, "Walked to the river.")
      #expect(try rig.stored().mark != nil && rig.driver.phase == .recovering && rig.room.pagesRead == 0)
      try await rig.moveOn(5_000)
    }
    Self.same(Self.page(try rig.page()), "spoken:Up early.\n\nWalked to", "the page as it was")
    let reports = rig.telemetry.all.filter { if case .failure("journal-talk-recover", _, _) = $0 { true } else { false } }
    #expect(reports == [.failure("journal-talk-recover", kind: "unsaved", ["room": "journal"])] && rig.room.typingSaves == 2)
    Self.leavesWhole(rig)
    rig.room.savesTyping = true
    try await Self.answer(rig, "Walked to the river.")
    #expect(try rig.stored().mark == nil && rig.room.pagesRead == 1)
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", answered: 1, written: 1)])
  }

  // The driver's own guard: a word to recover while a press is being checked begins nothing.
  @Test func aWordToRecoverWhileAPressIsCheckedBeginsNothing() async throws {
    let rig = try marked()
    rig.subscription.holding = true
    let press = rig.driver.press()
    try await Self.waitUntil { rig.driver.checking && rig.subscription.reads == 1 }
    let fed = rig.fed
    rig.driver.recover()
    #expect(rig.driver.phase == nil && rig.fed == fed && rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
    rig.subscription.letGo()
    await press?.value
  }

  // Every cause of a recovery's end, and why a mark waits, leave the app's privacy filter whole.
  @Test func everyRecoveryEndLeavesTheFilterWhole() {
    let entries: [TelemetryLog.Entry] = (RecoveryEnd.Cause.allCases.map(\.rawValue) + ["seat"]).map { Self.recovered($0, sessions: 2, answered: 1, gone: 1, written: 1) }
      + [Self.waiting("scope"), Self.waiting("session"), .failure("journal-talk-recover", kind: "unsaved", ["room": "journal"])]
    #expect(Self.filtered(entries) == Self.whole(entries))
  }

  // A take that ends with its mark standing is recovered at once, and while its Undo is offered the recovery's page lights
  // the take's passage, over the words its write put in place too.
  @Test func aTakesOwnRecoveryLightsItsPassageOverTheRewrittenWords() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { rig.driver.end() }
    try await rig.fed { socket.hangUp() }
    #expect(rig.driver.phase == .recovering && rig.driver.offersUndo)
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to|[]", "the page the take left")
    #expect(rig.driver.page?.passage == 11..<20)
    try await Self.answer(rig, "Walked to the river.")
    Self.same(Self.shown(rig.driver.page), "Up early.\n\nWalked to the river.|[]", "the page its recovery wrote")
    #expect(rig.driver.page?.passage == 11..<31 && rig.driver.offersUndo && rig.room.pagesRead == 1)
  }

  // A result the service no longer holds, for a session that said `started` in this process: a defect reported once, and
  // the part kept; one of a session not seen to start reports nothing, as its mark may come before its door opened.
  @Test func aStartedSessionsResultGoneIsReportedOnce() async throws {
    let rig = try rig()
    rig.pull()
    let socket = try await rig.listening()
    try await rig.say(socket, try Contract.text(1, "Walked to"))
    try await rig.fed { rig.driver.end() }
    try await rig.fed { socket.hangUp() }
    #expect(rig.driver.phase == .recovering)
    for _ in 0..<2 {
      try await Self.waitUntil { rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
      try await rig.fed { rig.service.results.give(try Contract.resultRefused("result_gone"), to: "AAAAAAAAAAAAAAAAAAAAAA") }
      if rig.driver.phase == .recovering { try await rig.moveOn(5_000) }
    }
    #expect(try rig.stored().mark == nil && rig.driver.phase == .recovered)
    let reports = rig.telemetry.all.filter { if case .failure("journal-talk-recover", _, _) = $0 { true } else { false } }
    #expect(reports == [.failure("journal-talk-recover", kind: "refusal", ["room": "journal", "code": "result_gone"])])
    #expect(Self.recoveredEvents(rig.telemetry) == [Self.recovered("recovered", gone: 1)])
    Self.leavesWhole(rig)
    let quiet = try marked()
    try await quiet.fed { quiet.driver.recover() }
    try await Self.waitUntil { quiet.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    try await quiet.fed { quiet.service.results.give(try Contract.resultRefused("call_unknown"), to: "AAAAAAAAAAAAAAAAAAAAAA") }
    #expect(!quiet.telemetry.all.contains { if case .failure = $0 { true } else { false } })
  }

  // MARK: - The shared stories, replayed

  // A story played through the driver: the person's acts on it, the door, the microphone and the phone's zone played from
  // the story's own inputs, the clock moved to each step's instant; after every step the store's page of the story's day
  // and its mark are the story's `saved` and `mark`, and what the driver publishes, its wake and what reached the door
  // are the step's. A step the story follows with `unsaved` is played with the store's refusal: another hand puts the
  // page and the mark as `unsaved` gives them right after the step's read, and the store takes none of its saves, so the
  // driver feeds `unsaved` itself and the two steps are checked as one. A `zone` input moves the played zone, which the
  // store dates its saves by, and tells the driver the time changed. A failure names the story and the step, never a
  // word. From the step at which a running take leaves its day, it shows the page that step was given, which on a device
  // is today's as stored, the new day's, where a story's one page is the take's own: `page` is compared with today's. A
  // story feeds `recover` itself, the room's and the driver's alike, so the driver plays it with its own recovery of an
  // ended take off, over the journal's scope pulled whole. A `press` is played with no standing kept, so it opens slow; a
  // `listen` with one kept that opens quick and its check held, which a `checked` lets go, the subscription read as the
  // check's answer says. Every story is played but the two of `unplayable`, whose
  // recovery begins with no mark stored, which the driver does not step, so that a launch with no mark tells nothing.
  nonisolated static let unplayable: Set<String> = ["recover-no-mark", "unsaved-recovery-begun-on-no-stored-mark"]

  nonisolated static func playable() throws -> [String] {
    try Contract.files(under: "journal/talk/takes").filter { file in !unplayable.contains { file.hasSuffix("/\($0).json") } }
  }

  @Test(arguments: try TalkDriverTests.playable())
  func aStoryPlayedThroughTheDriverLeavesTheStoreAsItSays(_ file: String) async throws {
    let name = String(file.split(separator: "/").last ?? "").replacingOccurrences(of: ".json", with: "")
    let story = try Contract.json(file)
    let given = try story.member("given"), steps = try story.member("steps").asArray()
    let page = try given.member("page"), mark = try given.member("mark")
    let rig = try rig(at: try steps[0].member("at").asInteger() - 1_000, offsetSeconds: Int(try given.member("offsetSeconds").asInteger()),
                      page: page.isNull ? nil : PageDocument(body: try page.member("body").asString(), source: try page.member("source").asString()),
                      mark: mark.isNull ? nil : try TalkMark(json: mark), callIds: try given.member("callIds").asArray().map { try $0.asString() },
                      recoversEndedTakes: false)
    rig.pull()
    let standings = rig.driver.access.standings
    // A quick press whose check is held.
    var checking: Task<Void, Never>?
    var sockets: [String: PlayedLiveSocket] = [:]
    // The socket a message of the session is said on: its open one, or a new one where its opening waits.
    let socket = { (callId: String) -> PlayedLiveSocket? in
      if let open = sockets[callId], !open.closed { return open }
      guard rig.service.upgrades.waiters(for: callId) > 0 else { return nil }
      let opened = rig.service.open(callId)
      sockets[callId] = opened
      return opened
    }
    // What reached each socket before the steps checked next, and what those steps sent.
    var sentBefore: [String: Int] = [:]
    // The day of the take the last press began, and whether a running take has left it.
    var takeDay = rig.day, leftItsDay = false
    // The instant of the step the store refused, whose word the next step gives, and the story's wake that word set, which
    // the driver's falls so much sooner, until it has passed.
    var refusedAt: Int64?, sooner: (story: Int64, early: Int64)?
    var expected: [String] = []
    for (index, step) in steps.enumerated() {
      let place = Comment(rawValue: "\(name) step \(index + 1)")
      let at = try step.member("at").asInteger(), out = try step.member("out")
      guard let (kind, value) = try step.member("in").asObject().members.first.map({ ($0.key, $0.value) }) else { throw ContractError("\(place)") }
      let unsaved = index + 1 < steps.count ? try steps[index + 1].member("in")["unsaved"] : nil
      if kind != "unsaved" {
        sentBefore = Dictionary(uniqueKeysWithValues: sockets.map { ($0.key, $0.value.sent.count) })
        expected = []
      }
      let ran = rig.driver.phase.map { [.connecting, .listening, .bridging, .ending].contains($0) } ?? false
      // The refusal covers the whole step, the saves of a deadline its instant fires among them.
      if let unsaved {
        let page = try unsaved.member("page"), mark = try unsaved.member("mark")
        let saved = SaveSpoken(day: rig.today, body: page.isNull ? "" : try page.member("body").asString(),
                               source: page.isNull ? "typed" : try page.member("source").asString(), mark: mark.isNull ? nil : try TalkMark(json: mark))
        let other = rig.inspect
        rig.replica.hand.withLock { $0 = { _ = try? other.run(saved) } }
        rig.replica.refusing.withLock { $0 = true }
        refusedAt = at
      }
      try await rig.move(to: at)
      switch kind {
      case "press":
        standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: false))
        await rig.driver.press()?.value
      case "listen":
        standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
        rig.subscription.holding = true
        checking = rig.driver.press()
      case "checked":
        rig.subscription.windmillOne = value == .bool(true)
        rig.subscription.letGo()
        await checking?.value
        (checking, rig.subscription.windmillOne) = (nil, true)
      case "end": rig.driver.end()
      case "undo": rig.driver.undo()
      case "background": rig.driver.background()
      case "clock": break
      case "frames":
        for (offset, energy) in try Self.expand(value).enumerated() {
          if offset > 0 { try await rig.move(to: at + Take.frame * Int64(offset)) }
          guard rig.driver.capture.take != nil else { continue }
          try await rig.fed { rig.microphone.hear?(Self.frame(energy)) }
        }
      case "microphoneTaken": if rig.driver.capture.take != nil { try await rig.fed { rig.microphone.lost?(.interrupted) } }
      case "captureFailed": if rig.driver.capture.take != nil { try await rig.fed { rig.microphone.lost?(.failed(.reset)) } }
      case "heard":
        if let target = socket(try value.member("callId").asString()) { try await rig.fed { target.say(try value.member("message")) } }
      case "lost":
        if let target = socket(try value.member("callId").asString()) { try await rig.fed { target.hangUp() } }
      case "unreadable":
        if let target = socket(try value.member("callId").asString()) { try await rig.fed { target.garble() } }
      case "unopened":
        let callId = try value.member("callId").asString()
        let upgrade: PlayedTalkService.Upgrade = switch try value.member("code").asString() {
        case "offline": .offline
        case "busy": .refused(status: 503)
        default: .refused(status: 403)
        }
        if rig.service.upgrades.waiters(for: callId) > 0 { try await rig.fed { rig.service.upgrades.give(upgrade, to: callId) } }
      case "result":
        let callId = try value.member("callId").asString()
        let reply: PlayedTalkService.Reply = if let message = value["message"] {
          .json(message, status: 200)
        } else if value["unread"] != nil {
          .offline
        } else {
          try Contract.resultRefused(try value.member("code").asString())
        }
        if rig.service.results.waiters(for: callId) > 0 { try await rig.fed { rig.service.results.give(reply, to: callId) } }
      case "unsaved": break
      case "recover": rig.driver.recover()
      case "zone":
        let offset = Int(try value.asInteger())
        rig.zone.offset.withLock { $0 = offset }
        rig.driver.timeChanged()
      case "changed":
        let mark = try rig.stored().mark
        _ = try rig.runner.run(SaveSpoken(day: rig.today, body: value.isNull ? "" : try value.member("body").asString(),
                                          source: value.isNull ? "typed" : try value.member("source").asString(), mark: mark))
      default: throw ContractError("\(place): no input \(kind)")
      }
      // Each order carried out. A step the store refuses gives its orders at that step or at the store's word after it,
      // which the driver hears before the room's word to recover: a read of a session the mark as stored does not name is
      // then never asked for, and is held absent.
      let named: Set<String>? = try unsaved.map { word in
        let mark = try word.member("mark")
        return mark.isNull ? [] : Set(try TalkMark(json: mark).sessions.map(\.callId))
      }
      for order in try out.member("do").asArray() {
        let carried: () -> Bool
        if let callId = order["open"] { carried = { rig.service.upgrades.waiters(for: (try? callId.asString()) ?? "") > 0 } }
        else if let callId = order["close"] { carried = { rig.service.upgrades.waiters(for: (try? callId.asString()) ?? "") == 0 } }
        else if let callId = order["read"] { carried = { rig.service.results.waiters(for: (try? callId.asString()) ?? "") > 0 } }
        else { continue }
        if let named, let callId = try order["read"]?.asString(), !named.contains(callId) {
          let asked = await Self.held { rig.service.results.waiters(for: callId) > 0 }
          #expect(!asked, "\(place): a read of a session the stored mark does not name")
        } else {
          try await Self.waitUntil(place, carried)
        }
      }
      expected += try out.member("send").asArray().flatMap { frame -> [String] in
        guard let range = frame["audio"] else { return [frame.jcsText] }
        let numbers = try range.asArray().map { try $0.asInteger() }
        return Array(repeating: "audio 4800", count: Int(numbers[1] - numbers[0] + 1))
      }
      rig.replica.refusing.withLock { $0 = false }
      guard unsaved == nil else { continue }
      // A page that holds no text is no page, and the journal saves one as an empty document.
      let held = try rig.stored(), drawn = try rig.page(), expectedSaved = try out.member("saved")
      let saved = try expectedSaved.isNull || !Passage.holdsText(expectedSaved.member("body").asString()) ? drawn?.hasText != true
        : drawn.map { ["body": .string($0.body), "source": .string($0.source)] } == expectedSaved
      if kind == "press" { takeDay = rig.today }
      if ran && rig.today != takeDay { leftItsDay = true }
      // A recovery shows the page it is given, which on a device is today's, the new day's once the day has turned.
      let recoveryShows = rig.driver.phase == .recovering || rig.driver.phase == .recovered
      let shown: JSON = rig.driver.page.map { page in
        ["text": .string(page.text), "unsettled": .array(page.unsettled.map { [JSON($0.lowerBound), JSON($0.upperBound)] })]
      } ?? .null
      let expectedPage: JSON = leftItsDay || recoveryShows && rig.today != takeDay ? ["text": .string(try rig.stored().text), "unsettled": []]
        : try out.member("page")
      // The driver gives the store's word at the instant of the save it answers, the story at the word's own instant: a read
      // again that word sets falls that much sooner.
      let early = kind == "unsaved" ? refusedAt.map { at - $0 } ?? 0 : 0
      let storyWake = try out.member("wakeAt")
      let wake = rig.driver.timer?.at, story: Int64? = storyWake.isNull ? nil : try storyWake.asInteger()
      if early > 0, let story, wake == story - early { sooner = (story, early) }
      let wakes = wake == story || story != nil && sooner?.story == story && wake == story.map { $0 - (sooner?.early ?? 0) }
      let sent = sockets.flatMap { $0.value.sent.dropFirst(sentBefore[$0.key] ?? 0) }.map { frame -> String in
        switch frame {
        case .binary(let bytes): "audio \(bytes.count)"
        case .text(let text): text
        }
      }
      let outputs: [(String, Bool)] = [
        ("saved", saved), ("mark", (held.mark?.json ?? .null) == (try out.member("mark"))),
        ("phase", (rig.driver.phase.map { JSON.string($0.rawValue) } ?? .null) == (try out.member("phase"))),
        ("page", shown == expectedPage), ("wakeAt", wakes),
        ("send", sent == expected),
      ]
      let differing = outputs.filter { !$0.1 }.map(\.0)
      #expect(differing.isEmpty, "\(place): \(differing.joined(separator: ", ")) differ")
      guard differing.isEmpty else { return }
    }
    let end = try story.member("end")
    let told = end.isNull ? nil : "\(try end.member("cause").asString()) code:\((try? end.member("code").asString()) ?? "none") "
      + "heard:\(try end.member("heard").asBool()) turns:\(try end.member("turns").asInteger()) commits:\(try end.member("commits").asInteger()) "
      + "bridges:\(try end.member("bridges").asInteger())"
    let endsAsTold = Self.told(rig.driver.ended?.end) == told
    #expect(endsAsTold, "\(name): end differs")
  }

  // The stories' list form: one value, or `[value, count]` for that value count times in a row.
  static func expand(_ list: JSON) throws -> [Int] {
    try list.asArray().flatMap { item -> [Int] in
      guard case .array(let run) = item else { return [Int(try item.asInteger())] }
      return Array(repeating: Int(try run[0].asInteger()), count: Int(try run[1].asInteger()))
    }
  }
}

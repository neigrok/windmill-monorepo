import DomainKit
import SyncCore

// §5.2 a session's counters, in whole numbers so two implementations agree to the frame.
public struct PauseRule: Sendable, LengthsOnly {
  public static let samples = 2_400
  public static let pause = 7
  public static let minTurn = 10
  public static let speechMin = 10_737

  // The energies of the last ten whole blocks, and the frames of the block being filled.
  var blocks: [Int] = []
  var block: [Int] = []
  var speech = 0
  var quiet = 0

  public init() {}

  // A frame's energy: the sum of its samples' squares divided by 2,400, rounded down.
  public static func energy(of samples: [Int16]) -> Int { samples.reduce(0) { $0 + Int($1) * Int($1) } / Self.samples }

  // Whether a commit follows this frame: the seventh in a row that is not speech, once ten speech frames have come since the last commit.
  public mutating func commits(after energy: Int) -> Bool {
    let floor = blocks.min() ?? 0
    block.append(energy)
    if block.count == 10 {
      blocks.append(block.reduce(0, +) / 10)
      block = []
      if blocks.count > 10 { blocks.removeFirst() }
    }
    if energy >= 10 * floor && energy >= Self.speechMin {
      speech += 1
      quiet = 0
    } else {
      quiet += 1
    }
    guard quiet >= Self.pause, speech >= Self.minTurn else { return false }
    speech = 0
    quiet = 0
    return true
  }

  public var description: String { "PauseRule(\(blocks.count) blocks)" }
}

// One input of a step, by the stories' names: the person's, the device's, the service's, the connection's, a result read's, the room's or the clock's.
public enum TakeInput: Sendable, LengthsOnly {
  case press, end, undo
  // Captured frames as their energies, each its own input 100 ms after the one before.
  case frames([Int])
  case background, microphoneTaken, captureFailed
  case heard(callId: String, TalkMessage)
  case lost(callId: String)
  case unopened(callId: String, code: String)
  case unreadable(callId: String)
  case result(callId: String, ResultAnswer)
  case recover
  case clock

  public var description: String {
    switch self {
    case .press: "press"
    case .end: "end"
    case .undo: "undo"
    case .frames(let energies): "frames(\(energies.count))"
    case .background: "background"
    case .microphoneTaken: "microphoneTaken"
    case .captureFailed: "captureFailed"
    case .heard(_, let message): "heard(\(message))"
    case .lost: "lost"
    case .unopened(_, let code): "unopened(\(code))"
    case .unreadable: "unreadable"
    case .result(_, let answer): "result(\(answer))"
    case .recover: "recover"
    case .clock: "clock"
    }
  }
}

// A message of the live door as a take reads it: its type, turn, words and code, nothing else.
public enum TalkMessage: Sendable, LengthsOnly {
  case started
  case text(turn: Int, delta: String)
  case turn(Int, text: String)
  case ended(code: String?, text: String)
  case failed(code: String, text: String)

  public var description: String {
    switch self {
    case .started: "started"
    case .text(let turn, let delta): "text(turn \(turn), \(delta.utf8.count) bytes)"
    case .turn(let turn, let text): "turn(\(turn), \(text.utf8.count) bytes)"
    case .ended(let code, let text): "ended(\(code ?? "no code"), \(text.utf8.count) bytes)"
    case .failed(let code, let text): "failed(\(code), \(text.utf8.count) bytes)"
    }
  }
}

// What a read of a session's result answered (§5.5 step 5): its last message's text, the result door's refusal, or a read that failed another way.
public enum ResultAnswer: Sendable, Equatable, LengthsOnly {
  case message(text: String)
  case conflict, resultGone, callUnknown, unread

  public var description: String {
    switch self {
    case .message(let text): "message(\(text.utf8.count) bytes)"
    case .conflict: "conflict"
    case .resultGone: "resultGone"
    case .callUnknown: "callUnknown"
    case .unread: "unread"
    }
  }
}

public enum TakePhase: String, Sendable {
  case connecting, listening, bridging, ending, ended
  case recovering, recovered
}

// The driver's orders of a step, listed in this order of kinds.
public enum TakeOrder: Sendable, LengthsOnly {
  public enum Microphone: String, Sendable { case open, closed }
  case microphone(Microphone)
  case close(callId: String)
  case open(callId: String)
  case read(callId: String)

  var rank: Int {
    switch self {
    case .microphone: 0
    case .close: 1
    case .open: 2
    case .read: 3
    }
  }

  public var description: String {
    switch self {
    case .microphone(let state): "microphone(\(state.rawValue))"
    case .close: "close"
    case .open: "open"
    case .read: "read"
    }
  }
}

// A frame sent on the current session's connection: captured frames by their number in the take from 1, a commit, or the end.
public enum CallerFrame: Sendable, Equatable {
  case audio(ClosedRange<Int>)
  case commit
  case end
}

// What one step of Talk gives the driver: the acting part's phase, what to do and send, the page to show, the saves to run in order, and when to wake.
public struct TakeStep: Sendable, LengthsOnly {
  public let phase: TakePhase?
  public let `do`: [TakeOrder]
  public let send: [CallerFrame]
  public let page: ShownPage?
  public let saves: [SaveSpoken]
  public let wakeAt: Int64?

  public var description: String {
    "TakeStep(\(phase?.rawValue ?? "nothing acting"), \(self.do.count) orders, \(send.count) frames, \(saves.count) saves)"
  }
}

// How a take ended (§10's counts): what first ended it, the service's or the door's code, and whether its last session was heard to its end.
public struct TakeEnd: Sendable, Equatable {
  public enum Cause: String, Sendable {
    case person, limit, dayEnd, background, microphone, capture, pageFull, refused, service, bridge, defect
  }
  public let cause: Cause
  public let code: String?
  public let heard: Bool
  public let turns: Int
  public let commits: Int
  public let bridges: Int
}

public struct RecoveryEnd: Sendable, Equatable {
  public enum Cause: String, Sendable { case recovered, dropped, press, undo }
  public let cause: Cause
  public let answered: Int
}

// A deadline standing for a part. Two at one instant take effect in this order of kinds, then in the mark's order of sessions.
struct Deadline: Comparable {
  enum Kind: Equatable {
    case dayEnd, limit, openWait, bridgeWait, endWait
    case expiry(callId: String)
    case retry
    case poll(callId: String)

    var rank: Int {
      switch self {
      case .dayEnd: 0
      case .limit: 1
      case .openWait: 2
      case .bridgeWait: 3
      case .endWait: 4
      case .expiry: 5
      case .retry: 6
      case .poll: 7
      }
    }
  }
  let at: Int64
  let kind: Kind
  var session = 0

  static func < (a: Deadline, b: Deadline) -> Bool { (a.at, a.kind.rank, a.session) < (b.at, b.kind.rank, b.session) }
}

// What one step orders, sends and saves, and the page and the mark as those saves leave them.
struct Effects {
  var orders: [TakeOrder] = []
  var sent: [CallerFrame] = []
  var saves: [SaveSpoken] = []
  var stored: Talk.Stored

  mutating func save(_ save: SaveSpoken) {
    saves.append(save)
    stored.apply(save)
  }

  mutating func sendAudio(_ number: Int) {
    guard case .audio(let range)? = sent.last, range.upperBound == number - 1 else { return sent.append(.audio(number...number)) }
    sent[sent.count - 1] = .audio(range.lowerBound...number)
  }
}

// One use of Talk, from the press until it ends (§5.1 to §5.5).
public struct Take: Sendable, LengthsOnly {
  public static let takeMax: Int64 = 600_000
  public static let frame: Int64 = 100
  public static let openWait: Int64 = 15_000
  public static let bridgeWait: Int64 = 10_000
  public static let maxBridges = 3
  public static let bridgeRetry: Int64 = 2_000
  public static let endWait: Int64 = 15_000

  struct Session: Sendable {
    struct Turn: Sendable {
      var text = ""
      var settled = false
    }
    let callId: String
    var heardAt: Int64
    var door = true
    var started = false
    var lost = false
    // It gave its last message or its result, or was given up: nothing more is read of it.
    var answered = false
    // Its unsettled words count as arrived, saved as they are.
    var arrived = false
    var last: String?
    var turns: [Int: Turn] = [:]
    var rule = PauseRule()
    var commits = 0
    var saved = ""

    var words: [Passage.Words] {
      if let last { return [Passage.Words(last)] }
      return turns.sorted { $0.key < $1.key }.map { Passage.Words($0.value.text, unsettled: !$0.value.settled && !arrived) }
    }
  }

  // A connection lost and the new session not yet started: its wait, a retry of a refused opening, the frames kept meanwhile, and an end owed.
  struct Bridge: Sendable {
    let endsAt: Int64
    var retryAt: Int64?
    var refusal: String?
    var kept: [(number: Int, energy: Int)] = []
    var endOwed = false
  }

  public private(set) var phase = TakePhase.connecting
  // Frames captured while the microphone was open, numbered from 1.
  public private(set) var captured = 0
  let pressedAt: Int64
  let day: LocalDay
  let dayEndsAt: Int64
  // The page as the press found it: what Undo, and a passage emptied after a save, return to.
  let found: PageDocument?
  let before: String
  var sessions: [Session] = []
  var reading = TakeRecovery.Reading()
  var microphone = false
  var bridge: Bridge?
  var endSentAt: Int64?
  var cause: TakeEnd.Cause?
  var code: String?
  var bridges = 0
  var full = false
  var wrote = false
  var undone = false
  // The page's text as the take last saved it, or found it before any save.
  var written: String
  // The page's text as the take last wrote it, shown once it has ended.
  var shownAfter: String

  // The press reads the page once; within END_WAIT of the day's end, or on a page with no room for the blank line and one byte, nothing opens and nothing is written.
  init(at: Int64, in zone: any Zone, minting mint: () -> String, _ effects: inout Effects) {
    let dayMs: Int64 = 86_400_000
    let offset = Int64(zone.offsetSeconds(at: Instant(ms: at))) * 1_000
    let local = at + offset
    pressedAt = at
    day = LocalDay(Instant(ms: at), in: zone)
    dayEndsAt = local - ((local % dayMs) + dayMs) % dayMs + dayMs - offset
    found = effects.stored.page
    before = found?.body ?? ""
    written = before
    shownAfter = before
    let head = Passage(after: before).head
    if at >= dayEndsAt - Self.endWait {
      stop(.dayEnd)
      return
    }
    if !head.isEmpty && head.utf8.count + 3 > JournalRules.body.max {
      stop(.pageFull)
      return
    }
    open(at, minting: mint, &effects)
    effects.save(SaveSpoken(day: day, body: nil, mark: mark))
  }

  public var end: TakeEnd? {
    guard phase == .ended, let cause else { return nil }
    let heard = sessions.last.map { $0.started && $0.answered && !$0.lost } ?? false
    let turns = sessions.map { $0.turns.values.filter { Passage.holdsText($0.text) }.count }.reduce(0, +)
    return TakeEnd(cause: cause, code: code, heard: heard, turns: turns, commits: sessions.map(\.commits).reduce(0, +), bridges: bridges)
  }

  var current: Session {
    get { sessions[sessions.count - 1] }
    set { sessions[sessions.count - 1] = newValue }
  }

  var passage: Passage {
    Passage(after: before, parts: sessions.map { full && $0.last == nil ? [Passage.Words($0.saved)] : $0.words })
  }

  // The page a save would write now: the passage after the page's text; the page as found once a saved passage holds no text; nothing while none was saved.
  var page: (body: String, source: String)? {
    if let text = passage.page { return (text, "spoken") }
    return wrote ? (before, found?.source ?? "typed") : nil
  }

  var fits: Bool { (page?.body.utf8.count ?? 0) <= JournalRules.body.max }

  var mark: TalkMark {
    TalkMark(day: day.text, bytesBefore: Passage(after: before).head.utf8.count, pageDigest: TalkMark.digest(of: written),
             sessions: sessions.map { TalkMark.Session(callId: $0.callId, bytesSaved: $0.saved.utf8.count, heardAt: $0.heardAt) })
  }

  var shown: ShownPage { phase == .ended || full ? ShownPage(text: shownAfter) : passage.shown }

  var deadlines: [Deadline] {
    guard phase != .ended else { return [] }
    var due = reading.deadlines(in: sessions.map(\.callId))
    if phase != .ending {
      due += [Deadline(at: dayEndsAt - Self.endWait, kind: .dayEnd), Deadline(at: pressedAt + Self.takeMax, kind: .limit)]
    }
    if phase == .connecting { due.append(Deadline(at: pressedAt + Self.openWait, kind: .openWait)) }
    if let bridge { due.append(Deadline(at: bridge.endsAt, kind: .bridgeWait)) }
    if let retryAt = bridge?.retryAt { due.append(Deadline(at: retryAt, kind: .retry)) }
    if let endSentAt { due.append(Deadline(at: min(endSentAt + Self.endWait, dayEndsAt - 1), kind: .endWait)) }
    return due
  }

  func hears(_ callId: String) -> Bool {
    phase != .ended && sessions.last.map { $0.callId == callId && $0.last == nil && !$0.lost } == true
  }

  mutating func open(_ at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    sessions.append(Session(callId: mint(), heardAt: at))
    effects.orders.append(.open(callId: current.callId))
  }

  mutating func stop(_ cause: TakeEnd.Cause, code: String? = nil) {
    because(cause, code: code)
    phase = .ended
  }

  // The cause is what first ended the take; the code is the last that arrived.
  mutating func because(_ cause: TakeEnd.Cause, code: String? = nil) {
    self.cause = self.cause ?? cause
    self.code = code ?? self.code
  }

  // One save: the page with every settled turn in place, and the mark or its clear, after `fits` has said the page fits.
  mutating func save(clearing clear: Bool = false, _ effects: inout Effects) {
    let passage = self.passage
    let page = self.page
    for (index, part) in passage.savedParts.enumerated() { sessions[index].saved = part }
    if let page {
      written = page.body
      wrote = passage.page != nil
      shownAfter = Passage.holdsText(page.body) ? page.body : ""
    }
    effects.save(SaveSpoken(day: day, body: page?.body, source: page?.source ?? "spoken", mark: clear ? nil : mark))
  }

  mutating func capture(_ energy: Int, _ effects: inout Effects) {
    guard microphone else { return }
    captured += 1
    if phase == .listening { return send(captured, energy, &effects) }
    bridge?.kept.append((captured, energy))
  }

  mutating func send(_ number: Int, _ energy: Int, _ effects: inout Effects) {
    effects.sendAudio(number)
    guard current.rule.commits(after: energy) else { return }
    effects.sent.append(.commit)
    current.commits += 1
  }

  mutating func heard(_ message: TalkMessage, from callId: String, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    guard hears(callId) else { return }
    current.heardAt = at
    switch message {
    case .started: started(at, &effects)
    case .text(let number, let delta):
      var turn = current.turns[number] ?? Session.Turn()
      if !turn.settled { turn.text += delta }
      current.turns[number] = turn
    case .turn(let number, let text): settle(number, text: text, at: at, &effects)
    case .ended(let code, let text): lastMessage(code: code, text: text, at: at, minting: mint, &effects)
    case .failed(let code, let text): lastMessage(code: code, text: text, at: at, minting: mint, &effects)
    }
  }

  mutating func started(_ at: Int64, _ effects: inout Effects) {
    guard !current.started else { return defect(&effects) }
    current.started = true
    let held = bridge
    bridge = nil
    if sessions.count == 1 {
      effects.orders.append(.microphone(.open))
      phase = .listening
      microphone = true
      return
    }
    for frame in held?.kept ?? [] { send(frame.number, frame.energy, &effects) }
    if held?.endOwed == true { return sendEnd(at, &effects) }
    phase = .listening
  }

  // A turn settles and is saved; a turn that would pass the page's size limit writes nothing, and the take ends with the page as saved.
  mutating func settle(_ number: Int, text: String, at: Int64, _ effects: inout Effects) {
    current.turns[number] = Session.Turn(text: text, settled: true)
    guard !full else { return }
    guard fits else {
      full = true
      return end(at, because: .pageFull, &effects)
    }
    save(&effects)
  }

  // A session's last message places its text; a provider's failure while listening is bridged, anything else after `started` ends the take.
  mutating func lastMessage(code: String?, text: String, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    guard current.started else { return refused(code, at: at, &effects) }
    place(text, in: sessions.count - 1)
    if code == "provider_failed" && phase == .listening { return bridge(at, written: true, minting: mint, &effects) }
    because(.service, code: code)
    finish(&effects)
  }

  // A session's last text replaces its part only when the page then fits.
  mutating func place(_ text: String, in index: Int) {
    sessions[index].last = text
    sessions[index].answered = true
    if !fits { sessions[index].last = sessions[index].saved }
  }

  mutating func refused(_ code: String?, at: Int64, _ effects: inout Effects) {
    current.door = false
    guard code == "concurrency_exhausted", sessions.count > 1, let endsAt = bridge?.endsAt else { return giveUp(code, &effects) }
    bridge?.refusal = code
    bridge?.retryAt = at + Self.bridgeRetry < endsAt ? at + Self.bridgeRetry : nil
  }

  // A first session refused clears the mark, since nothing was recorded; a bridge's ends the take with its words.
  mutating func giveUp(_ code: String?, _ effects: inout Effects) {
    guard sessions.count > 1 else {
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(.refused, code: code)
    }
    current.answered = true
    because(.bridge, code: code)
    finish(&effects)
  }

  mutating func unopened(_ callId: String, code: String, _ effects: inout Effects) {
    guard phase != .ended, let session = sessions.last, session.callId == callId, !session.started else { return }
    current.door = false
    giveUp(code, &effects)
  }

  mutating func unreadable(_ callId: String, _ effects: inout Effects) {
    guard hears(callId) else { return }
    defect(&effects)
  }

  // A defect closes the connection; before `started` it clears the mark, after it the words shown are saved and the mark stays.
  mutating func defect(_ effects: inout Effects) {
    effects.orders.append(.close(callId: current.callId))
    if phase == .connecting {
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(.defect)
    }
    current.lost = true
    because(.defect)
    finish(&effects)
  }

  mutating func lost(_ callId: String, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    guard hears(callId) else { return }
    current.lost = true
    current.door = false
    if phase == .connecting {
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(.refused)
    }
    if endSentAt != nil { return finish(&effects) }
    bridge(at, written: false, minting: mint, &effects)
  }

  // §5.5: a new session under a new callId, added to the mark in the same write, three times at most; the lost one is read for its words.
  mutating func bridge(_ at: Int64, written: Bool, minting mint: () -> String, _ effects: inout Effects) {
    let lost = current
    guard bridges < Self.maxBridges else {
      because(.bridge)
      return finish(&effects)
    }
    bridges += 1
    open(at, minting: mint, &effects)
    if lost.lost {
      reading.calls.append(lost.callId)
      effects.orders.append(.read(callId: lost.callId))
    }
    bridge = Bridge(endsAt: bridge?.endsAt ?? at + Self.bridgeWait, kept: bridge?.kept ?? [], endOwed: bridge?.endOwed ?? false)
    if phase == .listening { phase = .bridging }
    guard written && fits else { return effects.save(SaveSpoken(day: day, body: nil, mark: mark)) }
    save(&effects)
  }

  // An end: the microphone closes and `end` is sent, after the kept frames where a bridge is under way; before `started` the connection closes and the mark clears.
  mutating func end(_ at: Int64, because cause: TakeEnd.Cause, _ effects: inout Effects) {
    if cause == .background && bridge != nil { return leaveBridge(&effects) }
    guard phase != .ending && phase != .ended else { return }
    if phase == .connecting {
      effects.orders.append(.close(callId: current.callId))
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(cause)
    }
    because(cause)
    effects.orders.append(.microphone(.closed))
    phase = .ending
    microphone = false
    guard bridge == nil else {
      bridge?.endOwed = true
      return
    }
    sendEnd(at, &effects)
  }

  // INV-3, R-8: a bridge does not go on in the background; its kept frames are dropped, its opening closed, and the take ends with its words.
  mutating func leaveBridge(_ effects: inout Effects) {
    closeDoor(&effects)
    current.lost = true
    current.door = false
    because(.background)
    finish(&effects)
  }

  mutating func sendEnd(_ at: Int64, _ effects: inout Effects) {
    effects.sent.append(.end)
    endSentAt = at
  }

  // The take ends: every word shown is saved as it arrived, and the mark clears once every session has answered, or stays for the recovery.
  mutating func finish(_ effects: inout Effects) {
    if microphone { effects.orders.append(.microphone(.closed)) }
    for index in sessions.indices { sessions[index].arrived = true }
    phase = .ended
    microphone = false
    bridge = nil
    endSentAt = nil
    reading = TakeRecovery.Reading()
    let unanswered = sessions.contains { !$0.answered }
    guard fits else { return effects.save(SaveSpoken(day: day, body: nil, mark: unanswered ? mark : nil)) }
    save(clearing: !unanswered, &effects)
  }

  // A lost session's result, read as a recovery reads one: its text replaces its part, or its words stand as they arrived.
  mutating func result(_ answer: ResultAnswer, of callId: String, at: Int64, _ effects: inout Effects) {
    guard phase != .ended, reading.calls.contains(callId), let index = sessions.firstIndex(where: { $0.callId == callId }) else { return }
    let outcome = reading.answer(answer, of: callId, at: at)
    if outcome == .again { return }
    sessions[index].answered = true
    sessions[index].arrived = true
    if case .text(let text) = outcome { place(text, in: index) }
    if fits { save(&effects) }
  }

  mutating func fire(_ deadline: Deadline, _ effects: inout Effects) {
    switch deadline.kind {
    case .dayEnd: end(deadline.at, because: .dayEnd, &effects)
    case .limit: end(deadline.at, because: .limit, &effects)
    case .poll(let callId): effects.orders.append(reading.readAgain(callId))
    case .retry:
      bridge?.retryAt = nil
      bridge?.refusal = nil
      current.door = true
      effects.orders.append(.open(callId: current.callId))
    case .openWait:
      closeDoor(&effects)
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      stop(.refused)
    case .bridgeWait:
      closeDoor(&effects)
      current.answered = true
      because(.bridge, code: bridge?.refusal)
      finish(&effects)
    case .endWait:
      closeDoor(&effects)
      current.lost = true
      finish(&effects)
    case .expiry: break
    }
  }

  func closeDoor(_ effects: inout Effects) {
    if current.door { effects.orders.append(.close(callId: current.callId)) }
  }

  // §5.4 step 4: once, after the end, while the page's text has the digest of the page as the take or its recovery last saved it.
  mutating func undo(whilePage digest: String, _ effects: inout Effects) -> Bool {
    guard phase == .ended, !undone, !sessions.isEmpty else { return false }
    undone = true
    guard TalkMark.digest(of: effects.stored.page?.body ?? "") == digest else { return false }
    effects.save(SaveSpoken(day: day, body: before, source: found?.source ?? "typed", mark: nil, whilePage: digest))
    written = before
    shownAfter = before
    return true
  }

  public var description: String { "Take(\(phase.rawValue), \(sessions.count) sessions, \(captured) frames)" }
}

// §5.6 the same step for a mark with no take in memory, and the one home of the rules for reading a session's result.
public struct TakeRecovery: Sendable, LengthsOnly {
  public static let resultPoll: Int64 = 5_000
  public static let recoverFor: Int64 = 600_000

  // §5.5 step 5: the sessions whose results are still to come, in the mark's order, when each is read again, and those once answered gone.
  struct Reading: Sendable {
    enum Outcome: Equatable { case text(String), kept, again }
    var calls: [String] = []
    var polls: [String: Int64] = [:]
    var gone: Set<String> = []

    // A message gives the text; `conflict` and a failed read are read again; a first `result_gone` once more; `call_unknown` and a second keep the part.
    mutating func answer(_ answer: ResultAnswer, of callId: String, at: Int64) -> Outcome {
      switch answer {
      case .message(let text):
        stop(callId)
        return .text(text)
      case .callUnknown:
        stop(callId)
        return .kept
      case .resultGone where gone.contains(callId):
        stop(callId)
        return .kept
      case .resultGone, .conflict, .unread:
        if answer == .resultGone { gone.insert(callId) }
        polls[callId] = at + TakeRecovery.resultPoll
        return .again
      }
    }

    mutating func stop(_ callId: String) {
      calls.removeAll { $0 == callId }
      polls[callId] = nil
    }

    mutating func readAgain(_ callId: String) -> TakeOrder {
      polls[callId] = nil
      return .read(callId: callId)
    }

    func deadlines(in order: [String]) -> [Deadline] {
      polls.map { Deadline(at: $0.value, kind: .poll(callId: $0.key), session: order.firstIndex(of: $0.key) ?? 0) }
    }
  }

  public private(set) var phase = TakePhase.recovering
  public private(set) var recovered: RecoveryEnd?
  let zone: any Zone
  var mark: TalkMark?
  var reading = Reading()
  var answered = 0
  // The page's text as this recovery last wrote it.
  var written: String?

  // A recovery begins from the mark and the page as stored: no mark does nothing, a mark of another day or of no session is dropped, and each session heard within RECOVER_FOR is read.
  init(at: Int64, in zone: any Zone, _ effects: inout Effects) {
    self.zone = zone
    mark = effects.stored.mark
    guard let mark else {
      end(.dropped)
      return
    }
    guard mark.day == LocalDay(Instant(ms: at), in: zone).text, !mark.sessions.isEmpty else {
      drop(at, &effects)
      return
    }
    for session in mark.sessions where at < session.heardAt + Self.recoverFor {
      reading.calls.append(session.callId)
      effects.orders.append(.read(callId: session.callId))
    }
    settle(at, &effects)
  }

  var deadlines: [Deadline] {
    guard phase == .recovering, let mark else { return [] }
    let order = mark.sessions.map(\.callId)
    return reading.deadlines(in: order) + mark.sessions.enumerated().filter { reading.calls.contains($0.element.callId) }.map {
      Deadline(at: $0.element.heardAt + Self.recoverFor, kind: .expiry(callId: $0.element.callId), session: $0.offset)
    }
  }

  mutating func end(_ cause: RecoveryEnd.Cause) {
    phase = .recovered
    reading = Reading()
    recovered = RecoveryEnd(cause: cause, answered: answered)
  }

  mutating func drop(_ at: Int64, _ effects: inout Effects) {
    effects.save(SaveSpoken(day: LocalDay(Instant(ms: at), in: zone), body: nil, mark: nil))
    end(.dropped)
  }

  mutating func settle(_ at: Int64, _ effects: inout Effects) {
    guard phase == .recovering, reading.calls.isEmpty else { return }
    effects.save(SaveSpoken(day: LocalDay(Instant(ms: at), in: zone), body: nil, mark: nil))
    end(.recovered)
  }

  // Every step checks the day first, so an answer after midnight finds the mark cleared.
  mutating func checkDay(_ at: Int64, _ effects: inout Effects) {
    guard phase == .recovering, let mark, mark.day != LocalDay(Instant(ms: at), in: zone).text else { return }
    drop(at, &effects)
  }

  mutating func fire(_ deadline: Deadline, _ effects: inout Effects) {
    switch deadline.kind {
    case .poll(let callId): effects.orders.append(reading.readAgain(callId))
    case .expiry(let callId):
      reading.stop(callId)
      settle(deadline.at, &effects)
    case .dayEnd, .limit, .openWait, .bridgeWait, .endWait, .retry: break
    }
  }

  // A session's text replaces its part while the page has the mark's digest, in one guarded write that also clears the mark when it is the last answer.
  mutating func result(_ answer: ResultAnswer, of callId: String, at: Int64, _ effects: inout Effects) {
    guard phase == .recovering, let mark, reading.calls.contains(callId) else { return }
    let outcome = reading.answer(answer, of: callId, at: at)
    guard case .text(let text) = outcome else { return settle(at, &effects) }
    answered += 1
    let stored = effects.stored.page?.body ?? ""
    guard TalkMark.digest(of: stored) == mark.pageDigest, let index = mark.sessions.firstIndex(where: { $0.callId == callId }) else {
      return settle(at, &effects)
    }
    var passage = Passage(reading: stored, by: mark)
    passage.parts[index] = [Passage.Words(text)]
    guard let page = passage.page, page.utf8.count <= JournalRules.body.max else { return settle(at, &effects) }
    let saved = mark.saving(page, parts: passage.savedParts)
    let last = reading.calls.isEmpty
    effects.save(SaveSpoken(day: LocalDay(Instant(ms: at), in: zone), body: page, mark: last ? nil : saved, whilePage: mark.pageDigest))
    self.mark = saved
    written = page
    if last { end(.recovered) }
  }

  public var description: String { "TakeRecovery(\(phase.rawValue), \(reading.calls.count) reading, \(answered) answered)" }
}

// Talk in the journal room: the take a press began and the recovery of a mark, which of the two acts, and the one step the driver hands every input to.
public struct Talk: Sendable, LengthsOnly {
  // The page and the mark as stored at an instant: today's page as this device holds it, and the device row `talkTake`.
  public struct Stored: Sendable, LengthsOnly {
    public var page: PageDocument?
    public var mark: TalkMark?

    public init(page: PageDocument?, mark: TalkMark?) {
      self.page = page; self.mark = mark
    }

    public init(_ read: Reader) throws {
      page = try JournalWriteState(read, day: read.moment.today).held
      mark = try read.device(TalkMark.key).flatMap { $0.isNull ? nil : try TalkMark(json: $0) }
    }

    // What a save leaves standing, as SaveSpoken writes it: nothing when its guard fails, else its page, gone when it holds no text, and its mark.
    mutating func apply(_ save: SaveSpoken) {
      guard save.admits(page?.body ?? "") else { return }
      if let body = save.body {
        page = Passage.holdsText(body) ? PageDocument(body: body, mood: page?.mood, energy: page?.energy, source: save.source) : nil
      }
      mark = save.mark
    }

    public var description: String { "Stored(\(page.map { "\($0.body.utf8.count) bytes" } ?? "no page"), \(mark == nil ? "no mark" : "a mark"))" }
  }

  enum Acting: Sendable { case take, recovery }

  public private(set) var take: Take?
  public private(set) var recovery: TakeRecovery?
  let zone: any Zone
  var acting: Acting?

  public init(zone: any Zone) { self.zone = zone }

  // One input at its instant: the deadlines due by then take effect first, in their order, then the input is read.
  public mutating func step(_ input: TakeInput, at: Int64, stored: Stored, minting mint: () -> String) -> TakeStep {
    var effects = Effects(stored: stored)
    advance(to: at, &effects)
    hand(input, at: at, minting: mint, &effects)
    let orders = effects.orders.enumerated().sorted { ($0.element.rank, $0.offset) < ($1.element.rank, $1.offset) }.map(\.element)
    switch acting {
    case .take?:
      return TakeStep(phase: take?.phase, do: orders, send: effects.sent, page: take?.shown, saves: effects.saves, wakeAt: take?.deadlines.min()?.at)
    case .recovery?:
      return TakeStep(phase: recovery?.phase, do: orders, send: effects.sent, page: ShownPage(text: effects.stored.page?.body ?? ""),
                      saves: effects.saves, wakeAt: recovery?.deadlines.min()?.at)
    case nil:
      return TakeStep(phase: nil, do: orders, send: effects.sent, page: nil, saves: effects.saves, wakeAt: nil)
    }
  }

  mutating func advance(to at: Int64, _ effects: inout Effects) {
    switch acting {
    case .take?:
      while let due = take?.deadlines.filter({ $0.at <= at }).min() { take?.fire(due, &effects) }
    case .recovery?:
      recovery?.checkDay(at, &effects)
      while let due = recovery?.deadlines.filter({ $0.at <= at }).min() { recovery?.fire(due, &effects) }
    case nil: break
    }
  }

  mutating func hand(_ input: TakeInput, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    switch input {
    case .press: press(at, minting: mint, &effects)
    case .recover: recover(at, &effects)
    case .undo: undo(&effects)
    case .frames(let energies):
      for (index, energy) in energies.enumerated() {
        if index > 0 { advance(to: at + Take.frame * Int64(index), &effects) }
        take?.capture(energy, &effects)
      }
    case .result(let callId, let answer) where acting == .recovery: recovery?.result(answer, of: callId, at: at, &effects)
    case .result(let callId, let answer): take?.result(answer, of: callId, at: at, &effects)
    case .end: take?.end(at, because: .person, &effects)
    case .background: take?.end(at, because: .background, &effects)
    case .microphoneTaken: take?.end(at, because: .microphone, &effects)
    case .captureFailed: take?.end(at, because: .capture, &effects)
    case .heard(let callId, let message): take?.heard(message, from: callId, at: at, minting: mint, &effects)
    case .lost(let callId): take?.lost(callId, at: at, minting: mint, &effects)
    case .unopened(let callId, let code): take?.unopened(callId, code: code, &effects)
    case .unreadable(let callId): take?.unreadable(callId, &effects)
    case .clock: break
    }
  }

  // A press while a take runs or is still ending is no press; one that opens a take ends a recovery under way, and one that opens none leaves whatever acts.
  mutating func press(_ at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    if let take, take.phase != .ended { return }
    let pressed = Take(at: at, in: zone, minting: mint, &effects)
    take = pressed
    if pressed.phase == .ended && acting != nil { return }
    if recovery?.phase == .recovering { recovery?.end(.press) }
    acting = .take
  }

  // A recovery never starts while a take is in memory and has not ended.
  mutating func recover(_ at: Int64, _ effects: inout Effects) {
    if let take, take.phase != .ended { return }
    recovery = TakeRecovery(at: at, in: zone, &effects)
    acting = .recovery
  }

  // Undo's guard is the page as the recovery that followed the take last wrote it, or else as the take did; an Undo that writes ends that recovery.
  mutating func undo(_ effects: inout Effects) {
    guard let written = take?.written else { return }
    let followed = acting == .recovery ? recovery?.written : nil
    guard take?.undo(whilePage: TalkMark.digest(of: followed ?? written), &effects) == true else { return }
    if acting == .recovery && recovery?.phase == .recovering { recovery?.end(.undo) }
  }

  public var description: String {
    "Talk(\(take.map { "\($0)" } ?? "no take"), \(recovery.map { "\($0)" } ?? "no recovery"))"
  }
}

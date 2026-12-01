import DomainKit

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

// §5.4 step 4: what an ended take's Undo restores, and the page's text as the take or the recovery after it last saved it.
struct TakeUndo: Sendable {
  let day: LocalDay
  let restores: PageDocument?
  var saved: String
  // The take's own sessions: a recovery is the take's, and moves its guard, only while every session it reads is one of them.
  let calls: [String]

  // Undo is offered only while the page differs from the page the take found, byte for byte.
  var offered: Bool { !saved.utf8.elementsEqual((restores?.body ?? "").utf8) }

  func isRecovered(by recovery: TakeRecovery) -> Bool {
    recovery.mark?.sessions.allSatisfy { calls.contains($0.callId) } ?? false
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
  // How long before the phone's midnight a take's day ends, so that a save ordered at its last deadline commits inside the day when its wake is late.
  public static let dayMargin: Int64 = 5_000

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
    // The turns, and the last text, whose words the store holds.
    var stored: Set<Int> = []
    var lastStored = false

    var words: [Passage.Words] {
      if let last { return [Passage.Words(last)] }
      return turns.sorted { $0.key < $1.key }.map { Passage.Words($0.value.text, unsettled: !$0.value.settled && !arrived) }
    }

    // Words are shown settled only while the store holds them.
    var shownWords: [Passage.Words] {
      if let last { return [Passage.Words(last, unsettled: !lastStored)] }
      return turns.sorted { $0.key < $1.key }.map { Passage.Words($0.value.text, unsettled: !arrived && !($0.value.settled && stored.contains($0.key))) }
    }
  }

  // What a save replaced, which `unsaved` gives back: the take it was of, each session's part and stored words, and the page as saved before it.
  struct Stash: Sendable {
    let pressedAt: Int64
    let sessions: [(saved: String, stored: Set<Int>, lastStored: Bool)]
    let written: String
    let wrote: Bool
    let pageSaved: Bool
  }

  // A connection lost and the new session not yet started: its wait, a retry of a refused opening, the frames kept meanwhile, and an end owed.
  struct Bridge: Sendable {
    let endsAt: Int64
    var retryAt: Int64?
    var refusal: String?
    var kept: [(number: Int, energy: Int)] = []
    var endOwed = false
  }

  // What a save writes now: the page with every settled turn in place and each session's part. The page's size limit is this one rule.
  struct Writing {
    let page: (body: String, source: String)?
    let parts: [String]
    let holdsText: Bool

    var fits: Bool { (page?.body.utf8.count ?? 0) <= JournalRules.body.max }
  }

  public private(set) var phase = TakePhase.connecting
  // Frames captured while the microphone was open, numbered from 1.
  public private(set) var captured = 0
  public let pressedAt: Int64
  // When the microphone closed for good; nil while it is open or before it opened.
  public private(set) var microphoneClosedAt: Int64?
  // The local day of its press, which its mark keeps, and the phone's offset at the latest step, by which its day's end is worked out.
  let day: LocalDay
  var offsetSeconds: Int
  // The page as the press found it, or as stored while no save of its own has written it: what Undo, and a passage emptied after a save, return to.
  var found: PageDocument?
  var before: String
  var sessions: [Session] = []
  var reading = TakeRecovery.Reading()
  var bridge: Bridge?
  var endSentAt: Int64?
  var cause: TakeEnd.Cause?
  var code: String?
  var bridges = 0
  var full = false
  var wrote = false
  // Whether a save of its own has written the page; until one has, the store's word that a save did not land gives it its head again.
  var pageSaved = false
  // The Undo it offers once it has ended, which the room takes.
  var offer: TakeUndo?
  // The page's text as the take last saved it, or found it before any save.
  var written: String
  // The page's text as the take last wrote it, shown once it has ended.
  var shownAfter: String

  // The press reads the page once; within END_WAIT of the day's end, or on a page with no room for the blank line and one byte, nothing opens and nothing is written.
  init(at: Int64, offsetSeconds: Int, minting mint: () -> String, _ effects: inout Effects) {
    pressedAt = at
    day = LocalDay(Instant(ms: at), offsetSeconds: offsetSeconds)
    self.offsetSeconds = offsetSeconds
    found = effects.held.page
    before = effects.held.text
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

  // The instant the take must end by: TAKE_MAX after the press, or END_WAIT before its day's end where that comes first.
  public var mustEndBy: Int64 { min(pressedAt + Self.takeMax, dayEndsAt - Self.endWait) }

  // Its day's end: the phone's midnight that ends the day of its press, by the latest step's offset, less DAY_MARGIN.
  var dayEndsAt: Int64 {
    (Int64(Self.epoch.days(until: day)) + 1) * 86_400_000 - Int64(offsetSeconds) * 1_000 - Self.dayMargin
  }

  static let epoch = LocalDay(Instant(ms: 0), offsetSeconds: 0)

  public var end: TakeEnd? {
    guard phase == .ended, let cause else { return nil }
    let heard = sessions.last.map { $0.started && $0.answered && !$0.lost } ?? false
    let turns = sessions.map { $0.turns.values.filter { Passage.holdsText($0.text) }.count }.reduce(0, +)
    return TakeEnd(cause: cause, code: code, heard: heard, turns: turns, commits: sessions.map(\.commits).reduce(0, +), bridges: bridges)
  }

  var microphoneOpen: Bool { phase == .listening || phase == .bridging }

  var current: Session {
    get { sessions[sessions.count - 1] }
    set { sessions[sessions.count - 1] = newValue }
  }

  // The passage after the page's text; the page as found once a saved passage holds no text; no page while none was saved.
  var writing: Writing {
    let passage = Passage(after: before, parts: sessions.map { full && $0.last == nil ? [Passage.Words($0.saved)] : $0.words })
    if let text = passage.page { return Writing(page: (text, "spoken"), parts: passage.savedParts, holdsText: true) }
    return Writing(page: wrote ? (before, found?.source ?? "typed") : nil, parts: passage.savedParts, holdsText: false)
  }

  var mark: TalkMark {
    TalkMark(day: day.text, bytesBefore: Passage(after: before).head.utf8.count, pageDigest: TalkMark.digest(of: written),
             sessions: sessions.map { TalkMark.Session(callId: $0.callId, bytesSaved: $0.saved.utf8.count, heardAt: $0.heardAt) })
  }

  // Once it has ended, or the page is full, it shows a page, whose passage it lights only while that page is its own as it last saved it.
  var shown: ShownPage {
    let passage = Passage(after: before, parts: sessions.map(\.shownWords))
    guard phase == .ended || full else { return passage.shown }
    return ShownPage(text: shownAfter, passage: shownAfter.utf8.elementsEqual(written.utf8) ? passage.range(in: shownAfter) : nil)
  }

  var deadlines: [Deadline] {
    guard phase != .ended else { return [] }
    var due = reading.deadlines(in: sessions.map(\.callId))
    if phase != .ending {
      due += [Deadline(at: dayEndsAt - Self.endWait, kind: .dayEnd), Deadline(at: pressedAt + Self.takeMax, kind: .limit)]
    }
    if phase == .connecting { due.append(Deadline(at: pressedAt + Self.openWait, kind: .openWait)) }
    if let bridge { due.append(Deadline(at: bridge.endsAt, kind: .bridgeWait)) }
    if let retryAt = bridge?.retryAt { due.append(Deadline(at: retryAt, kind: .retry)) }
    if let endSentAt { due.append(Deadline(at: min(endSentAt + Self.endWait, dayEndsAt), kind: .endWait)) }
    return due
  }

  var wakeAt: Int64? { deadlines.min()?.at }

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

  // One save: the page and each part as `writing` gives them, and the mark or its clear; the caller has asked whether it fits.
  mutating func save(_ writing: Writing, clearing clear: Bool = false, _ effects: inout Effects) {
    let stash = Stash(pressedAt: pressedAt, sessions: sessions.map { ($0.saved, $0.stored, $0.lastStored) }, written: written, wrote: wrote, pageSaved: pageSaved)
    for (index, part) in writing.parts.enumerated() {
      sessions[index].saved = part
      sessions[index].stored = Set(sessions[index].turns.filter { $0.value.settled }.keys)
      sessions[index].lastStored = sessions[index].last != nil
    }
    if let page = writing.page {
      written = page.body
      wrote = writing.holdsText
      pageSaved = true
      shownAfter = Passage.holdsText(page.body) ? page.body : ""
    }
    effects.save(SaveSpoken(day: day, body: writing.page?.body, source: writing.page?.source ?? "spoken", mark: clear ? nil : mark), changing: .take(stash))
  }

  mutating func capture(_ energy: Int, _ effects: inout Effects) {
    guard microphoneOpen else { return }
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
    guard !current.started else { return defect(at, &effects) }
    current.started = true
    let held = bridge
    bridge = nil
    if sessions.count == 1 {
      effects.orders.append(.microphone(.open))
      phase = .listening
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
    let writing = self.writing
    guard writing.fits else {
      full = true
      return end(at, because: .pageFull, &effects)
    }
    save(writing, &effects)
  }

  // A session's last message places its text; a provider's failure while listening is bridged, anything else after `started` ends the take.
  mutating func lastMessage(code: String?, text: String, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    guard current.started else { return refused(code, at: at, &effects) }
    place(text, in: sessions.count - 1)
    if code == "provider_failed" && phase == .listening { return bridge(afterFailureAt: at, minting: mint, &effects) }
    because(.service, code: code)
    finish(at: at, &effects)
  }

  // A session's last text replaces its part only when the page then fits; else its part stands as stored.
  mutating func place(_ text: String, in index: Int) {
    sessions[index].last = text
    sessions[index].answered = true
    sessions[index].lastStored = false
    guard !writing.fits else { return }
    sessions[index].last = sessions[index].saved
    sessions[index].lastStored = true
  }

  // A bridge's session refused `concurrency_exhausted` is opened again BRIDGE_RETRY later; a retry at or past the wait's end never comes, the wait's end coming first.
  mutating func refused(_ code: String?, at: Int64, _ effects: inout Effects) {
    current.door = false
    guard code == "concurrency_exhausted", sessions.count > 1, bridge != nil else { return giveUp(code, at: at, &effects) }
    bridge?.refusal = code
    bridge?.retryAt = at + Self.bridgeRetry
  }

  // A first session refused clears the mark, since nothing was recorded; a bridge's ends the take with its words.
  mutating func giveUp(_ code: String?, at: Int64, _ effects: inout Effects) {
    guard sessions.count > 1 else {
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(.refused, code: code)
    }
    current.answered = true
    because(.bridge, code: code)
    finish(at: at, &effects)
  }

  mutating func unopened(_ callId: String, code: String, at: Int64, _ effects: inout Effects) {
    guard phase != .ended, let session = sessions.last, session.callId == callId, !session.started else { return }
    current.door = false
    giveUp(code, at: at, &effects)
  }

  mutating func unreadable(_ callId: String, at: Int64, _ effects: inout Effects) {
    guard hears(callId) else { return }
    defect(at, &effects)
  }

  // A defect closes the connection; before `started` it clears the mark, after it the words shown are saved and the mark stays.
  mutating func defect(_ at: Int64, _ effects: inout Effects) {
    effects.orders.append(.close(callId: current.callId))
    if phase == .connecting {
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(.defect)
    }
    current.lost = true
    because(.defect)
    finish(at: at, &effects)
  }

  mutating func lost(_ callId: String, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    guard hears(callId) else { return }
    current.lost = true
    current.door = false
    if phase == .connecting {
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(.refused)
    }
    if endSentAt != nil { return finish(at: at, &effects) }
    bridge(afterLossAt: at, minting: mint, &effects)
  }

  // §5.5: a lost session is read for its words, and the take bridges to a new session, which the mark gains in a write of its own.
  mutating func bridge(afterLossAt at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    let lost = current
    guard opensBridge(at, minting: mint, &effects) else { return }
    reading.calls.append(lost.callId)
    effects.orders.append(.read(callId: lost.callId))
    effects.save(SaveSpoken(day: day, body: nil, mark: mark))
  }

  // A provider's failure while listening gave the session's words in its last message: the take bridges, and saves them with the mark where the page fits.
  mutating func bridge(afterFailureAt at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    guard opensBridge(at, minting: mint, &effects) else { return }
    let writing = self.writing
    guard writing.fits else { return effects.save(SaveSpoken(day: day, body: nil, mark: mark)) }
    save(writing, &effects)
  }

  // A new session under a new callId, MAX_BRIDGES times at most; a loss past them ends the take with its words.
  mutating func opensBridge(_ at: Int64, minting mint: () -> String, _ effects: inout Effects) -> Bool {
    guard bridges < Self.maxBridges else {
      because(.bridge)
      finish(at: at, &effects)
      return false
    }
    bridges += 1
    open(at, minting: mint, &effects)
    bridge = Bridge(endsAt: bridge?.endsAt ?? at + Self.bridgeWait, kept: bridge?.kept ?? [], endOwed: bridge?.endOwed ?? false)
    if phase == .listening { phase = .bridging }
    return true
  }

  // An end: the microphone closes and `end` is sent, after the kept frames where a bridge is under way; before `started` the connection closes and the mark clears.
  mutating func end(_ at: Int64, because cause: TakeEnd.Cause, _ effects: inout Effects) {
    if cause == .background && bridge != nil { return leaveBridge(at, &effects) }
    guard phase != .ending && phase != .ended else { return }
    if phase == .connecting {
      effects.orders.append(.close(callId: current.callId))
      effects.save(SaveSpoken(day: day, body: nil, mark: nil))
      return stop(cause)
    }
    because(cause)
    effects.orders.append(.microphone(.closed))
    microphoneClosedAt = at
    phase = .ending
    guard bridge == nil else {
      bridge?.endOwed = true
      return
    }
    sendEnd(at, &effects)
  }

  // INV-3, R-8: a bridge does not go on in the background; its kept frames are dropped, its opening closed, and the take ends with its words.
  mutating func leaveBridge(_ at: Int64, _ effects: inout Effects) {
    closeDoor(&effects)
    current.lost = true
    current.door = false
    because(.background)
    finish(at: at, &effects)
  }

  mutating func sendEnd(_ at: Int64, _ effects: inout Effects) {
    effects.sent.append(.end)
    endSentAt = at
  }

  // The take ends: every word shown is saved as it arrived, the mark clears once all have answered or stays for the recovery, and its Undo is offered.
  mutating func finish(at: Int64, _ effects: inout Effects) {
    if microphoneOpen {
      effects.orders.append(.microphone(.closed))
      microphoneClosedAt = at
    }
    for index in sessions.indices { sessions[index].arrived = true }
    phase = .ended
    bridge = nil
    endSentAt = nil
    reading = TakeRecovery.Reading()
    let unanswered = sessions.contains { !$0.answered }
    let writing = self.writing
    if writing.fits {
      save(writing, clearing: !unanswered, &effects)
    } else {
      effects.save(SaveSpoken(day: day, body: nil, mark: unanswered ? mark : nil))
    }
    offer = undo
  }

  // Its Undo as it now stands.
  var undo: TakeUndo { TakeUndo(day: day, restores: found, saved: written, calls: sessions.map(\.callId)) }

  // A lost session's result, read as a recovery reads one: its text replaces its part, or its words stand as they arrived.
  mutating func result(_ answer: ResultAnswer, of callId: String, at: Int64, _ effects: inout Effects) {
    guard phase != .ended, reading.calls.contains(callId), let index = sessions.firstIndex(where: { $0.callId == callId }) else { return }
    let outcome = reading.answer(answer, of: callId, at: at)
    if outcome == .again { return }
    sessions[index].answered = true
    sessions[index].arrived = true
    if case .text(let text) = outcome { place(text, in: index) }
    let writing = self.writing
    if writing.fits { save(writing, &effects) }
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
      finish(at: deadline.at, &effects)
    case .endWait:
      closeDoor(&effects)
      current.lost = true
      finish(at: deadline.at, &effects)
    case .expiry: break
    }
  }

  func closeDoor(_ effects: inout Effects) {
    if current.door { effects.orders.append(.close(callId: current.callId)) }
  }

  // A step outside its day writes no page: a running or ending take ends there, `dayEnd`, waits for nothing, shows the page as stored, and clears its mark.
  mutating func leaveDay(_ at: Int64, in today: LocalDay, showing page: String, _ effects: inout Effects) {
    guard phase != .ended else { return }
    because(.dayEnd)
    if microphoneOpen {
      effects.orders.append(.microphone(.closed))
      microphoneClosedAt = at
    }
    if phase == .listening { effects.sent.append(.end) }
    closeDoor(&effects)
    for index in sessions.indices { sessions[index].arrived = true }
    phase = .ended
    bridge = nil
    endSentAt = nil
    reading = TakeRecovery.Reading()
    effects.save(SaveSpoken(day: today, body: nil, mark: nil))
    shownAfter = page
  }

  // After an Undo the take shows the page as it was restored.
  mutating func undone(showing page: String) {
    shownAfter = page
  }

  // A save of the step before did not land: the take believes what the store held before its first save that did not, and shows the stored page.
  mutating func unsaved(_ held: HeldPage, restoring stash: Stash?) {
    if let stash {
      for (index, kept) in zip(sessions.indices, stash.sessions) {
        sessions[index].saved = kept.saved
        sessions[index].stored = kept.stored
        sessions[index].lastStored = kept.lastStored
      }
      written = stash.written
      wrote = stash.wrote
      pageSaved = stash.pageSaved
    }
    // A take that has saved no page of its own reads its head again from the page the store holds, as at its press.
    if !pageSaved {
      found = held.page
      before = held.text
      written = before
    }
    if stash != nil, phase == .ended { offer = undo }
    shownAfter = held.text
  }

  public var description: String { "Take(\(phase.rawValue), \(sessions.count) sessions, \(captured) frames)" }
}

// §5.6 a recovery of a mark with no take in memory, and the one home of the rules for reading a session's result.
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
  // The phone's offset at the latest step, by which it reads the day.
  var offsetSeconds: Int
  var mark: TalkMark?
  var reading = Reading()
  var answered = 0

  // From the mark and the page as held: no mark does nothing; one of another day, of no session or that misfits is dropped; the rest are read, unless in flight.
  init(at: Int64, offsetSeconds: Int, inFlight: Set<String> = [], _ effects: inout Effects) {
    self.offsetSeconds = offsetSeconds
    mark = effects.held.mark
    guard let mark else {
      end(.dropped)
      return
    }
    let misfit = TalkMark.digest(of: effects.held.text) == mark.pageDigest && Passage(reading: effects.held.text, by: mark) == nil
    guard mark.day == day(at).text, !mark.sessions.isEmpty, !misfit else {
      drop(at, &effects)
      return
    }
    for session in mark.sessions where at < session.heardAt + Self.recoverFor {
      reading.calls.append(session.callId)
      if !inFlight.contains(session.callId) { effects.orders.append(.read(callId: session.callId)) }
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

  var wakeAt: Int64? { deadlines.min()?.at }

  // A recovery shows the page as held, and where it is lit the take's passage, as its mark's head and lengths place it in that page.
  func shown(_ held: HeldPage, lit: Bool) -> ShownPage {
    guard lit, let mark, let passage = Passage(reading: held.text, by: mark) else { return ShownPage(text: held.text) }
    return ShownPage(text: held.text, passage: passage.range(in: held.text))
  }

  func day(_ at: Int64) -> LocalDay { LocalDay(Instant(ms: at), offsetSeconds: offsetSeconds) }

  mutating func end(_ cause: RecoveryEnd.Cause) {
    phase = .recovered
    reading = Reading()
    recovered = RecoveryEnd(cause: cause, answered: answered)
  }

  mutating func drop(_ at: Int64, _ effects: inout Effects) {
    effects.save(SaveSpoken(day: day(at), body: nil, mark: nil))
    end(.dropped)
  }

  mutating func settle(_ at: Int64, _ effects: inout Effects) {
    guard phase == .recovering, reading.calls.isEmpty else { return }
    effects.save(SaveSpoken(day: day(at), body: nil, mark: nil))
    end(.recovered)
  }

  // Every step checks the day first, so an answer after midnight finds the mark cleared.
  mutating func checkDay(_ at: Int64, _ effects: inout Effects) {
    guard phase == .recovering, let mark, mark.day != day(at).text else { return }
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

  // A session's answer, and the page it wrote, if any; the mark's clearing after the last answer is a write of its own, under no guard.
  mutating func result(_ answer: ResultAnswer, of callId: String, at: Int64, _ effects: inout Effects) -> String? {
    guard phase == .recovering, let mark, reading.calls.contains(callId) else { return nil }
    guard case .text(let text) = reading.answer(answer, of: callId, at: at) else {
      settle(at, &effects)
      return nil
    }
    answered += 1
    let written = replace(callId, with: text, in: mark, at: at, &effects)
    settle(at, &effects)
    return written
  }

  // While the page has the mark's digest, the session's part is replaced by its text in a write guarded by that digest; a mark that does not fit is dropped.
  mutating func replace(_ callId: String, with text: String, in mark: TalkMark, at: Int64, _ effects: inout Effects) -> String? {
    let held = effects.held.text
    guard TalkMark.digest(of: held) == mark.pageDigest, let index = mark.sessions.firstIndex(where: { $0.callId == callId }) else { return nil }
    guard var passage = Passage(reading: held, by: mark) else {
      drop(at, &effects)
      return nil
    }
    passage.parts[index] = [Passage.Words(text)]
    guard let page = passage.page, page.utf8.count <= JournalRules.body.max else { return nil }
    let saved = TalkMark(mark, saving: page, parts: passage.savedParts)
    effects.save(SaveSpoken(day: day(at), body: page, mark: saved, whilePage: mark.pageDigest))
    self.mark = saved
    return page
  }

  // Whether a mark is the one it reads: the same sessions, each last heard at the same instant.
  func names(_ other: TalkMark) -> Bool {
    guard let mark else { return false }
    return mark.sessions.map(\.callId) == other.sessions.map(\.callId) && mark.sessions.map(\.heardAt) == other.sessions.map(\.heardAt)
  }

  // The sessions it has ordered read and awaits, with no read again pending.
  var inFlight: Set<String> { Set(reading.calls.filter { reading.polls[$0] == nil }) }

  // A session whose answer was not written is read again at an instant.
  mutating func read(_ callId: String, againAt at: Int64) {
    reading.polls[callId] = at
  }

  public var description: String { "TakeRecovery(\(phase.rawValue), \(reading.calls.count) reading, \(answered) answered)" }
}

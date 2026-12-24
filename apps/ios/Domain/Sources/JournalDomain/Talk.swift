import DomainKit
import SyncCore

// INV-4: a Talk value that holds a person's words, a level or a callId shows lengths and counts alone when it is printed, dumped or named in a failed test.
public protocol LengthsOnly: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {}

extension LengthsOnly {
  public var debugDescription: String { description }
  public var customMirror: Mirror { Mirror(self, children: [:]) }
}

// One input of a step, by the stories' names: the person's, the device's, the service's, the connection's, a result read's, the room's or the clock's.
public enum TakeInput: Sendable, LengthsOnly {
  // A slow open's press, once §4's check has passed and the room has saved the page; a quick open's touch (D-7), and its check.
  case press, listen
  case checked(passed: Bool)
  case end, undo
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
  // The store's: a save the step before ordered did not commit; the step is given the page and the mark as the store now holds them.
  case unsaved

  public var description: String {
    switch self {
    case .press: "press"
    case .listen: "listen"
    case .checked(let passed): passed ? "checked" : "checked(refused)"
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
    case .unsaved: "unsaved"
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
public enum TakeOrder: Sendable, Equatable, LengthsOnly {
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

// What a part shows: the page's text, a UTF-16 range for each turn shown and not saved, the range of the take's passage, nil where none is shown,
// and the page as saved, which holds none of the unsettled words.
public struct ShownPage: Sendable, Equatable, LengthsOnly {
  public let text: String
  public let unsettled: [Range<Int>]
  public let passage: Range<Int>?
  public let saved: String

  public init(text: String, unsettled: [Range<Int>], passage: Range<Int>?, saved: String) {
    self.text = text; self.unsettled = unsettled; self.passage = passage; self.saved = saved
  }

  // A page whose every word is saved.
  public init(text: String, passage: Range<Int>? = nil) {
    self.init(text: text, unsettled: [], passage: passage, saved: text)
  }

  public var description: String { "ShownPage(\(text.utf8.count) bytes, \(unsettled.count) unsettled\(passage == nil ? "" : ", a passage"))" }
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
  public enum Cause: String, Sendable, CaseIterable {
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
  public enum Cause: String, Sendable, CaseIterable { case recovered, dropped, press, undo }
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
  var held: HeldPage
  var ledger = Ledger()

  // One save, and what it changes in what a part believes, which the store's word that it did not land takes back.
  mutating func save(_ save: SaveSpoken, changing belief: Ledger.Belief? = nil) {
    if let belief { ledger.note(belief, save: saves.count) }
    saves.append(save)
    held = held.applying(save)
    ledger.leaves.append(held)
  }

  mutating func sendAudio(_ number: Int) {
    guard case .audio(let range)? = sent.last, range.upperBound == number - 1 else { return sent.append(.audio(number...number)) }
    sent[sent.count - 1] = .audio(range.lowerBound...number)
  }

  // The step's orders by kind, each once; an open and a close of one callId cancel, so no door opens for a session the same step closed.
  var listed: [TakeOrder] {
    let opened = Set(orders.compactMap { order -> String? in if case .open(let callId) = order { callId } else { nil } })
    let closed = Set(orders.compactMap { order -> String? in if case .close(let callId) = order { callId } else { nil } })
    var kept: [TakeOrder] = []
    for order in orders where !kept.contains(order) {
      switch order {
      case .open(let callId), .close(let callId): if opened.contains(callId) && closed.contains(callId) { continue }
      case .microphone, .read: break
      }
      kept.append(order)
    }
    return kept.enumerated().sorted { ($0.element.rank, $0.offset) < ($1.element.rank, $1.offset) }.map(\.element)
  }
}

// A step's saves as the store's word on them reads them: what each leaves standing, and what each changed in what a part believes.
struct Ledger: Sendable {
  enum Belief: Sendable {
    // A take's save: what the take believed the store held before it.
    case take(Take.Stash)
    // An Undo's save: the offer it spent, and the recovery it ended as that recovery was.
    case undo(TakeUndo, ended: TakeRecovery?)
    // A recovery's write of an answer: the recovery as it was before the answer, and the Undo's guard before the write moved it.
    case answer(callId: String, before: TakeRecovery, guarded: String?)
  }

  var leaves: [HeldPage] = []
  var changes: [(save: Int, belief: Belief)] = []

  mutating func note(_ belief: Belief, save: Int) {
    changes.append((save, belief))
  }

  // What the saves that did not land changed, the latest first; those that landed are every save up to the last that leaves the store as it is held.
  func takenBack(by held: HeldPage) -> [Belief] {
    let landed = (leaves.lastIndex { $0.same(as: held) } ?? -1) + 1
    return changes.filter { $0.save >= landed }.reversed().map(\.belief)
  }
}

// Talk in the journal room: the take a press began, the recovery of a mark, the Undo an ended take offers, which part acts, and the one step of every input.
public struct Talk: Sendable, LengthsOnly {
  enum Acting: Sendable { case take, recovery }

  public private(set) var take: Take?
  public private(set) var recovery: TakeRecovery?
  // The phone's offset at the step being taken, which every part reads the day by.
  var offsetSeconds = 0
  var acting: Acting?
  var undoOffer: TakeUndo?
  // The step before's saves, which the store's word on them reads.
  var ledger = Ledger()

  public init() {}

  // Whether an Undo would be heard: an ended take's page, as it or the recovery after it last saved it, differs from the page it found.
  public var offersUndo: Bool { undoOffer?.offered ?? false }

  // One input at its instant and the phone's offset then: the store's word on the step before, the take's day, the deadlines due in their order, the input.
  public mutating func step(_ input: TakeInput, at: Int64, offsetSeconds: Int, held: HeldPage, minting mint: () -> String) -> TakeStep {
    var effects = Effects(held: held)
    self.offsetSeconds = offsetSeconds
    take?.offsetSeconds = offsetSeconds
    recovery?.offsetSeconds = offsetSeconds
    if case .unsaved = input { takeBack(at: at, &effects) }
    keepToDay(at: at, &effects)
    advance(to: at, &effects)
    hand(input, at: at, minting: mint, &effects)
    handBack()
    takeUndo()
    ledger = effects.ledger
    let (phase, page): (TakePhase?, ShownPage?) = switch acting {
    case .take?: (take?.phase, take?.shown(effects.held))
    case .recovery?: (recovery?.phase, recovery?.shown(effects.held, lit: lightsPassage(on: effects.held)))
    case nil: (nil, nil)
    }
    let wakeAt = [take?.wakeAt, recovery?.wakeAt].compactMap { $0 }.min()
    return TakeStep(phase: phase, do: effects.listed, send: effects.sent, page: page, saves: effects.saves, wakeAt: wakeAt)
  }

  // Every part's deadlines take effect, the take's before the recovery's at one instant: a quick open keeps while a recovery still reads.
  mutating func advance(to at: Int64, _ effects: inout Effects) {
    recovery?.checkDay(at, &effects)
    while let (part, due) = due(at: at) {
      switch part {
      case .take: take?.fire(due, &effects)
      case .recovery: recovery?.fire(due, &effects)
      }
    }
    takeUndo()
    handBack()
  }

  func due(at: Int64) -> (Acting, Deadline)? {
    let standing = (take?.deadlines ?? []).map { (Acting.take, $0) } + (recovery?.deadlines ?? []).map { (Acting.recovery, $0) }
    return standing.filter { $0.1.at <= at }.min { $0.1 < $1.1 }
  }

  // A save of the step before did not land: what each save that did not land changed is taken back, the latest first; then a recovery reads by the stored mark.
  mutating func takeBack(at: Int64, _ effects: inout Effects) {
    let held = effects.held
    var restoring: Take.Stash?
    var returned = false
    for belief in ledger.takenBack(by: held) {
      switch belief {
      case .take(let stash): restoring = stash
      case .undo(let offer, let ended):
        undoOffer = offer
        returned = true
        if let ended { recovery = ended }
      case .answer(let callId, let before, let guarded):
        recovery = before
        recovery?.read(callId, againAt: at + TakeRecovery.resultPoll)
        if let guarded { undoOffer?.saved = guarded }
      }
    }
    let pressedAt = take?.pressedAt
    take?.unsaved(held, restoring: restoring.flatMap { $0.pressedAt == pressedAt ? $0 : nil })
    takeUndo()
    if returned, let offer = undoOffer, TalkMark.digest(of: held.text) != TalkMark.digest(of: offer.saved) { undoOffer = nil }
    guard let reading = recovery, reading.phase == .recovering else { return }
    if let mark = held.mark, reading.names(mark) {
      recovery?.mark = mark
    } else {
      recovery = TakeRecovery(at: at, offsetSeconds: offsetSeconds, inFlight: reading.inFlight, &effects)
    }
  }

  // A step outside the take's day writes no page: a take running or ending ends there, and its Undo is offered no more.
  mutating func keepToDay(at: Int64, _ effects: inout Effects) {
    let today = LocalDay(Instant(ms: at), offsetSeconds: offsetSeconds)
    if let offer = undoOffer, offer.day != today { undoOffer = nil }
    if let take, take.day != today { self.take?.leaveDay(at, in: today, showing: effects.held.text, &effects) }
  }

  // A recovery lights the take's passage while it is the take's own, the take's Undo is offered, and the page is as the take or that recovery last saved it.
  func lightsPassage(on held: HeldPage) -> Bool {
    guard let offer = undoOffer, let recovery, offer.offered, offer.isRecovered(by: recovery) else { return false }
    return held.text.utf8.elementsEqual(offer.saved.utf8)
  }

  // An ended take hands the room its Undo.
  mutating func takeUndo() {
    guard let offer = take?.offer else { return }
    undoOffer = offer
    take?.offer = nil
  }

  // A take that ended having opened no session hands the room back to a recovery that still reads.
  mutating func handBack() {
    guard let take, take.phase == .ended, take.sessions.isEmpty, recovery?.phase == .recovering else { return }
    acting = .recovery
  }

  mutating func hand(_ input: TakeInput, at: Int64, minting mint: () -> String, _ effects: inout Effects) {
    switch input {
    case .press: press(at, quick: false, minting: mint, &effects)
    case .listen: press(at, quick: true, minting: mint, &effects)
    case .checked(let passed):
      guard take?.awaitsCheck == true else { break }
      take?.checked(passed, at: at, minting: mint, &effects)
      takeOver()
    case .recover: recover(at, &effects)
    case .undo: undo(&effects)
    case .frames(let energies):
      for (index, energy) in energies.enumerated() {
        if index > 0 { advance(to: at + Take.frame * Int64(index), &effects) }
        take?.capture(energy, &effects)
      }
    case .result(let callId, let answer) where recovery?.phase == .recovering:
      guard let before = recovery else { break }
      let save = effects.saves.count, guarded = undoOffer?.saved
      guard let page = recovery?.result(answer, of: callId, at: at, &effects) else { break }
      if undoOffer?.isRecovered(by: before) == true { undoOffer?.saved = page }
      effects.ledger.note(.answer(callId: callId, before: before, guarded: guarded), save: save)
    case .result(let callId, let answer): take?.result(answer, of: callId, at: at, &effects)
    case .end: take?.end(at, because: .person, &effects)
    case .background: take?.end(at, because: .background, &effects)
    case .microphoneTaken: take?.end(at, because: .microphone, &effects)
    case .captureFailed: take?.end(at, because: .capture, &effects)
    case .heard(let callId, let message): take?.heard(message, from: callId, at: at, minting: mint, &effects)
    case .lost(let callId): take?.lost(callId, at: at, minting: mint, &effects)
    case .unopened(let callId, let code): take?.unopened(callId, code: code, at: at, &effects)
    case .unreadable(let callId): take?.unreadable(callId, at: at, &effects)
    case .clock, .unsaved: break
    }
  }

  // A press during a take is none, and one that opens no take changes nothing else but what acts; a take that opens acts, and takes over once its door opens.
  mutating func press(_ at: Int64, quick: Bool, minting mint: () -> String, _ effects: inout Effects) {
    if let take, take.phase != .ended { return }
    let pressed = Take(at: at, offsetSeconds: offsetSeconds, quick: quick, minting: mint, &effects)
    take = pressed
    guard pressed.phase != .ended else {
      if acting != .recovery { acting = .take }
      return
    }
    acting = .take
    takeOver()
  }

  // §5.1 step 2: a take whose door opens withdraws Undo and ends a recovery under way; a quick open's opens once its check has passed.
  mutating func takeOver() {
    guard take?.sessions.isEmpty == false else { return }
    undoOffer = nil
    if recovery?.phase == .recovering { recovery?.end(.press) }
  }

  // A recovery never starts while a take runs or a recovery reads, and a `recover` with no mark standing changes nothing once a part acts.
  mutating func recover(_ at: Int64, _ effects: inout Effects) {
    if let take, take.phase != .ended { return }
    if recovery?.phase == .recovering { return }
    if effects.held.mark == nil && acting != nil { return }
    recovery = TakeRecovery(at: at, offsetSeconds: offsetSeconds, &effects)
    acting = .recovery
  }

  // §5.4 step 4: heard while offered and taken once, it writes only while the page is as the take or its recovery last saved it, and ends a recovery.
  mutating func undo(_ effects: inout Effects) {
    guard let offer = undoOffer, offer.offered else { return }
    undoOffer = nil
    let digest = TalkMark.digest(of: offer.saved)
    guard TalkMark.digest(of: effects.held.text) == digest else { return }
    let ended = recovery?.phase == .recovering ? recovery : nil
    effects.save(SaveSpoken(day: offer.day, body: offer.restores?.body ?? "", source: offer.restores?.source ?? "typed", mark: nil, whilePage: digest,
                            typedOver: effects.held.page ?? PageDocument()),
                 changing: .undo(offer, ended: ended))
    take?.undone(showing: effects.held.text)
    if ended != nil { recovery?.end(.undo) }
  }

  public var description: String {
    "Talk(\(take.map { "\($0)" } ?? "no take"), \(recovery.map { "\($0)" } ?? "no recovery"), \(undoOffer == nil ? "no Undo" : "Undo offered"))"
  }
}

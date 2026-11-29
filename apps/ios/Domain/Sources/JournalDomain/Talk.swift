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

// What a part of Talk shows: the page's text, and one half-open range of UTF-16 offsets for each turn shown and not saved.
public struct ShownPage: Sendable, LengthsOnly {
  public let text: String
  public let unsettled: [Range<Int>]

  public init(text: String, unsettled: [Range<Int>] = []) {
    self.text = text; self.unsettled = unsettled
  }

  public var description: String { "ShownPage(\(text.utf8.count) bytes, \(unsettled.count) unsettled)" }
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
    // A recovery shows the page as stored; a take, the page as it last wrote it or its passage arriving.
    let (phase, page, wakeAt): (TakePhase?, ShownPage?, Int64?) = switch acting {
    case .take?: (take?.phase, take?.shown, take?.deadlines.min()?.at)
    case .recovery?: (recovery?.phase, ShownPage(text: effects.stored.page?.body ?? ""), recovery?.deadlines.min()?.at)
    case nil: (nil, nil, nil)
    }
    return TakeStep(phase: phase, do: orders, send: effects.sent, page: page, saves: effects.saves, wakeAt: wakeAt)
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

import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncSchema
import Testing

// Talk's shared stories (packages/api-contract/journal/talk): a failure names its file and its step, never a word, a level or a callId (INV-4).
struct TalkTests {
  @Test(arguments: try Contract.vectors("journal/talk/pauses.json"))
  func pause(_ vector: Vector) throws {
    let input = vector.input
    let actual: JSON
    switch try input.member("op").asString() {
    case "PauseRule.energy":
      let samples = try Self.expand(input.member("samples")).map { sample in
        guard let sample = Int16(exactly: sample) else { throw ContractError("\(vector): a sample is 16 bits") }
        return sample
      }
      actual = ["energy": JSON(PauseRule.energy(of: samples))]
    case "PauseRule.commits":
      var rule = PauseRule()
      var commits: [JSON] = []
      for (index, energy) in try Self.expand(input.member("energies")).enumerated() where rule.commits(after: energy) {
        commits.append(JSON(index + 1))
      }
      actual = ["commits": .array(commits)]
    case let op: throw ContractError("no Talk operation \(op)")
    }
    let same = actual == vector.expect
    #expect(same, "\(vector)")
  }

  // The README's runner: the page and the mark read as the app reads them, each save run in order as the journal's action, the outputs compared whole.
  @Test(arguments: try Contract.files(under: "journal/talk/takes"))
  func story(_ file: String) throws {
    let story = try Self.reading(file) { try TakeStory(Contract.json(file)) }
    var store = StoryStore(offsetSeconds: story.offsetSeconds, page: story.page, mark: story.mark)
    var minted = story.callIds[...]
    var overdrawn = false
    var talk = Talk()
    var out: JSON = .null
    var witness = PassageWitness()
    for (index, step) in story.steps.enumerated() {
      let place = "\(file) step \(index + 1)"
      let (at, input, expected) = try Self.reading(place) {
        try step.asObject().expectKeys(required: ["at", "in", "out"])
        try step.member("out").asObject().expectKeys(required: Self.outputs)
        return (try step.member("at").asInteger(), try step.member("in"), try step.member("out"))
      }
      if let page = input["changed"] {
        store.page = page
        var unchanged = try Self.reading(place) { try out.asObject() }
        unchanged["do"] = []
        unchanged["send"] = []
        unchanged["saved"] = page
        out = .object(unchanged)
      } else {
        let given = try Self.reading(place) { try Self.input(input) }
        let pressedBefore = talk.take?.pressedAt
        // The phone's zone: its offset is the one this step and every later step is given.
        if let zone = input["zone"] { store.offsetSeconds = Int(try Self.reading(place) { try zone.asInteger() }) }
        if let unsaved = input["unsaved"] {
          store.page = try Self.reading(place) { try unsaved.member("page") }
          store.mark = try Self.reading(place) { try unsaved.member("mark") }
          witness.unsaved(store)
        }
        let held = try Self.reading(place) { try store.held(at: at) }
        let stepped = talk.step(given, at: at, offsetSeconds: store.offsetSeconds, held: held) {
          guard let callId = minted.popFirst() else {
            overdrawn = true
            return String(repeating: "Z", count: 22)
          }
          return callId
        }
        witness.begin()
        for save in stepped.saves {
          try Self.reading(place) { try store.run(save, at: at) }
          witness.saved(save, store)
        }
        witness.stepped(store)
        out = ["phase": stepped.phase.map { .string($0.rawValue) } ?? .null, "do": .array(stepped.do.map(\.form)),
               "send": .array(stepped.send.map(\.form)), "page": stepped.page.map(\.form) ?? .null, "saved": store.page,
               "mark": store.mark, "wakeAt": stepped.wakeAt.map { JSON($0) } ?? .null]
        // A press or a listen that began a take, and a quick open's check that opened its first door: the take finds the page as the step's saves left it.
        let firstDoor = stepped.do.contains { if case .open = $0 { true } else { false } } && (try? store.mark.member("sessions").asArray().count) == 1
        let began = switch given {
        case .press, .listen: talk.take?.pressedAt != pressedBefore
        case .checked: firstDoor
        default: false
        }
        if began {
          let bytesBefore = firstDoor ? try Self.reading(place) { Int(try store.mark.member("bytesBefore").asInteger()) } : nil
          witness.opened(bytesBefore: bytesBefore, store)
        }
        let told = witness.passage(shown: stepped.page?.text ?? "", phase: stepped.phase, store, offered: talk.offersUndo)
        #expect(stepped.page?.passage == told, "\(place): the passage's range differs")
      }
      let differing = Self.outputs.filter { out[$0] != expected[$0] }
      #expect(differing.isEmpty, "\(place): \(differing.joined(separator: ", ")) differ")
      guard differing.isEmpty else { return }
    }
    let endsAsTold = (talk.take?.end.map(\.form) ?? .null) == story.end
    let recoversAsTold = (talk.recovery?.recovered.map(\.form) ?? .null) == story.recovered
    #expect(endsAsTold, "\(file): end differs")
    #expect(recoversAsTold, "\(file): recovered differs")
    #expect(minted.isEmpty && !overdrawn, "\(file): the take mints every callId given, and no more")
  }

  // D5: what the driver reads of a take for its events and its last minute.
  @Test func aTakeSaysWhenItWasPressed() {
    var talk = Talk()
    _ = talk.step(.press, at: 1_790_856_000_000, offsetSeconds: 0, held: HeldPage(page: nil, mark: nil)) { "AAAAAAAAAAAAAAAAAAAAAA" }
    #expect(talk.take?.pressedAt == 1_790_856_000_000)
  }

  @Test func aTakeSaysWhenItsMicrophoneClosedForGood() {
    var talk = Talk()
    var minted = ["AAAAAAAAAAAAAAAAAAAAAA", "BBBBBBBBBBBBBBBBBBBBBB"][...]
    var closed: [Int64?] = []
    for (input, at) in [(TakeInput.press, 1_790_856_000_000), (.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .started), 1_790_856_000_400),
                        (.lost(callId: "AAAAAAAAAAAAAAAAAAAAAA"), 1_790_856_001_000), (.heard(callId: "BBBBBBBBBBBBBBBBBBBBBB", .started), 1_790_856_001_500),
                        (.end, 1_790_856_002_000), (.heard(callId: "BBBBBBBBBBBBBBBBBBBBBB", .ended(code: nil, text: "")), 1_790_856_002_600)] as [(TakeInput, Int64)] {
      _ = talk.step(input, at: at, offsetSeconds: 0, held: HeldPage(page: nil, mark: nil)) { minted.popFirst() ?? "" }
      closed.append(talk.take?.microphoneClosedAt)
    }
    #expect(closed == [nil, nil, nil, nil, 1_790_856_002_000, 1_790_856_002_000])
    var unopened = Talk()
    _ = unopened.step(.press, at: 1_790_856_000_000, offsetSeconds: 0, held: HeldPage(page: nil, mark: nil)) { "AAAAAAAAAAAAAAAAAAAAAA" }
    _ = unopened.step(.end, at: 1_790_856_000_200, offsetSeconds: 0, held: HeldPage(page: nil, mark: nil)) { "" }
    #expect(unopened.take?.phase == .ended && unopened.take?.microphoneClosedAt == nil)
  }

  // D-7: what the driver reads of a quick open: its microphone is open from the touch, through its check, until the take ends.
  @Test func aQuickOpenSaysItsMicrophoneIsOpenFromTheTouch() {
    var talk = Talk()
    var open: [Bool?] = []
    for (input, at) in [(TakeInput.listen, 1_790_856_000_000), (.checked(passed: true), 1_790_856_000_600),
                        (.end, 1_790_856_000_900)] as [(TakeInput, Int64)] {
      _ = talk.step(input, at: at, offsetSeconds: 0, held: HeldPage(page: nil, mark: nil)) { "AAAAAAAAAAAAAAAAAAAAAA" }
      open.append(talk.take?.microphoneOpen)
    }
    #expect(open == [true, true, false])
    #expect(talk.take?.quick == true && talk.take?.microphoneClosedAt == 1_790_856_000_900)
  }

  // The store's word on the step before is read before the day: an Undo whose save did not land is offered again before midnight, and not after it.
  @Test func anUndoNotSavedIsNotOfferedAgainOnceItsDayHasGone() throws {
    let a = "AAAAAAAAAAAAAAAAAAAAAA", midnight: Int64 = 1_790_899_200_000
    var store = StoryStore(offsetSeconds: 0, page: ["body": "Up early.\n", "source": "typed"], mark: .null)
    var talk = Talk()
    func step(_ input: TakeInput, _ at: Int64) throws {
      let stepped = talk.step(input, at: at, offsetSeconds: 0, held: try store.held(at: at)) { a }
      for save in stepped.saves { try store.run(save, at: at) }
    }
    try step(.press, midnight - 60_000)
    try step(.heard(callId: a, .started), midnight - 59_600)
    try step(.heard(callId: a, .turn(1, text: "Walked.")), midnight - 59_000)
    try step(.end, midnight - 58_500)
    try step(.heard(callId: a, .ended(code: nil, text: "Walked.")), midnight - 58_200)
    let (page, mark) = (store.page, store.mark)
    try step(.undo, midnight - 1_000)
    let (spent, spentStore) = (talk, store)
    for (told, offered) in [(midnight - 500, true), (midnight + 1_000, false)] {
      (talk, store) = (spent, spentStore)
      (store.page, store.mark) = (page, mark)
      try step(.unsaved, told)
      #expect(talk.offersUndo == offered)
    }
  }

  @Test func aTakeSaysTheInstantItMustEndBy() {
    var noon = Talk()
    _ = noon.step(.press, at: 1_790_856_000_000, offsetSeconds: 0, held: HeldPage(page: nil, mark: nil)) { "AAAAAAAAAAAAAAAAAAAAAA" }
    var late = Talk()
    _ = late.step(.press, at: 1_790_906_100_000, offsetSeconds: -7_200, held: HeldPage(page: nil, mark: nil)) { "AAAAAAAAAAAAAAAAAAAAAA" }
    #expect(noon.take?.mustEndBy == 1_790_856_600_000)
    #expect(late.take?.mustEndBy == 1_790_906_380_000)
    // It follows the take's day's end as each step works it out: five minutes further west, midnight is five minutes later.
    _ = late.step(.clock, at: 1_790_906_101_000, offsetSeconds: -7_500, held: HeldPage(page: nil, mark: nil)) { "" }
    #expect(late.take?.mustEndBy == 1_790_906_680_000)
  }

  static let outputs = ["phase", "do", "send", "page", "saved", "mark", "wakeAt"]

  // A story's JSON error quotes the value it found, which may be a story's words: a failure names the place and the runner's own reason, nothing more.
  static func reading<T>(_ place: String, _ body: () throws -> T) throws -> T {
    do { return try body() } catch let error as ContractError {
      throw ContractError("\(place): \(error.description)")
    } catch {
      throw ContractError("\(place) does not read as a story's")
    }
  }

  static func input(_ json: JSON) throws -> TakeInput {
    let object = try json.asObject()
    guard object.count == 1, let (name, value) = object.members.first.map({ ($0.key, $0.value) }) else {
      throw ContractError("an input is an object of one key")
    }
    switch name {
    case "press": return .press
    case "listen": return .listen
    case "checked":
      guard case .bool(let passed) = value else { throw ContractError("a check passed or not") }
      return .checked(passed: passed)
    case "end": return .end
    case "undo": return .undo
    case "frames": return .frames(try expand(value))
    case "background": return .background
    case "microphoneTaken": return .microphoneTaken
    case "captureFailed": return .captureFailed
    case "heard": return .heard(callId: try value.member("callId").asString(), try message(value.member("message")))
    case "lost": return .lost(callId: try value.member("callId").asString())
    case "unopened": return .unopened(callId: try value.member("callId").asString(), code: try value.member("code").asString())
    case "unreadable": return .unreadable(callId: try value.member("callId").asString())
    case "result": return .result(callId: try value.member("callId").asString(), try answer(value))
    case "recover": return .recover
    case "clock", "zone": return .clock
    case "unsaved": return .unsaved
    case let name: throw ContractError("no Talk input \(name)")
    }
  }

  static func message(_ json: JSON) throws -> TalkMessage {
    switch try json.member("type").asString() {
    case "started": return .started
    case "text": return .text(turn: Int(try json.member("turn").asInteger()), delta: try json.member("delta").asString())
    case "turn": return .turn(Int(try json.member("turn").asInteger()), text: try json.member("text").asString())
    case "ended": return .ended(code: try json.member("code").isNull ? nil : json.member("code").asString(), text: try json.member("text").asString())
    case "failed": return .failed(code: try json.member("code").asString(), text: try json.member("text").asString())
    case let type: throw ContractError("no live message \(type)")
    }
  }

  static func answer(_ json: JSON) throws -> ResultAnswer {
    if let message = json["message"] { return .message(text: try message.member("text").asString()) }
    if json["unread"] != nil { return .unread }
    switch try json.member("code").asString() {
    case "conflict": return .conflict
    case "result_gone": return .resultGone
    case "call_unknown": return .callUnknown
    case let code: throw ContractError("no result code \(code)")
    }
  }

  // The stories' list form: one value, or `[value, count]` for that value count times in a row.
  static func expand(_ list: JSON) throws -> [Int] {
    try list.asArray().flatMap { item -> [Int] in
      guard case .array(let run) = item else { return [Int(try item.asInteger())] }
      guard run.count == 2 else { throw ContractError("a run is [value, count]") }
      return Array(repeating: Int(try run[0].asInteger()), count: Int(try run[1].asInteger()))
    }
  }
}

// A journal-take/v1 story as the runner reads it.
struct TakeStory {
  let steps: [JSON]
  let offsetSeconds: Int
  let page: JSON
  let mark: JSON
  let callIds: [String]
  let end: JSON
  let recovered: JSON

  init(_ json: JSON) throws {
    try json.asObject().expectKeys(required: ["format", "name", "given", "steps", "end", "recovered"])
    guard try json.member("format").asString() == "journal-take/v1" else { throw ContractError("not a journal-take/v1 story") }
    let given = try json.member("given")
    try given.asObject().expectKeys(required: ["offsetSeconds", "page", "mark", "callIds"])
    steps = try json.member("steps").asArray()
    offsetSeconds = Int(try given.member("offsetSeconds").asInteger())
    page = try given.member("page")
    mark = try given.member("mark")
    callIds = try given.member("callIds").asArray().map { try $0.asString() }
    end = try json.member("end")
    recovered = try json.member("recovered")
  }
}

// What the runner knows of a take's passage from the store's side: its head, its sessions, the page it or its own recovery last landed, the mark read.
struct PassageWitness {
  static let takePhases: Set<TakePhase> = [.connecting, .listening, .bridging, .ending, .ended]
  static let recoveryPhases: Set<TakePhase> = [.recovering, .recovered]

  var bytesBefore: Int?
  var calls: Set<String> = []
  var own = ""
  var ownBefore = ""
  // Whether a save of the take's own has written the page, and whether one had before the step.
  var paged = false
  var pagedBefore = false
  var read: JSON = .null
  var leaves: [(text: String, mark: JSON, written: String?, byTake: Bool)] = []

  // The store's word on the step before: its saves up to the last that left the store as now held landed; a take with no page saved finds its head again.
  mutating func unsaved(_ store: StoryStore) {
    let landed = leaves.prefix((leaves.lastIndex { $0.text.utf8.elementsEqual(store.text.utf8) && $0.mark == store.mark } ?? -1) + 1)
    own = landed.compactMap(\.written).last ?? ownBefore
    paged = landed.contains { $0.byTake && $0.written != nil } || pagedBefore
    guard !paged, bytesBefore != nil else { return }
    own = store.text
    bytesBefore = Passage(after: store.text).head.utf8.count
  }

  mutating func begin() {
    ownBefore = own
    pagedBefore = paged
    leaves = []
  }

  // A save as it left the store: a take's own is the one no guard holds, and a recovery's write is the take's own while its mark names only the take's sessions.
  mutating func saved(_ save: SaveSpoken, _ store: StoryStore) {
    let byTake = save.whilePage == nil
    if byTake, let mark = save.mark { calls.formUnion(mark.sessions.map(\.callId)) }
    let own = byTake || save.mark.map { Set($0.sessions.map(\.callId)).isSubset(of: calls) } == true
    leaves.append((store.text, store.mark, own ? save.body : nil, byTake))
    guard own, let body = save.body else { return }
    self.own = body
    if byTake { paged = true }
  }

  // The step's end: a recovery reads by the mark the store last held.
  mutating func stepped(_ store: StoryStore) {
    if !store.mark.isNull { read = store.mark }
  }

  // A take a press opened finds the page as the step's saves left it, and the saves before its press were another take's.
  mutating func opened(bytesBefore: Int?, _ store: StoryStore) {
    self.bytesBefore = bytesBefore
    calls = []
    if let callIds = try? store.mark.member("sessions").asArray() { calls = Set(callIds.compactMap { try? $0.member("callId").asString() }) }
    own = store.text
    ownBefore = own
    paged = false
    pagedBefore = false
    leaves = leaves.map { ($0.text, $0.mark, nil, false) }
  }

  // The range after the head and its blank line, to the end; none over a page not the take's own, nor for a recovery but the take's own while Undo is offered.
  func passage(shown text: String, phase: TakePhase?, _ store: StoryStore, offered: Bool) -> Range<Int>? {
    guard let phase else { return nil }
    let own = text.utf8.elementsEqual(self.own.utf8)
    if Self.recoveryPhases.contains(phase) {
      let sessions = (try? read.member("sessions").asArray().map { try $0.member("callId").asString() }) ?? []
      guard offered, own, !sessions.isEmpty, Set(sessions).isSubset(of: calls), let head = try? read.member("bytesBefore").asInteger() else { return nil }
      return Self.range(in: text, after: Int(head))
    }
    guard let bytesBefore, Self.takePhases.contains(phase) else { return nil }
    // An ended take shows a page; a running one shows its words, or the stored page once the page is full.
    if phase == .ended ? !own : !own && text.utf8.elementsEqual(store.text.utf8) { return nil }
    return Self.range(in: text, after: bytesBefore)
  }

  static func range(in text: String, after bytesBefore: Int) -> Range<Int>? {
    let bytes = Array(text.utf8), opening = bytesBefore + (bytesBefore > 0 ? 2 : 0)
    guard bytes.count >= opening, bytesBefore == 0 || bytes[bytesBefore..<opening].elementsEqual("\n\n".utf8),
          Passage.holdsText(String(decoding: bytes[opening...], as: UTF8.self)) else { return nil }
    return String(decoding: bytes[..<opening], as: UTF8.self).utf16.count..<text.utf16.count
  }
}

// A story's one page and its mark, as the reference's store holds them, read through the journal's reader and each save run as the journal's action.
struct StoryStore {
  var offsetSeconds: Int
  var page: JSON
  var mark: JSON
  var devices = JSON.Object()

  // What the journal's reader reads at an instant: the story's page as the record of the day it asks for, the mark and every device row a save wrote.
  func scene(at: Int64, day: LocalDay) throws -> JSON {
    let stamp: JSON = "1000:0:r_aaaaaaaaaaaa"
    var rows: [JSON] = []
    if !page.isNull {
      rows.append(["t": "page", "id": .string(day.text), "seq": 10,
                   "f": ["mood": [.null, stamp], "energy": [.null, stamp], "source": [try page.member("source"), stamp],
                         "documentStamp": [["ms": 0, "counter": 0, "actor": ""], stamp]],
                   "x": ["body": ["text": try page.member("body"), "rev": 1, "merged": false]]])
    }
    var held = devices
    held[TalkMark.key] = mark.isNull ? nil : mark
    return ["records": ["drawn": .array(rows)], "now": JSON(at), "offsetSeconds": JSON(offsetSeconds), "actor": "writer:a", "devices": .object(held)]
  }

  // The page's text as the journal reads it: a page that holds no text is none.
  var text: String {
    guard let body = try? page["body"]?.asString(), Passage.holdsText(body) else { return "" }
    return body
  }

  func held(at: Int64) throws -> HeldPage {
    let moment = Moment(now: Instant(ms: at), zone: FixedZone(offsetSeconds: offsetSeconds))
    let scene = try scene(at: at, day: moment.today)
    return try HeldPage(Reader(JournalVectorReader(scene), scope: Journal.scope, moment: moment, registry: SyncSchema.registry))
  }

  mutating func run(_ save: SaveSpoken, at: Int64) throws {
    let form = try JournalRulesTests.decision(save, Vector(file: "journal/talk/takes", name: "a save of the take", input: scene(at: at, day: save.day), expect: .null),
                                              result: { .of($0) })
    let decision = try form.member("decision")
    if decision["unchanged"] != nil { return }
    guard let gesture = decision["write"]?["gesture"] else { throw ContractError("a save of the take was refused") }
    if let command = gesture["cmd"], !command.isNull {
      let body = try command.member("args").member("body").asString()
      page = Passage.holdsText(body) ? ["body": .string(body), "source": try command.member("args").member("source")] : .null
    }
    for write in try gesture.member("local").asArray() {
      let key = try write.member("key").asString(), value = try write.member("value")
      if key == TalkMark.key { mark = value } else { devices[key] = value.isNull ? nil : value }
    }
  }
}

extension TakeOrder {
  var form: JSON {
    switch self {
    case .microphone(let state): ["microphone": .string(state.rawValue)]
    case .close(let callId): ["close": .string(callId)]
    case .open(let callId): ["open": .string(callId)]
    case .read(let callId): ["read": .string(callId)]
    }
  }
}

extension CallerFrame {
  var form: JSON {
    switch self {
    case .audio(let frames): ["audio": [JSON(frames.lowerBound), JSON(frames.upperBound)]]
    case .commit: ["type": "commit"]
    case .end: ["type": "end"]
    }
  }
}

extension ShownPage {
  var form: JSON { ["text": .string(text), "unsettled": .array(unsettled.map { [JSON($0.lowerBound), JSON($0.upperBound)] })] }
}

extension TakeEnd {
  var form: JSON {
    ["cause": .string(cause.rawValue), "code": .of(code), "heard": .bool(heard), "turns": JSON(turns), "commits": JSON(commits),
     "bridges": JSON(bridges)]
  }
}

extension RecoveryEnd {
  var form: JSON { ["cause": .string(cause.rawValue), "answered": JSON(answered)] }
}

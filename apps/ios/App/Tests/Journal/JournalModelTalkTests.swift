import Foundation
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import WindmillPlatform
@testable import Windmill

// The journal room with Talk in it: the room hands today's page to a press, saves only typing that waits unsaved, keeps
// the page from the editor while a take runs and until it has read the page Talk left, ends a take whose room is left or
// covered, draws what Talk shows, and says in its band what the driver published. A driver of the played service,
// microphone and clock over a stepped store whose page reads "Up early.\n", and the room's model over a replica of its
// own; the words are made up, and a failure prints no page's text, only its length.
@Suite(.serialized, .timeLimit(.minutes(2))) @MainActor struct JournalModelTalkTests {
  static let first = "EEEEEEEEEEEEEEEEEEEEEE", second = "FFFFFFFFFFFFFFFFFFFFFF"

  @MainActor struct Room {
    let rig: TalkDriverTests.Rig
    let model: JournalModel
    let driver: TalkDriver
    // The room's own replica over the rig's store, so the room's reads can fail apart from the driver's, and be counted.
    let reads: InterleavedReplica
    // What the room told, apart from what the driver told.
    let told: TelemetryLog
    let app: AppModel?
    let awake: ScreenAwake
    let applied: Applied
  }

  final class Applied { var values: [Bool] = [] }

  // The room as the app builds it over the rig's store, inside an app showing the journal room where `inApp`, and a driver
  // over the rig's parts in the room, whose hold on the screen's sleep is the app's one. A `draft` stands in the store as
  // the editor's typing that a process ended before saving, which the room opens with. The phone's answers are `services`,
  // Talk and Echoes past their asks unless a test says otherwise; the app reads them from the phone's preferences. The app's
  // App Store and subscription read are its own unless a test plays them.
  func room(at start: Int64 = 1_790_856_000_000, inApp: Bool = false, page: PageDocument? = PageDocument(body: "Up early.\n"),
            mark: TalkMark? = nil, draft: String? = nil, services: AiServicesModel = .answered(on: [.talk, .echoes]),
            subscriptionStore: (any SubscriptionStore)? = nil, subscriptionTransport: (any SubscriptionTransport)? = nil) throws -> Room {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    preferences.set(services.copy.json.jcsText, forKey: AiServicesModel.key)
    let rig = try TalkDriverTests().rig(at: start, page: page, mark: mark, preferences: preferences, services: services)
    if let draft { _ = try rig.inspect.run(PreserveEditorDraft(day: rig.today, document: PageDocument(body: draft))) }
    let reads = InterleavedReplica(rig.engine.replica)
    let runner = ActionRunner(replica: reads, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let told = TelemetryLog()
    let app = inApp
      ? try AppModel(runner: runner, preferences: preferences, telemetry: told, subscriptionStore: subscriptionStore,
                     subscriptionTransport: subscriptionTransport)
      : nil
    app?.selectedRoom = .journal
    app?.welcome = false
    let model = try app?.journal ?? JournalModel(runner: runner, preferences: preferences, aiServices: services, telemetry: told)
    var minted = [Self.first, Self.second][...]
    let applied = Applied()
    let awake = ScreenAwake { applied.values.append($0) }
    let driver = try TalkDriver(
      runner: rig.runner, access: rig.driver.access,
      capture: MicrophoneCapture(microphone: rig.microphone, foreground: rig.foreground, telemetry: rig.driver.access.telemetry, sleep: PlayedTicks().sleep),
      room: model, backgroundTime: BackgroundActivity(time: rig.lent),
      keepAwake: { awake.keep($0, for: .talk) }, clock: rig.time, mint: { minted.popFirst() ?? String(repeating: "Y", count: 22) })
    model.talk = driver
    return Room(rig: rig, model: model, driver: driver, reads: reads, told: told, app: app, awake: awake, applied: applied)
  }

  static func yields(_ count: Int = 200) async { for _ in 0..<count { await Task.yield() } }

  static func same<Value: Equatable>(_ actual: Value, _ expected: Value, _ what: Comment, sourceLocation: SourceLocation = #_sourceLocation) {
    TalkDriverTests.same(actual, expected, what, sourceLocation: sourceLocation)
  }

  // A take pressed and its session started, listening.
  func listening(_ room: Room, callId: String = first) async throws -> PlayedLiveSocket {
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: callId) == 1 }
    let socket = room.rig.service.open(callId)
    socket.say(try Contract.started(callId))
    try await TalkDriverTests.waitUntil { room.driver.phase == .listening }
    return socket
  }

  // A whole take whose one turn is `words`: settled and saved at the page's end, Stop, the service's last word, and the
  // page given back.
  func take(_ room: Room, callId: String = first, words: String = "Walked to the river.") async throws {
    let socket = try await listening(room, callId: callId)
    socket.say(try Contract.turn(1, words))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix(words) == true }
    room.driver.end()
    socket.say(try Contract.last("completed", words))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
  }

  // MARK: - The page between the room and the take

  // A reviewer's proof that the room's own save erased a take: the next press saved the document from before it.
  @Test func theRoomsOwnSaveAtTheNextPressKeepsTheLastTakesWords() async throws {
    let room = try room()
    try await take(room)
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page the take left")
    await room.driver.press()?.value
    let after = try room.rig.stored().text, kept = after.contains("Walked to the river.")
    #expect(kept, "the page after the second press: \(after.utf8.count) bytes")
    #expect(!room.driver.offersUndo)
  }

  // A reviewer's proof that an editor focused through a take erased it: one character typed after it saved the old page.
  @Test func typingInAnEditorFocusedThroughATakeKeepsItsWords() async throws {
    let room = try room()
    room.model.editing = true
    try await take(room)
    #expect(!room.model.editing && !room.model.dirty && room.model.writable && room.driver.offersUndo)
    room.model.type(room.model.document.body + " Home by six.")
    #expect(room.model.save())
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river. Home by six.", "the take's words and the typing after them")
  }

  // While a take runs the room draws the page Talk shows, its words not yet settled among them, takes no typing, and
  // reads nothing of its own as the words arrive.
  @Test func whileATakeRunsTheRoomDrawsWhatTalkShowsAndTakesNoTyping() async throws {
    let room = try room()
    await room.driver.press()?.value
    #expect(room.model.talkHolds && !room.model.writable && !room.model.editorEditable && room.model.talkLine == .connecting)
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = room.rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { room.driver.phase == .listening }
    await Self.yields()
    let reads = room.reads.reads.withLock { $0 }
    socket.say(try Contract.text(1, "Walked to"))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty == false }
    Self.same(room.model.drawnToday.text, "Up early.\n\nWalked to", "the page drawn while the words arrive")
    #expect(room.model.drawnToday.unsettled == [NSRange(location: 11, length: 9)] && room.model.drawnToday.lit == nil)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty }
    Self.same(room.model.drawnToday.text, "Up early.\n\nWalked to the river.", "the page drawn once the turn settled")
    await Self.yields()
    #expect(room.reads.reads.withLock { $0 } == reads, "the room read as the words arrived")
    #expect(room.model.talkLine == .listening)
    room.model.type("Typed over the take.")
    #expect(!room.model.dirty && room.model.talkHolds)
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page the take saved")
  }

  // §5.3: a scene made inactive mid-take, as the Home press, the App Switcher or Control Centre make it before the system's
  // snapshot, draws the page as saved, a turn that settles meanwhile in it, and the words still arriving come back once it
  // is active. The store holds the settled words whatever the phase, and VoiceOver reads them while words arrive.
  @Test func aSceneThatIsNotActiveDrawsThePageAsSaved() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    socket.say(try Contract.text(2, "Then tea"))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty == false }
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to the river. Then tea", unsettled: [NSRange(location: 32, length: 8)], lit: nil,
                                               saved: "Up early.\n\nWalked to the river."),
              "the page drawn while active")

    app.scenePhaseChanged(.inactive)
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to the river."), "the page drawn while inactive")
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page stored while inactive")

    socket.say(try Contract.turn(2, "Then tea at home."))
    socket.say(try Contract.text(3, "Rain"))
    try await TalkDriverTests.waitUntil { room.driver.page?.text.hasSuffix("Rain") == true }
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to the river. Then tea at home."), "the page drawn while inactive once a turn settled")
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river. Then tea at home.", "the page stored once the turn settled")

    app.scenePhaseChanged(.active)
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to the river. Then tea at home. Rain", unsettled: [NSRange(location: 50, length: 4)],
                                               lit: nil, saved: "Up early.\n\nWalked to the river. Then tea at home."),
              "the page drawn once active again")
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river. Then tea at home.", "the page stored once active again")
    #expect(room.model.talkHolds && room.driver.phase == .listening)
  }

  // §5.3: an earlier turn still arriving while a later one settled. The inactive scene draws the page byte for byte as the
  // store holds it, with no space left where the arriving words stood.
  @Test func anInactiveSceneDrawsThePageAsStoredWhileAnEarlierTurnStillArrives() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.text(1, "Then tea"))
    socket.say(try Contract.turn(2, "At home."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("At home.") == true }
    try await TalkDriverTests.waitUntil { room.model.drawnToday.text.hasSuffix("At home.") }
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nThen tea At home.", unsettled: [NSRange(location: 11, length: 8)], lit: nil,
                                               saved: "Up early.\n\nAt home."),
              "the page drawn while active")

    app.scenePhaseChanged(.inactive)
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nAt home."), "the page drawn while inactive")
    Self.same(try room.rig.stored().text, "Up early.\n\nAt home.", "the page stored")
  }

  // Control Centre over a take whose words are all still arriving: the take goes on listening and sending, asks for no
  // background time, and the page drawn is the page as it was before the take, which the store still holds.
  @Test func aTakeUnderControlCentreKeepsSendingAndDrawsThePageAsSaved() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.text(1, "Walked to"))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty == false }

    app.scenePhaseChanged(.inactive)
    let audioBefore = TalkDriverTests.received(socket).filter { $0.hasPrefix("audio") }.count
    for value in Int16(1)...3 { room.rig.microphone.hear?(TalkDriverTests.marked(value)) }
    try await TalkDriverTests.waitUntil { TalkDriverTests.received(socket).filter { $0.hasPrefix("audio") }.count == audioBefore + 3 }
    #expect(room.driver.phase == .listening && room.model.talkHolds && room.rig.lent.begun == [])
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n"), "the page drawn under Control Centre")
    Self.same(try room.rig.stored().text, "Up early.\n", "the page stored under Control Centre")

    app.scenePhaseChanged(.active)
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to", unsettled: [NSRange(location: 11, length: 9)], lit: nil, saved: "Up early.\n"),
              "the page drawn once active")
  }

  // The Home press, with the capture hearing it first, then back while the take still ends: the arriving words come back,
  // the take's last words are saved once, `end` is sent once and the background time is handed back once.
  @Test func leavingAndComingBackWhileTheTakeEndsSavesItsLastWordsOnce() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    socket.say(try Contract.text(2, "Then tea"))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty == false }

    app.scenePhaseChanged(.inactive)
    room.rig.foreground.left?()
    app.scenePhaseChanged(.background)
    await Self.yields()
    #expect(room.driver.phase == .ending && room.rig.lent.begun == ["journal-talk"] && room.rig.lent.ended == [])
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to the river."), "the page drawn in the background")

    app.scenePhaseChanged(.inactive)
    app.scenePhaseChanged(.active)
    Self.same(room.model.drawnToday, DrawnPage(text: "Up early.\n\nWalked to the river. Then tea", unsettled: [NSRange(location: 32, length: 8)], lit: nil,
                                               saved: "Up early.\n\nWalked to the river."),
              "the page drawn once back while the take ends")

    socket.say(try Contract.last("completed", "Walked to the river. Then tea at home."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    try await TalkDriverTests.waitUntil { room.rig.lent.ended == [1] }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river. Then tea at home.", "the page stored once the take ended")
    Self.same(room.model.drawnToday.text, "Up early.\n\nWalked to the river. Then tea at home.", "the page drawn once the take ended")
    #expect(TalkDriverTests.received(socket).filter { $0 == #"{"type":"end"}"# }.count == 1)
    #expect(room.rig.lent.begun == ["journal-talk"])
  }

  // The read as Talk gives the page back fails: the page stays Talk's, holding the take's words, the room shows its usual
  // failed read and tells it once under Talk's own name, and Talk takes no press; the read that then succeeds gives the
  // editor the page and Talk its press.
  @Test func aReadThatFailsAsTheTakeEndsDoesNotGiveTheEditorAPageWithoutTheTakesWords() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.text(1, "Walked to"))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty == false }
    Self.same(try room.rig.stored().text, "Up early.\n", "the page before the take's first save")

    room.driver.end()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    await Self.yields()
    room.reads.failing.withLock { $0 = 1 }
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && room.reads.failing.withLock { $0 } == 0 }
    await Self.yields()

    let stored = try room.rig.stored().text
    Self.same(stored, "Up early.\n\nWalked to the river.", "the page the take left")
    #expect(room.model.talkHolds && room.model.pageHold == .unread(failures: 1) && !room.model.writable && !room.model.editorEditable)
    #expect(room.model.readFailed && room.model.error == "Couldn't read the journal. Your current writing is kept here; try again.")
    #expect(!room.model.talkPressable && room.driver.press() == nil && room.model.talkAnswer == nil)
    Self.same(room.model.drawnToday.text, stored, "the page drawn while the read fails")

    room.model.type(room.model.document.body + "x")
    #expect(!room.model.dirty)

    room.model.refresh()
    #expect(!room.model.talkHolds && room.model.writable && !room.model.readFailed && room.model.error == nil && room.model.talkPressable)
    Self.same(room.model.document.body, stored, "the editor's page once the read succeeded")
    #expect(room.told.all.filter { if case .failure = $0 { true } else { false } } == [.failure("journal-talk-hand-back", kind: "unexpected", ["room": "journal"])])
    room.model.editing = true
    room.model.type(room.model.document.body + " Home by six.")
    #expect(room.model.save())
    Self.same(try room.rig.stored().text, stored + " Home by six.", "the take's words and the typing after them")
  }

  // The store stays unreadable after a take (R-23): the read as Talk lets go fails, and so does every read after it. Two
  // failed reads say the room's usual line; from the third the room says the take's words are saved and how to write
  // again. Through twenty the page stays Talk's, holding the take's words: nothing is typed on it, Talk takes no press, no
  // band stands, and the failed read is told once. A read that then succeeds gives the editor the page.
  @Test func aStoreThatStaysUnreadableAfterATakeSaysTheWordsAreSavedAndTakesNoPress() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }

    room.driver.end()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    await Self.yields()
    room.reads.failing.withLock { $0 = 20 }
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && room.reads.failing.withLock { $0 } == 19 }
    await Self.yields()

    room.model.refresh()
    #expect(room.model.pageHold == .unread(failures: 2))
    #expect(room.model.error == "Couldn't read the journal. Your current writing is kept here; try again.")

    room.model.refresh()
    #expect(room.model.pageHold == .unread(failures: 3))
    #expect(room.model.error == "Your words are saved. To write, close Windmill and open it again.")

    for _ in 4...20 { room.model.refresh() }
    #expect(room.reads.failing.withLock { $0 } == 0 && room.model.pageHold == .unread(failures: 20) && room.model.readFailed)
    #expect(room.model.error == "Your words are saved. To write, close Windmill and open it again.")
    #expect(room.model.talkHolds && !room.model.writable && !room.model.editorEditable && room.model.talkAnswer == nil)

    let presses = room.driver.presses, opened = room.rig.microphone.opened
    #expect(!room.model.talkPressable && room.driver.press() == nil)
    room.model.pressTalk()
    #expect(room.driver.presses == presses && room.driver.phase == .ended && room.rig.microphone.opened == opened)

    room.model.type(room.model.document.body + "x")
    #expect(!room.model.dirty)
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page the take left")
    #expect(room.told.all.filter { if case .failure = $0 { true } else { false } } == [.failure("journal-talk-hand-back", kind: "unexpected", ["room": "journal"])])

    let reads = room.reads
    reads.hand.withLock { $0 = { reads.failing.withLock { $0 = 1_000 } } }
    let relaunched = try JournalModel(runner: room.model.runner, preferences: room.model.preferences, aiServices: room.model.aiServices)
    #expect(relaunched.readFailed && relaunched.pageNeverRead && !relaunched.editorEditable && !relaunched.writable)
    relaunched.type("Home by six.")
    relaunched.background()
    #expect(!relaunched.dirty)
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page after a relaunch over the store still unreadable")

    reads.failing.withLock { $0 = 0 }
    room.model.refresh()
    #expect(!room.model.talkHolds && room.model.writable && room.model.error == nil && room.model.talkPressable)
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page once a read succeeded")
  }

  // The day turns while the store stays unreadable after a take, and the app leaves the foreground: nothing is saved, so
  // no Try again stands under the room's line, and once a read succeeds the editor holds the new day's page, with no page
  // written for it.
  @Test func aDayThatTurnsWhileTheStoreStaysUnreadableWritesNoPage() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }

    room.driver.end()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    await Self.yields()
    room.reads.failing.withLock { $0 = 1_000 }
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && room.model.pageUnread }
    await Self.yields()
    room.model.refresh()
    room.model.refresh()
    let oldDay = room.model.editorDay

    room.rig.time.move(to: 1_790_856_000_000 + 13 * 3_600_000)
    room.model.background()
    room.model.refresh()
    #expect(!room.model.dirty && room.model.error == "Your words are saved. To write, close Windmill and open it again.")

    room.reads.failing.withLock { $0 = 0 }
    room.model.refresh()
    let pages = try room.rig.inspect.read(Journal.scope) { read in
      try read.repository(Page.self).all(in: .drawn).map { "\($0.id.day == oldDay ? "old" : "new"): \($0.document.body)" }
    }
    #expect(pages == ["old: Up early.\n\nWalked to the river."])
    #expect(room.model.editorDay != oldDay && room.model.document.body.isEmpty && room.model.writable && room.model.error == nil)
  }

  // Write tonight, the home screen's action, while a take that left with the app is still ending opens no editor: the page
  // is Talk's, and once it is given back it holds the take's words.
  @Test func writeTonightWhileATakeEndsDoesNotOpenTheEditorOnAPageWithoutTheTakesWords() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.text(1, "Walked to"))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.unsettled.isEmpty == false }
    room.driver.background()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    app.writeTonight()
    #expect(!room.model.editing)
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    let stored = try room.rig.stored().text
    Self.same(stored, "Up early.\n\nWalked to the river.", "the page the take left")
    Self.same(room.model.document.body, stored, "the editor's page once given back")
    room.model.editing = true
    room.model.type(room.model.document.body + "x")
    _ = room.model.save()
    let after = try room.rig.stored().text, kept = after.contains("Walked to the river.")
    #expect(kept, "after one typed character the store holds \(after.utf8.count) bytes")
  }

  // The read that gives the page back takes it whatever the editor says, nothing having been typed while Talk held it:
  // an editor set editing meanwhile, as its focus would set it, is given the take's words.
  @Test func theReadThatGivesThePageBackTakesItWhateverTheEditorSays() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    room.model.editing = true
    room.driver.end()
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.model.editing && !room.model.dirty)
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page once given back")
  }

  // The poll reads while the take still ends: the page stays Talk's until the take has ended.
  @Test func theEditorIsNotGivenBackWhileTheTakeStillEnds() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    room.driver.end()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    room.model.refresh()
    await Self.yields()
    #expect(room.model.talkHolds && !room.model.writable && !room.model.editorEditable && room.model.talkLine == .ending)
    #expect(!room.model.talkPressable && room.model.takeUnderStop == nil && room.model.talkRuns)
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.model.talkLine == nil && room.model.talkPressable && room.model.editorEditable)
  }

  // Typing the instant a take ends, before the room has followed its end, is not taken; once given back the editor holds
  // the take's words and typing goes after them (a reviewer's).
  @Test func typingTheInstantATakeEndsIsNotTakenAndTypingAfterKeepsTheWords() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    room.driver.end()
    socket.say(try Contract.last("completed", "Walked to the river."))
    var typed = false, heldAtTheEnd = false
    try await TalkDriverTests.waitUntil {
      if room.driver.phase == .ended && !typed {
        typed = true
        heldAtTheEnd = room.model.talkHolds
        room.model.type(room.model.document.body + " Q")
      }
      return typed
    }
    #expect(heldAtTheEnd && !room.model.dirty)
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    room.model.editing = true
    room.model.type(room.model.document.body + " Home by six.")
    #expect(room.model.save())
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river. Home by six.", "the take's words and the typing after them")
    #expect(room.model.talkAnswer == nil, "typing let the band go")
  }

  // Typing waiting on its 600 ms save at the press is saved once, at the press, and the take follows it; the save it
  // waited for never runs after (a reviewer's).
  @Test func typingThatWaitsUnsavedIsSavedAtThePressAndNeverAfterTheTake() async throws {
    let room = try room()
    room.model.editing = true
    room.model.type("Up early.\nCoffee first.")
    #expect(room.model.dirty)
    try await take(room)
    try await Task.sleep(for: .milliseconds(900))
    Self.same(try room.rig.stored().text, "Up early.\nCoffee first.\n\nWalked to the river.", "the page the take left")
    Self.same(room.model.document.body, "Up early.\nCoffee first.\n\nWalked to the river.", "the editor's page")
    #expect(!room.model.dirty)
  }

  @Test func aCleanRoomsPressSavesNothingOverAPageChangedElsewhere() async throws {
    let room = try room()
    room.rig.subscription.windmillOne = false
    _ = try room.rig.inspect.run(SaveWords(day: room.rig.today, body: "Up early.\nWritten on the web.", retiring: []))
    Self.same(room.model.document.body, "Up early.\n", "the editor's page before the press")
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    Self.same(try room.rig.stored().text, "Up early.\nWritten on the web.", "the page after the press")
    Self.same(room.model.document.body, "Up early.\nWritten on the web.", "the editor's page after the press")
    #expect(room.model.talkBand == TalkBand("Talk is part of Windmill One.", .dismiss))
  }

  // Without Windmill One where the account may buy it on this phone (subscriptions INV-12), a press is checked to the store
  // door, the Windmill One screen Coach's Get Windmill One opens, which opens once the finger lifts, with no band, felt as a press
  // and not a refusal (03.26P row 4). Where the subscription read offers no App Store purchase, the band says Talk is part
  // of Windmill One and nothing opens (R-13).
  @Test func aPressWithoutWindmillOneOpensTheStoreDoorWhereTheAccountMayBuyIt() async throws {
    let offered = SubscriptionResponse(windmillOne: false, environment: "production", plan: nil, accessUntil: nil,
                                       governing: nil, others: [], manage: nil, purchasable: ["app_store"], offer: nil)
    let notOffered = SubscriptionResponse(windmillOne: false, environment: "production", plan: nil, accessUntil: nil,
                                          governing: nil, others: [], manage: nil, purchasable: [], offer: nil)
    let transport = FakeSubscriptionTransport()
    transport.state.withLock { $0.fetchResults = [.success(offered), .success(notOffered)] }

    let room = try room(inApp: true, subscriptionStore: FakeSubscriptionStore(), subscriptionTransport: transport)
    let app = try #require(room.app)
    app.subscription.sessionProvider = { SubscriptionSession(accountId: "00000000-0000-4000-8000-000000000001", token: SessionToken("played-token")) }
    app.account = "00000000-0000-4000-8000-000000000001"
    await app.subscription.refresh()
    room.rig.subscription.windmillOne = false
    #expect(room.model.canBuyWindmillOne)

    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 1 }
    let whileDown = app.windmillOneOpen
    room.model.liftTalkFinger()

    #expect(!whileDown && app.windmillOneOpen && !room.model.talkPressable)
    #expect(room.driver.refusal == .noWindmillOne && room.driver.lift == .windmillOne && room.model.talkAnswer == nil)
    #expect(room.driver.felt?.feel == .pressed && room.driver.phase == nil && room.rig.microphone.opened == 0)

    app.windmillOneOpen = false
    await app.subscription.refresh()
    #expect(!room.model.canBuyWindmillOne)

    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 2 }

    #expect(!app.windmillOneOpen && room.driver.refusal == .noWindmillOne && room.driver.lift == nil)
    #expect(room.model.talkBand == TalkBand("Talk is part of Windmill One.", .dismiss) && room.driver.felt?.feel == .refused)
    #expect(room.rig.telemetry.all == [TalkDriverTests.refused("noWindmillOne", phase: "before"), TalkDriverTests.refused("noWindmillOne", phase: "before")])
  }

  // A store door the app keeps shut by the lift, the subscription read having changed since the press was answered, leaves
  // the band to say Talk is part of Windmill One, felt as a refusal (R-13).
  @Test func aStoreDoorTheSubscriptionReadShutsBeforeTheLiftLeavesTheBandToSayWhy() async throws {
    let offered = SubscriptionResponse(windmillOne: false, environment: "production", plan: nil, accessUntil: nil,
                                       governing: nil, others: [], manage: nil, purchasable: ["app_store"], offer: nil)
    let notOffered = SubscriptionResponse(windmillOne: false, environment: "production", plan: nil, accessUntil: nil,
                                          governing: nil, others: [], manage: nil, purchasable: [], offer: nil)
    let transport = FakeSubscriptionTransport()
    transport.state.withLock { $0.fetchResults = [.success(offered), .success(notOffered)] }

    let room = try room(inApp: true, subscriptionStore: FakeSubscriptionStore(), subscriptionTransport: transport)
    let app = try #require(room.app)
    app.subscription.sessionProvider = { SubscriptionSession(accountId: "00000000-0000-4000-8000-000000000001", token: SessionToken("played-token")) }
    app.account = "00000000-0000-4000-8000-000000000001"
    await app.subscription.refresh()
    room.rig.subscription.windmillOne = false

    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 1 }
    #expect(room.driver.lift == .windmillOne && room.model.talkAnswer == nil)

    await app.subscription.refresh()
    room.model.liftTalkFinger()

    #expect(!app.windmillOneOpen && room.driver.refusal == .noWindmillOne && room.driver.lift == nil)
    #expect(room.model.talkBand == TalkBand("Talk is part of Windmill One.", .dismiss) && room.driver.felt?.feel == .refused)
  }

  // After a press that opened the store door, a press let go while it is checked, a hold lifted or Stop, opens nothing: it
  // forgets what the last press met.
  @Test func aPressLetGoAfterTheStoreDoorOpenedOpensNothing() async throws {
    let offered = SubscriptionResponse(windmillOne: false, environment: "production", plan: nil, accessUntil: nil,
                                       governing: nil, others: [], manage: nil, purchasable: ["app_store"], offer: nil)
    let transport = FakeSubscriptionTransport()
    transport.state.withLock { $0.fetchResults = [.success(offered)] }

    let room = try room(inApp: true, subscriptionStore: FakeSubscriptionStore(), subscriptionTransport: transport)
    let app = try #require(room.app)
    app.subscription.sessionProvider = { SubscriptionSession(accountId: "00000000-0000-4000-8000-000000000001", token: SessionToken("played-token")) }
    app.account = "00000000-0000-4000-8000-000000000001"
    await app.subscription.refresh()
    room.rig.subscription.windmillOne = false

    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 1 }
    #expect(app.windmillOneOpen)
    app.windmillOneOpen = false

    room.rig.subscription.holding = true
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.driver.pressed == .hold && room.driver.checking }
    room.model.liftTalkFinger()
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 2 && !room.model.talkHolds }
    await Self.yields()
    #expect(!app.windmillOneOpen && room.driver.refusal == nil && room.driver.lift == nil && room.driver.felt?.feel == .personEnded)

    room.rig.subscription.holding = true
    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.driver.checking }
    room.model.stopTalk()
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 3 && !room.model.talkHolds }
    await Self.yields()
    #expect(!app.windmillOneOpen && room.driver.refusal == nil && room.driver.lift == nil)
    #expect(room.rig.telemetry.all == [TalkDriverTests.refused("noWindmillOne", phase: "before"), .event("journal_talk_cancelled", ["step": "checking"]),
                                       .event("journal_talk_cancelled", ["step": "checking"])])
  }

  @Test func aPressWhoseTypingCannotBeSavedOpensNothing() async throws {
    let room = try room()
    room.model.type("Up early.\nCoffee first.")
    room.reads.refusing.withLock { $0 = true }
    #expect(room.driver.press() == nil)
    #expect(!room.model.talkHolds && room.model.dirty && room.rig.subscription.reads == 0)
    #expect(room.model.error == "Couldn't save on this phone. Your writing stays in the editor. Try again.")
  }

  // Two presses at once are one: one check, one answer, one take (a reviewer's).
  @Test func twoPressesAtOnceAreOne() async throws {
    let room = try room()
    room.rig.subscription.holding = true
    room.model.pressTalk()
    room.model.pressTalk()
    #expect(room.driver.press() != nil)
    try await TalkDriverTests.waitUntil { room.rig.subscription.reads == 1 }
    await Self.yields()
    #expect(room.rig.subscription.reads == 1)
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { room.driver.phase == .connecting && room.model.talkAnswers == 1 }
    await Self.yields()
    #expect(room.model.talkAnswers == 1 && room.rig.subscription.reads == 1)
  }

  // Another device's change to today's page lands during a take: the take's next save writes its passage again from the
  // head it found (§5.3), and once given back the editor holds exactly what the store holds (a reviewer's).
  @Test func aChangeElsewhereDuringATakeLeavesTheRoomHoldingWhatTheStoreHolds() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text) == "Up early.\n\nWalked to the river." }
    _ = try room.rig.inspect.run(SaveWords(day: room.rig.today, body: "Up early. Rang home.\n\nWalked to the river.", retiring: []))
    room.model.refresh()
    #expect(room.model.talkHolds)
    Self.same(room.model.drawnToday.text, "Up early.\n\nWalked to the river.", "the page drawn is what Talk shows")
    socket.say(try Contract.turn(2, "Then soup."))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.text.hasSuffix("Then soup.") }
    room.driver.end()
    socket.say(try Contract.last("completed", "Walked to the river. Then soup."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    let stored = try room.rig.stored().text
    Self.same(room.model.document.body, stored, "the editor's page once given back")
    Self.same(room.model.drawnToday.text, stored, "the page drawn once given back")
    let overwritten = !stored.contains("Rang home.")
    #expect(overwritten, "the take's next save writes from the head it found")
  }

  // The account answers a claim while a take writes after its words: they join the account's page, which this phone had not
  // shown, and the take's later turns go on in it.
  @Test func aClaimAnsweredDuringATakeLosesNoneOfTheAccountsWords() async throws {
    let room = try room(page: PageDocument(body: "Account words."))
    room.rig.engine.sync()
    let written = PendingClaim(day: room.rig.today, claimId: "early-words", document: PageDocument(body: "Early words."), retirements: [:])
    let claim = try ClaimPageCommand(day: room.rig.today, document: written.latest, claimId: written.claimId)
    _ = try room.rig.engine.replica.commit(Journal.scope, Gesture(changes: [], command: Command(name: ClaimPageCommand.name,
      args: .object(JSON.Object(uniqueKeysWithValues: claim.args.map { ($0.key, $0.value) }))), local: [DeviceWrite(key: written.key, value: written.json)]))
    room.model.refresh()

    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text) == "Early words.\n\nWalked to the river." }
    room.rig.engine.sync(); room.model.refresh()
    socket.say(try Contract.turn(2, "Then soup."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Then soup.") == true }
    room.driver.end()
    socket.say(try Contract.last("completed", "Walked to the river. Then soup."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }

    room.model.refresh()
    let joined = "Account words.\n\nEarly words.\n\nWalked to the river. Then soup."
    Self.same(try room.rig.stored().text, joined, "the account's words, then this phone's")
    Self.same(room.model.document.body, joined, "the editor's page once given back")
  }

  // A turn whose save the store does not take is drawn unsettled; once a later save lands and the take ends, the room
  // holds exactly the page the take left (a reviewer's).
  @Test func aTurnTheStoreDidNotTakeIsDrawnUnsettledUntilASaveLands() async throws {
    let room = try room()
    let socket = try await listening(room)
    room.rig.replica.refusing.withLock { $0 = true }
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.model.drawnToday.text.hasSuffix("Walked to the river.") }
    await Self.yields()
    Self.same(try room.rig.stored().text, "Up early.\n", "the page the store holds")
    #expect(room.model.drawnToday.unsettled.isEmpty == false, "words the store lacks are drawn unsettled")
    room.rig.replica.refusing.withLock { $0 = false }
    socket.say(try Contract.turn(2, "Then soup."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Then soup.") == true }
    room.driver.end()
    socket.say(try Contract.last("completed", "Walked to the river. Then soup."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    let stored = try room.rig.stored().text
    Self.same(stored, "Up early.\n\nWalked to the river. Then soup.", "the page the take left")
    Self.same(room.model.document.body, stored, "the editor's page once given back")
  }

  // A press whose read of the store fails opens nothing, says Talk is busy, and gives the page back (a reviewer's).
  @Test func aPressWhoseReadFailsSaysBusyAndGivesThePageBack() async throws {
    let room = try room()
    room.rig.replica.failing.withLock { $0 = 1 }
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(room.model.talkBand == TalkBand("Talk is busy. Try again in a moment.", .dismiss) && room.model.writable && room.driver.phase == nil)
  }

  // MARK: - The finger (D-6)

  // A tap's take runs on past its lift, and so does a locked hold's; a hold that has not locked ends at the lift, as Stop
  // ends it. The take's end tells how it was pressed.
  @Test(arguments: TalkPress.allCases)
  func theLiftEndsOnlyAnUnlockedHold(_ press: TalkPress) async throws {
    let room = try room()
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = room.rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { room.driver.phase == .listening }
    if press != .tap { try await TalkDriverTests.waitUntil { room.driver.pressed == .hold } }
    if press == .lock {
      room.model.moveTalkFinger(rising: TalkFinger.lockTravel - 1)
      #expect(room.driver.pressed == .hold)
      room.model.moveTalkFinger(rising: TalkFinger.lockTravel)
      #expect(room.driver.pressed == .lock && room.driver.felt?.feel == .locked)
    }
    room.model.liftTalkFinger()
    #expect(room.driver.phase == (press == .hold ? .ending : .listening) && room.model.finger == nil)
    if press != .hold { room.model.stopTalk() }
    #expect(room.driver.felt?.feel == .personEnded)
    socket.say(try Contract.last("completed", ""))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.rig.telemetry.all == [TalkDriverTests.started(), TalkDriverTests.ended("person", pressed: press.rawValue)])
  }

  // Talk not on: a press is checked to the ask, which opens at the lift with no microphone; after Turn on the next press takes.
  @Test func aPressWhileTalkIsNotOnAsksOnceTheFingerLifts() async throws {
    let services = AiServicesModel.answered(on: [])
    let room = try room(services: services)

    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 1 }
    let whileDown = room.model.aiAsk
    room.model.liftTalkFinger()
    let ask = try #require(room.model.aiAsk)

    #expect(whileDown == nil && ask == AiAsk(feature: .talk, kind: .ask))
    #expect(room.driver.refusal == .notTurnedOn && room.rig.microphone.opened == 0 && room.rig.service.upgrades.waiters(for: Self.first) == 0)

    _ = services.answer(ask, with: .turnOn)
    room.model.aiAskAnswered(ask)
    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: Self.first) == 1 }

    #expect(room.model.aiAsk == nil && room.driver.phase == .connecting)
  }

  // A hold lifted while its slow press is still checked ends silently: nothing opens, no band stands, and the page is
  // given back. It is told as a press let go while it was checked.
  @Test func aHoldLiftedBeforeItsMicrophoneOpenedEndsSilently() async throws {
    let room = try room()
    room.rig.subscription.holding = true
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.driver.pressed == .hold }
    #expect(room.driver.checking && !room.driver.microphoneOpen && room.model.talkLine == .connecting)
    room.model.liftTalkFinger()
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { !room.driver.checking && !room.model.talkHolds }
    await Self.yields()
    #expect(room.driver.phase == nil && room.driver.felt?.feel == .personEnded && room.model.talkAnswer == nil)
    #expect(room.rig.microphone.opened == 0 && room.rig.service.upgrades.waiters(for: Self.first) == 0)
    #expect(room.rig.telemetry.all == [.event("journal_talk_cancelled", ["step": "checking"])])
    TalkDriverTests.leavesWhole(room.rig)
  }

  // A touch the system takes ends a hold as a lift would: one whose microphone is open stops, and one still checked ends
  // silently.
  @Test func aTouchTheSystemTakesEndsAHoldAsALift() async throws {
    let room = try room()
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = room.rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { room.driver.phase == .listening && room.driver.pressed == .hold }
    room.model.talkFingerTaken()
    #expect(room.driver.phase == .ending && room.model.finger == nil)
    socket.say(try Contract.last("completed", ""))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    room.driver.access.standings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: false))
    room.rig.subscription.holding = true
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.driver.pressed == .hold && room.driver.checking }
    room.model.talkFingerTaken()
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { !room.driver.checking && !room.model.talkHolds }
    #expect(room.model.finger == nil && room.model.talkAnswer == nil && room.rig.service.upgrades.waiters(for: Self.second) == 0)
    #expect(room.rig.telemetry.all == [TalkDriverTests.started(), TalkDriverTests.ended("person", pressed: "hold"),
                                       .event("journal_talk_cancelled", ["step": "checking"])])
  }

  // The system's question on the microphone takes the finger from a hold: the take goes on as a tapped take, hands-free
  // under Stop, and its end says it was a tap.
  @Test func aHoldTheMicrophoneQuestionTakesGoesOnAsATap() async throws {
    let room = try room()
    let (answered, answer) = AsyncStream<Void>.makeStream()
    room.rig.microphone.permission = .undetermined
    room.rig.microphone.prompt = { for await _ in answered { return } }
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.rig.microphone.asked == 1 && room.driver.pressed == .hold }
    #expect(room.driver.access.asksForMicrophone)
    room.model.talkFingerTaken()
    #expect(room.model.finger == nil && room.driver.pressed == .tap && room.driver.checking && room.model.stopShown)
    answer.yield()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: Self.first) == 1 }
    #expect(!room.driver.access.asksForMicrophone)
    let socket = room.rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { room.driver.phase == .listening }
    room.model.stopTalk()
    socket.say(try Contract.last("completed", ""))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.rig.telemetry.all == [TalkDriverTests.started(), TalkDriverTests.ended("person", pressed: "tap")])
  }

  // A quick take that opened no session leaves an earlier take's Undo offered, but its band does not speak for it: Stop
  // before its check, with no speech kept, says nothing, and leaving the app says why with Dismiss.
  @Test func aQuickTakeThatOpenedNothingBringsNoEarlierUndoBack() async throws {
    let room = try room()
    try await take(room)
    #expect(room.model.talkAnswer == .added && room.driver.access.opensQuick())
    for leaves in [false, true] {
      room.rig.subscription.holding = true
      room.model.pressTalk()
      #expect(room.driver.microphoneOpen && room.driver.checking)
      if leaves { room.driver.background() } else { room.model.stopTalk() }
      room.rig.subscription.letGo()
      try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.driver.checking && !room.model.talkHolds }
      #expect(room.driver.offersUndo && room.driver.ended?.started == false)
      #expect(room.model.talkBand == (leaves ? TalkBand("Talk stopped when you left Windmill.", .dismiss) : nil))
    }
  }

  // The standing goes with the account: a change of seat and the account leaving the phone forget it, so the next press
  // opens slow until a check of its own.
  @Test func theStandingGoesWithTheAccount() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    app.talkStandings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
    #expect(room.driver.access.opensQuick())
    app.beforeAccountChange()
    app.journal.talkSeatSettled()
    #expect(app.talkStandings.load() == nil && app.preferences.object(forKey: TalkStandingPreferences.key) == nil)
    room.rig.subscription.holding = true
    room.model.pressTalk()
    #expect(room.driver.checking && !room.driver.microphoneOpen && room.driver.felt?.feel == .pressed)
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { room.driver.phase == .connecting }
    app.talkStandings.keep(TalkAccess.Standing(account: "acct-1", opensQuick: true))
    app.forgetAccount("acct-1")
    #expect(app.talkStandings.load() == nil && app.preferences.object(forKey: TalkStandingPreferences.key) == nil)
  }

  // MARK: - The first run's notes

  // The first press of Talk that begins a take lifts the first run's notes as the first keystroke does: the ink notes go,
  // told once, and the placeholder retires in the journal's state. A press refused lifts nothing, as a keystroke the
  // editor refuses lifts nothing; a second take, or a take after the keystroke, moves neither again.
  @Test(arguments: [true, false]) func theFirstPressThatBeginsATakeLiftsTheFirstRunsNotes(talking: Bool) async throws {
    let room = try room(page: nil)
    room.rig.pull()
    room.model.openJournal()
    #expect(room.model.inkVisible && room.model.showPlaceholder)
    if talking {
      room.rig.room.signedInFor = 0
      room.model.pressTalk()
      try await TalkDriverTests.waitUntil { room.model.talkAnswers == 1 }
      #expect(room.driver.refusal == .signedOut && room.model.inkVisible && room.model.showPlaceholder)
      room.rig.room.signedInFor = .max
      room.model.pressTalk()
      try await TalkDriverTests.waitUntil { room.driver.phase == .connecting }
    } else {
      room.model.type("A line.")
      room.model.saveTask?.cancel()
    }
    #expect(!room.model.inkVisible && room.model.room?.state.placeholder == "retired")
    #expect(try room.rig.inspect.read(Journal.scope, JournalRoom.init).state.placeholder == "retired")
    if talking {
      room.driver.end()
      try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
      #expect(!room.model.showPlaceholder && room.model.document.body.isEmpty)
    }
    try await take(room, callId: talking ? Self.second : Self.first, words: "Home by six.")
    #expect(!room.model.inkVisible && room.model.room?.state.placeholder == "retired")
    let inkTold = room.told.all.filter { if case .event(_, let properties) = $0 { return properties["screen"] == "ink_notes" }; return false }
    #expect(inkTold == [.event("first_run_screen_viewed", ["screen": "ink_notes"]),
                        .event("first_run_choice", ["screen": "ink_notes", "action": "dismiss_ink"])])
  }

  // A first run's press the take ends at once, the day's end near, opens no take: the ink notes stay, nothing is told of
  // them, and the placeholder stays pending, while the band says when Talk starts again.
  @Test func aFirstRunPressTheDaysEndEndsAtOnceLiftsNothing() async throws {
    let room = try room(at: 1_790_899_190_000, page: nil)
    room.rig.pull()
    room.model.openJournal()
    #expect(room.model.inkVisible && room.model.showPlaceholder)
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.driver.ended?.started == false && room.driver.ended?.end.cause == .dayEnd)
    #expect(room.model.inkVisible && room.model.showPlaceholder && room.model.room?.state.placeholder == "pending")
    #expect(try room.rig.inspect.read(Journal.scope, JournalRoom.init).state.placeholder == "pending")
    let inkTold = room.told.all.filter { if case .event(_, let properties) = $0 { return properties["screen"] == "ink_notes" }; return false }
    #expect(inkTold == [.event("first_run_screen_viewed", ["screen": "ink_notes"])])
  }

  // A placeholder the room cannot retire at a press is reported and shows no line, during the take or after it: nothing
  // the person wrote failed.
  @Test func aPlaceholderThatCannotRetireAtAPressIsReportedAndShowsNoLine() async throws {
    let room = try room(page: nil)
    room.rig.pull()
    room.model.openJournal()
    room.reads.refusing.withLock { $0 = true }
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { room.driver.phase == .connecting }
    #expect(room.model.error == nil && room.model.talkHolds && !room.model.inkVisible && room.model.room?.state.placeholder == "pending")
    room.reads.refusing.withLock { $0 = false }
    room.driver.end()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.model.error == nil && !room.model.dirty && room.model.document.body.isEmpty)
    let failures = room.told.all.filter { if case .failure = $0 { return true }; return false }
    #expect(failures == [.failure("journal_choice", kind: "unexpected", [:])])
  }

  // Signed out in the app, a press begins no take and retires no placeholder; its answer opens the sign-in sheet, which
  // lifts the ink notes as any sheet over the room does.
  @Test func aSignedOutPressInTheAppRetiresNothingAndItsSignInSheetLiftsTheInk() async throws {
    let room = try room(inApp: true, page: nil)
    room.rig.pull()
    room.model.openJournal()
    #expect(room.model.inkVisible && room.model.showPlaceholder)
    room.rig.room.signedInFor = 0
    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.model.talkAnswers == 1 }
    #expect(room.driver.refusal == .signedOut && room.driver.phase == nil && room.app?.sheet != nil)
    #expect(!room.model.inkVisible && room.model.room?.state.placeholder == "pending")
    let inkTold = room.told.all.filter { if case .event(_, let properties) = $0 { return properties["screen"] == "ink_notes" }; return false }
    #expect(inkTold == [.event("first_run_screen_viewed", ["screen": "ink_notes"]),
                        .event("first_run_choice", ["screen": "ink_notes", "action": "dismiss_ink"])])
  }

  // MARK: - Undo

  // Undo gives the room the page from before the take, leaves the bar with the lit passage, and typing after it keeps that
  // page and the typing.
  @Test func undoGivesTheRoomThePageFromBeforeTheTakeAndLeavesTheBar() async throws {
    let room = try room()
    try await take(room)
    #expect(room.model.talkAnswer == .added)
    #expect(room.model.drawnToday.lit == NSRange(location: 11, length: 20) && room.model.drawnToday.unsettled.isEmpty)
    room.model.undoTalk()
    Self.same(try room.rig.stored().text, "Up early.\n", "the page after Undo")
    Self.same(room.model.document.body, "Up early.\n", "the editor's page after Undo")
    #expect(room.model.talkAnswer == nil && room.model.drawnToday.lit == nil)
    room.model.editing = true
    room.model.type("Up early.\nTea after.")
    #expect(room.model.save())
    await Self.yields()
    Self.same(try room.rig.stored().text, "Up early.\nTea after.", "the page typed after Undo")
  }

  // The bar's Undo and the passage's light end together at a tap on the canvas, a keystroke or a new take, and no band ever
  // stands beside that Undo (J.4).
  @Test(arguments: ["tap", "keystroke", "take"]) func theBarsUndoAndTheLightEndTogether(at end: String) async throws {
    let room = try room()
    try await take(room)
    #expect(room.model.undoInBar && room.model.talkBand == nil && room.model.drawnToday.lit == NSRange(location: 11, length: 20))

    switch end {
    case "tap": room.model.canvasTapped()
    case "keystroke": room.model.editing = true
    default: room.model.pressTalk()
    }

    #expect(!room.model.undoInBar && room.model.talkBand == nil && room.model.drawnToday.lit == nil)
  }

  // A take that ended by itself says why, with its Undo in the band, which a tap on the canvas leaves standing.
  @Test func aTapLeavesABandThatSpeaks() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    room.driver.background()
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.model.talkBand == TalkBand("Talk stopped when you left Windmill.", .undo) && !room.model.undoInBar)

    room.model.canvasTapped()

    #expect(room.model.talkBand == TalkBand("Talk stopped when you left Windmill.", .undo) && room.model.drawnToday.lit != nil)
  }

  // A change elsewhere just after a take: the passage is lit only over the page the take left, and Undo says the page
  // changed and leaves it.
  @Test func anUndoAChangeMadeElsewhereRefusedLeavesTheWordsAndSaysSo() async throws {
    let room = try room()
    try await take(room)
    _ = try room.rig.inspect.run(SaveWords(day: room.rig.today, body: "Up early. Rang home after.\n\nWalked to the river.", retiring: []))
    room.model.refresh()
    #expect(room.model.talkAnswer == .added && room.model.drawnToday.lit == nil,
            "the lit passage stands only over the page the take left")
    room.model.undoTalk()
    #expect(room.driver.undone == false && !room.driver.offersUndo)
    Self.same(try room.rig.stored().text, "Up early. Rang home after.\n\nWalked to the river.", "the page after the refused Undo")
    Self.same(room.model.document.body, "Up early. Rang home after.\n\nWalked to the river.", "the editor's page after the refused Undo")
    #expect(room.model.talkBand == TalkBand("Couldn’t undo. The page changed.", .dismiss))
    room.model.dismissTalkBand()
    #expect(room.model.talkAnswer == nil)
  }

  // An Undo the store does not take leaves the words, the page as the store holds it, and Undo offered (a reviewer's).
  @Test func anUndoTheStoreDoesNotTakeLeavesTheWordsAndUndoOffered() async throws {
    let room = try room()
    try await take(room)
    room.rig.replica.refusing.withLock { $0 = true }
    room.model.undoTalk()
    room.rig.replica.refusing.withLock { $0 = false }
    await Self.yields()
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page after the Undo not taken")
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page after the Undo not taken")
    #expect(room.model.talkAnswer == .added)
    room.model.undoTalk()
    Self.same(try room.rig.stored().text, "Up early.\n", "the page after the second Undo")
    #expect(room.model.talkAnswer == nil)
  }

  // MARK: - The band

  @Test func theTakeTheDaysEndEndedSaysSoOnTheNewDaysPage() async throws {
    let room = try room(at: 1_790_899_140_000)
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text) == "Up early.\n\nWalked to the river." }
    let mustEndBy = try #require(room.driver.mustEndBy)
    room.rig.time.move(to: mustEndBy)
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.model.talkBand == TalkBand("Talk stops just before midnight.", .undo))
    room.rig.time.move(to: mustEndBy + 60_000)
    room.model.refresh()
    let empty = room.model.document.body.isEmpty
    #expect(room.model.editorDay == room.model.today && empty)
    #expect(room.model.talkBand == TalkBand("Talk stops just before midnight.", room.driver.offersUndo ? .undo : .dismiss))
  }

  @Test func theUndoOfATakeThatEndedBeforeTheDayChangedGoesWithTheDay() async throws {
    let room = try room()
    try await take(room)
    #expect(room.model.talkAnswer == .added)
    try await room.rig.moveOn(86_400_000)
    room.model.refresh()
    #expect(room.model.talkAnswer == nil)
  }

  @Test func theBandLeavesByItsControlWriteOrANewDayAndAPressBringsItsOwnAnswer() async throws {
    let room = try room()
    room.rig.subscription.windmillOne = false
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    let refused = TalkBand("Talk is part of Windmill One.", .dismiss)
    #expect(room.model.talkBand == refused)
    room.model.dismissTalkBand()
    #expect(room.model.talkAnswer == nil)
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(room.model.talkBand == refused)
    room.model.editing = true
    #expect(room.model.talkAnswer == nil)
    room.model.editing = false
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(room.model.talkBand == refused)
    try await room.rig.moveOn(86_400_000)
    room.model.refresh()
    #expect(room.model.talkAnswer == nil)
  }

  // A failed delete's band stands in Talk's place, so it leaves for what a press answers and for writing.
  @Test func aFailedDeletesBandLeavesAtAPressAndWithWriting() async throws {
    let room = try room()
    room.reads.refusing.withLock { $0 = true }
    room.model.deletePage(room.model.today.adding(days: -1))
    #expect(room.model.deleteFailed)

    room.reads.refusing.withLock { $0 = false }
    room.rig.subscription.windmillOne = false
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(!room.model.deleteFailed && room.model.talkBand == TalkBand("Talk is part of Windmill One.", .dismiss))

    room.reads.refusing.withLock { $0 = true }
    room.model.deletePage(room.model.today.adding(days: -1))
    #expect(room.model.deleteFailed)
    room.model.editing = true
    #expect(!room.model.deleteFailed)
  }

  // Update and Open Settings lead out of Windmill: each is told as a step of Talk's band, and the band goes.
  @Test func theBandsControlsThatLeadOutAreToldAndTheBandGoes() async throws {
    let room = try room()
    room.rig.subscription.windmillOne = false
    for step in ["update", "settings"] {
      await room.driver.press()?.value
      try await TalkDriverTests.waitUntil { !room.model.talkHolds }
      #expect(room.model.talkBand != nil)
      room.model.followTalkBand(step)
      #expect(room.model.talkAnswer == nil)
    }
    #expect(room.told.all.filter { if case .event("journal_talk_band", _) = $0 { true } else { false } }
              == [.event("journal_talk_band", ["step": "update", "door": "band"]), .event("journal_talk_band", ["step": "settings", "door": "band"])])
  }

  // A refused Undo, then a press the full page ends at once: the band says the page is full (a reviewer's).
  @Test func aPressTheFullPageEndsAfterARefusedUndoSaysThePageIsFull() async throws {
    let room = try room()
    try await take(room)
    _ = try room.rig.inspect.run(SaveWords(day: room.rig.today, body: String(repeating: "z", count: JournalRules.body.max - 2), retiring: []))
    room.model.refresh()
    room.model.undoTalk()
    #expect(room.model.talkBand == TalkBand("Couldn’t undo. The page changed.", .dismiss))
    room.model.dismissTalkBand()
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(room.driver.ended?.end.cause == .pageFull && room.driver.ended?.started == false && room.driver.refusal == nil)
    #expect(room.model.talkBand == TalkBand("Today’s page is full.", .dismiss),
            "the band says \(room.model.talkBand?.sentence ?? "nothing"); undone \(String(describing: room.driver.undone))")
  }

  // The same at the day's last seconds: the band says Talk starts after midnight (a reviewer's).
  @Test func aPressTheDaysEndEndsAfterARefusedUndoSaysTalkStartsAfterMidnight() async throws {
    let room = try room(at: 1_790_899_000_000)
    try await take(room)
    _ = try room.rig.inspect.run(SaveWords(day: room.rig.today, body: "Up early. Rang home.\n\nWalked to the river.", retiring: []))
    room.model.refresh()
    room.model.undoTalk()
    #expect(room.model.talkBand == TalkBand("Couldn’t undo. The page changed.", .dismiss))
    let dayEndsAt: Int64 = 1_790_899_200_000
    try await room.rig.move(to: dayEndsAt - 10_000)
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(room.driver.ended?.end.cause == .dayEnd && room.driver.ended?.started == false)
    #expect(room.model.talkBand == TalkBand("Talk starts again after midnight.", .dismiss),
            "the band says \(room.model.talkBand?.sentence ?? "nothing")")
  }

  // A take the person ends before it wrote a word shows no band, also after a refused Undo (a reviewer's).
  @Test func aPersonEndedTakeThatWroteNothingAfterARefusedUndoShowsNoBand() async throws {
    let room = try room()
    try await take(room)
    _ = try room.rig.inspect.run(SaveWords(day: room.rig.today, body: "Up early. Rang home.\n\nWalked to the river.", retiring: []))
    room.model.refresh()
    room.model.undoTalk()
    let socket = try await listening(room, callId: Self.second)
    room.driver.end()
    socket.say(try Contract.last("completed", ""))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    #expect(room.model.talkAnswer == nil, "the band says \(room.model.talkBand?.sentence ?? "nothing")")
  }

  // A refusal is what the last press said, over an earlier take that still offers Undo; dismissed, nothing stands
  // (a reviewer's).
  @Test func aRefusalOverAnEarlierTakeIsTheBandAndTheTakesUndoIsNotDrawn() async throws {
    let room = try room()
    try await take(room)
    room.rig.subscription.windmillOne = false
    await room.driver.press()?.value
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    #expect(room.model.talkBand == TalkBand("Talk is part of Windmill One.", .dismiss) && room.model.drawnToday.lit == nil)
    room.model.dismissTalkBand()
    #expect(room.model.talkAnswer == nil)
  }

  // MARK: - The room left, covered, or its account changed

  // Another room in front during a take ends it as Stop does: its words stay, and on return no band and no Undo stand.
  @Test func leavingTheRoomDuringATakeEndsItWithItsWordsAndNoBandOnReturn() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    app.selectedRoom = .gym
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    #expect(room.rig.microphone.closed == 1 && room.model.talkHolds)
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    app.selectedRoom = .journal
    await Self.yields()
    #expect(room.driver.ended?.end.cause == .person && room.model.talkAnswer == nil && room.model.drawnToday.lit == nil)
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page on return")
  }

  // A sheet over the room during a take, the account's or one of the room's own, ends it as Stop does; once the sheet
  // closes Undo stands in the bar.
  @Test(arguments: ["account", "room"]) func aSheetOverTheRoomDuringATakeEndsItAndUndoStandsOnceItCloses(_ sheet: String) async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    if sheet == "account" { app.sheet = .you } else { app.roomSheetUp = true }
    try await TalkDriverTests.waitUntil { room.driver.phase == .ending }
    #expect(!room.model.talkPressable)
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    if sheet == "account" { app.sheet = nil } else { app.roomSheetUp = false }
    await Self.yields()
    #expect(room.driver.ended?.end.cause == .person && room.model.talkPressable)
    #expect(room.model.talkAnswer == .added && room.model.drawnToday.lit == NSRange(location: 11, length: 20))
  }

  // A sheet that rises while a press is checked: the take the check then opens ends at once, out of sight, and no press
  // is taken while the sheet stands.
  @Test func aPressCheckedAsASheetRisesOpensNoTakeBehindIt() async throws {
    let room = try room(inApp: true)
    let app = try #require(room.app)
    room.rig.subscription.holding = true
    let answers = room.model.talkAnswers
    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.driver.checking && room.rig.subscription.reads == 1 }
    app.sheet = .you
    room.rig.subscription.letGo()
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds && room.model.talkAnswers == answers + 1 }
    #expect(room.driver.ended?.end.cause == .person && room.driver.ended?.started == false)
    room.model.pressTalk()
    #expect(!room.driver.checking && room.model.talkAnswers == answers + 1 && room.rig.subscription.reads == 1, "a press is taken at once, or not")
  }

  // The app leaving while a press is checked, and a change of seat then, each give the page back (a reviewer's).
  @Test(arguments: ["background", "seat"]) func aPressLetGoGivesThePageBack(_ how: String) async throws {
    let room = try room()
    room.rig.subscription.holding = true
    room.model.pressTalk()
    try await TalkDriverTests.waitUntil { room.driver.checking && room.rig.subscription.reads == 1 }
    #expect(room.model.talkHolds && !room.model.writable)
    if how == "background" { room.driver.background() } else { room.model.talkSeatWillChange() }
    try await TalkDriverTests.waitUntil { !room.model.talkHolds }
    room.rig.subscription.letGo()
    await Self.yields()
    #expect(room.model.writable && room.driver.phase == nil && room.model.talkAnswer == nil)
    Self.same(room.model.document.body, "Up early.\n", "the editor's page")
  }

  // The app leaving during a take: its words stay, the page is the store's, and the band says so with Undo (a reviewer's).
  @Test func leavingTheAppDuringATakeKeepsItsWordsAndTheBandSaysSo() async throws {
    let room = try room()
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    room.driver.background()
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { room.driver.phase == .ended && !room.model.talkHolds }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page the take left")
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page")
    #expect(room.model.talkBand == TalkBand("Talk stopped when you left Windmill.", .undo))
  }

  // A change of account during a take, as sign-out and account deletion make it through AppModel: the take's words are
  // saved, and the room has read them and has its page back before the account changes, with nothing of the take standing.
  @Test func anAccountChangeDuringATakeSavesItAndGivesThePageBackAtOnce() async throws {
    let room = try room(inApp: true)
    let socket = try await listening(room)
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text)?.hasSuffix("Walked to the river.") == true }
    Self.same(room.model.document.body, "Up early.\n", "the editor's page before the account changes")
    try #require(room.app).beforeAccountChange()
    #expect(!room.model.talkHolds && room.model.writable && room.driver.page == nil && room.model.talkAnswer == nil)
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the page the take left")
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page once the seat changed")
    #expect(room.awake.holders.isEmpty)
  }

  // MARK: - The screen awake

  // A Talk take and a workout on screen, ending in every order, through the real driver's hold (a reviewer's).
  @Test(arguments: [["talk+", "workout+", "talk-", "workout-"], ["talk+", "workout+", "workout-", "talk-"],
                    ["workout+", "talk+", "talk-", "workout-"], ["workout+", "talk+", "workout-", "talk-"],
                    ["talk+", "talk-", "workout+", "workout-"], ["workout+", "workout-", "talk+", "talk-"]])
  func theScreenStaysAwakeWhileEitherNeedsIt(_ order: [String]) async throws {
    let room = try room()
    var socket: PlayedLiveSocket?
    var expected: [Bool] = []
    var holders = 0
    for event in order {
      switch event {
      case "talk+": socket = try await listening(room, callId: socket == nil ? Self.first : Self.second)
      case "talk-":
        room.driver.end()
        socket?.say(try Contract.last("completed", ""))
        try await TalkDriverTests.waitUntil { room.driver.phase == .ended }
      case "workout+": room.awake.keep(true, for: .workout)
      default: room.awake.keep(false, for: .workout)
      }
      let before = holders
      holders += event.hasSuffix("+") ? 1 : -1
      if (before == 0) != (holders == 0) { expected.append(holders > 0) }
      #expect(room.awake.holders.count == holders, "after \(event)")
    }
    #expect(room.applied.values == expected && room.awake.holders.isEmpty)
  }

  // MARK: - A recovery

  // The room as a process that ended during a take leaves it: today's page with the session's words as they arrived and
  // the take's mark standing, and the editor's draft where a `draft` was typed and not yet saved; the journal's scope
  // pulled whole where `whole`.
  func marked(inApp: Bool = false, whole: Bool = true, draft: String? = nil) throws -> Room {
    let page = "Up early.\n\nWalked to"
    let mark = TalkMark(day: "2026-10-01", bytesBefore: 9, pageDigest: TalkMark.digest(of: page),
                        sessions: [TalkMark.Session(callId: "AAAAAAAAAAAAAAAAAAAAAA", bytesSaved: 9, heardAt: 1_790_856_000_000)])
    let room = try room(inApp: inApp, page: PageDocument(body: page, source: "spoken"), mark: mark, draft: draft)
    room.rig.room.pulled = false
    if whole { room.rig.pull() }
    return room
  }

  // The session's result answered with `words`, once its read waits.
  static func answer(_ room: Room, _ words: String) async throws {
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    room.rig.service.results.give(.json(try Contract.last("completed", words), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA")
  }

  // The room opened with a mark standing and its scope whole recovers it: the editor stays the person's, no hold is taken
  // and no band speaks, and the room reads the page the recovery wrote.
  @Test func aRoomOpenedWithAMarkStandingRecoversIt() async throws {
    let room = try marked()
    room.model.openJournal()
    #expect(room.driver.phase == .recovering && !room.model.talkHolds && room.model.editorEditable && room.model.talkLine == nil)
    try await Self.answer(room, "Walked to the river.")
    try await TalkDriverTests.waitUntil { room.driver.phase == .recovered }
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page")
    #expect(try room.rig.stored().mark == nil && room.model.talkAnswer == nil && !room.model.talkHolds)
    #expect(room.applied.values == [], "the screen was never kept awake")
  }

  // With the scope not yet whole the room's word starts nothing; the engine's word that it was pulled starts the
  // recovery. Signed out, it never starts.
  @Test func aRoomWaitsForItsScopeWholeAndRecoversNothingSignedOut() async throws {
    let room = try marked(inApp: true, whole: false)
    room.model.openJournal()
    #expect(room.driver.phase == nil)
    room.rig.pull()
    room.app?.poll()
    #expect(room.driver.phase == .recovering)
    let signedOut = try marked()
    signedOut.rig.room.signedInFor = 0
    signedOut.model.openJournal()
    #expect(signedOut.driver.phase == nil && signedOut.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
  }

  // The room's word is not given while a take runs: a press during a recovery ends it, and the room's next word while the
  // take connects starts nothing.
  @Test func theRoomGivesNoWordWhileATakeRuns() async throws {
    let room = try marked()
    room.model.openJournal()
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    await room.driver.press()?.value
    #expect(room.driver.phase == .connecting && room.model.talkRuns)
    room.model.recoverTalk()
    #expect(room.driver.phase == .connecting && room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
  }

  // R-16: a recovery's write under an editor focused and not dirty is read into the editor in the turn it is stored, with
  // no wait between, so the next keystroke's save keeps the settled words.
  @Test func aRecoverysWriteUnderAFocusedEditorMeetsTheNextKeystroke() async throws {
    let room = try marked()
    room.model.editing = true
    room.model.openJournal()
    try await Self.answer(room, "Walked to the river.")
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text) == "Up early.\n\nWalked to the river." }
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river.", "the editor's page the turn the write is stored")
    #expect(room.model.editing)
    room.model.type(room.model.document.body + " Home by six.")
    #expect(room.model.save())
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river. Home by six.", "the page after the next keystroke's save")
  }

  // R-16: typing that waits unsaved as the answer arrives is saved first, with no hold taken and the keyboard left alone,
  // and wins: the recovery writes nothing, the mark is cleared, and the typing stands in the store as the page.
  @Test func aRecoverysWriteUnderTypingNotYetSavedKeepsTheDraft() async throws {
    let room = try marked()
    room.model.editing = true
    room.model.openJournal()
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    room.model.type(room.model.document.body + "\n\nZebra kite.")
    room.model.saveTask?.cancel()
    try await Self.answer(room, "Walked to the river.")
    try await TalkDriverTests.waitUntil { room.driver.phase == .recovered }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to\n\nZebra kite.", "the typing, saved before the answer")
    Self.same(room.model.document.body, "Up early.\n\nWalked to\n\nZebra kite.", "the editor's page")
    #expect(try room.rig.stored().mark == nil && !room.model.dirty && room.model.editing && !room.model.talkHolds)
    #expect(room.rig.telemetry.all.contains(TalkDriverTests.recovered("recovered", answered: 1)))
  }

  // R-16 over a draft a process left: the room opens with the typing unsaved, the recovery's answer arrives, and the typing
  // is saved first and wins; launched again over the store, the typed words are on the page.
  @Test func aRecoverysWriteKeepsTheEditorsDraft() async throws {
    let room = try marked(draft: "Up early.\n\nWalked to\n\nZebra kite.")
    #expect(room.model.dirty)
    room.model.openJournal()
    try await Self.answer(room, "Walked to the river.")
    try await TalkDriverTests.waitUntil { room.driver.phase == .recovered }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to\n\nZebra kite.", "the typing, saved before the answer")
    #expect(try room.rig.stored().mark == nil)
    let again = try JournalModel(runner: ActionRunner(replica: room.rig.engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0)),
                                 preferences: UserDefaults(suiteName: UUID().uuidString)!, aiServices: .answered(on: []), telemetry: TelemetryLog())
    Self.same(again.document.body, "Up early.\n\nWalked to\n\nZebra kite.", "the page launched again")
  }

  // R-16: typing whose save does not commit keeps the answer from being stepped: the mark stands, the result is read again
  // `RESULT_POLL` later, and the failed save is told once, as Talk's, never as the room's; once the typing saves, it wins.
  @Test func anAnswerOverTypingThatCannotBeSavedIsReadAgain() async throws {
    let room = try marked()
    room.model.openJournal()
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    room.model.type(room.model.document.body + "\n\nZebra kite.")
    room.model.saveTask?.cancel()
    room.reads.refusing.withLock { $0 = true }
    for _ in 0..<2 {
      try await Self.answer(room, "Walked to the river.")
      try await TalkDriverTests.waitUntil { room.driver.timer?.at == room.rig.now + 5_000 }
      #expect(try room.rig.stored().mark != nil && room.driver.phase == .recovering && room.model.dirty)
      try await room.rig.moveOn(5_000)
    }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to", "the page as the process left it")
    let reports = room.rig.telemetry.all.filter { if case .failure("journal-talk-recover", _, _) = $0 { true } else { false } }
    #expect(reports == [.failure("journal-talk-recover", kind: "unsaved", ["room": "journal"])])
    #expect(!room.told.all.contains { if case .failure = $0 { true } else { false } }, "the room told nothing of Talk's saves")
    room.reads.refusing.withLock { $0 = false }
    try await Self.answer(room, "Walked to the river.")
    try await TalkDriverTests.waitUntil { room.driver.phase == .recovered }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to\n\nZebra kite.", "the typing, saved at last")
    #expect(try room.rig.stored().mark == nil && !room.model.dirty)
  }

  // Two sessions answer one after the other, under a focused editor: the room reads the page after each write, in the
  // turn it is stored.
  @Test func theRoomReadsThePageAfterEachOfTwoWrites() async throws {
    let page = "Up early.\n\nWalked to Then home"
    let mark = TalkMark(day: "2026-10-01", bytesBefore: 9, pageDigest: TalkMark.digest(of: page),
                        sessions: [TalkMark.Session(callId: "AAAAAAAAAAAAAAAAAAAAAA", bytesSaved: 9, heardAt: 1_790_856_000_000),
                                   TalkMark.Session(callId: "BBBBBBBBBBBBBBBBBBBBBB", bytesSaved: 9, heardAt: 1_790_856_000_000)])
    let room = try room(page: PageDocument(body: page, source: "spoken"), mark: mark)
    room.rig.pull()
    room.model.editing = true
    room.model.openJournal()
    let results = room.rig.service.results
    try await TalkDriverTests.waitUntil { results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 && results.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA")
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text) == "Up early.\n\nWalked to the river. Then home" }
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river. Then home", "the editor's page after the first write")
    results.give(.json(try Contract.last("completed", "Then home by six."), status: 200), to: "BBBBBBBBBBBBBBBBBBBBBB")
    try await TalkDriverTests.waitUntil { (try? room.rig.stored().text) == "Up early.\n\nWalked to the river. Then home by six." }
    Self.same(room.model.document.body, "Up early.\n\nWalked to the river. Then home by six.", "the editor's page after the second write")
    #expect(try room.rig.stored().mark == nil && room.rig.telemetry.all.contains(TalkDriverTests.recovered("recovered", sessions: 2, answered: 2, written: 2)))
  }

  // A1: from a change of seat until the app says the seat is settled, nothing begins: the sign-out's confirmation waits on
  // the person with the account still bound, and neither the next poll nor a press begins anything.
  @Test func aChangeOfSeatForgetsARecoveryAndNoPollBeginsItAgain() async throws {
    let room = try marked(inApp: true)
    let app = try #require(room.app)
    room.model.openJournal()
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    app.beforeAccountChange()
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 }
    app.poll()
    #expect(room.driver.phase == nil && room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
    let handedOver = room.model.talkHolds
    #expect(room.driver.press() == nil && room.model.talkHolds == handedOver && !room.driver.checking, "a press in the window opens nothing")
    #expect(try room.rig.stored().mark != nil, "the mark stays the account's")
  }

  // A sign-out the person calls off settles the seat: the same account's mark is recovered at the next poll.
  @Test func aSignOutCalledOffLetsTheMarkBeRecoveredAtTheNextPoll() async throws {
    let room = try marked(inApp: true)
    let app = try #require(room.app)
    app.beforeAccountChange()
    app.poll()
    #expect(room.driver.phase == nil)
    await app.cancelSignOut()
    app.poll()
    #expect(room.driver.phase == .recovering)
    try await Self.answer(room, "Walked to the river.")
    try await TalkDriverTests.waitUntil { room.driver.phase == .recovered }
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to the river.", "the part replaced by its result")
  }

  // A5: a driver replaced while it recovers is let go, and its recovery with it: its read goes and it writes nothing more.
  @Test func aDriverReplacedWhileItRecoversIsLetGo() async throws {
    let room = try marked()
    let rig = room.rig
    let driver = {
      try TalkDriver(
        runner: rig.runner, access: rig.driver.access,
        capture: MicrophoneCapture(microphone: rig.microphone, foreground: rig.foreground, telemetry: rig.driver.access.telemetry, sleep: PlayedTicks().sleep),
        room: room.model, backgroundTime: BackgroundActivity(time: rig.lent), keepAwake: { _ in }, clock: rig.time, mint: { "YYYYYYYYYYYYYYYYYYYYYY" })
    }
    weak var old: TalkDriver?
    do {
      let first = try driver()
      room.model.talk = first
      old = first
    }
    room.model.openJournal()
    try await TalkDriverTests.waitUntil { old?.phase == .recovering && rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    room.model.talk = try driver()
    try await TalkDriverTests.waitUntil("the driver replaced is let go") { old == nil && rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 }
    Self.same(try rig.stored().text, "Up early.\n\nWalked to", "the page as the process left it")
    #expect(try rig.stored().mark != nil)
  }

  // N2: a room held for a discard owed (`editorReadOnly`) begins no recovery and takes no press, so nothing of Talk's is
  // under way for the discard's retry to forget: no read, no wake, no press, no page held.
  @Test func aRoomHeldForAnOwedDiscardIsNotWrittenByARecovery() async throws {
    let room = try marked(inApp: true)
    let app = try #require(room.app)
    app.discardOwed = OwedDiscard(account: "acct-1", closingOn: nil)
    #expect(room.model.editorReadOnly)
    room.model.openJournal()
    app.poll()
    room.model.pressTalk()
    #expect(room.driver.phase == nil && room.driver.reads.isEmpty && room.driver.timer == nil && !room.driver.checking && !room.model.talkHolds)
    #expect(room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0 && room.model.talkAnswers == 0)
    Self.same(try room.rig.stored().text, "Up early.\n\nWalked to", "the page the process left")
  }

  // A sign-out refused after the change began settles the seat: the same account's mark is recovered at the next poll.
  @Test func aSignOutRefusedSettlesTheSeat() async throws {
    let room = try marked(inApp: true)
    let app = try #require(room.app)
    app.beforeAccountChange()
    app.poll()
    #expect(room.driver.phase == nil)
    await app.refuseSignOut("x")
    app.poll()
    #expect(room.driver.phase == .recovering)
  }

  // N4: a page too large to save before a recovery's answer is told once, as Talk's `unsaved`, and never as the room's
  // refused save, at each of its retries.
  @Test func aPageTooLargeIsNotToldAtEachRetry() async throws {
    let room = try marked()
    room.model.openJournal()
    try await TalkDriverTests.waitUntil { room.rig.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    room.model.editing = true
    room.model.type(room.model.document.body + "\n\n" + String(repeating: "Zebra kite. ", count: 11_000))
    room.model.saveTask?.cancel()
    let before = room.told.all.count
    for _ in 0..<3 {
      try await Self.answer(room, "Walked to the river.")
      try await TalkDriverTests.waitUntil { room.driver.timer?.at == room.rig.now + 5_000 }
      try await room.rig.moveOn(5_000)
    }
    #expect(!room.told.all.dropFirst(before).contains { if case .event("journal_save_refused", _) = $0 { true } else { false } })
    let unsaved = room.rig.telemetry.all.filter { if case .failure("journal-talk-recover", "unsaved", _) = $0 { true } else { false } }
    #expect(try room.rig.stored().mark != nil && unsaved.count == 1 && room.model.dirty)
  }

  // A4: a poll's read of the store that fails, with no take and no recovery under way, is the room's to report, never a
  // take's failed read.
  @Test func aPollsFailedReadIsNoTakesFailedRead() async throws {
    let room = try room(inApp: true)
    room.rig.pull()
    room.rig.replica.failing.withLock { $0 = 1 }
    try #require(room.app).poll()
    #expect(!room.rig.telemetry.all.contains { if case .failure("journal-talk-read", _, _) = $0 { true } else { false } })
  }
}

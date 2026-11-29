import Foundation
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncCore
import SyncEngine
import SyncIOS
@testable import Windmill

// The journal room with Talk in it: the room hands today's page to a press, saves only typing that waits unsaved, holds
// the editor while a take runs, reads the page again after each of a take's saves, its end, its Undo and a change of seat,
// and says in its band what the driver published. A driver of the played service, microphone and clock, over a stepped
// store whose page reads "Up early.\n"; the words are made up.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct JournalModelTalkTests {
  static let first = "EEEEEEEEEEEEEEEEEEEEEE", second = "FFFFFFFFFFFFFFFFFFFFFF"

  // The room's model over the rig's store, and a driver over the rig's parts whose typing save is the room's hand-over.
  func room(at start: Int64 = 1_790_856_000_000) throws -> (rig: TalkDriverTests.Rig, model: JournalModel, driver: TalkDriver) {
    let rig = try TalkDriverTests().rig(at: start)
    let model = try JournalModel(runner: rig.runner, preferences: UserDefaults(suiteName: UUID().uuidString)!)
    var minted = [Self.first, Self.second][...]
    let driver = try TalkDriver(
      runner: rig.runner, access: rig.driver.access,
      capture: MicrophoneCapture(microphone: rig.microphone, foreground: rig.foreground, telemetry: rig.driver.access.telemetry, sleep: PlayedTicks().sleep),
      saveTyping: { [weak model] in model?.handOverToTalk() ?? false }, backgroundTime: BackgroundActivity(time: rig.lent),
      keepAwake: { _ in }, clock: rig.time, mint: { minted.popFirst() ?? String(repeating: "Y", count: 22) })
    model.talk = driver
    return (rig, model, driver)
  }

  // A take pressed, its session started, "Walked to the river." settled and saved, then Stop and the service's last word.
  func take(_ rig: TalkDriverTests.Rig, _ driver: TalkDriver, callId: String = first) async throws {
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { rig.service.upgrades.waiters(for: callId) == 1 }
    let socket = rig.service.open(callId)
    socket.say(try Contract.started(callId))
    try await TalkDriverTests.waitUntil { driver.phase == .listening }
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? rig.stored().text)?.hasSuffix("\n\nWalked to the river.") == true }
    driver.end()
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { driver.phase == .ended }
  }

  // A reviewer's proof that the room's own save erased a take: the next press saved the document from before it.
  @Test func theRoomsOwnSaveAsTheTypingSaveErasesTheLastTakesWordsAtTheNextPress() async throws {
    let (rig, model, driver) = try room()
    #expect(model.document.body == "Up early.\n")
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { driver.phase == .listening }
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? rig.stored().text) == "Up early.\n\nWalked to the river." }
    driver.end()
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { driver.phase == .ended }
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river.")
    await driver.press()?.value
    let after = try rig.stored().text
    #expect(after.contains("Walked to the river."), "the page after the second press: \(after.utf8.count) bytes")
    #expect(!driver.offersUndo)
  }

  // A reviewer's proof that an editor focused through a take erased it: one character typed after it saved the old page.
  @Test func typingInAnEditorFocusedThroughATakeErasesItsWords() async throws {
    let (rig, model, driver) = try room()
    model.editing = true
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { driver.phase == .listening }
    socket.say(try Contract.turn(1, "Walked to the river."))
    driver.end()
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { driver.phase == .ended }
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river." && driver.offersUndo)
    model.type(model.document.body + "x")
    try await TalkDriverTests.waitUntil { !model.dirty }
    let after = try rig.stored().text
    #expect(after.contains("Walked to the river."), "the page after one typed character: \(after.utf8.count) bytes")
  }

  @Test func theEditorIsGivenBackOnlyOnceTheRoomHasReadThePageTheTakeLeft() async throws {
    let (rig, model, driver) = try room()
    model.editing = true
    try await take(rig, driver)
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(!model.editing && !model.dirty && model.writable)
    #expect(model.document.body == "Up early.\n\nWalked to the river.")
    model.type(model.document.body + " Home by six.")
    #expect(model.save())
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river. Home by six.")
  }

  @Test func whileATakeRunsTheRoomFollowsItsSavesAndTakesNoTyping() async throws {
    let (rig, model, driver) = try room()
    await driver.press()?.value
    #expect(model.talkHolds && !model.writable)
    try await TalkDriverTests.waitUntil { rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    socket.say(try Contract.text(1, "Walked to"))
    try await TalkDriverTests.waitUntil { model.talkPage?.unsettled.isEmpty == false }
    #expect(model.talkPage?.text == "Up early.\n\nWalked to")
    #expect(model.talkPage?.unsettled == [NSRange(location: 11, length: 9)])
    #expect(model.document.body == "Up early.\n")
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { model.document.body == "Up early.\n\nWalked to the river." }
    #expect(model.talkPage?.unsettled == [])
    model.type("Typed over the take.")
    #expect(!model.dirty && model.talkHolds)
    #expect(try rig.stored().text == "Up early.\n\nWalked to the river.")
  }

  @Test func aCleanRoomsPressSavesNothingOverAPageChangedElsewhere() async throws {
    let (rig, model, driver) = try room()
    rig.subscription.windmillOne = false
    _ = try rig.inspect.run(SaveWords(day: rig.today, body: "Up early.\nWritten on the web.", retiring: []))
    #expect(model.document.body == "Up early.\n")
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(try rig.stored().text == "Up early.\nWritten on the web.")
    #expect(model.document.body == "Up early.\nWritten on the web.")
    #expect(model.talkBand == TalkBand("Talk is part of Windmill One.", .dismiss))
  }

  @Test func typingThatWaitsUnsavedIsSavedAtThePressAndTheTakeFollowsIt() async throws {
    let (rig, model, driver) = try room()
    model.editing = true
    model.type("Up early.\nCoffee first.")
    #expect(model.dirty)
    try await take(rig, driver)
    #expect(try rig.stored().text == "Up early.\nCoffee first.\n\nWalked to the river.")
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(model.document.body == "Up early.\nCoffee first.\n\nWalked to the river.")
  }

  @Test func aPressWhoseTypingCannotBeSavedOpensNothing() async throws {
    let (rig, model, driver) = try room()
    model.type("Up early.\nCoffee first.")
    rig.replica.refusing.withLock { $0 = true }
    #expect(driver.press() == nil)
    #expect(!model.talkHolds && model.dirty && rig.subscription.reads == 0)
    #expect(model.error == "Couldn't save on this phone. Your writing stays in the editor. Try again.")
  }

  @Test func undoGivesTheRoomThePageFromBeforeTheTakeAndTheBandGoes() async throws {
    let (rig, model, driver) = try room()
    try await take(rig, driver)
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(model.talkBand == TalkBand("Added to today", .undo))
    #expect(model.talkPage?.passage == NSRange(location: 11, length: 20))
    model.undoTalk()
    #expect(try rig.stored().text == "Up early.\n")
    #expect(model.document.body == "Up early.\n")
    #expect(model.talkBand == nil)
  }

  @Test func anUndoAChangeMadeElsewhereRefusedLeavesTheWordsAndSaysSo() async throws {
    let (rig, model, driver) = try room()
    try await take(rig, driver)
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    _ = try rig.inspect.run(SaveWords(day: rig.today, body: "Up early. Rang home after.\n\nWalked to the river.", retiring: []))
    model.undoTalk()
    #expect(driver.undone == false && !driver.offersUndo)
    #expect(try rig.stored().text == "Up early. Rang home after.\n\nWalked to the river.")
    #expect(model.document.body == "Up early. Rang home after.\n\nWalked to the river.")
    #expect(model.talkBand == TalkBand("Couldn't undo. The page changed.", .dismiss))
    model.dismissTalkBand()
    #expect(model.talkBand == nil)
  }

  @Test func theTakeTheDaysEndEndedSaysSoOnTheNewDaysPage() async throws {
    let (rig, model, driver) = try room(at: 1_790_899_140_000)
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    try await TalkDriverTests.waitUntil { driver.phase == .listening }
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? rig.stored().text) == "Up early.\n\nWalked to the river." }
    let mustEndBy = try #require(driver.mustEndBy)
    rig.time.move(to: mustEndBy)
    try await TalkDriverTests.waitUntil { driver.phase == .ending }
    socket.say(try Contract.last("completed", "Walked to the river."))
    try await TalkDriverTests.waitUntil { driver.phase == .ended && !model.talkHolds }
    #expect(model.talkBand == TalkBand("Talk stops just before midnight.", .undo))
    rig.time.move(to: mustEndBy + 60_000)
    model.refresh()
    #expect(model.editorDay == model.today && model.document.body.isEmpty)
    #expect(model.talkBand == TalkBand("Talk stops just before midnight.", driver.offersUndo ? .undo : .dismiss))
  }

  @Test func theBandOfATakeThatEndedBeforeTheDayChangedGoesWithTheDay() async throws {
    let (rig, model, driver) = try room()
    try await take(rig, driver)
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(model.talkBand == TalkBand("Added to today", .undo))
    try await rig.moveOn(86_400_000)
    model.refresh()
    #expect(model.talkBand == nil)
  }

  @Test func aChangeOfSeatSavesTheTakeAndGivesTheRoomItsPage() async throws {
    let (rig, model, driver) = try room()
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { rig.service.upgrades.waiters(for: Self.first) == 1 }
    let socket = rig.service.open(Self.first)
    socket.say(try Contract.started(Self.first))
    socket.say(try Contract.turn(1, "Walked to the river."))
    try await TalkDriverTests.waitUntil { (try? rig.stored().text) == "Up early.\n\nWalked to the river." }
    model.talkSeatWillChange()
    #expect(!model.talkHolds && model.writable && model.talkPage == nil && driver.phase == nil)
    #expect(model.document.body == "Up early.\n\nWalked to the river.")
    #expect(model.talkBand == nil)
  }

  @Test func theBandLeavesByItsControlWriteOrANewDayAndAPressBringsItsOwnAnswer() async throws {
    let (rig, model, driver) = try room()
    rig.subscription.windmillOne = false
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    let refused = TalkBand("Talk is part of Windmill One.", .dismiss)
    #expect(model.talkBand == refused)
    model.dismissTalkBand()
    #expect(model.talkBand == nil)
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(model.talkBand == refused)
    model.editing = true
    #expect(model.talkBand == nil)
    model.editing = false
    await driver.press()?.value
    try await TalkDriverTests.waitUntil { !model.talkHolds }
    #expect(model.talkBand == refused)
    try await rig.moveOn(86_400_000)
    model.refresh()
    #expect(model.talkBand == nil)
  }
}

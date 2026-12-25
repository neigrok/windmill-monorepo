import SwiftUI
import UIKit
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncModelServer
import SyncSchema
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The journal's canvas in a window: which pages it mounts, what draws them again, and where they stand on the screen.
@Suite(.serialized) @MainActor struct JournalCanvasTests {
  // How a layer stands on the screen at one moment, in the middle of an animation too.
  struct Look: Equatable {
    let opacity: Float
    let position: CGPoint
    let size: CGSize

    init(_ layer: CALayer) {
      let shown = layer.presentation() ?? layer
      opacity = shown.opacity; position = shown.position; size = shown.bounds.size
    }
  }

  // What `look` sees: a picture as writing begins, and one at every frame drawn from there, however busy the machine.
  @MainActor final class Film: NSObject {
    let look: () -> [CALayer: Look]
    var pictures: [[CALayer: Look]] = []
    lazy var frames = CADisplayLink(target: self, selector: #selector(take))

    init(_ look: @escaping () -> [CALayer: Look]) { self.look = look }

    func begin() { take(); frames.add(to: .main, forMode: .common) }
    @objc func take() { pictures.append(look()) }
  }

  @MainActor final class Canvas {
    let app: AppModel
    let window: UIWindow
    let host: UIViewController

    init(_ app: AppModel) throws {
      self.app = app
      let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      window = UIWindow(windowScene: scene)
      window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
      host = UIHostingController(rootView: JournalScreen(model: app.journal, app: app).environment(\.scenePhase, .active))
      window.rootViewController = host
      window.makeKeyAndVisible()
      host.view.layoutIfNeeded()
    }

    func descendants(_ view: UIView) -> [UIView] { view.subviews.flatMap { [$0] + descendants($0) } }

    // Every page mounted, the earliest first and today's last.
    var pages: [JournalTextView] {
      descendants(host.view).compactMap { $0 as? JournalTextView }.sorted { top(of: $0) < top(of: $1) }
    }
    // All the room draws around the pages' words, a layer on its way out included.
    var drawn: [CALayer: Look] {
      func drawn(in layer: CALayer) -> [CALayer] {
        (layer.sublayers ?? []).filter { !($0.delegate is JournalTextView) }.flatMap { [$0] + drawn(in: $0) }
      }
      return Dictionary(uniqueKeysWithValues: drawn(in: host.view.layer).map { ($0, Look($0)) })
    }
    // The bar's buttons and the glass around them, which stand below the page's `foot`.
    func bar(below foot: CGFloat) -> [CALayer: Look] {
      drawn.filter { layer, _ in
        let place = layer.convert(layer.bounds, to: window.layer)
        return place.minY > foot && place.width < window.bounds.width / 2
      }
    }
    func controls(below foot: CGFloat) -> [UIView] { descendants(host.view).filter { $0 is UIControl && top(of: $0) > foot } }
    var earlier: [JournalTextView] { pages.filter { $0.accessibilityIdentifier?.hasPrefix("journal-body-") == true } }

    func top(of page: UIView) -> CGFloat { page.convert(page.bounds, to: window).minY }

    func scroll() throws -> UIScrollView {
      var above = try #require(pages.last).superview
      while above != nil && !(above is UIScrollView) { above = above?.superview }
      return try #require(above as? UIScrollView)
    }

    func settle() async throws {
      host.view.setNeedsLayout(); host.view.layoutIfNeeded()
      try await Task.sleep(for: .milliseconds(300))
    }

    // Writing begins, on a film that ends well after the bar and the page have changed for it.
    func write(_ look: @escaping () -> [CALayer: Look]) async throws -> [[CALayer: Look]] {
      let film = Film(look)
      let beginning = NotificationCenter.default.addObserver(forName: UITextView.textDidBeginEditingNotification, object: nil, queue: nil) { _ in
        MainActor.assumeIsolated { film.begin() }
      }
      defer { NotificationCenter.default.removeObserver(beginning); film.frames.invalidate() }
      app.journal.editing = true
      for _ in 0..<1_000 where film.pictures.count < 40 { try await Task.sleep(for: .milliseconds(10)) }
      try #require(film.pictures.count >= 40)

      let pictures = film.pictures
      for _ in 0..<4 { try await settle() }
      return pictures
    }

    func close() { app.journal.saveTask?.cancel(); window.isHidden = true; window.rootViewController = nil }
  }

  // A journal that holds one earlier page a day for each of `bodies`, its reads counted.
  func journal(_ bodies: [String]) throws -> (app: AppModel, replica: ReadCountingReplica) {
    let engine = SteppedEngine(registry: Journal.registry, startMs: 1_790_424_000_000, account: nil, rules: JournalServerRules())
    let replica = ReadCountingReplica(engine.replica)
    let runner = ActionRunner(replica: replica, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    for body in bodies {
      let page = SavePage(day: try runner.moment().today, document: PageDocument(body: body), typedOver: PageDocument())
      #expect(try runner.run(page).refusal == nil)
      engine.advance(ms: 86_400_000)
    }
    let preferences = try #require(UserDefaults(suiteName: UUID().uuidString))
    AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
    let app = try AppModel.overRooms(journal: runner, preferences: preferences)
    app.openJournal()
    return (app, replica)
  }

  // The canvas's day is the one being written: its page, its echoes and its earlier pages are drawn with no word from the store.
  @Test func aRenderAsksTheStoreNothing() async throws {
    let (app, replica) = try journal((1...12).map { "Earlier page \($0)." })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    try await canvas.settle()

    replica.forget()
    app.journal.error = "A change the canvas draws."
    try await canvas.settle()

    #expect(replica.asked.clockReads == 0 && replica.asked.reads == 0)
  }

  @Test func typingLeavesTheEarlierPagesAlone() async throws {
    let (app, _) = try journal((1...60).map { "Earlier page \($0)." })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    try await canvas.settle()
    let untouched = "not drawn again"
    for page in canvas.earlier { page.accessibilityLabel = untouched }

    for words in ["T", "Today", "Today I walked."] {
      app.journal.type(words)
      try await canvas.settle()
    }
    #expect(app.journal.save())
    try await canvas.settle()

    #expect(canvas.pages.last?.text == "Today I walked.")
    #expect(!canvas.earlier.isEmpty && canvas.earlier.filter { $0.accessibilityLabel != untouched }.count == 0)
  }

  // A fade beside the keyboard as it comes can stop the app for good, so the room's menu, the first run's note, the drawn caret
  // and its prompt go at once: from the moment editing begins, every picture shows each layer of theirs as it stood, or not at all.
  // What stays is not held here, though an animation that moves it then can stop the app too. The note's room stays, so the
  // keyboard alone moves the page.
  @Test func whatTheKeyboardTakesAwayGoesAtOnce() async throws {
    let (app, _) = try journal([])
    app.journal.inkVisible = true
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let before = canvas.drawn, height = try canvas.scroll().contentSize.height

    let pictures = try await canvas.write { canvas.drawn }
    let settled = canvas.drawn, going = before.filter { settled[$0.key] == nil }
    #expect(!going.isEmpty, "The menu, the note, the caret and the prompt stood on the screen")
    let partWay = pictures.filter { picture in going.contains { layer, look in (picture[layer] ?? look) != look } }
    #expect(partWay.isEmpty, "\(partWay.count) of \(pictures.count) pictures show one of them part-way")
    #expect(try canvas.scroll().contentSize.height == height)
  }

  // A page that turns read-only while somebody writes on it loses its keyboard. A text view resigns as it is made read-only, and
  // inside SwiftUI's update that can stop the app for good: so the update leaves the page its keyboard, and the turn after it takes it.
  // A key between the two writes nothing. The page may be written again as soon as what held it is over.
  @Test(arguments: ["a press of Talk", "an account step"]) func aPageHeldWhileSomebodyWritesLosesItsKeyboardAfterTheUpdate(_ holder: String) async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let app = try #require(room.app), canvas = try Canvas(app)
    defer { canvas.close() }
    try await canvas.settle()
    _ = try await canvas.write { [:] }
    let page = try #require(canvas.pages.last)
    #expect(page.isFirstResponder && page.isEditable)

    if holder == "an account step" { app.working = true } else { room.model.touchTalk() }
    canvas.host.view.layoutIfNeeded()
    #expect(!room.model.editorEditable && page.isFirstResponder, "The update leaves the page its keyboard")
    page.insertText(" A late key.")
    try await canvas.settle()
    #expect(!page.isFirstResponder && !page.isEditable && page.text == "Up early.\n")
    #expect(room.model.document.body == "Up early.\n" && !room.model.dirty)

    if holder == "an account step" { app.working = false } else { room.model.liftTalkFinger(); room.model.stopTalk() }
    try await TalkDriverTests.waitUntil("The page is given back") { room.model.editorEditable }
    try await canvas.settle()
    #expect(page.isEditable && page.text == "Up early.\n")
  }

  // A take begun under words an input method still holds: they stay as they stand, and the take's words come onto the page below them.
  @Test func aTakeBegunUnderMarkedWordsKeepsThemAndDrawsItsOwn() async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let canvas = try Canvas(try #require(room.app))
    defer { canvas.close() }
    try await canvas.settle()
    _ = try await canvas.write { [:] }
    let page = try #require(canvas.pages.last)
    page.setMarkedText("\u{306B}\u{307B}", selectedRange: NSRange(location: 2, length: 0))
    #expect(page.markedTextRange != nil)

    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: JournalModelTalkTests.first) == 1 }
    let socket = room.rig.service.open(JournalModelTalkTests.first)
    socket.say(try Contract.started(JournalModelTalkTests.first))
    try await TalkDriverTests.waitUntil { room.driver.phase == .listening }
    try await canvas.settle()
    #expect(page.markedTextRange == nil && page.text == "Up early.\n\u{306B}\u{307B}")
    #expect(!room.model.dirty, "The end of the marks is no typing")

    socket.say(try Contract.turn(1, "Walked to the river."))
    let words = "Up early.\n\u{306B}\u{307B}\n\nWalked to the river."
    try await TalkDriverTests.waitUntil { room.model.drawnToday.text == words }
    try await canvas.settle()
    #expect(page.text == words && !room.model.dirty)
    #expect(try room.rig.stored().text == words)
  }

  // The glass of a pressed button settles while the keyboard comes, which can stop the app for good as well: Write goes as writing
  // begins, long before the keyboard's own bar stands. From the second frame on the bar shows as it stays, Talk alone with its glass
  // drawn in around it. Write comes back with the end of the writing, and the page's foot stands where it stood.
  @available(iOS 26, *) @Test func writingLeavesTalkAloneInTheBarAtOnce() async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let canvas = try Canvas(try #require(room.app))
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let inset = try canvas.scroll().adjustedContentInset.bottom, foot = canvas.window.bounds.height - inset
    let before = canvas.bar(below: foot)
    #expect(!canvas.controls(below: foot).isEmpty, "Write stands in the bar")

    let pictures = try await canvas.write { canvas.bar(below: foot) }
    let settled = canvas.bar(below: foot)
    #expect(canvas.controls(below: foot).isEmpty, "Write is gone")
    #expect(!settled.isEmpty && settled != before, "Talk stands, in a glass of its own")
    let late = pictures.indices.filter { pictures[$0] != settled }
    #expect(late.allSatisfy { $0 < 2 }, "Pictures \(late) of \(pictures.count) show the bar otherwise than it stays")

    room.model.editing = false
    for _ in 0..<4 { try await canvas.settle() }
    #expect(!canvas.controls(below: foot).isEmpty, "Write is back")
    #expect(try canvas.scroll().adjustedContentInset.bottom == inset)
  }

  // A take ends the writing, and Write comes back to the bar under a finger that still holds Talk. The key under it is the same one
  // all along: one drawn anew lets the finger go, and its take would run on by itself.
  @Test func aHoldOnTalkWhileSomebodyWritesStaysAHold() async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let canvas = try Canvas(try #require(room.app))
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    _ = try await canvas.write { [:] }
    #expect(canvas.pages.last?.isFirstResponder == true)

    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: JournalModelTalkTests.first) == 1 }
    room.rig.service.open(JournalModelTalkTests.first).say(try Contract.started(JournalModelTalkTests.first))
    try await TalkDriverTests.waitUntil("The finger stays on Talk") { room.driver.phase == .listening && room.driver.pressed == .hold }
    for _ in 0..<4 { try await canvas.settle() }
    #expect(canvas.pages.last?.isFirstResponder == false && room.model.finger != nil && !room.model.stopShown)

    room.model.liftTalkFinger()
    #expect(room.driver.phase == .ending)
  }
}

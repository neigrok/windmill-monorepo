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

    init(_ app: AppModel, still: Bool = false) throws {
      self.app = app
      let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      window = UIWindow(windowScene: scene)
      window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
      host = UIHostingController(rootView: JournalScreen(model: app.journal, app: app)
        .environment(\.scenePhase, .active).environment(\._accessibilityReduceMotion, still))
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

    // Drags the canvas as a finger does, step by step, until `step` finds the place reached.
    func drag(_ step: () -> CGFloat) async throws {
      let scroll = try scroll()
      scroll.delegate?.scrollViewWillBeginDragging?(scroll)
      for _ in 0..<400 {
        let distance = step()
        if abs(distance) < 1 { break }
        scroll.contentOffset.y += distance
        try await Task.sleep(for: .milliseconds(20))
      }
      scroll.delegate?.scrollViewDidEndDragging?(scroll, willDecelerate: false)
      try await settle()
      #expect(abs(step()) < 1, "The drag ended \(step()) points from its place")
    }

    // Waits until the canvas has stood still for a third of a second, ten seconds at most: the places it stood at on its way.
    @discardableResult func rest() async throws -> [CGFloat] {
      let scroll = try scroll()
      var way = [scroll.contentOffset.y], still = 0
      for _ in 0..<1_000 where still < 33 {
        try await Task.sleep(for: .milliseconds(10))
        still = scroll.contentOffset.y == way.last ? still + 1 : 0
        way.append(scroll.contentOffset.y)
      }
      try #require(still == 33, "The canvas came to rest")
      try await settle()
      return way
    }

    // Where the first line of `passage` stands in the window, while its page is mounted.
    func place(of passage: String) throws -> CGRect {
      let page = try #require(earlier.first { $0.text.contains(passage) }, "The passage's page is mounted")
      let start = try #require(page.position(from: page.beginningOfDocument, offset: (page.text as NSString).range(of: passage).location))
      return page.convert(page.caretRect(for: start), to: window)
    }

    // The middle of the canvas a reader sees, between the bars.
    func middle() throws -> CGFloat {
      let covered = try scroll().adjustedContentInset
      return (covered.top + window.bounds.height - covered.bottom) / 2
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

  // A page nobody looks at costs nothing: of a year only the pages near the screen have a text view, wherever the reader stands,
  // and none is missing on the way. Ten of these short pages fill a screen, and the stack keeps some more on either side.
  @Test func aYearMountsOnlyThePagesNearTheScreen() async throws {
    let bodies = (1...365).map { "Earlier page \($0)." + String(repeating: " A walk by the river.", count: $0 % 30) }
    let (app, _) = try journal(bodies)
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let scroll = try canvas.scroll(), top = -scroll.adjustedContentInset.top
    #expect(canvas.earlier.last?.text == bodies.last, "The canvas opens at today, the last pages above it")
    #expect(canvas.pages.count < 50, "\(canvas.pages.count) of 366 pages are mounted at the end")

    var seen: Set<String> = []
    for (place, name) in [(scroll.contentOffset.y / 2, "in the middle"), (top, "at the first page")] {
      try await canvas.drag {
        seen.formUnion(canvas.earlier.map(\.text))
        return max(place - scroll.contentOffset.y, -600)
      }
      #expect(canvas.pages.count < 50, "\(canvas.pages.count) of 366 pages are mounted \(name)")
    }
    #expect(seen == Set(bodies), "\(bodies.count - seen.count) pages were not met on the way up")

    let first = try #require(canvas.earlier.first), stands = first.convert(first.bounds, to: scroll).minY
    #expect(first.text == bodies.first && (50...100).contains(stands), "The first page's words stand \(stands) points under the canvas's top, its date above them")
  }

  // Tonight's echo of `passage`, which one of the journal's earlier pages holds, as the room's own model would have it.
  func echo(of passage: String, in app: AppModel) async throws -> (match: JournalEchoMatch, today: String) {
    let source = try #require(app.journal.earlierPages.first { $0.document.body.contains(passage) }), today = app.journal.editorDay.text
    let service = JournalEchoServiceFake(), match = JournalEchoMatch(day: source.day.text, text: passage)
    service.response = JournalEchoResponse(pages: [JournalEchoPage(day: today, matches: [match])])
    let echoes = JournalEchoes(service: service, preferences: app.preferences)
    echoes.activate(JournalEchoAccess(account: app.account, today: today, available: true))
    echoes.updateBodies(app.journal.echoBodies)
    await echoes.reload()
    app.journal.echoes = echoes
    return (match, today)
  }

  // An echo leads to a page that is not mounted: it stands there with its passage in the middle of the screen, and the way back
  // ends at the foot of today's page. Under Reduce Motion the canvas is there at once, at the same places.
  @Test(arguments: [false, true]) func anEchoLeadsToAPageFarAwayAndBack(still: Bool) async throws {
    let passage = "The long walk home helped me notice the evening."
    let first = String(repeating: "We carried the boxes upstairs. ", count: 60) + passage + String(repeating: " Then it rained.", count: 60)
    let (app, _) = try journal([first] + (2...365).map { String(repeating: "Earlier page \($0). ", count: 1 + $0 % 40) })
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    let canvas = try Canvas(app, still: still)
    defer { canvas.close(); app.journal.echoes.suspend() }
    for _ in 0..<4 { try await canvas.settle() }
    let (match, today) = try await echo(of: passage, in: app)
    try await canvas.settle()
    let scroll = try canvas.scroll()
    #expect(!canvas.earlier.contains { $0.text == first }, "The passage's page is far from the screen")

    #expect(app.journal.echoes.walk(from: today, to: match))
    try await canvas.rest()
    let line = try canvas.place(of: passage), middle = try canvas.middle()
    #expect(abs(line.midY - middle) < line.height, "The passage stands at \(line.midY), the middle of the screen at \(middle)")

    app.journal.echoes.stand(on: today)
    try await canvas.rest()
    let foot = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
    #expect(canvas.pages.last?.text == "The evening came slowly on the way home.")
    #expect(abs(scroll.contentOffset.y - foot) < 1, "The canvas stands at \(scroll.contentOffset.y), its foot at \(foot)")
  }

  // The passage stands just above the screen, on a page whose middle is far below it: the canvas goes up to the passage and never
  // down on its way.
  @Test func anEchoToAPageOnTheScreenGoesStraightToItsPassage() async throws {
    let passage = "The long walk home helped me notice the evening."
    let long = "We carried the boxes upstairs. " + passage + String(repeating: " Then it rained for an hour.", count: 120)
    let (app, _) = try journal((1...20).map { "Earlier page \($0)." } + [long])
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    let canvas = try Canvas(app)
    defer { canvas.close(); app.journal.echoes.suspend() }
    for _ in 0..<4 { try await canvas.settle() }
    let (match, today) = try await echo(of: passage, in: app)
    let scroll = try canvas.scroll()
    scroll.contentOffset.y += try canvas.place(of: passage).maxY - scroll.adjustedContentInset.top + 20
    try await canvas.settle()
    #expect(try canvas.place(of: passage).maxY < scroll.adjustedContentInset.top)

    #expect(app.journal.echoes.walk(from: today, to: match))
    let way = try await canvas.rest()

    let line = try canvas.place(of: passage), middle = try canvas.middle()
    #expect(abs(line.midY - middle) < line.height, "The passage stands at \(line.midY), the middle of the screen at \(middle)")
    let turned = zip(way, way.dropFirst()).filter { $1 > $0 + 0.5 }
    #expect(turned.isEmpty, "The canvas went down \(turned.count) times, \(turned.map { $1 - $0 }.reduce(0, +)) points in all")
  }

  // What another device wrote on an older day comes in above the page being read, which stays where the reader has it: today's at
  // the foot of the canvas, and an earlier one that fills the top of the screen, whether the new page is far above or the next one up.
  @Test func anOlderPageThatComesInLeavesTheReaderInPlace() async throws {
    let (app, _) = try journal((1...60).map { $0 == 30 ? "" : String(repeating: "Earlier page \($0). ", count: 1 + $0 % 40) })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let first = try #require(app.journal.earlierPages.first?.day), next = first.adding(days: 29)
    let older = String(repeating: "An older page. ", count: 30)

    let today = try #require(canvas.pages.last), foot = canvas.top(of: today)
    try app.journal.runner.write(body: older, on: first.adding(days: -1)); app.journal.refresh()
    try await canvas.rest()
    #expect(abs(canvas.top(of: today) - foot) < 1, "Today's page moved from \(foot) to \(canvas.top(of: today))")

    try await canvas.drag { canvas.earlier.first { $0.text.hasPrefix("Earlier page 31.") }.map { canvas.top(of: $0) + 50 } ?? -400 }
    let read = try #require(canvas.earlier.first { $0.text.hasPrefix("Earlier page 31.") }), stood = canvas.top(of: read)
    for (day, place) in [(first.adding(days: -2), "far above"), (next, "just above")] {
      try app.journal.runner.write(body: older, on: day); app.journal.refresh()
      try await canvas.rest()
      #expect(abs(canvas.top(of: read) - stood) < 1, "For a page \(place) the page being read moved from \(stood) to \(canvas.top(of: read))")
    }
    #expect(app.journal.earlierPages.count == 62)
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

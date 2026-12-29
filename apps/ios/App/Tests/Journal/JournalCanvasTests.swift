import SwiftUI
import UIKit
import Testing
import Synchronization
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

  // Whether the canvas was on its way to its end, or stood there, as writing began.
  @MainActor final class Beginning { var leads: Bool? }

  // What `look` sees: a picture as writing begins, and one at every frame drawn from there, however busy the machine.
  @MainActor final class Film: NSObject {
    let look: () -> [CALayer: Look]
    var pictures: [[CALayer: Look]] = []
    lazy var frames = CADisplayLink(target: self, selector: #selector(take))

    init(_ look: @escaping () -> [CALayer: Look]) { self.look = look }

    func begin() { take(); frames.add(to: .main, forMode: .common) }
    @objc func take() { pictures.append(look()) }
  }

  // The earlier pages of the canvas by themselves, with the echo counts and the lit passage that the whole room shows only while its
  // server answers.
  struct EchoedPages: View {
    let journal: JournalModel
    @State private var canvas = CanvasStand()
    @AccessibilityFocusState private var echoFocus: String?

    var body: some View {
      ScrollView {
        EarlierPages(model: journal, canvas: canvas, echoesVisible: true, led: nil, destination: journal.echoes.destination, still: true, readAloud: false,
                     selection: PageSelection(), echoDetent: .constant(.medium), echoFocus: $echoFocus)
          .padding(.top, JournalScreen.canvasTop).background { CanvasGround(canvas: canvas) }
      }.onScrollGeometryChange(for: CGRect.self) { $0.visibleRect } action: { canvas.scrolled(to: $1) }
        .defaultScrollAnchor(.bottom)
    }
  }

  // Whose words the canvas has measured since it was last asked, and which of them on the main thread. Held back, whoever measures them
  // away from the main thread waits until they are let in, twenty seconds at most.
  final class WordsMeasured: Sendable {
    private let measured = Mutex<(all: [String], onMain: [String])>(([], []))
    private let gate: DispatchSemaphore?

    init(heldBack: Bool = false) { gate = heldBack ? DispatchSemaphore(value: 0) : nil }

    nonisolated func height(of words: PageRoom.Words, in width: CGFloat) -> CGFloat {
      measured.withLock { measured in
        measured.all.append(words.text)
        if Thread.isMainThread { measured.onMain.append(words.text) }
      }
      if let gate, !Thread.isMainThread {
        if YearProbe.wrong.contains("hold=old") { gate.wait() } else { _ = gate.wait(timeout: .now() + 20) }
        gate.signal()
      }
      return words.height(in: width)
    }

    func letIn() { gate?.signal() }
    var isUnderWay: Bool { measured.withLock { $0.all.count > $0.onMain.count } }
    func take() -> [String] { takeBoth().all }
    func takeBoth() -> (all: [String], onMain: [String]) { measured.withLock { measured in defer { measured = ([], []) }; return measured } }
  }

  @MainActor final class Canvas {
    let app: AppModel
    let window: UIWindow
    let host: UIHostingController<AnyView>
    private let room: (_ readAloud: Bool, _ typeSize: DynamicTypeSize) -> AnyView

    init(_ app: AppModel, still: Bool = false, of size: CGSize = CGSize(width: 390, height: 844), at typeSize: DynamicTypeSize = .large, echoed: Bool = false,
         readAloud: Bool = false) throws {
      self.app = app
      room = { readAloud, typeSize in
        let room = echoed ? AnyView(EchoedPages(journal: app.journal)) : YearProbe.hostsBefore ? AnyView(JournalScreenOf10(model: app.journal, app: app)) : AnyView(JournalScreen(model: app.journal, app: app, readAloud: readAloud))
        return AnyView(room.environment(\.dynamicTypeSize, typeSize).environment(\.scenePhase, .active).environment(\._accessibilityReduceMotion, still))
      }
      let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      window = UIWindow(windowScene: scene)
      window.frame = CGRect(origin: .zero, size: size)
      host = UIHostingController(rootView: room(readAloud, typeSize))
      window.rootViewController = host
      window.makeKeyAndVisible()
      host.view.layoutIfNeeded()
    }

    // VoiceOver goes on over the open room, or off.
    func turnVoiceOver(on: Bool) { host.rootView = room(on, .large) }
    // The text grows or shrinks over the open room.
    func turnText(_ typeSize: DynamicTypeSize) { host.rootView = room(false, typeSize) }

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

    var ground: CanvasGround.Ground? { descendants(host.view).compactMap { $0 as? CanvasGround.Ground }.first }
    var places: [PagePlace] { ground?.canvas.places.last ?? [] }

    // The widest stretch of the screen between one page's words and the next's, all of it where no page has any. A page whose words are
    // missing would stand in it.
    var widestGap: CGFloat {
      let words = pages.map { $0.convert($0.bounds, to: window) }.filter { $0.intersects(window.bounds) }
      guard !words.isEmpty else { return window.bounds.height }

      return zip(words, words.dropFirst()).map { $1.minY - $0.maxY }.max() ?? 0
    }

    func scroll() throws -> UIScrollView {
      var above = try #require(pages.last).superview
      while above != nil && !(above is UIScrollView) { above = above?.superview }
      return try #require(above as? UIScrollView)
    }

    func settle() async throws {
      host.view.setNeedsLayout(); host.view.layoutIfNeeded()
      try await Task.sleep(for: .milliseconds(300))
    }

    // How far above its end the canvas stands.
    func fromTheEnd() throws -> CGFloat {
      let scroll = try scroll()
      return scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y
    }

    // A finger on the canvas, until it lifts.
    @MainActor private final class Touch {
      let scroll: UIScrollView
      var holds = true
      init(_ scroll: UIScrollView) { self.scroll = scroll }
      func lift() {
        guard holds else { return }
        holds = false
        scroll.delegate?.scrollViewDidEndDragging?(scroll, willDecelerate: false)
      }
    }

    // The canvas under a finger until that lifts or its pan is turned off, as its scroll view and the delegate tell of it. Nothing within the
    // app can touch the screen, so for as long the scroll view is of a class of its own that says so.
    func hold(_ act: () async throws -> Void) async throws {
      let scroll = try scroll(), itself: AnyClass = type(of: scroll), touch = Touch(scroll)
      let held: AnyClass = try #require(objc_allocateClassPair(itself, "\(NSStringFromClass(itself))UnderAFinger\(UUID())", 0))
      let isTracking: @convention(block) (UIScrollView) -> Bool = { _ in touch.holds }
      class_addMethod(held, #selector(getter: UIScrollView.isTracking), imp_implementationWithBlock(isTracking), "B@:")
      objc_registerClassPair(held)

      try #require(scroll.panGestureRecognizer.isEnabled, "A finger can take the canvas")
      object_setClass(scroll, held)
      scroll.delegate?.scrollViewWillBeginDragging?(scroll)
      let turnedOff = scroll.panGestureRecognizer.observe(\.isEnabled) { _, _ in
        MainActor.assumeIsolated { if !touch.scroll.panGestureRecognizer.isEnabled { touch.lift() } }
      }
      defer {
        turnedOff.invalidate()
        touch.lift()
        object_setClass(scroll, itself)
      }
      try #require(scroll.isTracking, "The scroll view tells of the finger")
      try await act()
    }

    // Rolls the canvas with a finger, which then lets go of it. Whoever reads on scrolls, and the system takes a canvas that a finger has
    // scrolled another way than one that never was, as a phone opens for example.
    func roll(by distance: CGFloat) async throws {
      let scroll = try scroll()
      try await hold { scroll.contentOffset.y += distance }
    }

    // Drags the canvas with a finger, step by step, until `step` finds the place reached.
    func drag(_ step: () -> CGFloat) async throws {
      let scroll = try scroll()
      try await hold {
        for _ in 0..<400 {
          let distance = step()
          if abs(distance) < 1 { break }
          scroll.contentOffset.y += distance
          try await Task.sleep(for: .milliseconds(20))
        }
      }
      try await settle()
      #expect(abs(step()) < 1, "The drag ended \(step()) points from its place")
    }

    // Waits until the canvas has stood still for so many hundredths of a second, ten seconds at most: the places it stood at on its way.
    var sampled: [(at: Double, offset: CGFloat)] = []
    @discardableResult func rest(for hundredths: Int = 33) async throws -> [CGFloat] {
      sampled = []
      defer { sampled.removeAll { _ in false } }
      let scroll = try scroll()
      var way = [scroll.contentOffset.y], still = 0
      for _ in 0..<1_000 where still < hundredths {
        try await Task.sleep(for: .milliseconds(10))
        still = scroll.contentOffset.y == way.last ? still + 1 : 0
        sampled.append((CACurrentMediaTime(), scroll.contentOffset.y))
        way.append(scroll.contentOffset.y)
      }
      try #require(still == hundredths, "The canvas came to rest")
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

  // Of a year only the pages within a screen of what shows have a text view, wherever the reader stands, and none is missing on the
  // way: between the words of two pages stand only a date and the space around it, 72 points, 74 over today's. Ten of these short
  // pages fill a screen.
  @Test func aYearMountsOnlyThePagesNearTheScreen() async throws {
    let bodies = (1...365).map { "Earlier page \($0)." + String(repeating: " A walk by the river.", count: $0 % 30) }
    let (app, _) = try journal(bodies)
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let scroll = try canvas.scroll(), top = -scroll.adjustedContentInset.top
    #expect(canvas.earlier.last?.text == bodies.last, "The canvas opens at today, the last pages above it")
    #expect(canvas.pages.count < 50, "\(canvas.pages.count) of 366 pages are mounted at the end")

    var seen: Set<String> = [], widest: CGFloat = 0
    for (place, name) in [(scroll.contentOffset.y / 2, "in the middle"), (top, "at the first page")] {
      try await canvas.drag {
        seen.formUnion(canvas.earlier.map(\.text))
        widest = max(widest, canvas.widestGap)
        return max(place - scroll.contentOffset.y, -600)
      }
      #expect(canvas.pages.count < 50, "\(canvas.pages.count) of 366 pages are mounted \(name)")
    }
    #expect(seen == Set(bodies), "\(bodies.count - seen.count) pages were not met on the way up")
    #expect(widest < 75, "\(widest) points of the screen stood without words on the way up")

    let first = try #require(canvas.earlier.first), stands = first.convert(first.bounds, to: scroll).minY
    #expect(first.text == bodies.first && (50...100).contains(stands), "The first page's words stand \(stands) points under the canvas's top, its date above them")
  }

  // A fling and the way to the beginning of a year take the canvas further in a frame than the pages mounted reach, so those it comes to
  // are on the screen in that very frame.
  @Test func pagesComeInTheFrameThatRollsToThem() async throws {
    let (app, _) = try journal((1...365).map { "Earlier page \($0)." + String(repeating: " A walk by the river.", count: $0 % 30) })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    try await canvas.settle()

    let scroll = try canvas.scroll()
    var gaps: [CGFloat] = []
    for _ in 0..<8 {
      scroll.contentOffset.y -= 3_000
      CATransaction.flush()
      gaps.append(canvas.widestGap)
      try await Task.sleep(for: .milliseconds(20))
    }

    #expect(gaps.filter { $0 >= 75 } == [], "The screen stood without words in \(gaps.filter { $0 >= 75 }.count) of 8 frames")
  }

  // Where the ground finds no scroll view around it, the canvas still knows which pages are near: a roll puts none of them away.
  @Test func aGroundOutsideAnyScrollViewKeepsThePagesNear() throws {
    let canvas = CanvasStand(), ground = CanvasGround.Ground(canvas), first = try #require(LocalDay("2026-09-01"))
    canvas.places.tell((0..<28).map { PagePlace(day: first.adding(days: $0), top: CGFloat($0) * 200, bottom: CGFloat($0) * 200 + 160) })
    canvas.scrolled(to: CGRect(x: 0, y: 2_100, width: 390, height: 800))
    ground.layoutIfNeeded()
    let near = canvas.near.days

    canvas.scrolled(to: CGRect(x: 0, y: 2_110, width: 390, height: 800))

    #expect(near.count == 15 && canvas.near.days == near)
  }

  // Of two moves within one frame SwiftUI may tell the first alone. The canvas rests at the second, and the pages there are mounted.
  @Test func aMoveNobodyToldOfMountsThePagesItComesTo() throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    scroll.contentOffset.y = 4_000
    canvas.scrolled(to: CGRect(x: 0, y: 2_100, width: 390, height: 800))
    ground.layoutIfNeeded()

    #expect(canvas.near.days == Set(days[14...28]))
  }

  // A finger on the scroll indicator takes the canvas past hundreds of pages. The frame that comes to a new place mounts what shows there,
  // the next one the pages around it. A move that keeps a mounted page on the screen mounts them all at once.
  @Test func aPlaceFarAwayMountsWhatShowsFirst() async throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    func near(at y: CGFloat) -> Set<LocalDay> {
      scroll.contentOffset.y = y
      canvas.scrolled(to: scroll.bounds)
      ground.layoutIfNeeded()
      return canvas.near.days
    }
    #expect(near(at: 2_100) == Set(days[5...19]), "The canvas opens")
    #expect(near(at: 12_000) == Set(days[59...63]), "It comes to a place far away")

    for _ in 0..<50 where ground.waitsForTheNextFrame { try await Task.sleep(for: .milliseconds(10)) }
    ground.layoutIfNeeded()
    #expect(canvas.near.days == Set(days[54...68]), "The next frame comes")
    #expect(near(at: 12_900) == Set(days[59...73]), "It rolls on by a screen")
  }

  // Where today's page is taller than the screen no earlier page shows, and the canvas rolls over it as over any other.
  @Test func todaysPageTallerThanTheScreenIsNoPlaceFarAway() throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    for y in [21_000, 21_040] as [CGFloat] {
      scroll.contentOffset.y = y
      canvas.scrolled(to: scroll.bounds)
      ground.layoutIfNeeded()
    }

    #expect(canvas.near.days == [days[99]] && !ground.waitsForTheNextFrame)
  }

  // The canvas leaves its end by a finger's width, and within the same frame an older page comes in above: what shows stays in place.
  @Test func anOlderPageThatComesInAsTheCanvasLeavesItsEndLeavesTheReaderInPlace() throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    scroll.contentOffset.y = 19_200
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    scroll.contentOffset.y = 19_160
    canvas.scrolled(to: scroll.bounds)
    let older = PagePlace(day: days[0].adding(days: -1), top: 0, bottom: 1_660)
    canvas.places.tell([older] + canvas.places.last.map { PagePlace(day: $0.day, top: $0.top + 1_700, bottom: $0.bottom + 1_700) })
    scroll.contentSize.height += 1_700
    ground.layoutIfNeeded()

    #expect(scroll.contentOffset.y == 20_860)
  }

  // The canvas comes to its end, and within the same frame a page above goes: SwiftUI has told of the end before the pages change, so
  // nobody is put back to where they read a frame ago.
  @Test func aReaderWhoComesToTheEndAsThePagesChangeStaysThere() throws {
    let (canvas, ground, scroll, _) = try stand(over: 100)
    scroll.contentOffset.y = 18_900
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    scroll.contentOffset.y = 19_200
    canvas.scrolled(to: scroll.bounds)
    canvas.places.tell(canvas.places.last.dropFirst().map { PagePlace(day: $0.day, top: $0.top - 200, bottom: $0.bottom - 200) })
    scroll.contentSize.height -= 200
    scroll.contentOffset.y = 19_000
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    #expect(scroll.contentOffset.y == 19_000)
  }

  // The canvas is taken far, the pages it comes to are measured, and SwiftUI takes it to its end as it grows by that. The page being read
  // stands where it stood, for only pages below it have changed, and the canvas comes back to it.
  @Test func aCanvasTakenToItsEndComesBackToTheReader() throws {
    let (canvas, ground, scroll, _) = try stand(over: 100)
    scroll.contentOffset.y = 4_050
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    canvas.places.tell(canvas.places.last.enumerated().map { index, page in
      PagePlace(day: page.day, top: page.top + (index > 21 ? 20 : 0), bottom: page.bottom + (index > 20 ? 20 : 0))
    })
    scroll.contentSize.height += 20
    scroll.contentOffset.y = scroll.contentSize.height - scroll.bounds.height
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    #expect(scroll.contentOffset.y == 4_050)
  }

  // The canvas stands at its end, as when the room opens, and the pages near it are measured: SwiftUI follows the first of two changes in
  // a turn and not the second (iOS 18.6). The canvas stays at its end. One that a finger or a way of ours takes away from there goes with
  // today's page instead, though the pages have changed before it is told of the first step. A way that never sets out is over after a
  // while, with nobody waiting for it, and the canvas is at rest again.
  @Test func aCanvasAtItsEndStaysThereAsItsPagesChange() async throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    func pagesGrow(by points: CGFloat) {
      let pages = canvas.places.last, last = pages[pages.count - 1]
      canvas.places.tell(pages.dropLast() + [PagePlace(day: last.day, top: last.top, bottom: last.bottom + points)])
      scroll.contentSize.height += points
    }
    scroll.contentOffset.y = 19_200
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    pagesGrow(by: -88)
    scroll.contentOffset.y = 19_112
    pagesGrow(by: 48)
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()
    #expect(scroll.contentOffset.y == 19_160)

    for taken in ["a finger", "a way"] {
      if taken == "a finger" { scroll.isUnderAFinger = true } else { canvas.setOut(for: .page(days[20]), to: .top, glides: true) }
      let end = scroll.contentOffset.y
      pagesGrow(by: 48)
      scroll.contentOffset.y = end - 6
      canvas.scrolled(to: scroll.bounds)
      ground.layoutIfNeeded()
      #expect(scroll.contentOffset.y == end + 42, "With \(taken) the canvas stands at \(scroll.contentOffset.y), not at \(end + 42)")
      scroll.isUnderAFinger = false
      scroll.contentOffset.y = end + 48
      canvas.scrolled(to: scroll.bounds)
      ground.layoutIfNeeded()
    }

    try await until("The way that never set out is over") { !canvas.isOnItsWay }
    let end = scroll.contentOffset.y
    pagesGrow(by: -88)
    scroll.contentOffset.y = end - 88
    pagesGrow(by: 48)
    ground.setNeedsLayout()
    ground.layoutIfNeeded()
    #expect(scroll.contentOffset.y == end - 40)
  }

  // SwiftUI loses a cut asked for as the pages change (iOS 18.6, 26.5, 27.0 and 27.2). The canvas goes to the place itself, but
  // only as the pages are laid out: before that it would go over the pages as they were, and be taken for a reader at its end as
  // the others come in. It goes once, and stays with the reader after.
  @Test func aLostCutIsMadeByTheCanvasItself() async throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    let pages = canvas.places.last, older = PagePlace(day: days[0].adding(days: -1), top: 0, bottom: 960)
    scroll.contentOffset.y = 19_200
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    canvas.places.tell(pages, mark: .init(place: .page(days[20]), top: pages[20].top, bottom: pages[20].bottom))
    canvas.setOut(for: .page(days[20]), to: .top, glides: false)
    try await Task.sleep(for: .milliseconds(100))
    #expect(scroll.contentOffset.y == 19_200)

    let moved = pages.map { PagePlace(day: $0.day, top: $0.top + 1_000, bottom: $0.bottom + 1_000) }
    canvas.places.tell([older] + moved, mark: .init(place: .page(days[20]), top: moved[20].top, bottom: moved[20].bottom))
    scroll.contentSize.height += 1_000
    for _ in 1...2 {
      ground.setNeedsLayout()
      ground.layoutIfNeeded()
      #expect(scroll.contentOffset.y == JournalScreen.canvasTop + 5_000)
    }

    scroll.contentOffset.y = 9_000
    ground.setNeedsLayout()
    ground.layoutIfNeeded()
    #expect(scroll.contentOffset.y == 9_000)
  }

  // A way home passes pages that are measured as they come near. Its last step leads to where the canvas ended a frame before, and the
  // canvas goes on to where it ends now. The way is over then: what today's page grows by afterwards takes nobody along.
  @Test func theLastStepOfAWayGoesOnToWhereTheWayEndsNow() throws {
    let (canvas, ground, scroll, _) = try stand(over: 100)
    scroll.contentOffset.y = 4_000
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    canvas.setOut(for: .today, to: .bottom, glides: true)
    canvas.phase = .animating
    for (offset, grows) in [(4_900, 40), (17_500, 88), (19_240, 0)] as [(CGFloat, CGFloat)] {
      scroll.contentOffset.y = offset
      if grows == 0 { canvas.phase = .idle }
      canvas.scrolled(to: scroll.bounds)
      ground.layoutIfNeeded()
      if grows > 0 {
        let pages = canvas.places.last, last = pages[pages.count - 1]
        canvas.places.tell(pages.dropLast() + [PagePlace(day: last.day, top: last.top, bottom: last.bottom + grows)])
        scroll.contentSize.height += grows
        ground.setNeedsLayout()
        ground.layoutIfNeeded()
        #expect(scroll.contentOffset.y == offset, "It is on its way")
      }
    }
    #expect(scroll.contentOffset.y == 19_328)

    ground.setNeedsLayout()
    ground.layoutIfNeeded()
    scroll.contentSize.height += 30
    ground.setNeedsLayout()
    ground.layoutIfNeeded()
    #expect(scroll.contentOffset.y == 19_328)
  }

  // Another device's page goes during a glide to an earlier page. The canvas goes along with the page being read, and SwiftUI's glide takes
  // its end along by as much (iOS 26.5 and 27.0), so it ends short of the place, and the canvas goes on there.
  @Test func aGlideDuringWhichAPageGoesEndsAtItsPlace() throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    let pages = canvas.places.last
    scroll.contentOffset.y = 19_000
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    canvas.places.tell(pages, mark: .init(place: .page(days[80]), top: pages[80].top, bottom: pages[80].bottom))
    canvas.setOut(for: .page(days[80]), to: .top, glides: true)
    canvas.phase = .animating
    scroll.contentOffset.y = 18_900
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    let left = pages.prefix(4) + pages.dropFirst(5).map { PagePlace(day: $0.day, top: $0.top - 200, bottom: $0.bottom - 200) }
    canvas.places.tell(Array(left), mark: .init(place: .page(days[80]), top: left[79].top, bottom: left[79].bottom))
    scroll.contentSize.height -= 200
    ground.setNeedsLayout()
    ground.layoutIfNeeded()
    #expect(scroll.contentOffset.y == 18_700, "It goes with the page being read")

    canvas.phase = .idle
    scroll.contentOffset.y = 15_650
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()
    #expect(scroll.contentOffset.y == JournalScreen.canvasTop + 15_800)
  }

  // SwiftUI loses a glide asked for as the pages change (iOS 18.6, 26.5, 27.0 and 27.2). The canvas waits for it as long as it may
  // still set out, and then goes to the place itself. The page that has come in has carried the canvas along, which is no setting
  // out. A glide that has moved the canvas and ends elsewhere was taken there, and the canvas stays.
  @Test func aGlideThatNeverSetsOutBecomesACut() async throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    scroll.contentOffset.y = 9_200
    canvas.scrolled(to: scroll.bounds)
    ground.layoutIfNeeded()

    canvas.setOut(for: .today, to: .bottom, glides: true)
    let frames = DrawnFrames()
    defer { frames.stop() }
    let moved = canvas.places.last.map { PagePlace(day: $0.day, top: $0.top + 1_000, bottom: $0.bottom + 1_000) }
    canvas.places.tell([PagePlace(day: days[0].adding(days: -1), top: 0, bottom: 960)] + moved)
    scroll.contentSize.height += 1_000
    for _ in 1...45 { await frames.next(); ground.layoutIfNeeded() }
    #expect(scroll.contentOffset.y == 10_200, "The glide may yet set out")
    try await until("The canvas is at its end") { ground.layoutIfNeeded(); return scroll.contentOffset.y == 20_200 }

    canvas.setOut(for: .today, to: .bottom, glides: true)
    scroll.contentOffset.y = 9_200
    canvas.scrolled(to: scroll.bounds)
    let ends = Task { await canvas.endsItsWay() }
    for _ in 1...150 { await frames.next(); ground.layoutIfNeeded() }
    await ends.value
    #expect(scroll.contentOffset.y == 9_200, "Something else has taken it there")
  }

  // The canvas alone over pages of 160 points, in a scroll view as tall as a phone.
  private final class HeldScrollView: UIScrollView {
    var isUnderAFinger = false
    // Where a fling's next step takes the canvas: on along its own path, wherever something else has put the canvas meanwhile.
    var throwsTo: CGFloat?
    override var isTracking: Bool { isUnderAFinger }
    override var isDecelerating: Bool { throwsTo != nil }
    override func setContentOffset(_ offset: CGPoint, animated: Bool) {
      throwsTo = nil
      super.setContentOffset(offset, animated: animated)
    }
    func rollOn() { if let throwsTo { contentOffset.y = throwsTo } }
  }

  private func stand(over pages: Int) throws -> (canvas: CanvasStand, ground: CanvasGround.Ground, scroll: HeldScrollView, days: [LocalDay]) {
    let canvas = CanvasStand(), ground = CanvasGround.Ground(canvas), first = try #require(LocalDay("2026-01-01"))
    let places = (0..<pages).map { PagePlace(day: first.adding(days: $0), top: CGFloat($0) * 200, bottom: CGFloat($0) * 200 + 160) }
    canvas.places.tell(places)

    let scroll = HeldScrollView(frame: CGRect(x: 0, y: 0, width: 390, height: 800))
    scroll.contentSize = CGSize(width: 390, height: CGFloat(pages) * 200)
    scroll.addSubview(ground)
    return (canvas, ground, scroll, places.map(\.day))
  }

  // A page is as tall on the screen as it was away from it: its words end where its room does. An echo count is taller than a line, and
  // on the narrowest screen, an SE's zoomed one, a date at the largest text wraps for the count beside it.
  @Test(arguments: DynamicTypeSize.allCases) func everyPageFillsItsRoom(_ typeSize: DynamicTypeSize) async throws {
    let (app, _) = try journal((1...40).map { "Earlier page \($0)." })
    let canvas = try Canvas(app, of: CGSize(width: 320, height: 568), at: typeSize, echoed: true)
    for _ in 0..<4 { try await canvas.settle() }
    let echoes = await echoCounts(in: app), days = app.journal.earlierPages.map(\.day.text)
    defer { canvas.close(); echoes.suspend() }
    try await canvas.settle()

    let scroll = try canvas.scroll(), top = -scroll.adjustedContentInset.top, stand = try #require(canvas.ground?.canvas)
    var off: [String: CGFloat] = [:]
    try await canvas.drag {
      let rooms = stand.places.last
      for page in canvas.earlier {
        guard let room = rooms.first(where: { page.accessibilityIdentifier == "journal-body-\($0.day.text)" }) else { continue }
        off[room.day.text] = page.convert(page.bounds, to: scroll).maxY - JournalScreen.canvasTop - room.bottom
      }
      return max(top - scroll.contentOffset.y, -600)
    }
    #expect(echoes.pages.count == 26 && Set(off.keys) == Set(days), "\(echoes.pages.count) pages have echoes, \(off.count) of 40 were met")
    // What this has to catch is a date that breaks into a line more or less than its row reckons, over fifty points at the largest sizes: of
    // 8,784 dates, a year's on eight widths of a phone, none did in any language. The half point is that a date is measured up to a third of
    // a point taller than it is drawn at the two largest sizes.
    let slack = typeSize >= .accessibility4 ? 0.5 : 0.2
    #expect(off.filter { abs($0.value) >= slack } == [:], "These pages end off their rooms")
    // Each date of a year, as tall as its row reckons it and as SwiftUI draws it, at the width every phone leaves it: without an echo count,
    // beside a count of one digit and beside one of two.
    let font = JournalType.dateFont(at: typeSize), first = try #require(app.journal.earlierPages.first?.day)
    var differ: [String] = [], widest: CGFloat = 0
    for phone in (typeSize < .xxxLarge ? [] : [320, 375, 390, 393, 402, 420, 430, 440]) as [CGFloat] {
      for count in [nil, 3, 12] as [Int?] {
        let digits = count.map { (JournalEchoTab.text($0) as NSString).size(withAttributes: [.font: font]).width.rounded(.up) }
        let width = phone - 2 * PageRoom.margin - (digits.map { max(RoomSpace.minimumTarget, $0 + 2 * PageRoom.echoSide) + PageRoom.echoSpacing } ?? 0)
        for day in (0..<366).map({ first.adding(days: -$0) }) {
          let reckoned = PageRoom.DateRow(day: day, echoes: nil, echoCapsule: 22, font: font).height(in: width) + 2 * PageRoom.overlap
          let drawn = max(RoomSpace.minimumTarget, UIHostingController(rootView: JournalDateStamp(day: day).environment(\.dynamicTypeSize, typeSize))
            .sizeThatFits(in: CGSize(width: width, height: .greatestFiniteMagnitude)).height)
          widest = max(widest, abs(reckoned - drawn))
          if abs(reckoned - drawn) >= 0.5 { differ.append("\(phone) \(count ?? 0) \(JournalDateStamp.text(day)) \(reckoned) drawn \(drawn)") }
        }
      }
    }
    print("LINES \(Locale.app.identifier) \(typeSize) \(differ.count) of \(typeSize < .xxxLarge ? 0 : 8784) dates differ by half a point or more, at most \(widest): \(differ.prefix(6).joined(separator: "; "))")
    print("ROOMS \(Locale.app.identifier) \(typeSize) \(echoes.pages.count) counts, off by \(off.values.min() ?? 0) to \(off.values.max() ?? 0)")
  }

  // An opening costs what its pages' words cost to measure, so each page's are measured once away from the main thread, and on it once
  // for those the opening draws. Not again for the echo counts that come, which change its date row alone, nor for the room opened again.
  // Today's page holds words: over its placeholder a window of a test's own, unlike the app's, tries the room at another width first.
  @Test func eachPagesWordsAreMeasuredOnce() async throws {
    let bodies = (1...40).map { "Earlier page \($0)." }
    let (app, _) = try journal(bodies), measured = WordsMeasured()
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    app.journal.pageHeights = PageHeights { measured.height(of: $0, in: $1) }
    func opens() async throws {
      let canvas = try Canvas(app)
      for _ in 0..<4 { try await canvas.settle() }
      canvas.close()
    }

    try await opens()
    let opening = measured.takeBoth()
    #expect(Set(opening.all) == Set(bodies) && opening.all.count == bodies.count + opening.onMain.count, "The room opens")
    #expect(Set(opening.onMain).count == opening.onMain.count && opening.onMain.count < bodies.count, "The room draws its first pages")

    print("ASKED as the room opens:", Asked.take())
    if YearProbe.wrong.contains("wrong=room") { app.journal.pageHeights = PageHeights { measured.height(of: $0, in: $1) } }
    try await opens()
    print("ASKED as it opens again:", Asked.take())
    #expect(measured.take() == [], "The room opens again")

    let canvas = try Canvas(app, echoed: true)
    for _ in 0..<4 { try await canvas.settle() }
    let echoes = await echoCounts(in: app)
    defer { canvas.close(); echoes.suspend() }
    try await canvas.settle()
    #expect(echoes.pages.count == 26 && measured.take() == [], "\(echoes.pages.count) echo counts come")
  }

  // A layout measures the words of the pages it draws and of no other. The rest are measured away from the main thread, once however many
  // layouts ask for them, and come in together.
  @Test func theRestIsMeasuredAwayFromTheMainThreadAndComesInOnce() async throws {
    let bodies = (1...40).map { "Earlier page \($0)." + String(repeating: " A walk by the river.", count: $0) }
    let (app, _) = try journal(bodies), measured = WordsMeasured(heldBack: true), canvas = CanvasStand()
    let heights = PageHeights { measured.height(of: $0, in: $1) }, rooms = rooms(of: app.journal, in: .systemFont(ofSize: 17))
    let drawn = Set(rooms.suffix(3).map(\.day))

    let reckoned = heights.heights(of: rooms, drawn: drawn, in: 390).heights
    #expect(measured.take() == Array(bodies.suffix(3)), "A layout measures what it draws")
    for _ in 0..<3 {
      heights.measure(rooms, in: 390, for: canvas)
      _ = heights.heights(of: rooms, drawn: drawn, in: 390)
      try await until("The rest is being measured") { measured.isUnderWay }
    }
    measured.letIn()
    try await until("The rest comes in") { heights.landed.count > 0 }
    try await Task.sleep(for: .milliseconds(100))

    let rest = measured.takeBoth(), exact = heights.heights(of: rooms, drawn: Set(rooms.map(\.day)), in: 390).heights
    #expect(rest.all.sorted() == bodies.dropLast(3).sorted() && rest.onMain == [], "\(rest.all.count) readings, \(rest.onMain.count) on the main thread")
    #expect(heights.landed.count == 1 && measured.take() == [], "Nothing is left to measure")
    #expect(exact != reckoned && exact.suffix(3) == reckoned.suffix(3))
  }

  // What a pass has measured waits while the canvas is on a way. When the width changes meanwhile another pass takes its place, and the
  // first one's heights, come too late, are thrown away.
  @Test func heightsThatComeTooLateAreThrownAway() async throws {
    let bodies = (1...20).map { "Earlier page \($0)." + String(repeating: " A walk by the river.", count: $0) }
    let (app, _) = try journal(bodies), measured = WordsMeasured(), (canvas, _, scroll, days) = try stand(over: 100)
    let heights = PageHeights { measured.height(of: $0, in: $1) }, rooms = rooms(of: app.journal, in: .systemFont(ofSize: 17))
    canvas.setOut(for: .page(days[20]), to: .top, glides: true)

    for width in [390, 320] as [CGFloat] {
      _ = heights.heights(of: rooms, drawn: [], in: width)
      heights.measure(rooms, in: width, for: canvas)
      try await until("The words are measured at \(width)") { Set(measured.take()).isSuperset(of: [bodies[19]]) }
    }
    try await Task.sleep(for: .milliseconds(200))
    #expect(heights.landed.count == 0, "The canvas is on its way")

    stand(scroll, canvas, at: days[20])
    try await until("The way has ended") { heights.landed.count > 0 }
    try await Task.sleep(for: .milliseconds(100))
    _ = measured.take()
    _ = heights.heights(of: rooms, drawn: Set(rooms.map(\.day)), in: 320)
    #expect(heights.landed.count == 1 && measured.take() == [], "The heights at the last width came in")
    _ = heights.heights(of: rooms, drawn: Set(rooms.map(\.day)), in: 390)
    #expect(measured.take() == bodies, "Those at the width before did not")
  }

  // A flung canvas stands for a frame just where a cut leads, and the fling's next step would take it on along its own path. The cut is
  // made all the same, and that ends the fling.
  @Test func aCutStopsAThrowWhereItLeads() throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    scroll.throwsTo = 9_000
    stand(scroll, canvas, at: days[20])
    canvas.setOut(for: .page(days[20]), to: .top, glides: false)
    for _ in 1...3 {
      ground.setNeedsLayout()
      ground.layoutIfNeeded()
      scroll.rollOn()
      #expect(scroll.contentOffset.y == JournalScreen.canvasTop + 4_000)
    }
    #expect(!canvas.isOnItsWay, "The way is over")
  }

  // Whoever waits for the canvas to end its way waits until it stands where the way leads. A way that a finger takes ends there, one that
  // another replaces ends with the other, and one that never arrives once the canvas has stood still for sixty frames, counted anew for
  // each way. A canvas that has left the screen is on no way.
  @Test func aWayEndsWhereItLeadsOrWhereItIsTaken() async throws {
    let (canvas, ground, scroll, days) = try stand(over: 100)
    final class Wait { var isOver = false }
    func wait() -> Wait {
      let wait = Wait()
      Task { await canvas.endsItsWay(); wait.isOver = true }
      return wait
    }
    func frames(_ count: Int) async throws {
      for _ in 0..<count { try await Task.sleep(for: .milliseconds(17)); ground.layoutIfNeeded() }
    }
    try await until("A canvas on no way") { [wait = wait()] in wait.isOver }

    canvas.setOut(for: .page(days[20]), to: .top, glides: true)
    let arrives = wait()
    for step in 1...20 { scroll.contentOffset.y = CGFloat(step) * 100; canvas.scrolled(to: scroll.bounds); try await frames(1) }
    #expect(!arrives.isOver, "It is on its way")
    stand(scroll, canvas, at: days[20])
    try await frames(20)
    #expect(arrives.isOver, "It has arrived")

    canvas.setOut(for: .page(days[60]), to: .top, glides: true)
    let taken = wait()
    try await frames(5)
    scroll.isUnderAFinger = true
    canvas.phase = .tracking
    try await frames(20)
    #expect(taken.isOver, "A finger has taken it")
    scroll.isUnderAFinger = false
    canvas.phase = .idle

    canvas.setOut(for: .page(days[60]), to: .top, glides: true)
    let replaced = wait()
    try await frames(5)
    canvas.setOut(for: .page(days[30]), to: .top, glides: true)
    stand(scroll, canvas, at: days[30])
    try await frames(20)
    #expect(replaced.isOver, "Another way has replaced it, and has arrived")

    canvas.setOut(for: .page(days[60]), to: .top, glides: true)
    let still = wait(), drawn = DrawnFrames()
    defer { drawn.stop() }
    for _ in 1...45 { await drawn.next() }
    canvas.setOut(for: .page(days[70]), to: .top, glides: true)
    for _ in 1...45 { await drawn.next() }
    #expect(!still.isOver, "The second way may yet set out")
    try await until("It never sets out") { still.isOver }

    canvas.setOut(for: .page(days[60]), to: .top, glides: true)
    let gone = wait()
    try await frames(5)
    ground.removeFromSuperview()
    try await frames(20)
    #expect(gone.isOver, "The canvas has left the screen")
  }

  private func until(_ what: Comment, _ isSo: () -> Bool) async throws {
    var waited = 0
    while !isSo() {
      try #require(waited < 500, what)
      waited += 1
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  // The canvas alone stands with the page at its top, where a way to it ends.
  private func stand(_ scroll: UIScrollView, _ canvas: CanvasStand, at day: LocalDay) {
    guard let page = canvas.places.last.first(where: { $0.day == day }) else { return }
    canvas.places.tell(canvas.places.last, mark: .init(place: .page(day), top: page.top, bottom: page.bottom))
    scroll.contentOffset.y = JournalScreen.canvasTop + page.top
    canvas.scrolled(to: scroll.bounds)
  }

  // A page is measured once at the screen's width, however it is rounded, and anew in another font, larger or bolder.
  @Test func eachPageIsMeasuredOnceInAFont() throws {
    let bodies = ["First page.", "Second page."]
    let (app, _) = try journal(bodies), measured = WordsMeasured()
    let heights = PageHeights { measured.height(of: $0, in: $1) }, rooms = rooms(of: app.journal, in: .systemFont(ofSize: 17))
    func draws(_ rooms: [PageRoom], in width: CGFloat) { _ = heights.heights(of: rooms, drawn: Set(rooms.map(\.day)), in: width) }

    draws(rooms, in: 390)
    #expect(measured.take() == bodies)
    draws(rooms, in: 390)
    draws(rooms, in: CGFloat(390).nextUp)
    #expect(measured.take() == [], "The same width, a rounding error apart")

    draws(self.rooms(of: app.journal, in: .systemFont(ofSize: 34)), in: 390)
    #expect(measured.take() == bodies, "The text grows")
    draws(self.rooms(of: app.journal, in: .systemFont(ofSize: 34, weight: .semibold)), in: 390)
    #expect(measured.take() == bodies, "The text turns bold")
    draws(rooms, in: 390)
    #expect(measured.take() == bodies, "The text is as before")
  }

  // The heights know a page by its words, so they hold only what the journal still says: nothing of a page deleted, of an account
  // signed out, or of one whose days another account's pages now fill.
  @Test func noPageLeavesItsWordsInTheHeights() async throws {
    let server = ModelBackend(), measured = WordsMeasured()
    let runtime = try AppRuntime.inMemory(server, modelServer: true, auth: NativeAuth(baseURL: nil, fake: server))
    let app = try AppModel(runtime: runtime, preferences: #require(UserDefaults(suiteName: UUID().uuidString))), journal = app.journal
    journal.pageHeights = PageHeights { measured.height(of: $0, in: $1) }

    func write(_ bodies: [String]) throws {
      for (body, days) in zip(bodies, (1...bodies.count).reversed()) {
        let then = ActionRunner(replica: runtime.journalEngine, registry: Journal.registry, zone: FixedZone(offsetSeconds: -days * 86_400))
        #expect(try then.run(SavePage(day: then.moment().today, document: PageDocument(body: body), typedOver: PageDocument())).refusal == nil)
      }
      journal.refresh()
    }

    try await app.signIn(server.identity(email: "john@example.com"))
    try write(["First page", "Second page", "Third page"])
    let rooms = rooms(of: journal, in: .systemFont(ofSize: 17))
    func measuredAgain() -> [String] {
      _ = journal.pageHeights.heights(of: rooms, drawn: Set(rooms.map(\.day)), in: 390)
      return measured.take()
    }
    #expect(measuredAgain() == ["First page", "Second page", "Third page"])
    #expect(measuredAgain() == [])

    journal.deletePage(rooms[1].day)
    #expect(journal.earlierPages.map(\.document.body) == ["First page", "Third page"] && measuredAgain() == ["Second page"], "A page is deleted")

    await app.beginSignOut(); await app.finishSignOut(.keep)
    #expect(app.account == nil && journal.earlierPages == [])
    #expect(measuredAgain() == ["First page", "Second page", "Third page"], "The account signs out")

    try await app.signIn(server.identity(email: "jane@example.com"))
    try write(["Jane's first page", "Jane's second page", "Jane's third page"])
    #expect(journal.earlierPages.map(\.day) == rooms.map(\.day))
    #expect(measuredAgain() == ["First page", "Second page", "Third page"], "Another account's pages stand on the same days")
  }

  // The rooms of the journal's earlier pages with their words in `font`, and no echoes.
  func rooms(of journal: JournalModel, in font: UIFont) -> [PageRoom] {
    journal.earlierPages.map {
      PageRoom(row: PageRoom.DateRow(day: $0.day, echoes: nil, echoCapsule: 22, font: JournalType.dateFont(at: .large)), words: PageRoom.Words(text: $0.document.body, font: font))
    }
  }

  // An echo count of 1 or 12 on two earlier pages of every three.
  func echoCounts(in app: AppModel) async -> JournalEchoes {
    app.account = "account-a"
    let days = app.journal.earlierPages.map(\.day.text), service = JournalEchoServiceFake()
    service.response = JournalEchoResponse(pages: days.enumerated().filter { $0.offset % 3 > 0 }.map { number, day in
      JournalEchoPage(day: day, matches: (0..<(number % 3 == 1 ? 1 : 12)).map { JournalEchoMatch(day: days[$0], text: "Earlier page \($0 + 1).") })
    })
    let echoes = JournalEchoes(service: service, preferences: app.preferences)
    app.journal.echoes = echoes
    echoes.activate(JournalEchoAccess(account: app.account, today: app.journal.editorDay.text, available: true))
    await echoes.reload()
    return echoes
  }

  // Tonight's echo of `passage`, which one of the journal's earlier pages holds, as the room's own model would have it.
  func echo(of passage: String, in app: AppModel) async throws -> (match: JournalEchoMatch, today: String) {
    let source = try #require(app.journal.earlierPages.first { $0.document.body.contains(passage) }), today = app.journal.editorDay.text
    let service = JournalEchoServiceFake(), match = JournalEchoMatch(day: source.day.text, text: passage)
    service.response = JournalEchoResponse(pages: [JournalEchoPage(day: today, matches: [match])])
    let echoes = JournalEchoes(service: service, preferences: app.preferences)
    app.journal.echoes = echoes
    echoes.activate(JournalEchoAccess(account: app.account, today: today, available: true))
    await echoes.reload()
    return (match, today)
  }

  // A journal open at today, whose pages hold so many sentences each and a passage of their own in the middle. Today's page has an
  // echo of the `first` of them, and that one of the `second`.
  func echoes(over sentences: [Int], of first: Int, then second: Int, still: Bool = false, readAloud: Bool = false) async throws -> (canvas: Canvas, matches: [JournalEchoMatch]) {
    let line = "Then it rained for an hour."
    let (app, _) = try journal(sentences.enumerated().map { number, count in
      String(repeating: line + " ", count: count / 2) + "The passage of page \(number)." + String(repeating: " " + line, count: count - count / 2)
    })
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    let canvas = try Canvas(app, still: still, readAloud: readAloud)
    for _ in 0..<4 { try await canvas.settle() }

    let today = app.journal.editorDay.text, days = app.journal.earlierPages.map(\.day.text)
    let matches = [first, second].map { JournalEchoMatch(day: days[$0], text: "The passage of page \($0).") }
    let service = JournalEchoServiceFake()
    service.response = JournalEchoResponse(pages: [JournalEchoPage(day: today, matches: [matches[0]]), JournalEchoPage(day: days[first], matches: [matches[1]])])
    let echoes = JournalEchoes(service: service, preferences: app.preferences)
    app.journal.echoes = echoes
    echoes.activate(JournalEchoAccess(account: app.account, today: today, available: true))
    await echoes.reload()
    try await canvas.settle()
    return (canvas, matches)
  }

  // Four ways, each to a page that is not on the screen as it sets out: from today's foot to the first passage, on from there to the
  // second, each in the middle of the screen, back to the first page as the trail goes, and back to today's foot.
  func followEchoes(over sentences: [Int], to first: Int, then second: Int, still: Bool = false, readAloud: Bool = false) async throws {
    let (canvas, matches) = try await echoes(over: sentences, of: first, then: second, still: still, readAloud: readAloud)
    let echoes = canvas.app.journal.echoes, today = canvas.app.journal.editorDay.text, scroll = try canvas.scroll()
    defer { canvas.close(); echoes.suspend() }
    func way(to page: String, _ setOut: () -> Void) async throws {
      try await canvas.settle()
      let shown = canvas.earlier.filter { $0.convert($0.bounds, to: canvas.window).intersects(canvas.window.bounds) }
      #expect(!shown.contains { $0.text.contains(page) }, "\(page) It is not on the screen")
      setOut()
      try await canvas.rest()
    }

    for (trigger, match) in zip([today, matches[0].day], matches) {
      try await way(to: match.text) { echoes.walk(from: trigger, to: match) }
      let line = try canvas.place(of: match.text), middle = try canvas.middle()
      #expect(abs(line.midY - middle) < line.height, "\(match.text) It stands at \(line.midY), the middle of the screen at \(middle)")
    }

    try await way(to: matches[0].text) { echoes.stand(on: matches[0].day) }
    let page = try #require(canvas.earlier.first { $0.text.contains(matches[0].text) }, "The first page is mounted")
    let words = page.convert(page.bounds, to: canvas.window), middle = try canvas.middle()
    #expect(abs(words.midY - middle) < 40, "The first page's middle stands at \(words.midY), the middle of the screen at \(middle)")

    echoes.stand(on: today)
    try await canvas.rest()
    let foot = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
    #expect(canvas.pages.last?.text == "The evening came slowly on the way home.")
    #expect(abs(scroll.contentOffset.y - foot) < 1, "The canvas stands at \(scroll.contentOffset.y), its foot at \(foot)")
  }

  // Pages of a sentence and pages of several screens by turns, while something else holds the main thread for most of every frame.
  @Test func echoesArriveAmongUnevenPagesOnASlowPhone() async throws {
    let load = Film { Thread.sleep(forTimeInterval: 0.04); return [:] }
    load.begin()
    defer { load.frames.invalidate() }
    try await followEchoes(over: (0..<60).map { $0 % 2 == 0 ? $0 * 53 % 300 : 1 }, to: 50, then: 18)
  }

  // Pages of 27,000 characters, some thirty screens each, among pages of a sentence or two, under Reduce Motion.
  @Test func echoesArriveAmongPagesOfThirtyScreens() async throws {
    try await followEchoes(over: (0..<120).map { $0 % 13 == 0 ? 1_000 : $0 % 4 }, to: 69, then: 6, still: true)
  }

  // VoiceOver finds a page by its view alone, so while it reads the room every page is one, and the ways end no differently.
  @Test func echoesArriveWithVoiceOver() async throws {
    try await followEchoes(over: (0..<60).map { $0 % 2 == 0 ? $0 * 53 % 300 : 1 }, to: 50, then: 18, readAloud: true)
  }

  // VoiceOver goes on in the middle of a year, and off again: the page being read stays where the reader has it, and the pages around it
  // stay mounted.
  @Test func voiceOverGoesOnAndLeavesTheReaderInPlace() async throws {
    let (app, _) = try journal((1...365).map { "Earlier page \($0)." + String(repeating: " A walk by the river.", count: $0 % 30) })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let scroll = try canvas.scroll(), middle = scroll.contentOffset.y / 2
    try await canvas.drag { max(middle - scroll.contentOffset.y, -2_000) }

    let read = try #require(canvas.earlier.first { canvas.top(of: $0) > 200 }), stood = canvas.top(of: read), mounted = canvas.earlier.map(\.text)
    for isOn in [true, false] {
      canvas.turnVoiceOver(on: isOn)
      try await canvas.rest()
      #expect(read.window != nil && abs(canvas.top(of: read) - stood) < 1, "The page being read stands at \(canvas.top(of: read)), not at \(stood)")
      #expect(canvas.earlier.map(\.text) == mounted)
    }
  }

  // A way to a page near the screen is a glide, as every way to today's page is. One to a page far from it is a cut: from the first moment its
  // passage shows on the screen, it stands still, though the heights that come in then move the canvas. Its page is mounted only then.
  @Test func aWayNearbyIsAGlideAndOneFarAwayACut() async throws {
    YearProbe.hostsBefore = YearProbe.wrong.contains("room=before")
    defer { YearProbe.hostsBefore = false }
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 40), of: 37, then: 10)
    let echoes = canvas.app.journal.echoes, stand = try #require(canvas.ground?.canvas)
    defer { canvas.close(); echoes.suspend() }
    let nearby = try #require(LocalDay(matches[0].day)), far = try #require(LocalDay(matches[1].day))

    #expect(stand.isNear(.page(nearby)), "To an echo nearby the canvas glides")
    echoes.walk(from: canvas.app.journal.editorDay.text, to: matches[0])
    try await canvas.rest()
    #expect(stand.isNear(.today), "Home the canvas glides")
    #expect(!stand.isNear(.page(far)), "To an echo far away the canvas cuts")

    echoes.walk(from: matches[0].day, to: matches[1])
    var stood: [CGFloat] = []
    for _ in 0..<100 {
      try await Task.sleep(for: .milliseconds(10))
      guard canvas.earlier.contains(where: { $0.text.contains(matches[1].text) }) else { continue }
      let line = try canvas.place(of: matches[1].text)
      if canvas.window.bounds.intersects(line) { stood.append(line.midY) }
    }
    let first = try #require(stood.first, "The passage shows")
    #expect(stood.allSatisfy { abs($0 - first) < 1 }, "The passage came at \(first) and stood between \(stood.min() ?? 0) and \(stood.max() ?? 0)")
  }

  // The page an echo leads to is drawn wherever it stands, and its passage is lit.
  @Test func thePassageAnEchoLeadsToIsLitFarFromTheScreen() async throws {
    let passage = "The long walk home helped me notice the evening."
    let (app, _) = try journal((1...40).map { $0 == 3 ? "It rained. " + passage : "Earlier page \($0)." })
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    let (match, today) = try await echo(of: passage, in: app)
    let canvas = try Canvas(app, echoed: true)
    defer { canvas.close(); app.journal.echoes.suspend() }
    for _ in 0..<4 { try await canvas.settle() }
    #expect(!canvas.earlier.contains { $0.text.contains(passage) })

    #expect(app.journal.echoes.walk(from: today, to: match))
    try await canvas.settle()

    let page = try #require(canvas.earlier.first { $0.text.contains(passage) })
    var lit: [String] = []
    page.textStorage.enumerateAttribute(.backgroundColor, in: NSRange(location: 0, length: page.textStorage.length)) { colour, range, _ in
      if colour != nil { lit.append((page.text as NSString).substring(with: range)) }
    }
    #expect(lit == [passage])
  }

  // Whoever asks for a way has said last where the canvas is to go, so a finger that still holds it lets go, also where SwiftUI tells of
  // none, as while the system scrolls under one. The way is then like any other: to an echo near the screen, home, by Write, and
  // to an echo far from it. The next finger can take the canvas again.
  @Test func aWayEndsAFingersHold() async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 40), of: 37, then: 10)
    let journal = canvas.app.journal, scroll = try canvas.scroll(), stand = try #require(canvas.ground?.canvas)
    let covered = scroll.adjustedContentInset.bottom
    defer { canvas.close(); journal.echoes.suspend() }
    func leads(_ setOut: () throws -> Void) async throws {
      try await canvas.hold {
        stand.phase = .idle
        try setOut()
        try await canvas.rest()
        #expect(!scroll.isTracking, "The finger has let go")
      }
    }
    func stands(on match: JournalEchoMatch) throws {
      let line = try canvas.place(of: match.text), middle = try canvas.middle()
      #expect(abs(line.midY - middle) < line.height, "\(match.text) It stands at \(line.midY), the middle of the screen at \(middle)")
    }

    try await leads { journal.echoes.walk(from: journal.editorDay.text, to: matches[0]) }
    try stands(on: matches[0])
    try await leads { journal.echoes.stand(on: journal.editorDay.text) }
    #expect(abs(try canvas.fromTheEnd()) < 1)

    // As writing begins: from there iOS keeps the caret in sight by itself, wherever the canvas stands.
    let beginning = Beginning()
    let begins = NotificationCenter.default.addObserver(forName: UITextView.textDidBeginEditingNotification, object: nil, queue: nil) { _ in
      MainActor.assumeIsolated {
        guard beginning.leads == nil else { return }
        beginning.leads = stand.isOnItsWay || (try? canvas.fromTheEnd()).map { abs($0) < 1 } == true
      }
    }
    defer { NotificationCenter.default.removeObserver(begins) }
    let above = scroll.contentOffset.y - 700
    try await canvas.drag { max(above - scroll.contentOffset.y, -100) }
    try #require(!stand.isOnItsWay, "Any way from here on is Write's")
    try await leads {
      let foot = canvas.window.bounds.height - scroll.adjustedContentInset.bottom
      try #require(canvas.controls(below: foot).first as? UIControl).performPrimaryAction()
    }
    #expect(journal.editing)

    for _ in 0..<1_000 where beginning.leads == nil { try await Task.sleep(for: .milliseconds(10)) }
    print("COUNT WRITING begins with the canvas on its way or there: \(beginning.leads == true)")
    #expect(beginning.leads == true, "As writing begins, the canvas is on its way to its end or stands there")

    for _ in 0..<1_000 where scroll.adjustedContentInset.bottom == covered { try await Task.sleep(for: .milliseconds(10)) }
    try await canvas.rest()

    // As the tap on an echo count does, before a sheet stands to open the echo from.
    let from = Date.now, frames = Task { [scroll] in
      var told = CGPoint(x: -1, y: -1)
      while !Task.isCancelled {
        let now = CGPoint(x: scroll.adjustedContentInset.bottom, y: scroll.contentOffset.y)
        if now != told { told = now; print("COUNT COVERED \(Int(Date.now.timeIntervalSince(from) * 1_000)) ms: \(now.x) points at the foot, the canvas at \(now.y)") }
        try? await Task.sleep(for: .milliseconds(4))
      }
    }
    defer { frames.cancel() }
    if !YearProbe.wrong.contains("wrong=writing") {
      journal.editing = false
      for _ in 0..<1_000 where scroll.adjustedContentInset.bottom != covered { try await Task.sleep(for: .milliseconds(10)) }
      try #require(scroll.adjustedContentInset.bottom == covered, "The keyboard has gone")
    }
    print("COUNT COVERED \(Int(Date.now.timeIntervalSince(from) * 1_000)) ms: the echo is asked for, \(covered) points were covered before the writing")

    try await leads { journal.echoes.walk(from: matches[0].day, to: matches[1]) }
    try stands(on: matches[1])
  }

  // Whether a hosted canvas knows the echoes' own sheet: what it covers, and which hand presses a row of it.
  @Test func theRealSheet() async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 40), of: 37, then: 10)
    let journal = canvas.app.journal, scroll = try canvas.scroll(), bare = scroll.adjustedContentInset.bottom
    defer { canvas.close(); journal.echoes.suspend() }
    journal.echoes.open(journal.editorDay.text)
    try await Task.sleep(for: .seconds(3))
    let sheet = try #require(canvas.host.presentedViewController, "The sheet is up"), list = canvas.descendants(sheet.view).compactMap { $0 as? UICollectionView }.first
    print("COUNT SHEET covered \(bare), then \(scroll.adjustedContentInset.bottom), of it \(scroll.contentInset.bottom); the list \(list != nil), rows \(list?.visibleCells.count ?? 0)")

    func inside(_ object: NSObject) -> [NSObject] {
      let named = (object.accessibilityElements ?? []).compactMap { $0 as? NSObject }, views = (object as? UIView)?.subviews ?? []
      return [object] + (named + views).flatMap(inside)
    }
    let rows = inside(sheet.view).filter { ($0 as? UIAccessibilityIdentification)?.accessibilityIdentifier == "echo-open-\(matches[0].day)" }
    let pressed = rows.contains { $0.accessibilityActivate() }
    try await Task.sleep(for: .milliseconds(100))
    print("COUNT SHEET the row \(rows.count) times, pressed \(pressed), hops \(journal.echoes.hops.count), covered \(scroll.contentInset.bottom)")
    if journal.echoes.hops.isEmpty, let list, let at = list.indexPathsForVisibleItems.min() {
      list.delegate?.collectionView?(list, didSelectItemAt: at)
      list.delegate?.collectionView?(list, performPrimaryActionForItemAt: at)
      try await Task.sleep(for: .milliseconds(100))
      print("COUNT SHEET pressed as a cell, hops \(journal.echoes.hops.count), covered \(scroll.contentInset.bottom)")
    }
    try await Task.sleep(for: .seconds(2))
    print("COUNT SHEET at last covered \(scroll.contentInset.bottom), the passage \(try canvas.place(of: matches[0].text).midY - canvas.middle()) from the middle")
  }

  // Where a passage near the screen stands whose sheet sinks at one moment or another, from a cover smaller than the screen and from one greater.
  @Test func aPassageWhoseSheetSinks() async throws {
    for before in [400.0, 800.0] {
      for moment in ["as it is asked for", "after a commit, the main thread held", "at rest"] {
        let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 40), of: 37, then: 10)
        let journal = canvas.app.journal, scroll = try canvas.scroll(), stand = try #require(canvas.ground?.canvas)
        defer { canvas.close(); journal.echoes.suspend() }
        canvas.host.additionalSafeAreaInsets.bottom = before
        try await canvas.settle()
        let stood = scroll.contentOffset.y, over = Int(scroll.adjustedContentInset.bottom)

        journal.echoes.walk(from: journal.editorDay.text, to: matches[0])
        let latest = ContinuousClock.now + .seconds(5)
        while !(stand.isOnItsWay || scroll.contentOffset.y != stood) && .now < latest { await withCheckedContinuation { next in DispatchQueue.main.async { next.resume() } } }
        if moment.hasPrefix("after") { CATransaction.flush() }
        if moment == "at rest" { try await canvas.rest() }
        let aimed = scroll.contentOffset.y, sinks = Int(scroll.adjustedContentInset.bottom)
        canvas.host.additionalSafeAreaInsets.bottom = 140
        if moment.hasPrefix("after") { usleep(800_000) }
        await stand.endsItsWay()
        try await canvas.rest()

        let line = try canvas.place(of: matches[0].text), middle = try canvas.middle()
        print("COUNT SINKS from \(Int(before)), \(moment): off by \(String(format: "%.1f", line.midY - middle)), stood \(Int(stood)), as it sank \(Int(aimed)), at last \(Int(scroll.contentOffset.y)), covered \(over), \(sinks), \(Int(scroll.adjustedContentInset.bottom))")
      }
    }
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
    try await canvas.roll(by: try canvas.place(of: passage).maxY - scroll.adjustedContentInset.top + 20)
    try await canvas.settle()
    #expect(try canvas.place(of: passage).maxY < scroll.adjustedContentInset.top)

    #expect(app.journal.echoes.walk(from: today, to: match))
    let way = try await canvas.rest()

    let line = try canvas.place(of: passage), middle = try canvas.middle()
    #expect(abs(line.midY - middle) < line.height, "The passage stands at \(line.midY), the middle of the screen at \(middle)")
    let turned = zip(way, way.dropFirst()).filter { $1 > $0 + 0.5 }
    #expect(turned.isEmpty, "The canvas went down \(turned.count) times, \(turned.map { $1 - $0 }.reduce(0, +)) points in all")
  }

  // An older page that another device wrote comes in while the canvas glides to a passage, and moves it 900 points down on the way.
  @Test func anEchoStillEndsAtItsPassageAsAnOlderPageComesIn() async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 40), of: 37, then: 10)
    let journal = canvas.app.journal, first = try #require(journal.earlierPages.first?.day)
    defer { canvas.close(); journal.echoes.suspend() }

    journal.echoes.walk(from: journal.editorDay.text, to: matches[0])
    try await Task.sleep(for: .milliseconds(150))
    try journal.runner.write(body: String(repeating: "An older page. ", count: 90), on: first.adding(days: -1)); journal.refresh()
    try await canvas.rest()

    let line = try canvas.place(of: matches[0].text), middle = try canvas.middle()
    #expect(abs(line.midY - middle) < line.height, "The passage stands at \(line.midY), the middle of the screen at \(middle)")
  }

  // Whoever taps the clock while an echo's glide is under way stays where that takes them: to the beginning of the journal, or to the
  // glide's end where SwiftUI goes there first (iOS 27.0). The canvas never goes back to the echo by itself.
  @Test func theClockDuringAnEchosWayIsNotUndone() async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 40), of: 37, then: 10)
    let echoes = canvas.app.journal.echoes, scroll = try canvas.scroll(), stand = try #require(canvas.ground?.canvas)
    defer { canvas.close(); echoes.suspend() }

    let stands = scroll.contentOffset.y, beginning = -scroll.adjustedContentInset.top
    echoes.walk(from: canvas.app.journal.editorDay.text, to: matches[0])
    try await Task.sleep(for: .milliseconds(150))
    try #require(scroll.contentOffset.y != stands, "The glide is under way")
    scroll.setContentOffset(CGPoint(x: 0, y: beginning), animated: true)
    let taken = try #require(try await canvas.rest(for: 10).last)
    await stand.endsItsWay()
    try await canvas.rest()
    #expect(scroll.contentOffset.y == taken, "It stood \(taken - beginning) points from the beginning")
  }

  // An echo tapped while the canvas still rolls, on the clock's way here, leads to its passage: a cut stops what rolls, which would take
  // the canvas back otherwise.
  @Test func anEchoFarAwayStopsWhatStillRolls() async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 90), of: 40, then: 10)
    let journal = canvas.app.journal, scroll = try canvas.scroll()
    defer { canvas.close(); journal.echoes.suspend() }

    scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: true)
    try await Task.sleep(for: .milliseconds(17))
    journal.echoes.walk(from: journal.editorDay.text, to: matches[0])
    try await canvas.rest()

    let line = try canvas.place(of: matches[0].text), middle = try canvas.middle()
    #expect(abs(line.midY - middle) < line.height, "The passage stands at \(line.midY), the middle of the screen at \(middle)")
  }

  // With motion reduced, Write asked for right after the clock, while the canvas still stands at its end: it stays there, and the clock's
  // way is over. The ground is laid out before the clock's first step.
  @Test func aCutStopsTheClockBeforeItSetsOut() async throws {
    let (canvas, _) = try await echoes(over: Array(repeating: 10, count: 90), of: 40, then: 10)
    let scroll = try canvas.scroll(), ground = try #require(canvas.ground), stands = scroll.contentOffset.y
    defer { canvas.close(); canvas.app.journal.echoes.suspend() }

    scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: true)
    ground.canvas.setOut(for: .today, to: .bottom, glides: false)
    ground.setNeedsLayout()
    ground.layoutIfNeeded()
    try await canvas.rest()
    #expect(scroll.contentOffset.y == stands, "It stands \(stands - scroll.contentOffset.y) points above its end")
  }

  // Another device's page comes in, or one goes, as an echo leads somewhere: in the turn in which it is opened, and in the one
  // after the canvas has set out, by which a cut may be made. SwiftUI may lose the way then (iOS 18.6, 26.5, 27.0 and 27.2), and the
  // sheet would name a day the canvas doesn't stand on.
  @Test(arguments: ["an older page comes in", "a page far above goes", "the page above today's grows"], ["far away", "nearby"])
  func anEchoEndsAtItsPassageAsThePagesChange(_ change: String, _ place: String) async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 90), of: place == "nearby" ? 87 : 40, then: 10)
    let journal = canvas.app.journal, days = journal.earlierPages.map(\.day), stand = try #require(canvas.ground?.canvas)
    defer { canvas.close(); journal.echoes.suspend() }

    for (turn, moment) in ["as it is opened", "as the canvas sets out"].enumerated() {
      let scroll = try canvas.scroll(), stood = scroll.contentOffset.y
      // The canvas is asked to go there in the update after the echo is opened.
      func setsOut() async throws {
        func hasSetOut() -> Bool { stand.isOnItsWay || scroll.contentOffset.y != stood }
        let latest = ContinuousClock.now + .seconds(5)
        while !hasSetOut() && .now < latest { await withCheckedContinuation { next in DispatchQueue.main.async { next.resume() } } }
        try #require(hasSetOut(), "The canvas has set out")
      }
      journal.echoes.walk(from: journal.editorDay.text, to: matches[0])
      if turn == 1 { try await setsOut() }
      switch change {
      case "an older page comes in": try journal.runner.write(body: String(repeating: "An older page. ", count: 90), on: days[0].adding(days: -1 - turn))
      case "a page far above goes": #expect(try journal.runner.run(DeletePage(day: days[5 + turn])).refusal == nil)
      default: try journal.runner.write(body: String(repeating: "A longer page. ", count: 90 - 60 * turn), on: days[89])
      }
      journal.refresh()
      try await setsOut()
      await stand.endsItsWay()
      try await canvas.rest()

      let line = try canvas.place(of: matches[0].text), middle = try canvas.middle()
      #expect(abs(line.midY - middle) < line.height, "Changed \(moment), the passage stands at \(line.midY), the middle of the screen at \(middle)")
      journal.echoes.stand(on: journal.editorDay.text)
      await stand.endsItsWay()
      try await canvas.rest()
    }
  }

  @Test(.enabled(if: YearProbe.wrong.contains("ways=twenty")), arguments: ["the same turn", "a turn before", "a turn after the tap", "a turn after the asking"], ["nearby", "far away"])
  func twentyEchoesAsThePagesChange(_ moment: String, _ place: String) async throws {
    let (canvas, matches) = try await echoes(over: Array(repeating: 10, count: 90), of: place == "nearby" ? 87 : 40, then: 10)
    let journal = canvas.app.journal, days = journal.earlierPages.map(\.day), stand = try #require(canvas.ground?.canvas), scroll = try canvas.scroll()
    defer { canvas.close(); journal.echoes.suspend() }
    func turn() async { await withCheckedContinuation { left in DispatchQueue.main.async { left.resume() } } }

    for change in ["an older page comes in", "the page above today's grows"] {
      var off: [Int] = [], cuts = 0, never = 0, unasked = 0
      for number in 0..<20 {
        func changes() throws {
          if change == "an older page comes in" { try journal.runner.write(body: String(repeating: "An older page. ", count: 90), on: days[0].adding(days: -1 - number)) } else {
            try journal.runner.write(body: String(repeating: "A longer page. ", count: number % 2 == 0 ? 30 : 4), on: days[89])
          }
          journal.refresh()
        }
        if !stand.near.days.contains(try #require(LocalDay(matches[0].day))) { cuts += 1 }
        if moment == "a turn before" { try changes(); await turn() }
        let from = scroll.contentSize.height - scroll.contentOffset.y
        // The canvas is asked to go there in the update after the echo is opened, and a cut is over in that same update.
        func asked() async {
          let latest = ContinuousClock.now + .seconds(5)
          while !stand.isOnItsWay && abs(scroll.contentSize.height - scroll.contentOffset.y - from) < 1 && .now < latest { await turn() }
          if !(.now < latest) { unasked += 1 }
        }
        journal.echoes.walk(from: journal.editorDay.text, to: matches[0])
        switch moment {
        case "the same turn": try changes()
        case "a turn after the tap": await turn(); try changes()
        case "a turn after the asking": await asked(); try changes()
        default: break
        }
        await asked()
        await stand.endsItsWay()
        try await canvas.rest()
        let middle = try canvas.middle(), line = try? canvas.place(of: matches[0].text)
        if let line { if abs(line.midY - middle) >= line.height { off.append(Int(line.midY - middle)) } } else { off.append(9_999) }
        if abs(scroll.contentSize.height - scroll.contentOffset.y - from) < 1 { never += 1 }

        journal.echoes.stand(on: journal.editorDay.text)
        await stand.endsItsWay()
        try await canvas.rest()
      }
      print("LINES loses \(place), \(change), \(moment): \(off.count) of 20 off, \(never) never left, \(cuts) were cuts, \(unasked) not seen asked \(off)")
    }
  }

  @Test(.enabled(if: YearProbe.wrong.contains("ways=late"))) func theHeightsComeInAfterAFarCut() async throws {
    let line = "Then it rained for an hour."
    let (app, _) = try journal((0..<40).map { String(repeating: line + " ", count: 5) + "The passage of page \($0)." + String(repeating: " " + line, count: 5) })
    let measured = WordsMeasured(heldBack: true), heights = PageHeights { measured.height(of: $0, in: $1) }
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    app.journal.pageHeights = heights
    let canvas = try Canvas(app)
    defer { measured.letIn(); canvas.close(); app.journal.echoes.suspend() }
    for _ in 0..<4 { try await canvas.settle() }
    let (match, today) = try await echo(of: "The passage of page 10.", in: app), scroll = try canvas.scroll()
    let from = scroll.contentOffset.y
    #expect(app.journal.echoes.walk(from: today, to: match))
    try await canvas.rest()
    let cut = scroll.contentOffset.y, stood = try canvas.place(of: match.text).midY
    measured.letIn()
    try await until("The heights come in") { heights.landed.count > 0 }
    try await canvas.rest()
    print("LINES late: the cut took \(Int(cut - from)), the heights moved the canvas \(Int(scroll.contentOffset.y - cut)) more, the passage stood at \(Int(stood)) and stands at \(Int(try canvas.place(of: match.text).midY))")
  }

  // What another device wrote on an older day comes in above the page being read, which stays where the reader has it: today's at
  // the foot of the canvas, and an earlier one that fills the top of the screen, whether the new page is far above or the next one up.
  // It stays as one far above goes too.
  @Test func anOlderPageThatComesInLeavesTheReaderInPlace() async throws {
    let (app, _) = try journal((1...60).map { $0 == 30 ? "" : String(repeating: "Earlier page \($0). ", count: 1 + $0 % 40) })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    #expect(try canvas.ground?.scroll === canvas.scroll(), "The canvas finds the scroll view it holds the reader in")
    let first = try #require(app.journal.earlierPages.first?.day), next = first.adding(days: 29)
    let older = String(repeating: "An older page. ", count: 30)

    let today = try #require(canvas.pages.last), foot = canvas.top(of: today)
    try app.journal.runner.write(body: older, on: first.adding(days: -1)); app.journal.refresh()
    try await canvas.rest()
    #expect(abs(canvas.top(of: today) - foot) < 1, "Today's page moved from \(foot) to \(canvas.top(of: today))")

    try await canvas.drag { canvas.earlier.first { $0.text.hasPrefix("Earlier page 31.") }.map { canvas.top(of: $0) + 50 } ?? -400 }
    let read = try #require(canvas.earlier.first { $0.text.hasPrefix("Earlier page 31.") }), stood = canvas.top(of: read), mounted = canvas.pages
    for (day, place) in [(first.adding(days: -2), "far above"), (next, "just above")] {
      try app.journal.runner.write(body: older, on: day); app.journal.refresh()
      try await canvas.rest()
      #expect(abs(canvas.top(of: read) - stood) < 1, "For a page \(place) the page being read moved from \(stood) to \(canvas.top(of: read))")
      #expect(day == next || mounted.allSatisfy { $0.window != nil }, "A page far above mounts none of these anew")
    }
    #expect(app.journal.earlierPages.count == 62)

    #expect(try app.journal.runner.run(DeletePage(day: first)).refusal == nil); app.journal.refresh()
    try await canvas.rest()
    #expect(app.journal.earlierPages.count == 61 && abs(canvas.top(of: read) - stood) < 1, "The page being read stands at \(canvas.top(of: read)), not at \(stood)")
  }

  // The pages are lists, far taller than their length tells, and their words are still being measured as the room opens at its end. The
  // reader stays there, or where the canvas is taken meanwhile, and nothing moves as the heights come in: the page being read stands in
  // its place, and is the very one that stood there.
  @Test(arguments: ["the end", "a page far above"]) func heightsThatComeInLeaveTheReaderInPlace(_ place: String) async throws {
    let (app, _) = try journal((1...100).map { "Earlier page \($0)." + String(repeating: "\nMilk", count: $0 * 7 % 12) })
    let measured = WordsMeasured(heldBack: true), heights = PageHeights { measured.height(of: $0, in: $1) }
    app.account = "account-a"
    if !YearProbe.wrong.contains("hold=old") { app.journal.type("The evening came slowly on the way home.") }
    app.journal.pageHeights = heights
    let canvas = try Canvas(app)
    defer { measured.letIn(); canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let opened = try canvas.fromTheEnd()
    #expect(abs(opened) < 1, "The room opens \(opened) points above its end")

    let scroll = try canvas.scroll()
    if place != "the end" {
      try await canvas.roll(by: -(scroll.contentOffset.y * 0.6).rounded())
      for _ in 0..<2 { try await canvas.settle() }
    }
    let read = try #require(canvas.pages.last { canvas.top(of: $0) < 600 }), stood = canvas.top(of: read)
    #expect(heights.landed.count == 0, "The words are still being measured")
    print("TRACE the heights are let in")
    let seen = Seen(canvas); seen.looks(); defer { seen.isOver = true }

    measured.letIn()
    try await until("The heights come in") { heights.landed.count > 0 }
    try await canvas.rest()
    #expect(read.window != nil, "The page being read was taken down")
    #expect(abs(canvas.top(of: read) - stood) < 1, "The page being read moved from \(stood) to \(canvas.top(of: read))")
  }

  // SwiftUI asks for the places far more often than they change, so the stack holds them as it last reckoned them. Whatever they hang on
  // changes, they are at once those of a room opened anew: a page that comes near before the others are measured, the heights that come
  // in, a page that grows, one that goes, larger text, another width, and the width before it again.
  @Test func thePlacesAreThoseOfThePagesAsTheyAreNow() async throws {
    let (app, _) = try journal((1...60).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: $0 * 7 % 24) })
    let journal = app.journal, days = journal.earlierPages.map(\.day), measured = WordsMeasured(heldBack: true)
    app.account = "account-a"
    journal.type("The evening came slowly on the way home.")
    journal.pageHeights = PageHeights { measured.height(of: $0, in: $1) }
    let canvas = try Canvas(app)
    defer { measured.letIn(); canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    var stood = canvas.places

    func changed(_ what: Comment, of size: CGSize = CGSize(width: 390, height: 844), at typeSize: DynamicTypeSize = .large) async throws {
      for _ in 0..<4 { try await canvas.settle() }
      let anew = try Canvas(app, of: size, at: typeSize)
      defer { anew.close() }
      for _ in 0..<4 { try await anew.settle() }
      #expect(canvas.places == anew.places, what)
      #expect(canvas.places != stood, what)
      stood = canvas.places
    }

    let scroll = try canvas.scroll()
    try await canvas.roll(by: -(scroll.contentOffset.y * 0.5).rounded())
    try await changed("Pages come near")
    #expect(journal.pageHeights.landed.count == 0, "The words are still being measured")
    measured.letIn()
    try await until("The heights come in") { journal.pageHeights.landed.count > 0 }
    try await changed("Heights come in")

    try journal.runner.write(body: String(repeating: "A longer page. ", count: 90), on: days[59]); journal.refresh()
    try await changed("A page grows")
    #expect(try journal.runner.run(DeletePage(day: days[5])).refusal == nil); journal.refresh()
    try await changed("A page goes")

    canvas.turnText(.xxxLarge)
    try await changed("The text grows", at: .xxxLarge)
    for size in [CGSize(width: 320, height: 844), CGSize(width: 390, height: 844)] {
      canvas.window.frame.size = size
      try await changed("The room is \(size.width) points wide", of: size, at: .xxxLarge)
    }
  }

  // A phone that opens has two widths, closed and open. The page being read stays in its place as the phone is opened and as it is closed
  // again, in the last third of the pages too, where the canvas opened is shorter than where it stood, and the system takes one that a
  // finger has scrolled elsewhere before its pages are placed. Closing measures nothing: the heights at that width are still known. The
  // limit is a page so far under the glass that, shorter as it is once the phone is open, it ends there: the page below it is the one
  // being read from then on, and closed again the first has grown upwards.
  @Test func aPhoneThatOpensAndClosesKeepsTheReadersPlace() async throws {
    let (app, _) = try journal((1...100).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: $0 * 7 % 24) })
    let closed = CGSize(width: 466, height: 678), open = CGSize(width: 951, height: 669), measured = WordsMeasured()
    app.journal.pageHeights = PageHeights { measured.height(of: $0, in: $1) }
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    let canvas = try Canvas(app, of: closed)
    defer { canvas.close() }
    func resize(to size: CGSize) async throws {
      canvas.window.frame.size = size
      for _ in 0..<4 { try await canvas.settle() }
    }
    try await resize(to: closed)
    _ = measured.take()

    try await resize(to: open)
    #expect(Set(measured.take()).count == 100)
    try await resize(to: closed)

    let scroll = try canvas.scroll(), glass = scroll.adjustedContentInset.top
    func opensAndCloses(at part: CGFloat, cut: CGFloat) async throws {
      try await canvas.roll(by: (scroll.contentSize.height * part - scroll.contentOffset.y).rounded())
      for _ in 0..<2 { try await canvas.settle() }
      let read = try #require(canvas.pages.first { canvas.top(of: $0) > glass && $0.bounds.height > 200 })
      try await canvas.roll(by: (canvas.top(of: read) - glass + read.bounds.height * cut).rounded())
      for _ in 0..<2 { try await canvas.settle() }
      let stood = canvas.top(of: read)

      for (state, size) in [("Opened", open), ("Closed", closed)] {
        try await resize(to: size)
        #expect(read.window != nil && abs(canvas.top(of: read) - stood) < 1, "\(state) at \(part), cut at \(cut), the page stands at \(canvas.top(of: read)), not at \(stood)")
      }
    }
    for part in [0.2, 0.5, 0.8] {
      for cut in [0, 0.3] { try await opensAndCloses(at: part, cut: cut) }
    }
    #expect(measured.take() == [])

    canvas.turnText(.xxxLarge)
    for size in [open, closed] { try await resize(to: size) }
    try await opensAndCloses(at: 0.8, cut: 0.1)
  }

  // Smaller text makes the canvas shorter than where it stands, in the last third of the pages, and the system takes it to its end. The
  // page being read stays in its place all the same.
  @Test func smallerTextLeavesTheReaderInPlace() async throws {
    let (app, _) = try journal((1...100).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: $0 * 7 % 24) })
    let canvas = try Canvas(app, at: .xxxLarge)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }

    let scroll = try canvas.scroll()
    try await canvas.roll(by: -(scroll.contentOffset.y * 0.2).rounded())
    for _ in 0..<2 { try await canvas.settle() }
    let stands = scroll.contentOffset.y, top = scroll.adjustedContentInset.top
    let read = try #require(canvas.pages.first { canvas.top(of: $0) + $0.bounds.height > top }), stood = canvas.top(of: read)

    canvas.turnText(.small)
    for _ in 0..<4 { try await canvas.settle() }
    #expect(scroll.contentSize.height < stands, "The canvas is \(scroll.contentSize.height) points tall and stood at \(stands)")
    #expect(read.window != nil && abs(canvas.top(of: read) - stood) < 1, "The page stands at \(canvas.top(of: read)), not at \(stood)")
  }

  // The page below the one being read goes, or smaller text shortens them all, until they fill less than a screen from its top on. The canvas
  // then stands at its end, and not beyond it over nothing, where the page would have kept its place.
  @Test(arguments: ["The page below goes", "The text is smaller"]) func aCanvasTooShortForTheReaderStandsAtItsEnd(_ change: String) async throws {
    let (app, _) = try journal((1...40).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: 8) })
    let canvas = try Canvas(app, at: .xxxLarge)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }

    let scroll = try canvas.scroll(), read = try #require(canvas.earlier.dropLast().last)
    try await canvas.roll(by: canvas.top(of: read) - scroll.adjustedContentInset.top)
    for _ in 0..<2 { try await canvas.settle() }
    try #require(try canvas.fromTheEnd() > 1 && abs(canvas.top(of: read) - scroll.adjustedContentInset.top) < 1, "The page stands at the top")
    let stood = scroll.contentOffset.y

    if change == "The text is smaller" {
      canvas.turnText(.small)
    } else {
      #expect(try app.journal.runner.run(DeletePage(day: try #require(app.journal.earlierPages.last).day)).refusal == nil)
      app.journal.refresh()
    }
    for _ in 0..<4 { try await canvas.settle() }
    let left = try canvas.fromTheEnd()
    #expect(scroll.contentOffset.y < stood && abs(left) < 1, "\(change), and the canvas stands \(-left) points beyond its end")
  }

  // Words selected on a page keep it: the canvas goes to its end, far from the page, and the heights come in meanwhile. The words are
  // still selected as the canvas comes back.
  @Test func selectedWordsKeepTheirPage() async throws {
    let (app, _) = try journal((1...100).map { "Earlier page \($0)." + String(repeating: "\nMilk", count: $0 * 7 % 12) })
    let measured = WordsMeasured(heldBack: true), heights = PageHeights { measured.height(of: $0, in: $1) }
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    app.journal.pageHeights = heights
    let canvas = try Canvas(app)
    defer { measured.letIn(); canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }

    let scroll = try canvas.scroll()
    try await canvas.roll(by: -(scroll.contentOffset.y * 0.6).rounded())
    for _ in 0..<2 { try await canvas.settle() }
    let page = try #require(canvas.pages.last { canvas.top(of: $0) < 600 }), words = NSRange(location: 0, length: 7)
    page.selectedRange = words

    try await canvas.roll(by: try canvas.fromTheEnd())
    measured.letIn()
    try await until("The heights come in") { heights.landed.count > 0 }
    try await canvas.rest()
    #expect(page.window != nil && canvas.top(of: page) < -844, "The page was taken down, or stands \(canvas.top(of: page)) points from the top")

    try await canvas.roll(by: canvas.top(of: page) - 300)
    try await canvas.rest()
    #expect(page.window != nil && page.selectedRange == words && abs(canvas.top(of: page) - 300) < 1, "\(page.selectedRange) at \(canvas.top(of: page))")
  }

  // What each commit gives the screen: the pages that show, whether each is the view it was, and how many of its layers hold words.
  @MainActor final class Seen {
    let canvas: Canvas
    var isOver = false, last = "", commits = 0
    init(_ canvas: Canvas) { self.canvas = canvas }

    func looks() {
      afterThisCommit { [weak self] in
        guard let self, !self.isOver else { return }
        self.commits += 1
        let shows = self.canvas.pages.filter { $0.convert($0.bounds, to: self.canvas.window).intersects(self.canvas.window.bounds) }.map { page in
          "\(page.text.prefix(16).replacing("\n", with: " ")) at \(Int(self.canvas.top(of: page))), \(YearProbe.layers(in: page.layer).filter { $0.contents != nil }.count) drawn, \(UInt(bitPattern: ObjectIdentifier(page).hashValue) % 0xffff)"
        }.joined(separator: "; ")
        if shows != self.last { print("TRACE commit", self.commits, "shows", shows); self.last = shows }
        DispatchQueue.main.async { self.looks() }
      }
    }
  }

  // A phone that opens and closes, and text made smaller and larger again, at three places of the canvas with the page at the screen's edge cut
  // at five depths: how far that page is moved by the change, and how far from where it stood it is once all is as before.
  @Test(.enabled(if: YearProbe.wrong.contains("ways=duo")), arguments: ["1.0", "ours", "ours, both"], ["opens", "smaller text", "the page under the glass grows"])
  func thePlaceAsTheWidthOrTheTextChanges(_ room: String, _ change: String) async throws {
    let (app, _) = try journal((1...100).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: $0 * 7 % 24) })
    let closed = CGSize(width: 466, height: 678), open = CGSize(width: 951, height: 669)
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    YearProbe.readsFromTheScreensEdge = room == "ours, both"
    defer { YearProbe.readsFromTheScreensEdge = false }
    YearProbe.hostsBefore = room == "1.0"
    let canvas = try Canvas(app, of: closed, at: .xxxLarge)
    defer { canvas.close(); YearProbe.hostsBefore = false }
    for _ in 0..<4 { try await canvas.settle() }
    let scroll = try #require(canvas.descendants(canvas.host.view).compactMap { $0 as? UIScrollView }.filter { !($0 is UITextView) }.max { $0.contentSize.height < $1.contentSize.height })
    func pages() -> [UITextView] {
      canvas.descendants(scroll).compactMap { $0 as? UITextView }.filter { ($0.accessibilityIdentifier ?? "").hasPrefix("journal-body") }.sorted { canvas.top(of: $0) < canvas.top(of: $1) }
    }
    func rolls(to offset: CGFloat) async throws {
      scroll.delegate?.scrollViewWillBeginDragging?(scroll)
      scroll.contentOffset.y = offset.rounded()
      scroll.delegate?.scrollViewDidEndDragging?(scroll, willDecelerate: false)
      for _ in 0..<2 { try await canvas.settle() }
    }
    func changes(_ on: Bool) async throws {
      if change == "opens" { canvas.window.frame.size = on ? open : closed } else { canvas.turnText(on ? .small : .xxxLarge) }
      for _ in 0..<3 { try await canvas.settle() }
    }

    var lines: [String] = []
    for place in [2, 5, 8] {
      for cut in [0.1, 0.3, 0.5, 0.7, 0.9] {
        try await rolls(to: scroll.contentSize.height * CGFloat(place) / 10)
        guard let page = pages().first(where: { canvas.top(of: $0) > 0 && $0.bounds.height > 200 }) else { lines.append("\(place)/\(cut) no page"); continue }
        let name = page.accessibilityIdentifier
        // Its foot alone stands under the glass, and it grows there: how far the page below it is moved.
        if change == "the page under the glass grows" {
          let body = page.text ?? "", day = try #require(LocalDay(String((name ?? "").dropFirst("journal-body-".count))))
          try await rolls(to: scroll.contentOffset.y + canvas.top(of: page) + page.bounds.height - scroll.adjustedContentInset.top * cut)
          guard let below = pages().first(where: { canvas.top(of: $0) > scroll.adjustedContentInset.top })?.accessibilityIdentifier else { lines.append("\(place)/\(cut) none below"); continue }
          func top() -> CGFloat? { pages().first { $0.accessibilityIdentifier == below }.map { canvas.top(of: $0) } }
          guard let stood = top() else { continue }
          func moved() -> String { top().map { String(Int(($0 - stood).rounded())) } ?? "gone" }
          try app.journal.runner.write(body: body + String(repeating: " Words from another phone.", count: 20), on: day); app.journal.refresh()
          for _ in 0..<2 { try await canvas.settle() }
          let grown = moved()
          try app.journal.runner.write(body: body, on: day); app.journal.refresh()
          for _ in 0..<2 { try await canvas.settle() }
          lines.append("\(place)/\(cut) \(grown) \(moved())")
          continue
        }
        try await rolls(to: scroll.contentOffset.y + canvas.top(of: page) + page.bounds.height * cut)
        func top() -> CGFloat? { pages().first { $0.accessibilityIdentifier == name }.map { canvas.top(of: $0) } }
        guard let stood = top() else { lines.append("\(place)/\(cut) page gone"); continue }
        try await changes(true); let changed = top()
        try await changes(false); let back = top()
        func moved(_ now: CGFloat?) -> String { now.map { String(Int(($0 - stood).rounded())) } ?? "gone" }
        lines.append("\(place)/\(cut) \(moved(changed)) \(moved(back))")
      }
    }
    print("DUO \(room), \(change), place/cut, moved, back: \(lines.joined(separator: "; "))")
  }

  // What makes the phone that opens lose its page without the condition in `hold`: the reader's finger, the text's size from the start, how
  // often it was opened before.
  @Test(.enabled(if: YearProbe.wrong.contains("ways=opens")), arguments: ["a finger", "none"], ["from the start", "turned"])
  func thePhoneThatOpensInLargerText(_ finger: String, _ size: String) async throws {
    let (app, _) = try journal((1...100).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: $0 * 7 % 24) })
    let closed = CGSize(width: 466, height: 678), open = CGSize(width: 951, height: 669)
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    let canvas = try Canvas(app, of: closed, at: size == "turned" ? .large : .xxxLarge)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    if size == "turned" { canvas.turnText(.xxxLarge); for _ in 0..<4 { try await canvas.settle() } }
    let scroll = try canvas.scroll(), glass = scroll.adjustedContentInset.top
    func rolls(_ offset: CGFloat) async throws {
      if finger == "a finger" { scroll.delegate?.scrollViewWillBeginDragging?(scroll) }
      scroll.contentOffset.y = offset.rounded()
      if finger == "a finger" { scroll.delegate?.scrollViewDidEndDragging?(scroll, willDecelerate: false) }
      for _ in 0..<2 { try await canvas.settle() }
    }
    var said: [String] = []
    for (part, cut) in [(0.8, 0.0), (0.8, 0.1), (0.8, 0.1), (0.2, 0.1), (0.7, 0.1), (0.8, 0.1), (0.9, 0.1), (0.8, 0.5)] as [(CGFloat, CGFloat)] {
      try await rolls(scroll.contentSize.height * part)
      let read = try #require(canvas.pages.first { canvas.top(of: $0) > glass && $0.bounds.height > 200 })
      try await rolls(scroll.contentOffset.y + canvas.top(of: read) - glass + read.bounds.height * cut)
      let stood = canvas.top(of: read), from = scroll.contentOffset.y
      canvas.window.frame.size = open
      for _ in 0..<4 { try await canvas.settle() }
      let opened = read.window == nil ? "gone" : "\(Int(canvas.top(of: read) - stood))", at = scroll.contentOffset.y, high = scroll.contentSize.height
      canvas.window.frame.size = closed
      for _ in 0..<4 { try await canvas.settle() }
      said.append("\(part)/\(cut) \(opened) from \(Int(from)) to \(Int(at)) of \(Int(high)), back \(read.window == nil ? "gone" : "\(Int(canvas.top(of: read) - stood))")")
    }
    print("DUO \(finger), \(size): \(said.joined(separator: "; "))")
  }

  // Home by Write from the page above today's, in 1.0's room and in the new one: when each step came and how far it went.
  @Test(.enabled(if: YearProbe.wrong.contains("ways=first")), arguments: YearProbe.wrong.contains("room=before") ? [true, false] : [false, true])
  func theFirstWayHomeByWrite(_ before: Bool) async throws {
    let (app, _) = try journal((1...40).map { "Earlier page \($0)." + String(repeating: " Then it rained for an hour.", count: 10) })
    app.account = "account-a"
    app.journal.type("The evening came slowly on the way home.")
    YearProbe.hostsBefore = before
    let canvas = try Canvas(app); YearProbe.hostsBefore = false
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let scroll = try #require(canvas.descendants(canvas.host.view).compactMap { $0 as? UIScrollView }.filter { !($0 is UITextView) }.max { $0.contentSize.height < $1.contentSize.height })
    let end = scroll.contentOffset.y
    scroll.delegate?.scrollViewWillBeginDragging?(scroll)
    for _ in 0..<7 { scroll.contentOffset.y -= 100; try await Task.sleep(for: .milliseconds(20)) }
    scroll.delegate?.scrollViewDidEndDragging?(scroll, willDecelerate: false)
    try await canvas.settle()

    let stood = scroll.contentOffset.y, pressed = CACurrentMediaTime()
    try #require(canvas.controls(below: canvas.window.bounds.height - scroll.adjustedContentInset.bottom).first as? UIControl).performPrimaryAction()
    var last = (at: pressed, y: stood), steps: [String] = []
    await Ticks.run {
      let at = CACurrentMediaTime(), y = scroll.contentOffset.y
      if y != last.y || at - last.at > 0.04 { steps.append("\(Int((at - pressed) * 1000)): \(Int(y - last.y))") }
      last = (at, y)
      return at - pressed < 1.5
    }
    print("HOME \(before ? "1.0" : "ours"), from \(Int(stood)) of \(Int(end)), ms: points \(steps.prefix(30).joined(separator: ", "))")
  }

  // The canvas comes to its end in the very turn in which a page above goes, and then in which one comes in: it stays at its end.
  @Test func aReaderWhoComesToTheEndAsThePagesChangeStaysAtIt() async throws {
    let (app, _) = try journal((1...60).map { String(repeating: "Earlier page \($0). ", count: 1 + $0 % 40) })
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let first = try #require(app.journal.earlierPages.first?.day)

    for change in ["goes", "comes in"] {
      try await canvas.roll(by: -900)
      try await canvas.rest()
      try await canvas.roll(by: try canvas.fromTheEnd())
      if change == "goes" {
        #expect(try app.journal.runner.run(DeletePage(day: first.adding(days: 20))).refusal == nil)
      } else {
        try app.journal.runner.write(body: "Written on another phone.", on: first.adding(days: -1))
      }
      app.journal.refresh()
      try await canvas.rest()
      let left = try canvas.fromTheEnd()
      #expect(abs(left) < 1, "A page \(change), and the canvas stands \(left) points above its end")
    }
  }

  // The only earlier page goes and comes back over somebody who reads the middle of a long page of today's, which stays.
  @Test func theOnlyEarlierPageGoesAndLeavesTheReaderInPlace() async throws {
    let (app, _) = try journal([String(repeating: "The day before. ", count: 60)])
    app.journal.type(String(repeating: "Today it rained for an hour. ", count: 300))
    let canvas = try Canvas(app)
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    let day = try #require(app.journal.earlierPages.first?.day), today = try #require(canvas.pages.last)
    let scroll = try canvas.scroll(), place = scroll.contentOffset.y - 1_200
    try await canvas.drag { max(place - scroll.contentOffset.y, -300) }
    let stood = canvas.top(of: today)

    #expect(try app.journal.runner.run(DeletePage(day: day)).refusal == nil); app.journal.refresh()
    try await canvas.rest()
    #expect(app.journal.earlierPages.isEmpty && abs(canvas.top(of: today) - stood) < 1, "Today's page moved from \(stood) to \(canvas.top(of: today)) as the page went")

    try app.journal.runner.write(body: "Written on another phone.", on: day.adding(days: -1)); app.journal.refresh()
    try await canvas.rest()
    #expect(app.journal.earlierPages.count == 1 && abs(canvas.top(of: today) - stood) < 1, "Today's page moved from \(stood) to \(canvas.top(of: today)) as a page came")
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

  // A finger put on Talk and held until its take listens. The key under it is the same one all along: one drawn anew as the Talk
  // line comes into the bar lets the finger go, and the take runs on by itself.
  func holdTalk(in room: JournalModelTalkTests.Room, on canvas: Canvas) async throws -> PlayedLiveSocket {
    room.model.touchTalk()
    try await TalkDriverTests.waitUntil { room.rig.service.upgrades.waiters(for: JournalModelTalkTests.first) == 1 }
    let socket = room.rig.service.open(JournalModelTalkTests.first)
    socket.say(try Contract.started(JournalModelTalkTests.first))
    let held = await TalkDriverTests.held { room.driver.phase == .listening && room.driver.pressed == .hold }
    try #require(held, "The finger stays on Talk: a \(room.driver.pressed) \(String(describing: room.driver.phase)), finger \(room.model.finger != nil)")
    for _ in 0..<4 { try await canvas.settle() }
    #expect(room.model.finger != nil && !room.model.stopShown)
    return socket
  }

  // The lift of a hold is told to the service, and the microphone is closed: nobody is heard on once the finger is gone.
  @Test func aHoldOnTalkEndsWithItsLift() async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let canvas = try Canvas(try #require(room.app))
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }

    let socket = try await holdTalk(in: room, on: canvas)
    #expect(room.driver.microphoneOpen)

    room.model.liftTalkFinger()
    try await TalkDriverTests.waitUntil("The service hears the end") { socket.sent.contains(.text(#"{"type":"end"}"#)) }
    #expect(room.driver.phase == .ending && !room.driver.microphoneOpen && !room.model.stopShown)
  }

  // A hold that rises to the lock runs on after the lift, Stop in Talk's place, as the lock it is and not as a tap.
  @Test func aHoldOnTalkThatRisesLocks() async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let canvas = try Canvas(try #require(room.app))
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }

    _ = try await holdTalk(in: room, on: canvas)
    room.model.moveTalkFinger(rising: TalkFinger.lockTravel)
    for _ in 0..<4 { try await canvas.settle() }
    room.model.liftTalkFinger()
    #expect(room.driver.pressed == .lock && room.driver.phase == .listening && room.driver.microphoneOpen && room.model.stopShown)
  }

  // A take ends the writing, and Write comes back to the bar under a finger that still holds Talk.
  @Test func aHoldOnTalkWhileSomebodyWritesStaysAHold() async throws {
    let room = try JournalModelTalkTests().room(inApp: true)
    let canvas = try Canvas(try #require(room.app))
    defer { canvas.close() }
    for _ in 0..<4 { try await canvas.settle() }
    _ = try await canvas.write { [:] }
    #expect(canvas.pages.last?.isFirstResponder == true)

    _ = try await holdTalk(in: room, on: canvas)
    #expect(canvas.pages.last?.isFirstResponder == false)

    room.model.liftTalkFinger()
    #expect(room.driver.phase == .ending)
  }
}

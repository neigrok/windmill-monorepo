import SwiftUI
import UIKit
import Testing
import DomainKit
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

    nonisolated(unsafe) var pictures: [[CALayer: Look]] = []
    let beginning = NotificationCenter.default.addObserver(forName: UITextView.textDidBeginEditingNotification, object: nil, queue: nil) { _ in
      MainActor.assumeIsolated { pictures.append(canvas.drawn) }
    }
    defer { NotificationCenter.default.removeObserver(beginning) }
    app.journal.editing = true
    for _ in 0..<300 where pictures.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
    try #require(!pictures.isEmpty)
    for _ in 0..<120 {
      try await Task.sleep(for: .milliseconds(4))
      pictures.append(canvas.drawn)
    }

    for _ in 0..<4 { try await canvas.settle() }
    let settled = canvas.drawn, going = before.filter { settled[$0.key] == nil }
    #expect(!going.isEmpty, "The menu, the note, the caret and the prompt stood on the screen")
    let partWay = pictures.filter { picture in going.contains { layer, look in (picture[layer] ?? look) != look } }
    #expect(partWay.isEmpty, "\(partWay.count) of \(pictures.count) pictures show one of them part-way")
    #expect(try canvas.scroll().contentSize.height == height)
  }
}

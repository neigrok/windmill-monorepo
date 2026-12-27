import SwiftUI
import UIKit
import Synchronization

nonisolated struct PageRoom: Equatable, Sendable {
  static let margin: CGFloat = 24, rowSpacing: CGFloat = 10
  let row: DateRow; let words: Words
  var day: LocalDay { row.day }
  struct DateRow: Equatable, Sendable { let day: LocalDay; func height(in width: CGFloat) -> CGFloat { 22 } }
  struct Words: Equatable, Sendable { let text: String; let tall: CGFloat; func height(in width: CGFloat) -> CGFloat { tall } }
}
nonisolated enum JournalRoom { struct Day: Sendable { let day: LocalDay; let document: Document }; struct Document: Sendable { let body: String } }

// What happened between two commits, in its order.
@MainActor enum Trace {
  static var steps: [(String, Double)] = []
  static func say(_ step: String) { if steps.last?.0 != step { steps.append((step, CACurrentMediaTime())) } }
}

struct Page: Identifiable, Equatable { let id: Int; var height: CGFloat; var day: LocalDay { LocalDay(n: id) } }

@MainActor @Observable final class Journal {
  var pages: [Page]
  var foot: CGFloat = 400
  var band = false
  @ObservationIgnored let heights = PageHeights()
  init(_ count: Int) { pages = (1...count).map { Page(id: $0 * 10, height: 60 + CGFloat($0 * 37 % 200)) } }
}

final class Words: UITextView {}

struct Mark: UIViewRepresentable {
  let id: Int
  static var made = 0
  func makeUIView(context: Context) -> Words {
    Self.made += 1; Trace.say("made")
    let view = Words(); view.isScrollEnabled = false; view.isEditable = false; view.tag = id
    view.text = "Page \(id). " + String(repeating: "Then it rained for an hour. ", count: abs(id) % 12); view.backgroundColor = .clear
    return view
  }
  func updateUIView(_ view: Words, context: Context) {}
  func sizeThatFits(_ proposal: ProposedViewSize, uiView: Words, context: Context) -> CGSize? { proposal.replacingUnspecifiedDimensions() }
}

final class BlankView: UIView {}
struct Blank: UIViewRepresentable { func makeUIView(context: Context) -> BlankView { BlankView() }; func updateUIView(_ view: BlankView, context: Context) {} }

// The app's own way: every page in its place, the words of those near the screen mounted.
struct Pages: View {
  let journal: Journal
  let canvas: CanvasStand
  var body: some View {
    if !journal.pages.isEmpty { stack.onDisappear { canvas.places.tell([]) } }
  }
  var stack: some View {
    PageStack(rooms: journal.pages.map { PageRoom(row: .init(day: $0.day), words: .init(text: "\($0.id)", tall: $0.height)) }, heights: journal.heights, places: canvas.places) {
      ForEach(journal.pages) { page in
        Row(page: page, nearness: canvas.nearness(of: page.day)).id(page.id)
      }
    }
  }
}

struct Row: View {
  let page: Page
  let nearness: PageNearness
  var body: some View {
    if nearness.isNear {
      VStack(alignment: .leading, spacing: 10) {
        HStack { Text("\(page.id)").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle()).padding(.vertical, -11) }.frame(minHeight: 22)
        Mark(id: page.id).frame(height: page.height)
      }.padding(.horizontal, 24)
    } else {
      Blank()
    }
  }
}

struct Canvas: View {
  let journal: Journal
  @State var canvas = CanvasStand()
  let stage: Stage
  var body: some View {
    ScrollViewReader { proxy in
    ScrollView {
      VStack(alignment: .leading, spacing: 40) {
        Pages(journal: journal, canvas: canvas)
        Mark(id: 9999).frame(height: journal.foot).id("today")
      }.padding(.top, 50).background { CanvasGround(canvas: canvas) }
    }
    .onScrollGeometryChange(for: CGRect.self) { $0.visibleRect } action: { stage.asked += 1; stage.told = $1.minY; Trace.say("told"); canvas.scrolled(to: $1) }
    .defaultScrollAnchor(.bottom)
    .defaultScrollAnchor(.bottom, for: .alignment)
    .defaultScrollAnchor(nil, for: .sizeChanges)
    .safeAreaInset(edge: .bottom, spacing: 0) { Color.gray.frame(height: journal.band ? 340 : 60) }
    .onAppear { stage.canvas = canvas; stage.proxy = proxy }
    }
  }
}

// Runs once the transaction under way is committed: the very state the screen is given. Private, so only here.
@MainActor func afterThisCommit(_ look: @escaping () -> Void) -> Bool {
  let add = NSSelectorFromString("addCommitHandler:forPhase:")
  guard let method = class_getClassMethod(CATransaction.self, add) else { return false }
  typealias Add = @convention(c) (AnyClass, Selector, @escaping @convention(block) () -> Void, Int32) -> Void
  unsafeBitCast(method_getImplementation(method), to: Add.self)(CATransaction.self, add, { look() }, 2)
  return true
}

@MainActor final class Stage {
  let window: UIWindow
  let journal: Journal
  var host: UIViewController!
  var canvas: CanvasStand?
  var asked = 0
  // Where the modifier last said the canvas stands, how far that is from the scroll view's own word when both rest, and the commits in
  // which the two differed: the calls that didn't come.
  var told: CGFloat = 0, apart: CGFloat = 0, behind = 0
  var proxy: ScrollViewProxy?
  // Every state the window was committed in: where the page asked for stood, and how much of the screen's pages lacked their words.
  var watched: Int?
  var film: [(y: CGFloat?, bare: Int, at: Double)] = []
  var observer: CFRunLoopObserver?
  // Each commit that carries the canvas somewhere else, and whether pages on the screen were bare in it.
  var moves: NSKeyValueObservation?
  var carries = false
  var sent: [Bool] = []
  // The topmost page on the screen in each of them, where it stood, and how far the canvas was rolled by then.
  var stands: [(id: Int, y: CGFloat, rolled: CGFloat)] = []
  var rolled: CGFloat = 0
  func follow() {
    moves = scroll.observe(\.contentOffset) { scroll, _ in
      MainActor.assumeIsolated {
        Trace.say("moved")
        guard !self.carries else { return }
        self.carries = afterThisCommit { self.carries = false; self.sent.append(self.bare > 0); if abs(self.told - scroll.contentOffset.y - self.apart) > 1 { self.behind += 1 }
          let words = self.all(self.host.view).compactMap { $0 as? Words }.map { ($0.tag, $0.convert($0.bounds, to: self.window)) }.filter { $0.1.maxY > 100 && $0.1.minY < 784 }
          if let top = words.min(by: { $0.1.minY < $1.1.minY }) { self.stands.append((top.0, top.1.minY, self.rolled)) }
          Trace.say(self.bare > 0 ? "SENT bare" : "sent") }
      }
    }
  }

  init(_ scene: UIWindowScene, _ count: Int) {
    window = UIWindow(windowScene: scene)
    window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
    journal = Journal(count)
    observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue, true, 2_000_001) { _, _ in
      MainActor.assumeIsolated { self.take() }
    }
    CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    let began = Date()
    host = UIHostingController(rootView: Canvas(journal: journal, stage: self))
    window.rootViewController = host
    window.isHidden = false
    if CommandLine.arguments.contains("forced") { host.view.layoutIfNeeded() }
    print("\(count) pages: laid out in \(Int(Date().timeIntervalSince(began) * 1000)) ms, \(all(host.view).filter { $0 is Words }.count) with words, bare \(bare)")
  }
  func all(_ view: UIView) -> [UIView] { view.subviews.flatMap { [$0] + all($0) } }
  lazy var scroll: UIScrollView = all(host.view).compactMap { $0 as? UIScrollView }.first { !($0 is Words) }!
  func words(_ id: Int) -> UIView? { all(host.view).first { $0.tag == id && $0 is Words } }
  func top(_ id: Int) -> CGFloat? { words(id).map { $0.convert($0.bounds, to: window).minY } }
  // Pages on the screen that stand without their words.
  var bare: Int {
    all(host.view).filter { $0 is BlankView && $0.convert($0.bounds, to: window).intersects(CGRect(x: 0, y: 100, width: 390, height: 684)) }.count
  }
  func take() {
    guard host != nil else { return }
    film.append((nil, bare, CACurrentMediaTime())); Trace.say(bare > 0 ? "COMMIT bare" : "commit")
  }
  // Pages on the screen as it is drawn, not as the canvas stands, that have no words.
  var bareAsDrawn: Bool {
    guard let drawn = scroll.layer.presentation()?.bounds else { return false }
    return all(host.view).contains { $0 is BlankView && $0.convert($0.bounds, to: scroll).intersects(CGRect(x: 0, y: drawn.minY + 100, width: 390, height: 684)) }
  }
  func settle(_ ms: Int = 250) async { try? await Task.sleep(for: .milliseconds(ms)) }
  func change(_ name: String, _ what: () -> Void) async {
    film = [(watched.flatMap(top), bare, CACurrentMediaTime())]; let made = Mark.made
    what()
    await settle()
    var steps: [String] = []
    let began = film[0].at
    for picture in film { let step = "\(number(picture.y))\(picture.bare > 0 ? "(\(picture.bare) bare)" : "")"; if steps.last?.hasPrefix(step + "@") != true { steps.append(step + "@\(((picture.at - began) * 1000).formatted(.number.precision(.fractionLength(1))))") } }
    print("  \(name), \(Mark.made - made) made: \(steps.joined(separator: " → "))")
  }
}

@MainActor func number(_ value: CGFloat?) -> String { value.map { "\(Int($0.rounded()))" } ?? "gone" }


@MainActor final class Ticks: NSObject {
  let step: () -> Bool; var left: CheckedContinuation<Void, Never>?
  lazy var link = CADisplayLink(target: self, selector: #selector(tick))
  init(_ step: @escaping () -> Bool) { self.step = step }
  @objc func tick() { if !step() { link.invalidate(); left?.resume(); left = nil } }
  static func run(_ step: @escaping () -> Bool) async { let ticks = Ticks(step); await withCheckedContinuation { ticks.left = $0; ticks.link.add(to: .main, forMode: .common) } }
}

// The one frame in which the canvas leaves its end, or rolls on, while a page above it comes in or one below it grows: where the pages that
// stood on the screen go, less what the roll asked for.
@MainActor func play(_ scene: UIWindowScene) async {
  setvbuf(stdout, nil, _IOLBF, 0)
  print("system \(UIDevice.current.systemVersion)")
  func situation(_ name: String, from: CGFloat, by: CGFloat, _ change: (Journal) -> Void) async {
    var ends: [String] = []
    for _ in 1...5 {
      let stage = Stage(scene, 200); await stage.settle(500)
      let scroll = stage.scroll
      if from > 0 { scroll.contentOffset.y -= from; await stage.settle(400) }
      func places() -> [Int: CGFloat] { Dictionary(stage.all(stage.host.view).compactMap { $0 as? Words }.map { ($0.tag, $0.convert($0.bounds, to: stage.window).minY) }.filter { $0.1 > -400 && $0.1 < 844 }, uniquingKeysWith: { one, _ in one }) }
      let before = places(), tall = scroll.contentSize.height, end = tall + scroll.adjustedContentInset.bottom - scroll.bounds.height, left = end - scroll.contentOffset.y
      scroll.contentOffset.y -= by; change(stage.journal)
      await stage.settle(400)
      let after = places(), page = before.keys.filter { after[$0] != nil && $0 != 9999 }.min()
      let gone = page.map { String(Int((after[$0]! - before[$0]! - by).rounded())) } ?? "none stays"
      ends.append("\(gone) (from the end \(Int(left)) to \(Int(scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y)), canvas \(Int(scroll.contentSize.height - tall)) taller)")
      stage.window.isHidden = true; stage.window.rootViewController = nil
    }
    print("LEAVES \(name): off by \(ends.joined(separator: "; "))")
  }
  let older: (Journal) -> Void = { $0.pages.insert(Page(id: 1, height: 1_700), at: 0) }
  let grows: (Journal) -> Void = { $0.pages[$0.pages.count - 1].height += 300 }
  let foot: (Journal) -> Void = { $0.foot += 300 }
  for by in [CGFloat(40), 400] { await situation("its end by \(Int(by)), an older page above", from: 0, by: by, older) }
  for by in [CGFloat(40), 400, 3_000] { await situation("its end by \(Int(by)), today's page grows by 300", from: 0, by: by, foot) }
  for by in [CGFloat(400), 3_000] { await situation("its end by \(Int(by)), the page before it grows by 300", from: 0, by: by, grows) }
  await situation("a place in the middle by 400, an older page above", from: 6_000, by: 400, older)
  await situation("a place in the middle by 400, today's page grows by 300", from: 6_000, by: 400, foot)
  await situation("no place, resting in the middle, today's page grows by 300", from: 6_000, by: 0, foot)
  exit(0)
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
    guard let scene = scene as? UIWindowScene else { return }
    Task { await play(scene) }
  }
}

final class AppDelegate: UIResponder, UIApplicationDelegate {
  func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
    configuration.delegateClass = SceneDelegate.self
    return configuration
  }
}

@main struct Program {
  static func main() {
    setvbuf(stdout, nil, _IONBF, 0)
    DispatchQueue.global().asyncAfter(deadline: .now() + 500) { print("out of time"); exit(3) }
    UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(AppDelegate.self))
  }
}

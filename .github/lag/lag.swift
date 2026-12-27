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

// The canvas goes up by 150 points and rests, sixty times: what a frame with a page made in it costs, and one without.
@MainActor func mounts(_ scene: UIWindowScene, _ count: Int) async {
  let stage = Stage(scene, count)
  await stage.settle(600)
  let scroll = stage.scroll
  scroll.contentOffset.y = scroll.contentSize.height * 0.7; await stage.settle()
  var made: [Double] = [], plain: [Double] = []
  for _ in 0..<60 {
    Trace.steps = []
    let from = CACurrentMediaTime()
    scroll.contentOffset.y -= 150
    CATransaction.flush()
    let took = (CACurrentMediaTime() - from) * 1000
    if Trace.steps.contains(where: { $0.0 == "made" }) { made.append(took) } else { plain.append(took) }
    try? await Task.sleep(for: .milliseconds(30))
  }
  func middle(_ all: [Double]) -> String { all.isEmpty ? "-" : (all.sorted()[all.count / 2]).formatted(.number.precision(.fractionLength(1))) }
  print("MOUNTS of \(count) pages: a frame with a page made \(middle(made)) ms (\(made.count), at most \(made.max().map { Int($0) } ?? 0)), one without \(middle(plain)) ms (\(plain.count))")
  exit(0)
}

// The control: a modifier whose own action changes what it watches, so SwiftUI does drop calls. Three bursts, to see whether it says so
// each time.
@MainActor @Observable final class Loop { var tall: CGFloat = 1_000; @ObservationIgnored var calls = 0; @ObservationIgnored var left = 0; @ObservationIgnored var told: CGFloat = 0 }
struct LoopView: View {
  let loop: Loop
  var body: some View {
    ScrollView { Color.gray.frame(height: loop.tall) }
      .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height } action: { _, height in
        loop.calls += 1; loop.told = height
        if loop.left > 0 { loop.left -= 1; loop.tall += 10 }
      }
  }
}
@MainActor func control(_ scene: UIWindowScene) async {
  let window = UIWindow(windowScene: scene), loop = Loop()
  window.frame = CGRect(x: 0, y: 0, width: 390, height: 844); window.rootViewController = UIHostingController(rootView: LoopView(loop: loop)); window.isHidden = false
  try? await Task.sleep(for: .milliseconds(300))
  for burst in 1...3 {
    (loop.calls, loop.left) = (0, 12)
    loop.tall += 10
    try? await Task.sleep(for: .milliseconds(500))
    print("CONTROL burst \(burst): \(loop.calls) calls of 13 wanted, stands at \(Int(loop.tall)), told \(Int(loop.told))")
  }
  window.isHidden = true
}

@MainActor func play(_ scene: UIWindowScene) async {
  setvbuf(stdout, nil, _IOLBF, 0)
  if let count = ProcessInfo.processInfo.environment["PAGES"].flatMap(Int.init) { return await mounts(scene, count) }
  await control(scene); print("CONTROL ends")
  let stage = Stage(scene, 600)
  await stage.settle(600)
  let scroll = stage.scroll
  print("OPENED: the loop slept \(stage.film.count) times, bare after \(stage.film.filter { $0.bare > 0 }.count) of them")
  print("system \(UIDevice.current.systemVersion), \(Int(scroll.contentSize.height)) points of canvas")
  let end = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
  stage.follow()

  for roll in [600.0, 1_500, 3_000, 6_000] {
    scroll.contentOffset.y = end; await stage.settle(); stage.film = []; stage.sent = []
    var frames = 0
    await Ticks.run { scroll.contentOffset.y -= roll; frames += 1; return frames < 14 }
    await stage.settle()
    print("ROLL \(Int(roll)) a frame: \(stage.sent.count) commits carried the canvas, \(stage.sent.filter { $0 }.count) of them bare; the loop slept \(stage.film.count) times, bare after \(stage.film.filter { $0.bare > 0 }.count)")
  }
  // The canvas is moved several times within one frame, laid out each time or not: whether the modifier tells of the last of them.
  for laid in [false, true] {
    for times in [1, 2, 3, 4, 6] {
      scroll.contentOffset.y = end; await stage.settle(400); stage.apart = stage.told - scroll.contentOffset.y
      (stage.asked, stage.behind, stage.sent) = (0, 0, []); var frames = 0
      await Ticks.run {
        for _ in 0..<times { scroll.contentOffset.y -= 1_600; if laid { stage.host.view.layoutIfNeeded() } }
        frames += 1; return frames < 10
      }
      await stage.settle()
      print("OFTEN \(times) moves a frame\(laid ? ", laid out each time" : ""): \(stage.asked) calls in 10 frames, \(stage.sent.count) commits, \(stage.behind) of them with a place not told, \(stage.sent.filter { $0 }.count) of them bare")
    }
  }
  // The canvas rolls up from its middle, and an older page comes in above it at every tenth frame: whether the page being read keeps to
  // the roll, and how many pages are made for it.
  for roll in [40.0, 400, 1_500] {
    for arrives in [false, true] {
      scroll.contentOffset.y = (scroll.contentSize.height * 0.6).rounded(); await stage.settle(400)
      (stage.stands, stage.sent, stage.rolled, stage.behind, stage.apart) = ([], [], 0, 0, stage.told - scroll.contentOffset.y)
      let made = Mark.made; var frames = 0
      await Ticks.run {
        if arrives && frames % 10 == 5 { let first = stage.journal.pages[0]; stage.journal.pages.insert(Page(id: first.id - 1, height: 1_700), at: 0) }
        stage.rolled += roll; scroll.contentOffset.y -= roll; frames += 1
        return frames < 40
      }
      await stage.settle()
      let jumps = zip(stage.stands, stage.stands.dropFirst()).filter { $0.id == $1.id && abs($1.y - $0.y - ($1.rolled - $0.rolled)) > 1 }.map { "\(Int($1.y - $0.y - ($1.rolled - $0.rolled)))" }
      print("ARRIVALS \(arrives ? 4 : 0) at \(Int(roll)) a frame: \(stage.sent.count) commits, \(stage.sent.filter { $0 }.count) of them bare, \(jumps.count) jumps \(jumps.prefix(6)), \(Mark.made - made) pages made, \(stage.behind) with a place not told")
    }
  }
  // One roll by itself, step by step.
  scroll.contentOffset.y = end; await stage.settle(); Trace.steps = []
  var frames = 0
  await Ticks.run { scroll.contentOffset.y -= 6_000; frames += 1; return frames < 3 }
  await stage.settle()
  let began = Trace.steps.first?.1 ?? 0
  print("STEPS " + Trace.steps.prefix(40).map { "\($0.0) \((($0.1 - began) * 1000).formatted(.number.precision(.fractionLength(1))))" }.joined(separator: ", "))

  func way(_ name: String, _ go: () -> Void) async {
    await stage.settle(400); Trace.steps = []; stage.film = []; stage.sent = []
    let from = scroll.contentOffset.y; var moving: [String] = [], seen: [String] = [], bare = 0, drawnFrames = 0, still = 0, last = from
    go()
    await Ticks.run {
      let drawn = scroll.layer.presentation()?.bounds.minY ?? -1, stands = scroll.contentOffset.y
      if stage.bareAsDrawn { bare += 1 }
      if moving.isEmpty {
        func layers(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(layers) }
        for layer in layers(stage.window.layer) {
          for key in layer.animationKeys() ?? [] {
            guard let animation = layer.animation(forKey: key), moving.count < 6 else { continue }
            let from = (animation as? CABasicAnimation).map { "\(String(describing: $0.fromValue ?? "-")) to \(String(describing: $0.toValue ?? "-"))\($0.isAdditive ? " added" : "")" } ?? ""
            moving.append("\(type(of: layer.delegate as AnyObject)) key \(key), \(type(of: animation)) of \((animation as? CAPropertyAnimation)?.keyPath ?? "-") in \(Int(animation.duration * 1000)) ms \(from), bounds \(Int(layer.bounds.minY)) drawn \(Int(layer.presentation()?.bounds.minY ?? 0))")
          }
        }
      }
      drawnFrames += 1; if seen.count < 12 || abs(drawn - stands) > 2 { seen.append("\(Int(stands))/\(Int(drawn))") }
      still = drawn == last ? still + 1 : 0; last = drawn
      return drawnFrames < 180 && (still < 20 || drawnFrames < 30)
    }
    if !moving.isEmpty { print("MOVED BY " + moving.joined(separator: "; ")) }
    print("WAY \(name): from \(Int(from)) to \(Int(scroll.contentOffset.y)), \(drawnFrames) frames, bare as drawn \(bare), \(stage.sent.count) commits carried the canvas, \(stage.sent.filter { $0 }.count) of them bare, bare as the loop slept \(stage.film.filter { $0.bare > 0 }.count), keys \(scroll.layer.animationKeys() ?? []); stands/drawn \(seen.prefix(26).joined(separator: " "))")
  }
  scroll.contentOffset.y = end; await stage.settle()
  await way("to the beginning, UIKit's motion") { scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: true) }
  await way("to the end, SwiftUI's motion") { withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo("today", anchor: .bottom) } }
  await way("to a page 700 up, SwiftUI's motion") { withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo(5_950, anchor: .center) } }
  await way("to the beginning, a view's animation") { UIView.animate(withDuration: 0.5) { scroll.contentOffset.y = 0 } }
  scroll.contentOffset.y = end; await stage.settle()
  let top = NSSelectorFromString("_scrollToTopIfPossible:")
  if scroll.responds(to: top) {
    typealias Go = @convention(c) (AnyObject, Selector, Bool) -> Void
    await way("to the beginning, as the clock asks") { unsafeBitCast(scroll.method(for: top), to: Go.self)(scroll, top, true) }
    scroll.contentOffset.y = -scroll.adjustedContentInset.top + 500; await stage.settle()
    await way("500 to the beginning, as the clock asks") { unsafeBitCast(scroll.method(for: top), to: Go.self)(scroll, top, true) }
  } else { print("WAY as the clock asks: no such way here") }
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
    DispatchQueue.global().asyncAfter(deadline: .now() + 130) { print("out of time"); exit(3) }
    UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(AppDelegate.self))
  }
}

import SwiftUI
import UIKit
import Synchronization

// The pass away from the main thread stands at the gate until the walk lets it in.
nonisolated enum Gate {
  static let isOpen = Mutex(true)
  static func wait() { let until = Date().addingTimeInterval(12); while !isOpen.withLock({ $0 }), Date() < until { usleep(300) } }
}
nonisolated struct PageRoom: Equatable, Sendable {
  static let margin: CGFloat = 24, rowSpacing: CGFloat = 10
  let row: DateRow; let words: Words
  var day: LocalDay { row.day }
  struct DateRow: Equatable, Sendable { let day: LocalDay }
  struct Words: Equatable, Sendable { let text: String; let tall: CGFloat }
  func height(in width: CGFloat) -> CGFloat { if !Thread.isMainThread { Gate.wait() }; return 32 + words.tall }
  // Between six and thirteen tenths of the truth.
  func reckoned(in width: CGFloat) -> CGFloat { 32 + (words.tall * (0.6 + CGFloat(abs(row.day.n / 10) % 8) / 10)).rounded() }
}
nonisolated enum JournalRoom { struct Day: Sendable { let day: LocalDay; let document: Document }; struct Document: Sendable { let body: String } }

// What happened between two commits, in its order.
@MainActor enum Trace {
  static var steps: [(String, Double)] = []
  static var on = false
  static func say(_ step: String) { if steps.last?.0 != step { steps.append((step, CACurrentMediaTime())) } }
}

struct Page: Identifiable, Equatable { let id: Int; var height: CGFloat; var day: LocalDay { LocalDay(n: id) } }

@MainActor @Observable final class Journal {
  // As the app's own models: SwiftUI may draw the readers of the standard registrar before the change is stored, and they miss it.
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  var pages: [Page]
  var foot: CGFloat = 400
  var band = false
  // The page an echo leads to, a view wherever it is.
  var led: Int?
  var line: CGFloat?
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
// The stack of 1.0: lazy from iOS 27 on, every page mounted below it.
struct Pages: View {
  let journal: Journal
  let canvas: CanvasStand
  var body: some View {
    if #available(iOS 27, *) { LazyVStack(alignment: .leading, spacing: 40) { pages }.scrollTargetLayout() } else { VStack(alignment: .leading, spacing: 40) { pages } }
  }
  var pages: some View {
    ForEach(journal.pages) { page in
      VStack(alignment: .leading, spacing: 10) {
        HStack { Text("\(page.id)").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle()).padding(.vertical, -11) }.frame(minHeight: 22)
        Mark(id: page.id).frame(height: page.height)
      }.padding(.horizontal, 24).id(page.id)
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
      }.padding(.top, 50)
    }
    .onScrollGeometryChange(for: CGRect.self) { $0.visibleRect } action: { stage.asked += 1; stage.told = $1.minY; Trace.say("told"); canvas.scrolled(to: $1) }
    .onScrollPhaseChange { canvas.phase = $1; stage.said.append((String(describing: $1), CACurrentMediaTime())) }
    .defaultScrollAnchor(.bottom)
    .defaultScrollAnchor(.bottom, for: .alignment)
    .defaultScrollAnchor(nil, for: .sizeChanges)
    .safeAreaInset(edge: .bottom, spacing: 0) { Color.gray.frame(height: journal.band ? 340 : 60) }
    .onAppear { stage.canvas = canvas; stage.proxy = proxy; journal.heights.canvas = canvas }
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
    guard let canvas, !canvas.places.last.isEmpty else { return 999 }
    let words = Set(all(host.view).compactMap { $0 as? Words }.map(\.tag)), offset = scroll.contentOffset.y
    return canvas.places.last.filter { $0.bottom + 50 - offset > 100 && $0.top + 50 - offset < 784 && !words.contains($0.day.n) }.count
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
  func leads(to page: Int, line: CGFloat? = nil, glides: Bool) {
    (journal.led, journal.line) = (page, line)
    way = .init(day: LocalDay(n: page), line: line, edge: Self.edge)
    canvas?.setOut(on: way!)
    // In the app the sheet's way is asked for in the turn that sets the mark.
    guard ProcessInfo.processInfo.environment["LEAD"] != "same" else { return goes(to: page, glides: glides) }
    Task { try? await Task.sleep(for: .milliseconds(20)); goes(to: page, glides: glides) }
  }
  func goes(to page: Int, glides: Bool) {
    said = [("asked", CACurrentMediaTime())]
    withAnimation(glides ? .easeInOut(duration: 0.35) : nil) { arrive(page) } completion: {
      self.said.append(("completion", CACurrentMediaTime()))
      if ProcessInfo.processInfo.environment["AGAIN"] == "at once" { self.arrive(page) }
    }
    // The last step once more when the way has ended beside its place.
    guard ProcessInfo.processInfo.environment["AGAIN"] == "yes", let canvas else { return }
    let taken = canvas.taken, way = CanvasStand.Way(day: LocalDay(n: page), line: journal.line, edge: Self.edge)
    Task {
      await canvas.endsItsWay()
      if canvas.taken == taken, !canvas.stands(at: way) { arrive(page); again += 1 }
    }
  }
  var again = 0
  // The page and the line in it which stand so far above what the canvas shows at its end.
  func line(_ up: CGFloat) -> (page: Int, line: CGFloat) {
    let at = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height + scroll.adjustedContentInset.top - up - 50
    let page = canvas!.places.last.first { $0.bottom + 40 > at }!
    return (page.day.n, max(0, at - page.top))
  }
  var said: [(String, Double)] = []
  var way: CanvasStand.Way?
  // Where on the screen the ways end: at its top, in its middle, at its foot.
  static let edge = CGFloat(Double(ProcessInfo.processInfo.environment["EDGE"] ?? "") ?? 0)
  func arrive(_ page: Int) { proxy?.scrollTo(page, anchor: UnitPoint(x: 0.5, y: Self.edge)) }
  // How far the canvas stands from the place it is led to.
  var fromLed: CGFloat? { way.flatMap { way in canvas?.end(of: way, in: scroll) }.map { scroll.contentOffset.y - $0 } }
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

// What a commit put on the screen: where every page with words stands, and whether a page of the screen was bare.
struct Shot { let pages: [Int: CGFloat]; let offset: CGFloat; let bare: Bool; let passes: Int; let rolled: CGFloat }

@MainActor func play(_ scene: UIWindowScene) async {
  setvbuf(stdout, nil, _IOLBF, 0)
  print("system \(UIDevice.current.systemVersion)")
  let top = NSSelectorFromString("_scrollToTopIfPossible:")

  // One situation: the canvas opened with its pages reckoned, brought where it begins, then moved by `step` frame by frame, or by `go` at
  // once; the true heights come in at the frame `lands`.
  func situation(_ name: String, count: Int = 600, from: (UIScrollView) -> CGFloat?, lands: Int, frames: Int, go: ((Stage) -> Void)? = nil, step: CGFloat = 0, ends: ((Stage) -> String)? = nil) async {
    let only = CommandLine.arguments.dropFirst().filter { $0 != "down" }
    guard only.isEmpty || only.contains(where: { name.contains($0) }) else { return }
    Gate.isOpen.withLock { $0 = false }
    let stage = Stage(scene, count); await stage.settle(500)
    let scroll = stage.scroll
    if let from = from(scroll) {
      scroll.contentOffset.y = from.rounded(); let set = scroll.contentOffset.y; await stage.settle(300)
      if abs(scroll.contentOffset.y - set) > 3_000 { print("NOT where it was put: \(Int(set)), now \(Int(scroll.contentOffset.y))") }
    }
    var shots: [Shot] = [], rolled: CGFloat = 0
    func shoot() {
      let words = stage.all(stage.host.view).compactMap { $0 as? Words }.map { ($0.tag, $0.convert($0.bounds, to: stage.window)) }.filter { $0.1.maxY > 100 && $0.1.minY < 784 }
      shots.append(Shot(pages: Dictionary(words.map { ($0.0, $0.1.minY) }, uniquingKeysWith: { a, _ in a }), offset: scroll.contentOffset.y, bare: stage.bare > 0, passes: stage.journal.heights.passes.count, rolled: rolled))
    }
    shoot(); let tall = scroll.contentSize.height
    go?(stage)
    var frame = 0
    await Ticks.run {
      if frame == lands { Gate.isOpen.withLock { $0 = true } }
      if step != 0, frame < frames - 30 { scroll.contentOffset.y -= step; rolled += step }
      _ = afterThisCommit { shoot() }; stage.window.setNeedsLayout(); CATransaction.setDisableActions(false)
      frame += 1; return frame < frames
    }
    await stage.settle(400); shoot()
    // How far a page on the screen went from one shot to the next, less what the roll asked for.
    func shift(_ a: Shot, _ b: Shot) -> CGFloat? { a.pages.keys.filter { b.pages[$0] != nil }.min().map { b.pages[$0]! - a.pages[$0]! - (b.rolled - a.rolled) } }
    let shifts = zip(shots, shots.dropFirst()).map(shift)
    let landed = shots.firstIndex { $0.passes > 0 } ?? -1
    let around = landed < 0 ? "never landed" : shifts[max(0, landed - 5)..<min(shifts.count, landed + 5)].map { $0.map { "\(Int($0.rounded()))" } ?? "-" }.joined(separator: " ")
    if CommandLine.arguments.contains("GLIDE700") { print("   offsets from the end: " + shots.map { String(Int(($0.passes > 0 ? 138_566 : tall - 784) - $0.offset)) }.prefix(34).joined(separator: " ")) }
    let jumps = step != 0 || go == nil ? "\(shifts.compactMap { $0 }.filter { abs($0) > 1 }.count) jumps" : "back \(shifts.compactMap { $0 }.filter { $0 < -1 }.count) times"
    print("\(name): \(jumps), bare \(shots.filter(\.bare).count) of \(shots.count); the heights came at shot \(landed), canvas \(Int(tall)) to \(Int(scroll.contentSize.height)); shifts around it \(around); offset \(Int(scroll.contentOffset.y))\(ends.map { ", " + $0(stage) } ?? "")")
    stage.window.isHidden = true; stage.window.rootViewController = nil
  }
  func atTop(_ stage: Stage) -> String { let first = stage.journal.pages[0].id; return "the first page's words at \(number(stage.top(first))), at the beginning \(abs(stage.scroll.contentOffset.y + stage.scroll.adjustedContentInset.top) < 1)" }
  func atEnd(_ stage: Stage) -> String { "from the end \(Int(stage.scroll.contentSize.height + stage.scroll.adjustedContentInset.bottom - stage.scroll.bounds.height - stage.scroll.contentOffset.y))" }
  func at(_ id: Int) -> (Stage) -> String { { "page \(id)'s words at \(number($0.top(id)))" } }
  func beginning(_ stage: Stage) { typealias Go = @convention(c) (AnyObject, Selector, Bool) -> Void; if stage.scroll.responds(to: top) { unsafeBitCast(stage.scroll.method(for: top), to: Go.self)(stage.scroll, top, true) } else { print("no clock's way") } }

  if CommandLine.arguments.contains("down") {
    for part in [0.3, 0.6] { for step in [CGFloat(-8), -40, -400] {
      Trace.steps = []; Trace.on = true
      await situation("ROLL down \(Int(-step)) a frame from \(part)", from: { $0.contentSize.height * part }, lands: 15, frames: 80, step: step)
      Trace.on = false
      if let at = Trace.steps.firstIndex(where: { $0.0.hasPrefix("LAND") && $0.0.contains("pages to 138860") || $0.0.contains("tall 139350") }) { print("   " + Trace.steps[max(0, at - 9)..<min(Trace.steps.count, at + 16)].map(\.0).joined(separator: " | ")) }
    } }
    exit(0)
  }
  // Home to today and the way to the beginning: in how many frames a page on the screen goes against the way, and where it ends.
  if CommandLine.arguments.contains("ROWS") {
    let words = CommandLine.arguments
    print("keys: " + ["UIScrollView", "UIResponder", "UIView"].compactMap { NSClassFromString($0) }.flatMap { kind -> [String] in
      var count: UInt32 = 0; guard let list = class_copyMethodList(kind, &count) else { return [] }
      return (0..<Int(count)).map { NSStringFromSelector(method_getName(list[$0])) }.filter { name in ["eyboardScroll", "scrollToTop", "ScrollToTop", "scrollToBeginning", "scrollToEnd", "KeyCommand", "accessibilityScroll", "ToExtent"].contains { name.contains($0) } }
    }.sorted().joined(separator: " "))
    for (name, from, lands) in [("HOME", 0.3, 0), ("HOME", 0.3, 8), ("HOME", 0.3, -60), ("TOP", 1.0, 0), ("TOP", 1.0, 8), ("TOP", 1.0, -60), ("TOP", 0.1, -60), ("CLOCK", 1.0, 8), ("CLOCK", 1.0, -60)] {
      guard words.count == 2 || words.contains(name) else { continue }
      var lines: [String] = []
      for _ in 1...5 {
        Gate.isOpen.withLock { $0 = lands < 0 }
        let stage = Stage(scene, 600); await stage.settle(700)
        let scroll = stage.scroll
        if from < 1 { scroll.contentOffset.y = (scroll.contentSize.height * from).rounded(); await stage.settle(400) }
        func stands() -> [Int: CGFloat] { Dictionary(stage.all(stage.host.view).compactMap { $0 as? Words }.map { ($0.tag, $0.convert($0.bounds, to: stage.window)) }.filter { $0.1.maxY > 100 && $0.1.minY < 784 }.map { ($0.0, $0.1.minY) }, uniquingKeysWith: { a, _ in a }) }
        func left() -> CGFloat { name == "HOME" ? scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y : scroll.contentOffset.y + scroll.adjustedContentInset.top }
        var was = stands(), against: [Int] = [], frame = 0, came = -1, arrived = -1
        switch name {
        case "HOME": stage.canvas?.setOut(on: .init(day: nil, edge: 1)); withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo("today", anchor: .bottom) }
        case "CLOCK": beginning(stage)
        default: scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: true)
        }
        await Ticks.run {
          if frame == lands { Gate.isOpen.withLock { $0 = true } }
          let at = frame
          _ = afterThisCommit {
            let now = stands()
            if let page = was.keys.filter({ now[$0] != nil }).min() { let went = now[page]! - was[page]!; if (name == "HOME") == (went > 1), abs(went) > 1 { against.append(Int(went.rounded())) } }
            was = now; if arrived < 0, abs(left()) < 1 { arrived = at }
            if came < 0, stage.journal.heights.passes.count > 0 { came = at }
          }
          stage.window.setNeedsLayout(); frame += 1; return frame < 130
        }
        await stage.settle(500)
        lines.append("against \(against.count)\(against.isEmpty ? "" : " \(against)"), there at \(arrived), ends \(Int(left().rounded())) from it, heights in at \(came)")
        Gate.isOpen.withLock { $0 = true }
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("ROW \(name) from \(from), heights \(lands < 0 ? "in before" : "ready at \(lands)"): " + lines.joined(separator: " | "))
    }
    exit(0)
  }
  // Every way to a page, the heights ready at one frame of it: whether it ends at the page, and whether it ever went away from it.
  if CommandLine.arguments.contains("WAYS") {
    for (page, glides) in [(1_500, false), (1_500, true), (5_950, true), (5_800, true)] { for lands in [0, 1, 2, 3, 5, 8, 14, 400] {
      var lines: [String] = []
      for _ in 0..<(Int(ProcessInfo.processInfo.environment["REPS"] ?? "") ?? 3) {
        Gate.isOpen.withLock { $0 = false }
        let stage = Stage(scene, 600); await stage.settle(500)
        var apart: [CGFloat] = [], bare = 0, frame = 0, landed = -1, words: [CGFloat?] = []
        stage.leads(to: page, glides: glides)
        await Ticks.run {
          if frame == lands { Gate.isOpen.withLock { $0 = true } }
          let at = frame
          _ = afterThisCommit { if let now = stage.fromLed { apart.append(now) }; words.append(stage.top(page)); bare += stage.bare > 0 ? 1 : 0; if landed < 0, stage.journal.heights.passes.count > 0 { landed = at } }
          stage.window.setNeedsLayout(); frame += 1; return frame < 80
        }
        await stage.settle(300)
        let there = apart.firstIndex { abs($0) < 1 } ?? apart.count, ended = stage.top(page)
        let after = zip(words.dropFirst(there), words.dropFirst(there + 1)).map { abs(($0 ?? 0) - ($1 ?? 9_999)) }.max() ?? -1
        let away = zip(apart, apart.dropFirst()).filter { abs($1) > abs($0) + 1 }.count
        if away > 0 { print("   away: " + zip(apart, apart.dropFirst()).enumerated().filter { abs($1.1) > abs($1.0) + 1 }.map { "frame \($0 + 1) \(Int($1.0)) to \(Int($1.1))" }.joined(separator: ", ") + "; the first frames " + apart.prefix(6).map { String(Int($0)) }.joined(separator: " ")) }
        stage.arrive(page); await stage.settle(200)
        lines.append("off by \(number(ended.flatMap { ended in stage.top(page).map { ended - $0 } })), away \(away), there at frame \(there), after that moved \(Int(after)), bare \(bare), heights in at \(landed)")
        Gate.isOpen.withLock { $0 = true }
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("WAY \(glides ? "glides" : "cuts") to \(page), heights ready at \(lands): " + lines.joined(separator: " | "))
    } }
    exit(0)
  }
  // What SwiftUI tells of a way, and when: its completion, the scroll's phases, and the first commit in which the canvas stands at the page.
  if CommandLine.arguments.contains("TOLD") {
    for (name, page, glides) in [("cuts", 1_500, false), ("glides far", 1_500, true), ("glides near", 5_950, true), ("glides where it stands", -1, true)] {
      var lines: [String] = []
      for _ in 1...4 {
        Gate.isOpen.withLock { $0 = true }
        let stage = Stage(scene, 600); await stage.settle(800)
        let to = page < 0 ? 5_950 : page
        if page < 0 { stage.leads(to: to, glides: false); await stage.settle(500) }
        stage.leads(to: to, glides: glides)
        var frame = 0, there: Double?, was = stage.scroll.contentOffset.y, animates = false, moves: [Double] = []
        await Ticks.run {
          if stage.scroll.isScrollAnimating != animates { animates.toggle(); stage.said.append(("isScrollAnimating \(animates)", CACurrentMediaTime())) }
          _ = afterThisCommit { if stage.scroll.contentOffset.y != was { was = stage.scroll.contentOffset.y; moves.append(CACurrentMediaTime()) }; if there == nil, stage.said.first?.0 == "asked", abs(stage.fromLed ?? 9_999) < 1 { there = CACurrentMediaTime() } }
          stage.window.setNeedsLayout(); frame += 1; return frame < 90
        }
        let began = stage.said.first?.1 ?? 0
        lines.append(stage.said.dropFirst().map { "\($0.0) \(Int(($0.1 - began) * 1_000))" }.joined(separator: ", ") + ", moves \(moves.count) from \(Int(((moves.first ?? began) - began) * 1_000)) to \(Int(((moves.last ?? began) - began) * 1_000)), longest still \(Int((zip(moves, moves.dropFirst()).map { $1 - $0 }.max() ?? 0) * 1_000)), there \(there.map { String(Int(($0 - began) * 1_000)) } ?? "never")")
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("TOLD \(name), ms after it was asked for: " + lines.joined(separator: " | "))
    }
    exit(0)
  }
  if CommandLine.arguments.contains("HELD") {
    for (name, up, glides) in [("100 up", 100.0, true), ("300 up", 300, true), ("700 up", 700, true), ("1,500 pages up", 0, true), ("1,500 pages up", 0, false)] {
      for (holds, ms) in [([], 0), ([1, 4], 60), ([2, 6], 90), ([0, 3, 8], 120), ([10, 14], 90)] as [([Int], Int)] {
        var lost: [String] = [], came: [Int] = [], refused = 0, count = Int(ProcessInfo.processInfo.environment["REPS"] ?? "") ?? 6
        for run in 0..<count {
          Gate.isOpen.withLock { $0 = false }
          let stage = Stage(scene, 600); await stage.settle(400)
          let to = up > 0 ? stage.line(up) : (1_500, 0)
          var frame = 0, landed = -1, still: CGFloat = 0, was = stage.scroll.contentOffset.y
          // The heights are ready just before the way, with it, and at four frames of it.
          let lands = [-1, 0, 5, 12, 18, 21][run % 6]
          if lands < 0 { Gate.isOpen.withLock { $0 = true } }
          stage.leads(to: to.0, line: up > 0 ? to.1 : nil, glides: glides)
          await Ticks.run {
            if frame == lands { Gate.isOpen.withLock { $0 = true } }
            if holds.contains(frame) { Thread.sleep(forTimeInterval: Double(ms) / 1_000) }
            if landed < 0, stage.journal.heights.passes.count > 0 { landed = frame }
            stage.window.setNeedsLayout(); frame += 1; return frame < 110
          }
          _ = (still, was); still = 0; was = 0
          await stage.settle(300)
          let off = stage.fromLed ?? 9_999
          if landed == 0 { refused += 1 } else if abs(off) > 1 { lost.append(String(Int(off))) }
          came.append(landed)
          stage.window.isHidden = true; stage.window.rootViewController = nil
        }
        print("HELD \(glides ? "glides" : "cuts") \(name), held \(ms) ms at \(holds): \(refused) refused, \(lost.count) of \(count - refused) not at the place \(lost.joined(separator: " ")); heights in at \(came.map(String.init).joined(separator: " "))")
      }
    }
    exit(0)
  }
  // What the scroll view says of the system's own ways: the clock, a key's, and a finger that lets go (as its delegate is told).
  if CommandLine.arguments.contains("SAYS") {
    for name in ["TOP", "CLOCK"] {
      Gate.isOpen.withLock { $0 = true }
      let stage = Stage(scene, 600); await stage.settle(800)
      let scroll = stage.scroll, began = CACurrentMediaTime(); var says: [String] = [], was = "", moved = scroll.contentOffset.y, frame = 0, last = 0
      stage.said = []
      if name == "TOP" { scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: true) } else { beginning(stage) }
      says.append("at once \(scroll.isScrollAnimating ? "animating" : "-") \(scroll.isDecelerating ? "decelerating" : "-")")
      await Ticks.run {
        let now = "\(scroll.isScrollAnimating ? "animating" : "-") \(scroll.isDecelerating ? "decelerating" : "-") \(scroll.isDragging ? "dragging" : "-")"
        if now != was { says.append("\(Int((CACurrentMediaTime() - began) * 1_000)) ms \(now)"); was = now }
        if scroll.contentOffset.y != moved { moved = scroll.contentOffset.y; last = Int((CACurrentMediaTime() - began) * 1_000) }
        stage.window.setNeedsLayout(); frame += 1; return frame < 130
      }
      print("SAYS \(name): " + says.joined(separator: ", ") + "; the last move at \(last) ms; phases " + stage.said.map { "\($0.0) \(Int(($0.1 - began) * 1_000))" }.joined(separator: ", "))
      stage.window.isHidden = true; stage.window.rootViewController = nil
    }
    exit(0)
  }
  if CommandLine.arguments.contains("LOST") {
    for (page, glides) in [(1_500, false), (5_950, true)] { for lands in [-2, -1, 0, 1, 2, 3, 4, 8] {
      var lost = 0, landed: [Int] = [], asked = 0, refused = 0
      for _ in 0..<(Int(ProcessInfo.processInfo.environment["REPS"] ?? "") ?? 12) {
        Gate.isOpen.withLock { $0 = false }
        let stage = Stage(scene, 600); await stage.settle(400)
        var frame = 0, came = -1
        if lands < 0 { Gate.isOpen.withLock { $0 = true }; if lands == -2 { await Ticks.run { frame += 1; return frame < 4 }; frame = 0 } }
        stage.leads(to: page, glides: glides)
        await Ticks.run {
          if frame == lands { Gate.isOpen.withLock { $0 = true } }
          if came < 0, stage.journal.heights.passes.count > 0 { came = frame }
          stage.window.setNeedsLayout(); frame += 1; return frame < 70
        }
        await stage.settle(250)
        if came == 0 { refused += 1 } else { asked += 1; if abs(stage.fromLed ?? 9_999) > 1 { lost += 1 } }
        landed.append(came)
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("LOST \(glides ? "glides" : "cuts") to \(page), heights ready at \(lands): \(lost) of \(asked) not at the page, \(refused) refused; heights in at \(landed.map(String.init).joined(separator: " "))")
    } }
    exit(0)
  }
  // A cut to page 1,500 in the turn in which the journal's pages change, or alone, as the app asks for it: one turn for all.
  if CommandLine.arguments.contains("CUTS") {
    let changes: [(String, ((Journal) -> Void)?)] = [("nothing changes", nil), ("an older page comes in", { $0.pages.insert(Page(id: 1, height: 1_700), at: 0) }), ("the page above today's grows", { $0.pages[599].height += 30 })]
    for start in ["the end", "the middle"] { for order in ["the way first", "the change first", "the change a turn before", "the change a turn after"] { for (name, change) in changes {
      if change == nil, order != "the way first" { continue }
      var ends: [String] = []
      for _ in 1...4 {
        Gate.isOpen.withLock { $0 = true }
        let stage = Stage(scene, 600); await stage.settle(700)
        if start == "the middle" { stage.scroll.contentOffset.y = (stage.scroll.contentSize.height * 0.5).rounded(); await stage.settle(400) }
        func turn() async { await withCheckedContinuation { left in DispatchQueue.main.async { left.resume() } } }
        if order == "the change first" { change?(stage.journal) }
        if order == "the change a turn before" { change?(stage.journal); await turn() }
        withAnimation(nil) { stage.proxy?.scrollTo(1_500, anchor: .top) }
        if order == "the change a turn after" { await turn(); change?(stage.journal) }
        if order == "the way first" { change?(stage.journal) }
        await stage.settle(600)
        ends.append(number(stage.top(1_500)))
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("CUTS from \(start), \(order), \(name): page 1500 at \(ends.joined(separator: " "))")
    } } }
    exit(0)
  }
  if CommandLine.arguments.contains("GLIDES") {
        let changes: [(String, ((Journal) -> Void)?)] = [("nothing changes", nil), ("an older page comes in", { $0.pages.insert(Page(id: 1, height: 1_700), at: 0) }), ("the page above today's grows", { $0.pages[$0.pages.count - 2].height += 30 }), ("a page far above goes", { $0.pages.remove(at: 3) })]
    let count = Int(ProcessInfo.processInfo.environment["REPS"] ?? "") ?? 6
    for home in [false, true] { for order in ["the way first", "the change first", "the change a turn before", "the change a turn after"] { for (name, change) in changes {
      if change == nil, order != "the way first" { continue }
      var runs: [String] = [], off = 0
      for _ in 1...count {
        Gate.isOpen.withLock { $0 = true }
        let stage = Stage(scene, 600); await stage.settle(500)
        let scroll = stage.scroll
        if home { scroll.contentOffset.y -= 700; await stage.settle(200) }
        func turn() async { await withCheckedContinuation { left in DispatchQueue.main.async { left.resume() } } }
        func apart() -> CGFloat {
          home ? scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y : (stage.top(5_950) ?? 9_999) - (scroll.adjustedContentInset.top > 80 ? 94 : 73)
        }
        if order == "the change first" { change?(stage.journal) }
        if order == "the change a turn before" { change?(stage.journal); await turn() }
        stage.said = []; let began = CACurrentMediaTime()
        if home {
          withAnimation(.easeOut(duration: 0.48)) { stage.proxy?.scrollTo("today", anchor: .bottom) }
        } else {
                    withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo(5_950, anchor: .top) }
        }
        if order == "the change a turn after" { await turn(); change?(stage.journal) }
        if order == "the way first" { change?(stage.journal) }
        var frame = 0, steps = 0, was = scroll.contentOffset.y, tall = scroll.contentSize.height, there = -1
        await Ticks.run {
          _ = afterThisCommit {
            let now = scroll.contentOffset.y, grew = scroll.contentSize.height - tall
            if abs(now - was) > 0.5, abs(now - was - grew) > 0.5 { steps += 1 }
            (was, tall) = (now, scroll.contentSize.height)
            if there < 0, abs(apart()) < 1.5 { there = Int((CACurrentMediaTime() - began) * 1_000) }
          }
          stage.window.setNeedsLayout(); frame += 1; return frame < 100
        }
        await stage.settle(1_300)
        if abs(apart()) >= 1.5 { off += 1 }
        runs.append("\(Int(apart()))/\(steps)/\(there)\(stage.said.contains { $0.0 == "animating" } ? "" : "!")")
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("GLIDES \(home ? "home" : "to a near page"), \(order), \(name): \(off) of \(count) off; points off/steps/ms to the place, ! never animating: " + runs.joined(separator: " "))
    } } }
    exit(0)
  }
  if CommandLine.arguments.contains("CLOCKS") {
        for (name, sets, glides) in [("a glide of SwiftUI's", true, true), ("a glide SwiftUI has lost", false, true), ("a glide home", true, false)] { for at in [1, 8, 20] {
      var runs: [String] = [], off = 0
      for _ in 1...2 {
        Gate.isOpen.withLock { $0 = true }
        let stage = Stage(scene, 40); await stage.settle(500)
        let scroll = stage.scroll; stage.said = []
        let page = 350; var path: [Int] = []
        if !glides { scroll.contentOffset.y -= 700; await stage.settle(200) }
        if glides { _ = page } else { _ = page }
        if sets { withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo(glides ? AnyHashable(page) : AnyHashable("today"), anchor: glides ? .top : .bottom) } }
        var frame = 0, from: CGFloat = 0
        await Ticks.run {
          if frame == at { from = scroll.contentOffset.y; stage.said.append(("clock", CACurrentMediaTime())); beginning(stage) }
          if [2, 9, 12, 16, 21, 25, 35, 50, 80, 120, 200, 320].contains(frame) { path.append(Int(scroll.contentOffset.y + scroll.adjustedContentInset.top)) }
          stage.window.setNeedsLayout(); frame += 1; return frame < 330
        }
        await stage.settle(1_500)
        let ends = Int(scroll.contentOffset.y + scroll.adjustedContentInset.top); if ends != 0 { off += 1 }
        runs.append("\(Int(from + scroll.adjustedContentInset.top)) to \(ends) \(stage.said.map { $0.0 }.joined(separator: " ")) by \(path.map(String.init).joined(separator: " "))")
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("CLOCKS on \(name) at frame \(at): \(off) of 2 off; from the beginning, before and at last, and what was said: " + runs.joined(separator: " | "))
    } }
    exit(0)
  }
  if CommandLine.arguments.contains("TWO") {
    func glide(_ stage: Stage, to page: Int) {
      if page == 0 { withAnimation(.easeOut(duration: 0.48)) { stage.proxy?.scrollTo(AnyHashable("today"), anchor: .bottom) }; return }
      _ = page
      withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo(AnyHashable(page), anchor: .top) }
    }
    for (first, second) in [(370, 0), (0, 350), (370, 350)] { for at in [-1, 3, 12, 20, 40] {
      var ends: [String] = []
      for _ in 1...3 {
        Gate.isOpen.withLock { $0 = true }
        let stage = Stage(scene, 40); await stage.settle(500)
        let scroll = stage.scroll
        if first == 0 { scroll.contentOffset.y -= 700; await stage.settle(200) }
        if at >= 0 { glide(stage, to: first) } else if first > 0 { scroll.contentOffset.y -= 300; await stage.settle(100) }
        var frame = 0
        await Ticks.run { if frame == max(at, 0) { glide(stage, to: second) }; stage.window.setNeedsLayout(); frame += 1; return frame < 170 }
        await stage.settle(300)
        ends.append(String(Int(scroll.contentOffset.y)))
        stage.window.isHidden = true; stage.window.rootViewController = nil
      }
      print("TWO \(second == 0 ? "home" : "a near page"), asked for \(at < 0 ? "alone" : "at frame \(at) of a glide \(first == 0 ? "home" : "to a near page")"): stands at \(ends.joined(separator: " "))")
    } }
    exit(0)
  }
  if CommandLine.arguments.contains("ASKS") {
    let asked = ProcessInfo.processInfo.environment, count = Int(asked["REPS"] ?? "") ?? 14, pages = Int(asked["PAGES"] ?? "") ?? 120, alone = asked["ALONE"] == "yes"
    print("ASKS \(alone ? "SwiftUI alone" : "1.0's stack"), \(pages) pages")
    let changes: [(String, ((Journal) -> Void)?)] = [("nothing changes", nil), ("an older page comes in", { $0.pages.insert(Page(id: 1, height: 1_700), at: 0) }), ("the page above today's grows", { $0.pages[$0.pages.count - 2].height += 30 }), ("a page far above goes", { $0.pages.remove(at: 4) })]
    for way in ["a near glide", "a cut far away", "the glide home"] { for order in ["in the same turn, the way first", "in the same turn, the change first", "the change a turn before", "the change a turn after"] {
      var all = 0, allOff = 0
      for (name, change) in changes {
        if change == nil, order != "in the same turn, the way first" { continue }
        let home = way == "the glide home", page = way == "a near glide" ? pages * 10 - 50 : 300
        var ends: [String] = [], off = 0
        for _ in 1...(home ? max(1, count / 3) : count) {
          Gate.isOpen.withLock { $0 = true }
          let stage = Stage(scene, pages); await stage.settle(400)
          let scroll = stage.scroll
          if home { scroll.contentOffset.y -= 700; await stage.settle(200) }
          func turn() async { await withCheckedContinuation { left in DispatchQueue.main.async { left.resume() } } }
          if order == "in the same turn, the change first" { change?(stage.journal) }
          if order == "the change a turn before" { change?(stage.journal); await turn() }
          if home {
            withAnimation(.easeOut(duration: 0.48)) { stage.proxy?.scrollTo("today", anchor: .bottom) }
          } else {
            withAnimation(way == "a near glide" ? .easeInOut(duration: 0.35) : nil) { stage.proxy?.scrollTo(page, anchor: .top) }
          }
          if order == "the change a turn after" { await turn(); change?(stage.journal) }
          if order == "in the same turn, the way first" { change?(stage.journal) }
          var was = scroll.contentOffset.y, still = 0, frames = 0
          await Ticks.run {
            still = scroll.contentOffset.y == was ? still + 1 : 0
            was = scroll.contentOffset.y
            stage.window.setNeedsLayout(); frames += 1; return still < (alone ? 50 : 80) && frames < 400
          }
          let apart = home ? scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height - scroll.contentOffset.y : (stage.top(page) ?? 9_999) - (scroll.adjustedContentInset.top > 80 ? 94 : 73)
          if abs(apart) >= 1.5 { off += 1; ends.append(String(Int(apart))) }
          stage.window.isHidden = true; stage.window.rootViewController = nil
        }
        let asked = home ? max(1, count / 3) : count
        if change != nil { all += asked; allOff += off }
        print("  ASKS \(way), \(order), \(name): \(off) of \(asked) off" + (ends.isEmpty ? "" : ", by " + ends.joined(separator: " ")))
      }
      print("ASKS \(way), \(order): \(allOff) of \(all) off")
    } }
    exit(0)
  }
  // The canvas leaves its end by 40 points as an older page comes in above.
  if CommandLine.arguments.contains("LEAVES") {
    for _ in 1...5 {
      let stage = Stage(scene, 600); await stage.settle(900)
      let scroll = stage.scroll, tall = scroll.contentSize.height, page = 5_990, stood = stage.top(page)
      scroll.contentOffset.y -= 40; stage.journal.pages.insert(Page(id: 1, height: 1_700), at: 0)
      await stage.settle(300)
      print("LEAVES its end by 40, an older page above: canvas \(Int(scroll.contentSize.height - tall)) taller, off by \(number(stage.top(page).flatMap { now in stood.map { now - $0 - 40 } }))")
      stage.window.isHidden = true; stage.window.rootViewController = nil
    }
    exit(0)
  }
  await situation("REST at the end", from: { _ in nil }, lands: 10, frames: 60, ends: atEnd)
  await situation("REST in the middle", from: { $0.contentSize.height * 0.5 }, lands: 10, frames: 60)
  await situation("REST near the beginning", from: { _ in 2_000 }, lands: 10, frames: 60)
  for step in [CGFloat(8), 40, 400, 1_500] { await situation("ROLL up \(Int(step)) a frame", from: { $0.contentSize.height * 0.6 }, lands: 15, frames: 80, step: step) }
  for step in [CGFloat(8), 40, 400, 1_500] { await situation("ROLL down \(Int(step)) a frame", from: { $0.contentSize.height * 0.2 }, lands: 15, frames: 80, step: -step) }
  await situation("FAR up 3000 a frame", from: { $0.contentSize.height * 0.95 }, lands: 5, frames: 68, step: 3_000)
  await situation("FAR up 20000 a frame", from: { $0.contentSize.height * 0.95 }, lands: 2, frames: 36, step: 20_000)
  // The heights are all true from the start; an older page of 1,700 points comes in above at one frame of the short glide.
  if CommandLine.arguments.contains("OLDER700") {
    for lands in [0, 1, 2, 3, 5, 8] { for _ in 1...5 {
      let stage = Stage(scene, 600); await stage.settle(700)
      let scroll = stage.scroll, tall = scroll.contentSize.height; var ends: [Int] = [], frame = 0, bare = 0
      let end = tall + scroll.adjustedContentInset.bottom - scroll.bounds.height
      stage.leads(to: 5_950, glides: true)
      await Ticks.run {
        if frame == lands { stage.journal.pages.insert(Page(id: 1, height: 1_700), at: 0) }
        _ = afterThisCommit { ends.append(Int(end + (scroll.contentSize.height - tall) - scroll.contentOffset.y)); bare += stage.bare > 0 ? 1 : 0 }
        stage.window.setNeedsLayout(); frame += 1; return frame < 40
      }
      await stage.settle(200)
      print("OLDER at \(lands): grew \(Int(scroll.contentSize.height - tall)), bare \(bare), ends at \(number(stage.top(5_950))); from the end \(ends.prefix(26).map(String.init).joined(separator: " "))")
      stage.window.isHidden = true; stage.window.rootViewController = nil
    } }
    exit(0)
  }
  if CommandLine.arguments.contains("GLIDE700") {
    for lands in [0, 1, 2, 3, 5, 8, 12, 16, 20, 30] { for _ in 1...4 {
      await situation("GLIDE700 lands \(lands)", from: { _ in nil }, lands: lands, frames: 70, go: { $0.leads(to: 5_950, glides: true) }, ends: at(5_950))
    } }
    exit(0)
  }
  for lands in [0, 8, 25] { await situation("CLOCK, the heights after \(lands) frames", from: { _ in nil }, lands: lands, frames: 150, go: beginning, ends: atTop) }
  await situation("CLOCK from 3,000, after 8 frames", from: { _ in 3_000 }, lands: 8, frames: 150, go: beginning, ends: atTop)
  for lands in [0, 8] {
    await situation("ECHO cut to page 1500, after \(lands) frames", from: { _ in nil }, lands: lands, frames: 80, go: { $0.leads(to: 1_500, glides: false) }, ends: at(1_500))
    await situation("ECHO glides to page 1500, after \(lands) frames", from: { _ in nil }, lands: lands, frames: 110, go: { $0.leads(to: 1_500, glides: true) }, ends: at(1_500))
    await situation("ECHO glides 700 up, after \(lands) frames", from: { _ in nil }, lands: lands, frames: 110, go: { $0.leads(to: 5_950, glides: true) }, ends: at(5_950))
    await situation("HOME glides to today, after \(lands) frames", from: { $0.contentSize.height * 0.3 }, lands: lands, frames: 110, go: { stage in withAnimation(.easeInOut(duration: 0.35)) { stage.proxy?.scrollTo("today", anchor: .bottom) } }, ends: atEnd)
    await situation("UIKit's way to the beginning, after \(lands) frames", from: { _ in nil }, lands: lands, frames: 110, go: { $0.scroll.setContentOffset(CGPoint(x: 0, y: -$0.scroll.adjustedContentInset.top), animated: true) }, ends: atTop)
  }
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
    DispatchQueue.global().asyncAfter(deadline: .now() + (Double(ProcessInfo.processInfo.environment["LIMIT"] ?? "") ?? 130)) { print("out of time"); exit(3) }
    UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(AppDelegate.self))
  }
}

import SwiftUI
import UIKit
import Synchronization

nonisolated struct PageRoom: Equatable, Sendable { let day: LocalDay; let tall: CGFloat; func height(in width: CGFloat) -> CGFloat { tall + 32 } }

struct Page: Identifiable, Equatable { let id: Int; var height: CGFloat; var day: LocalDay { LocalDay(n: id) } }

@MainActor @Observable final class Journal {
  var pages: [Page]
  var foot: CGFloat = 400
  var band = false
  init(_ count: Int) { pages = (1...count).map { Page(id: $0 * 10, height: 60 + CGFloat($0 * 37 % 200)) } }
}

final class Words: UITextView {}

struct Mark: UIViewRepresentable {
  let id: Int
  static var made = 0
  func makeUIView(context: Context) -> Words {
    Self.made += 1
    let view = Words(); view.isScrollEnabled = false; view.isEditable = false; view.tag = id
    view.text = "Page \(id). " + String(repeating: "Then it rained for an hour. ", count: id % 12); view.backgroundColor = .clear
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
    if !journal.pages.isEmpty { stack.onDisappear { canvas.places.last.withLock { $0 = [] } } }
  }
  var stack: some View {
    PageStack(rooms: journal.pages.map { PageRoom(day: $0.day, tall: $0.height) }, places: canvas.places) {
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
    ScrollView {
      VStack(alignment: .leading, spacing: 40) {
        Pages(journal: journal, canvas: canvas)
        Mark(id: 9999).frame(height: journal.foot)
      }.padding(.top, 50).background { CanvasGround(canvas: canvas) }
    }
    .onScrollGeometryChange(for: CGRect.self) { $0.visibleRect } action: { stage.asked += 1; canvas.scrolled(to: $1) }
    .defaultScrollAnchor(.bottom)
    .defaultScrollAnchor(.bottom, for: .alignment)
    .defaultScrollAnchor(nil, for: .sizeChanges)
    .safeAreaInset(edge: .bottom, spacing: 0) { Color.gray.frame(height: journal.band ? 340 : 60) }
    .onAppear { stage.canvas = canvas }
  }
}

@MainActor final class Stage {
  let window: UIWindow
  let journal: Journal
  var host: UIViewController!
  var canvas: CanvasStand?
  var asked = 0
  // Every state the window was committed in: where the page asked for stood, and how much of the screen's pages lacked their words.
  var watched: Int?
  var film: [(y: CGFloat?, bare: Int, at: Double)] = []
  var observer: CFRunLoopObserver?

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
  func take() { guard host != nil else { return }; film.append((watched.flatMap(top), bare, CACurrentMediaTime())) }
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

@MainActor func play(_ scene: UIWindowScene) async {
  let count = Int(CommandLine.arguments.dropFirst().first ?? "60")!
  let stage = Stage(scene, count), journal = stage.journal
  await stage.settle()
  let scroll = stage.scroll
  print("  opening: \(stage.film.count) commits, bare \(stage.film.map(\.bare).reduce(into: [Int]()) { if $0.last != $1 { $0.append($1) } }), \(stage.all(stage.host.view).filter { $0 is Words }.count) with words, \(Mark.made) made, at \(Int(scroll.contentOffset.y)) of \(Int(scroll.contentSize.height + scroll.adjustedContentInset.bottom - 844))")

  stage.watched = 9999
  await stage.change("at the end, an older page comes in") { journal.pages.insert(Page(id: 5, height: 500), at: 0) }
  await stage.change("at the end, the last page grows") { journal.pages[journal.pages.count - 1].height += 120 }
  await stage.change("at the end, it grows again") { journal.pages[journal.pages.count - 1].height += 120 }
  await stage.change("at the end, a page goes") { journal.pages.remove(at: 7) }
  await stage.change("at the end, the band comes") { journal.band = true }
  await stage.change("at the end, the band goes") { journal.band = false }

  for (name, speed) in [("a drag up, 2,400 points a second", 40.0), ("a fling, 12,000 a second", 200.0), ("a flight, 60,000 a second", 1000.0)] {
    let end = scroll.contentOffset.y; stage.film = []; stage.asked = 0
    scroll.delegate?.scrollViewWillBeginDragging?(scroll)
    let began = Date(); var frames = 0
    while scroll.contentOffset.y > end * 0.4, frames < 240 { scroll.contentOffset.y -= speed; frames += 1; try? await Task.sleep(for: .milliseconds(16)) }
    scroll.delegate?.scrollViewDidEndDragging?(scroll, willDecelerate: false)
    print("  \(name): \(frames) frames of \(Int(Date().timeIntervalSince(began) * 1000) / max(1, frames)) ms, commits \(stage.film.count), with a bare page \(stage.film.filter { $0.bare > 0 }.count), asked \(stage.asked)")
    if name != "a flight, 60,000 a second" { scroll.contentOffset.y = end; await stage.settle() }
  }
  await stage.settle()
  let seen = stage.all(stage.host.view).filter { $0 is Words }.filter { let y = $0.convert($0.bounds, to: stage.window).minY; return y > 100 && y < 700 }.map(\.tag).min()!
  stage.watched = seen
  let index = { journal.pages.firstIndex { $0.id == seen }! }
  await stage.change("in the middle, page \(seen), an older page comes in") { journal.pages.insert(Page(id: 4, height: 500), at: 0) }
  await stage.change("one comes in just above") { journal.pages.insert(Page(id: seen - 15, height: 300), at: index() - 1) }
  await stage.change("a page above grows") { journal.pages[2].height += 200 }
  await stage.change("a page above goes") { journal.pages.remove(at: 1) }
  await stage.change("two come in and one goes") { journal.pages.remove(at: 3); journal.pages.insert(Page(id: 3, height: 90), at: 0); journal.pages.insert(Page(id: 2, height: 700), at: 0) }
  await stage.change("today grows") { journal.foot += 200 }
  await stage.change("a page below grows") { journal.pages[journal.pages.count - 1].height += 200 }
  await stage.change("the band comes") { journal.band = true }
  await stage.change("the band goes") { journal.band = false }
  await stage.change("the band comes and an older page with it") { journal.band = true; journal.pages.insert(Page(id: 1, height: 400), at: 0) }
  await stage.change("the band goes and a page above grows") { journal.band = false; journal.pages[0].height += 130 }
  await stage.change("the band comes with motion and an older page with it") { withAnimation(.easeOut(duration: 0.3)) { journal.band = true }; journal.pages.insert(Page(id: 0, height: 400), at: 0) }
  await stage.change("the band goes") { journal.band = false }
  await stage.change("larger text: every page half as tall again") { for index in journal.pages.indices { journal.pages[index].height *= 1.5 }; journal.foot *= 1.5 }

  // Today's page of three screens, read in its middle, then written at its end.
  journal.foot = 2600; await stage.settle()
  scroll.contentOffset.y = scroll.contentSize.height - 1900; await stage.settle()
  stage.watched = 9999
  await stage.change("in the middle of today's page, an older page comes in") { journal.pages.insert(Page(id: -1, height: 400), at: 0) }
  await stage.change("the page above it grows") { journal.pages[journal.pages.count - 1].height += 90 }
  scroll.contentOffset.y = scroll.contentSize.height + scroll.adjustedContentInset.bottom - 844; await stage.settle()
  await stage.change("at the end, the band comes and an older page with it") { journal.band = true; journal.pages.insert(Page(id: -2, height: 400), at: 0) }
  await stage.change("at the end, today grows by a line and the last page by 90") { journal.foot += 24; journal.pages[journal.pages.count - 1].height += 90 }
  await stage.change("at the end, the band goes and a page above grows") { journal.band = false; journal.pages[0].height += 130 }
  await stage.change("at the end, larger text") { for index in journal.pages.indices { journal.pages[index].height *= 1.2 }; journal.foot *= 1.2 }
  print("  ends \(Int(scroll.contentOffset.y)) of \(Int(scroll.contentSize.height + scroll.adjustedContentInset.bottom - 844))")

  // Three hundred points from the end, a page above goes that is taller than that.
  journal.foot = 600; await stage.settle()
  scroll.contentOffset.y = scroll.contentSize.height + scroll.adjustedContentInset.bottom - 844 - 300; await stage.settle()
  await stage.change("300 from the end, a page of 400 above goes") { journal.pages.removeFirst() }
  await stage.change("300 from the end, a page above of 400 comes") { journal.pages.insert(Page(id: -9, height: 400), at: 0) }

  // Every earlier page goes under a reader in the middle of today's page, and others come in.
  let kept = journal.pages; journal.foot = 2600; await stage.settle()
  scroll.contentOffset.y = scroll.contentSize.height - 1500; await stage.settle()
  stage.watched = 9999
  await stage.change("in the middle of today's page, all \(kept.count) pages go") { journal.pages = [] }
  await stage.change("the first page comes") { journal.pages = [Page(id: 5000, height: 300)] }
  await stage.change("it goes again") { journal.pages = [] }
  await stage.change("all come") { journal.pages = kept }
  journal.foot = 600; await stage.settle()

  // A glide of the canvas's own, and an older page in the middle of it.
  scroll.contentOffset.y = scroll.contentSize.height / 2; await stage.settle()
  for turn in 1...8 {
    let set = scroll.contentOffset.y, goal = set - 700
    scroll.setContentOffset(CGPoint(x: 0, y: goal), animated: true)
    var way: [Int] = []
    for frame in 0..<45 {
      if frame == 3 + turn { journal.pages.insert(Page(id: -10 - turn, height: 400), at: 0) }
      way.append(Int(scroll.contentOffset.y - set)); try? await Task.sleep(for: .milliseconds(12))
    }
    print("  a glide of −700, an older page of 472 at frame \(3 + turn), ends \(way.last! + 700 - 472) from its goal")
    scroll.contentOffset.y += 700; await stage.settle()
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
    DispatchQueue.global().asyncAfter(deadline: .now() + 75) { print("out of time"); exit(3) }
    UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(AppDelegate.self))
  }
}

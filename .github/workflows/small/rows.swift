import SwiftUI
import UIKit
import Synchronization

// What a year of rows costs by the way they are mounted: rows.app <variant> <count>
nonisolated struct PageRoom: Equatable, Sendable { let day: LocalDay; let words: String
  nonisolated(unsafe) static var asked = 0
  nonisolated(unsafe) static var took = 0.0
  nonisolated(unsafe) static var widths: [Int: (rooms: Int, ms: Double)] = [:]
  func height(in width: CGFloat) -> CGFloat { let at = CACurrentMediaTime(); defer { let ms = (CACurrentMediaTime() - at) * 1000; Self.asked += 1; Self.took += ms / 1000; Self.widths[Int(width), default: (0, 0)].rooms += 1; Self.widths[Int(width)]!.ms += ms }; return Room(text: words).height(width - 48) + 32 }
}
nonisolated struct Page: Identifiable, Equatable { let id: Int; let text: String; var height: CGFloat; var day: LocalDay { LocalDay(n: id) } }

@MainActor @Observable final class Near { var isNear = false }

@MainActor @Observable final class Journal {
  var pages: [Page]
  var sheetDay: Int?
  var echoes: [Int: Int] = [:]
  @ObservationIgnored var nearOf: [Int: Near] = [:]
  func near(_ id: Int) -> Near { if let near = nearOf[id] { return near }; let near = Near(); nearOf[id] = near; return near }
  init(_ count: Int) {
    pages = (1...count).map { n in
      let long = Int(ProcessInfo.processInfo.environment["PARTS"] ?? "0")!
      let text = long > 0 ? "Page \(n). " + (0..<long).map { _ in String(repeating: "Then it rained for an hour. ", count: 6) }.joined(separator: "\n\n") : "Page \(n). " + String(repeating: "Then it rained for an hour. ", count: [3, 20, 1, 12, 0, 9, 6][n % 7])
      let height = (text as NSString).boundingRect(with: CGSize(width: 342, height: 1e6), options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: [.font: UIFont.systemFont(ofSize: 17)], context: nil).height + 8
      return Page(id: n, text: text, height: height)
    }
  }
}

struct Words: UIViewRepresentable {
  let text: String
  func makeUIView(context: Context) -> UITextView {
    let view = UITextView(); view.isScrollEnabled = false; view.isEditable = false; view.backgroundColor = .clear; view.textContainerInset = .zero
    view.font = .systemFont(ofSize: 17); view.text = text
    return view
  }
  func updateUIView(_ view: UITextView, context: Context) {}
  func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? { proposal.replacingUnspecifiedDimensions() }
}

struct Menu: ViewModifier {
  let page: Page
  @State private var asks = false
  @Environment(\.dynamicTypeSize) private var typeSize
  func body(content: Content) -> some View {
    content.contextMenu { Button("Copy", systemImage: "doc.on.doc") {}; Section { Button("Delete", role: .destructive) { asks = true } } } preview: { Text(page.text).padding() }
      .accessibilityActions { Button("Copy") {}; Button("Delete") { asks = true } }
      .confirmationDialog("Delete?", isPresented: $asks, titleVisibility: .visible) { Button("Delete Page", role: .destructive) {} } message: { Text("You can’t undo this.") }
      .onChange(of: asks) { _, _ in }
  }
}

struct DateRow: View {
  let journal: Journal
  let page: Page
  var body: some View {
    HStack(spacing: 6) {
      Text("WED \(page.id) SEP").font(.caption2.monospacedDigit()).tracking(0.7).foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle()).modifier(Menu(page: page)).accessibilityIdentifier("d\(page.id)").padding(.vertical, -11)
      if journal.sheetDay == page.id { Text("3") }
    }.frame(minHeight: 22)
  }
}
struct Far: View {
  let page: Page
  var body: some View { Color.clear.accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityLabel("Page \(page.id)").accessibilityValue(page.text).accessibilityIdentifier("b\(page.id)") }
}

struct Row: View {
  let journal: Journal
  let page: Page
  let way: String
  var isNear = false
  var body: some View {
    switch way {
    case "every":
      frame { DateRow(journal: journal, page: page); Words(text: page.text).frame(height: page.height) }
    case "set":
      frame { DateRow(journal: journal, page: page); Group { if isNear { Words(text: page.text) } else { Far(page: page) } }.frame(height: page.height) }
    case "own":
      frame { DateRow(journal: journal, page: page); OwnWords(near: journal.near(page.id), page: page) }
    case "own-under":
      frame { DateRow(journal: journal, page: page); Color.clear.frame(height: page.height).overlay { OwnSwap(near: journal.near(page.id), page: page) } }
    case "whole-set":
      if isNear { frame { DateRow(journal: journal, page: page); Words(text: page.text).frame(height: page.height) } } else { Far(page: page).frame(height: 32 + page.height).id(page.id) }
    case "whole-under":
      Color.clear.frame(height: 32 + page.height).overlay(alignment: .top) { Whole(journal: journal, near: journal.near(page.id), page: page) }.id(page.id)
    default: // whole-own
      WholeOwn(journal: journal, near: journal.near(page.id), page: page, way: way).id(page.id)
    }
  }
  func frame(@ViewBuilder _ parts: () -> some View) -> some View {
    VStack(alignment: .leading, spacing: 10) { parts() }.padding(.horizontal, 24).contentShape(Rectangle()).onTapGesture {}
      .accessibilityElement(children: .contain).accessibilityIdentifier("p\(page.id)").id(page.id)
  }
}
struct OwnWords: View { let near: Near; let page: Page; var body: some View { Group { if near.isNear { Words(text: page.text) } else { Far(page: page) } }.frame(height: page.height) } }
struct OwnSwap: View { let near: Near; let page: Page; var body: some View { if near.isNear { Words(text: page.text) } else { Far(page: page) } } }
struct Whole: View {
  let journal: Journal; let near: Near; let page: Page
  var body: some View {
    if near.isNear {
      VStack(alignment: .leading, spacing: 10) { DateRow(journal: journal, page: page); Words(text: page.text).frame(height: page.height) }.padding(.horizontal, 24).contentShape(Rectangle()).onTapGesture {}
        .accessibilityElement(children: .contain).accessibilityIdentifier("p\(page.id)")
    } else { Far(page: page) }
  }
}
nonisolated struct Room: Layout {
  let text: String; var over: CGFloat = 0
  func height(_ width: CGFloat) -> CGFloat { (text as NSString).boundingRect(with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: [.font: UIFont.systemFont(ofSize: 17)], context: nil).height + 8 }
  func makeCache(subviews: Subviews) -> [CGFloat: CGFloat] { [:] }
  func updateCache(_ cache: inout [CGFloat: CGFloat], subviews: Subviews) {}
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout [CGFloat: CGFloat]) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    if cache[width] == nil { cache[width] = height(width) }
    let row = subviews.first.map { max(22, max(44, $0.sizeThatFits(.unspecified).height) - 22) + 10 } ?? 0
    return CGSize(width: width, height: cache[width]! + row)
  }
  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout [CGFloat: CGFloat]) {}
}
// The page's place as the app has it, and two cheaper ones.
struct Stamp: View {
  let day: Int
  static let zero = Date(timeIntervalSince1970: 1_700_000_000)
  var body: some View {
    let noon = Self.zero.addingTimeInterval(Double(day) * 86_400), style = Date.FormatStyle(locale: .init(identifier: "de_DE"), timeZone: .gmt)
    Text("\(noon.formatted(style.weekday(.abbreviated))) \(noon.formatted(style.day())) \(noon.formatted(style.month(.abbreviated)))".uppercased(with: Locale(identifier: "de_DE"))).font(.caption2.monospacedDigit()).tracking(0.7).foregroundStyle(.secondary)
  }
}
struct Count: View {
  let journal: Journal; let day: Int
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @ScaledMetric(relativeTo: .caption) var capsule = 22.0
  @State private var visible = false
  var body: some View { if let count = journal.echoes[day] { Text("\(count)").padding(.horizontal, 7).frame(minWidth: capsule, minHeight: capsule).frame(minWidth: 44, minHeight: 44).onScrollVisibilityChange { visible = $0 } } }
}
struct Place: View {
  var journal: Journal! = nil
  let page: Page; let way: String
  var body: some View {
    Group {
      switch way {
      case "place-app":
        VStack(alignment: .leading, spacing: 10) {
          HStack(spacing: 6) { Text(verbatim: " ").font(.caption2.monospacedDigit()).frame(minHeight: 44).padding(.vertical, -11) }.frame(minHeight: 22)
          Room(text: page.text) {}
        }
      case "place-real", "place-real-shown":
        VStack(alignment: .leading, spacing: 10) {
          Group {
            HStack(spacing: 6) {
              Stamp(day: page.id).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).padding(.vertical, -11)
              Count(journal: journal, day: page.id).padding(.vertical, -11)
            }.frame(minHeight: 22)
          }.opacity(way == "place-real" ? 0 : 1)
          Room(text: page.text) {}
        }
      case "place-one": Room(text: page.text) { Text(verbatim: " ").font(.caption2.monospacedDigit()) }
      case "place-fixed": Color.clear.frame(height: page.height + 32)
      default: Room(text: page.text) {}.padding(.top, 32)
      }
    }.padding(.horizontal, 24).accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityLabel("Page \(page.id)").accessibilityValue(page.text).accessibilityIdentifier("b\(page.id)")
  }
}
struct WholeOwn: View {
  let journal: Journal; let near: Near; let page: Page; var way = ""
  var body: some View { if way.hasPrefix("place") { if near.isNear { Whole(journal: journal, near: near, page: page) } else if way == "place-mute" { Room(text: page.text) {}.padding(.top, 32).padding(.horizontal, 24) } else if way == "place-one-word" { Room(text: page.text) {}.padding(.top, 32).padding(.horizontal, 24).accessibilityElement().accessibilityLabel(Text(verbatim: page.text)) } else if way == "place-bare" { Color.clear.frame(height: page.height + 32) } else { Place(journal: journal, page: page, way: way) } } else { old } }
  @ViewBuilder var old: some View { if near.isNear { Whole(journal: journal, near: near, page: page) } else { Far(page: page).frame(height: 32 + page.height) } }
}

// Only the mounted pages are views; the others are heights alone.
nonisolated struct OldStack: Layout {
  let days: [LocalDay]
  let spacing: CGFloat
  let places: PageStack.Places
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width, page = ProposedViewSize(width: width, height: nil)
    let heights = subviews.reduce(0) { $0 + $1.sizeThatFits(page).height }
    return CGSize(width: width, height: heights + spacing * CGFloat(max(0, subviews.count - 1)))
  }
  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let page = ProposedViewSize(width: bounds.width, height: nil)
    var y: CGFloat = 0, placed: [PagePlace] = []
    for (day, subview) in zip(days, subviews) {
      subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + y), proposal: page)
      placed.append(PagePlace(day: day, top: y, bottom: y + subview.sizeThatFits(page).height))
      y = placed[placed.count - 1].bottom + spacing
    }
    places.last.withLock { $0 = placed }
  }
}
nonisolated struct Exact: Layout {
  final class Heights: Sendable { let known = Mutex<[Int: (String, CGFloat, CGFloat)]>([:]) }
  let pages: [Page]; let mounted: [Int]?; let spacing: CGFloat; let places: PageStack.Places; let heights: Heights
  func tops(_ width: CGFloat) -> [PagePlace] {
    heights.known.withLock { known in
      var y: CGFloat = 0
      return pages.map { page in
        if known[page.id].map({ $0.1 != width || $0.0 != page.text }) ?? true { known[page.id] = (page.text, width, Room(text: page.text).height(width - 48) + 32) }
        let top = y; y += known[page.id]!.2 + spacing
        return PagePlace(day: page.day, top: top, bottom: y - spacing)
      }
    }
  }
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width, tops = tops(width)
    if subviews.isEmpty { places.last.withLock { $0 = tops } }
    return CGSize(width: width, height: tops.last?.bottom ?? 0)
  }
  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let tops = tops(bounds.width), of = mounted == nil ? [:] : Dictionary(uniqueKeysWithValues: tops.map { ($0.day.n, $0) })
    for (n, subview) in subviews.enumerated() { let place = mounted == nil ? tops[n] : of[mounted![n]]!; subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + place.top), proposal: ProposedViewSize(width: bounds.width, height: place.bottom - place.top)) }
    places.last.withLock { $0 = tops }
  }
}
@MainActor @Observable final class NearSet { var near: Set<Int> = [] }

struct OfApp: View {
  let journal: Journal; let near: PageNearness; let page: Page
  var body: some View {
    if near.isNear { Row(journal: journal, page: page, way: "every") }
    else { Color.clear.accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityIdentifier("b\(page.id)").accessibilityLabel(Text(verbatim: "Page \(page.id)")).accessibilityValue(Text(verbatim: page.text)) }
  }
}
struct NearOr: View {
  let journal: Journal; let near: Near; let page: Page; let spoken: Bool
  var body: some View {
    if near.isNear { Row(journal: journal, page: page, way: "every") }
    else if spoken { Color.clear.accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityIdentifier("b\(page.id)").accessibilityLabel(Text(verbatim: "Page \(page.id)")).accessibilityValue(Text(verbatim: page.text)) }
    else { Color.clear }
  }
}
struct Pages: View {
  let journal: Journal; let canvas: CanvasStand; let way: String; let stage: Stage
  var body: some View {
    if way == "app" {
      PageStack(rooms: journal.pages.map { PageRoom(day: $0.day, words: $0.text) }, places: canvas.places) {
        ForEach(journal.pages) { OfApp(journal: journal, near: canvas.nearness(of: $0.day), page: $0).id($0.id) }
      }
    } else if way == "exact" {
      let mounted = journal.pages.filter { stage.nearSet.near.contains($0.id) }
      Exact(pages: journal.pages, mounted: mounted.map(\.id), spacing: 40, places: canvas.places, heights: stage.heights) {
        ForEach(mounted) { Row(journal: journal, page: $0, way: "every") }
      }
    } else if way.hasPrefix("exact-") {
      Exact(pages: journal.pages, mounted: nil, spacing: 40, places: canvas.places, heights: stage.heights) {
        ForEach(journal.pages) { NearOr(journal: journal, near: journal.near($0.id), page: $0, spoken: way == "exact-spoken") }
      }
    } else if way == "lazy" {
      LazyVStack(alignment: .leading, spacing: 40) { ForEach(journal.pages) { Row(journal: journal, page: $0, way: "every") } }.scrollTargetLayout()
    } else {
      OldStack(days: journal.pages.map(\.day), spacing: 40, places: canvas.places) {
        ForEach(journal.pages) { page in Row(journal: journal, page: page, way: way, isNear: way.hasSuffix("set") && canvas.near.contains(page.day)) }
      }
    }
  }
}
struct Canvas: View {
  let journal: Journal; let way: String; let stage: Stage
  @State var canvas = CanvasStand()
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 40) { Pages(journal: journal, canvas: canvas, way: way, stage: stage); Color.yellow.frame(height: 400) }
        .padding(.top, 50).background { CanvasGround(canvas: canvas) }
    }
    .onScrollGeometryChange(for: CGRect.self) { $0.visibleRect } action: {
      canvas.scrolled(to: $1)
      guard !way.hasSuffix("set"), way != "lazy", way != "every", way != "app" else { return }
      let days = Set(canvas.near.map(\.n))
      if way == "exact" { if stage.nearSet.near != days { stage.nearSet.near = days }; return }
      for id in days.subtracting(stage.near) { journal.near(id).isNear = true }
      for id in stage.near.subtracting(days) { journal.near(id).isNear = false }
      stage.near = days
    }
    .defaultScrollAnchor(.bottom).defaultScrollAnchor(.bottom, for: .alignment).defaultScrollAnchor(nil, for: .sizeChanges)
  }
}

@MainActor final class Stage {
  let nearSet = NearSet(), heights = Exact.Heights()
  var near: Set<Int> = [], busy = 0.0, woke = 0.0, turns: [Double] = [], observers: [CFRunLoopObserver] = [], host: UIViewController!, window: UIWindow
  static func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
  static func memory() -> Int {
    var info = task_vm_info_data_t(), count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    _ = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
    return Int(info.phys_footprint / 1_000_000)
  }
  init(_ scene: UIWindowScene) {
    window = UIWindow(windowScene: scene); window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
    let wakes = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue, true, .min) { _, _ in MainActor.assumeIsolated { self.woke = Self.now() } }
    let sleeps = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, .max) { _, _ in MainActor.assumeIsolated { let turn = Self.now() - self.woke; self.busy += turn; self.turns.append(turn); self.woke = Self.now() } }
    observers = [wakes!, sleeps!]
    for observer in observers { CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes) }
  }
  func all(_ view: UIView) -> [UIView] { view.subviews.flatMap { [$0] + all($0) } }
  func run(_ way: String, _ count: Int) async {
    let journal = Journal(count)
    try? await Task.sleep(for: .milliseconds(300))
    let was = Self.memory()
    (busy, turns, woke) = (0, [], Self.now())
    host = UIHostingController(rootView: Canvas(journal: journal, way: way, stage: self)); window.rootViewController = host; window.isHidden = false
    try? await Task.sleep(for: .milliseconds(1_500))
    let scroll = all(host.view).compactMap { $0 as? UIScrollView }.first { !($0 is UITextView) }!
    let views = all(host.view)
    print(String(format: "%-12@ %4d opening %6.0f ms busy, longest %5.0f, +%d MB, %d text views of %d views", way as NSString, count, busy, turns.max() ?? 0, Self.memory() - was, views.filter { $0 is UITextView }.count, views.count))
    if way == "app" { print("measured \(PageRoom.asked) rooms in \(Int(PageRoom.took * 1000)) ms, by width \(PageRoom.widths.map { "\($0.key): \($0.value.rooms) in \(Int($0.value.ms)) ms" })") }
    (busy, turns) = (0, [])
    var frames: [Double] = []
    for _ in 0..<180 {
      let before = busy
      scroll.contentOffset.y -= 40
      try? await Task.sleep(for: .milliseconds(16)); frames.append(busy - before)
    }
    var arrivals: [Double] = [], most: [Double] = []
    let times = Int(ProcessInfo.processInfo.environment["ARRIVALS"] ?? "8")!
    for n in 1...times {
      (busy, turns, woke) = (0, [], Self.now())
      journal.pages.insert(Page(id: -n, text: "An older page.", height: 30), at: 0)
      try? await Task.sleep(for: .milliseconds(250)); arrivals.append(busy); most.append(turns.max() ?? 0)
    }
    if let margin = ProcessInfo.processInfo.environment["MARGIN"] { print("margin \(margin)", terminator: " ") }
    print(String(format: "%-12@      an older page comes in: %5.1f ms busy, longest %5.1f", way as NSString, arrivals.sorted()[times / 2], most.sorted()[times / 2]))
    let sorted = frames.sorted()
    print(String(format: "%-12@      a drag: frame median %5.1f ms, ninety %5.1f, most %5.1f, whole %5.0f, over 8 ms %d of %d, %d MB, text views %d", way as NSString, sorted[90], sorted[162], sorted[179], frames.reduce(0, +), frames.filter { $0 > 8 }.count, frames.count, Self.memory(), all(host.view).filter { $0 is UITextView }.count))
  }
}
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var stage: Stage?
  func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
    stage = Stage(scene as! UIWindowScene)
    if let margin = ProcessInfo.processInfo.environment["MARGIN"] { _ = margin }
    Task { await stage!.run(CommandLine.arguments[1], Int(CommandLine.arguments[2])!); exit(0) }
  }
}
@main final class App: UIResponder, UIApplicationDelegate {
  func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: nil, sessionRole: session.role); configuration.delegateClass = SceneDelegate.self; return configuration
  }
}

import SwiftUI
import UIKit
import SyncEngine
import SyncStore

nonisolated enum OnboardingPage: Int, CaseIterable {
  case windmill, roadmap, journal, gym
  var name: String { ["windmill", "roadmap", "journal", "gym"][rawValue] }
  var eyebrow: LocalizedStringResource? { [nil, "Roadmap", "Journal", "Gym"][rawValue] }
  var title: LocalizedStringResource { ["Three ways to grow.", "Map what you’re learning.", "A page a night.", "Log the set."][rawValue] }
  var message: LocalizedStringResource {
    ["A skill tree, a journal and a workout log under one roof. You can start without an account.",
     "Plant a goal as a tree of steps. Each one you finish opens the next, and you watch it grow.",
     "End the day with a line or a page, in your own words. Nothing is graded or shared.",
     "Two taps a set, and next time your numbers are already there."][rawValue]
  }
  var location: Location? { [nil, .web, .app, .app][rawValue] }
  // A square stained-glass picture whose inscribed circle is the picture, and what it shows as VoiceOver reads it.
  var picture: String { ["onboarding/golden-hour", "onboarding/dusk", "onboarding/deep-night", "onboarding/dawn"][rawValue] }
  var scene: LocalizedStringResource {
    ["A traveller walks a winding path toward a windmill at sunset.",
     "A picker reaches for ripe fruit on a tree at dusk.",
     "A writer at a table, writing by candlelight under the moon.",
     "A lifter raises a barbell from the floor at dawn."][rawValue]
  }
  // The lead rim of every first-run picture: these roundels, and the windows and rows of Where to start?.
  static let rim = Color("onboarding/rim")

  // Where a page's room lives, as its tag says it: the app in hand wears the brand, the web the neutral capsule.
  nonisolated enum Location {
    case web, app
    var label: LocalizedStringResource { self == .web ? "On the web" : "In this app" }
    var ink: Color { self == .app ? ShellPalette.brand : ShellPalette.inkDim }
    var ground: Color { self == .app ? ShellPalette.brandWash : ShellPalette.raised }
    var edge: Color { self == .app ? ShellPalette.brand : ShellPalette.lineStrong }
  }

  // Every page's column, between 24 pt gutters: a 9 pt top inset, the picture, a 26 pt gap, the text block (eyebrow,
  // title, body, tag) and a 16 pt foot.
  static let gutter: CGFloat = 24
  static let topInset: CGFloat = 9
  static let gap: CGFloat = 26
  static let foot: CGFloat = 16
  static let fullPicture: CGFloat = 346
  static let floor: CGFloat = 150
  static let accessiblePicture: CGFloat = 260

  // One picture size on every page, the height the tallest text block leaves: full down to a 150 pt floor, never wider than the
  // column, or 260 pt after the text at the accessibility sizes. Nothing cuts a sentence: a page whose words don't fit scrolls.
  // A pager not yet laid out has no column, and its picture no size.
  static func layout(width: CGFloat, height: CGFloat, textBlocks: [OnboardingPage: CGFloat], accessible: Bool)
    -> (picture: CGFloat, scrolling: Set<OnboardingPage>) {
    let column = max(0, width - 2 * gutter)
    let rooms = textBlocks.mapValues { height - topInset - gap - $0 - foot }
    let picture = accessible ? min(column, accessiblePicture) : min(fullPicture, column, max(floor, rooms.values.min() ?? .infinity))
    return (picture, Set(rooms.filter { $0.value < picture }.keys))
  }
}

// Device history is checked before the model enters the view tree.
enum OnboardingLaunch {
  static let shownKey = "windmillIntroductionShown"
  static func shouldPresent(model: AppModel, deepLink: Bool) throws -> Bool {
    guard !model.preferences.bool(forKey: shownKey) else { return false }
    defer { model.preferences.set(true, forKey: shownKey) }
    guard !deepLink, model.account == nil, !model.journal.readFailed, model.welcome,
          !model.journal.dirty, model.journal.room?.stance == .empty, model.journal.room?.days.isEmpty == true,
          !model.preferences.bool(forKey: "journalOpened"),
          model.preferences.string(forKey: "lastRoom") == nil, !model.gym.hasData, !model.gym.readFailed,
          !model.preferences.bool(forKey: "keepDismissed") else { return false }
    if let runtime = model.runtime {
      guard !runtime.hadInstallHistory, runtime.tokens.accounts().isEmpty, runtime.revocations.accounts().isEmpty else { return false }
      // One anon replica that holds no entry, no row and no device row, each asked of the store without reading one.
      return try runtime.storageRead { tx in
        guard let device = try tx.deviceMeta() else { throw StoreError.noDevice }
        let replicas = try tx.replicaIDs()
        guard device.meta.pendingSignIn == nil, replicas.count == 1, try tx.meta(of: replicas[0])?.state == .anon,
              try tx.outboxTally(of: replicas[0]).isEmpty, try !tx.holdsRows(replicas[0]),
              let held = try tx.replica(replicas[0], entries: .init(), journal: .unread) else { return false }
        return held.deviceRows.values.allSatisfy { $0.isEmpty }
      }
    }
    return true
  }
}

final class OnboardingLaunchDelegate: NSObject, UIApplicationDelegate {
  var deepLink = false
  func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
    deepLink = options?[.url] != nil || options?[.userActivityDictionary] != nil
    return true
  }
  // A quick action that launches Windmill is a door the person chose, so it opens past the introduction.
  func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                   options: UIScene.ConnectionOptions) -> UISceneConfiguration {
    if let item = options.shortcutItem, let action = QuickAction(item) { deepLink = true; QuickActionHandler.perform(action) }
    let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
    configuration.delegateClass = QuickActionSceneDelegate.self
    return configuration
  }
}

struct OnboardingScreen: View {
  let replay: Bool
  let telemetry: any Telemetry
  let finish: () -> Void
  @State var page = OnboardingPage.windmill
  @State var settles = 0
  @State var exited = false
  @State var pageSize = CGSize.zero
  @State var textBlocks: [OnboardingPage: CGFloat] = [:]
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @Environment(\.dynamicTypeSize) var typeSize
  var properties: [String: String] { ["page": page.name, "presentation": replay ? "replay" : "first_launch"] }

  var body: some View {
    GeometryReader { geometry in
      VStack(spacing: 0) {
        // Where Skip can't stand on one line beside the wordmark, in a long language or at large text, the mark stands alone.
        ViewThatFits(in: .horizontal) {
          topRow(wordmark: true)
          topRow(wordmark: false)
        }.frame(minHeight: RoomSpace.controlHeight).padding(.horizontal, 24).padding(.top, 4)
        VStack(spacing: 0) {
          let layout = OnboardingPage.layout(width: pageSize.width, height: pageSize.height, textBlocks: textBlocks,
                                             accessible: typeSize.isAccessibilitySize)
          let measured = textBlocks.count == OnboardingPage.allCases.count && pageSize.height > 0
          TabView(selection: $page) {
            ForEach(OnboardingPage.allCases, id: \.self) { item in
              let scrolls = layout.scrolling.contains(item)
              ScrollView {
                // A page draws once every page's words are measured, so its first frame already holds the shared picture size.
                if measured {
                  VStack(spacing: OnboardingPage.gap) {
                    if !typeSize.isAccessibilitySize { picture(item, size: layout.picture) }
                    words(item)
                    if typeSize.isAccessibilitySize { picture(item, size: layout.picture) }
                  }.frame(maxWidth: .infinity)
                    .padding(.horizontal, OnboardingPage.gutter).padding(.top, OnboardingPage.topInset).padding(.bottom, OnboardingPage.foot)
                }
              }.scrollDisabled(!scrolls).scrollBounceBehavior(.basedOnSize).modifier(SoftEdge(.bottom, active: scrolls))
                .tag(item).accessibilityElement(children: .contain).accessibilitySortPriority(60)
            }
          }.tabViewStyle(.page(indexDisplayMode: .never))
            .indexViewStyle(.page(backgroundDisplayMode: .never))
            .onGeometryChange(for: CGSize.self) { $0.size } action: { pageSize = $0 }
            // Every page's words, laid out at the column width whether or not the pager has built their pages yet.
            .background {
              ZStack {
                ForEach(OnboardingPage.allCases, id: \.self) { item in
                  words(item).fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { textBlocks[item] = $0 }
                }
              }.padding(.horizontal, OnboardingPage.gutter).hidden().accessibilityHidden(true).allowsHitTesting(false)
            }
            .accessibilityElement(children: .contain).accessibilitySortPriority(70)
          OnboardingPageControl(page: $page, change: changePage)
            .frame(width: 100, height: 36).accessibilitySortPriority(20)
        }.accessibilityElement(children: .contain).accessibilitySortPriority(70)
        Button {
          if page == .gym { exit(skipped: false) }
          else { changePage(OnboardingPage(rawValue: page.rawValue + 1)!) }
        } label: {
          Text(page == .gym ? replay ? "Done" : "Get started" : "Next")
            .font(ShellType.action).frame(maxWidth: .infinity, minHeight: 38)
        }.buttonStyle(RoomPrimaryStyle(room: .shell)).padding(.horizontal, 24).padding(.top, 14).padding(.bottom, 16)
          .accessibilityIdentifier("onboarding-next").accessibilitySortPriority(10)
      }.frame(width: geometry.size.width, height: geometry.size.height).accessibilityElement(children: .contain)
    }.background(ShellPalette.canvas.ignoresSafeArea())
      .onChange(of: page, initial: true) { telemetry.event("onboarding_screen_viewed", properties: properties) }
      // A page that stays put for 320 ms has settled, and the phone ticks once.
      .task(id: page) {
        do { try await Task.sleep(for: .milliseconds(320)) } catch { return }
        settles += 1
      }
      .sensoryFeedback(.selection, trigger: settles)
      .onDisappear { if replay && !exited { telemetry.event("onboarding_finished", properties: properties) } }
  }

  // The first page's identity, and Skip on every page of a first run but the last.
  func topRow(wordmark: Bool) -> some View {
    HStack {
      if page == .windmill {
        HStack(spacing: 10) {
          Image("OnboardingBrandMark").resizable().frame(width: 42.45, height: 44).accessibilityHidden(true)
          if wordmark { Text("Windmill").font(.system(size: 30, weight: .bold)).foregroundStyle(ShellPalette.brand).accessibilityHidden(true) }
        }.accessibilityElement(children: .ignore).accessibilityLabel("Windmill").accessibilityIdentifier("onboarding-identity").accessibilitySortPriority(90)
      }
      Spacer(minLength: 4)
      if !replay && page != .gym {
        Button("Skip") {
          exit(skipped: true)
        }.font(ShellType.action).foregroundStyle(ShellPalette.ink).buttonStyle(.plain)
          .padding(.horizontal, 16).frame(minHeight: RoomSpace.controlHeight)
          .accessibilityIdentifier("onboarding-exit").accessibilitySortPriority(80)
      }
    }
  }

  // The picture clipped round under a 3 pt lead rim, which covers its outer edge so no canvas shows between them. At the
  // standard sizes it leads the page; at the accessibility sizes it follows the words, which open each page.
  func picture(_ item: OnboardingPage, size: CGFloat) -> some View {
    Image(item.picture, label: Text(item.scene)).resizable().interpolation(.high)
      .clipShape(Circle())
      .overlay(Circle().strokeBorder(OnboardingPage.rim, lineWidth: 3))
      .frame(width: size, height: size)
      .accessibilityIdentifier("onboarding-picture").accessibilitySortPriority(30)
  }

  // A page's words, centred under its picture: the room's eyebrow, the title, the body and where the room lives.
  func words(_ item: OnboardingPage) -> some View {
    VStack(spacing: 10) {
      if let eyebrow = item.eyebrow {
        HStack(spacing: 8) {
          Circle().fill(item == .roadmap ? RoadmapPalette.kind("terracotta") : item == .journal ? JournalPalette.lamp : GymPalette.accent).frame(width: 7, height: 7).accessibilityHidden(true)
          Text(String(localized: eyebrow).uppercased(with: .app)).font(ShellType.caption).foregroundStyle(ShellPalette.inkDim)
            .accessibilityIdentifier("onboarding-eyebrow").accessibilitySortPriority(70)
        }
      }
      BalancedLines {
        Text(item.title).foregroundStyle(ShellPalette.ink).multilineTextAlignment(.center)
          .accessibilityIdentifier("onboarding-title").accessibilityAddTraits(.isHeader).accessibilitySortPriority(60)
        BalancedLines.widestWord(of: item.title)
      }.font(ShellType.display).tracking(0.2)
      BalancedLines {
        Text(item.message).foregroundStyle(ShellPalette.inkDim).multilineTextAlignment(.center)
          .accessibilityIdentifier("onboarding-body").accessibilitySortPriority(50)
        BalancedLines.widestWord(of: item.message)
      }.font(ShellType.body).tracking(-0.3)
      if let location = item.location {
        Text(location.label).font(ShellType.caption).foregroundStyle(location.ink).multilineTextAlignment(.center)
          .padding(.horizontal, 10).padding(.vertical, 5)
          .background(location.ground, in: Capsule())
          .overlay(Capsule().stroke(location.edge, lineWidth: 1))
          .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-tag").accessibilitySortPriority(40)
      }
    }
  }

  func exit(skipped: Bool) {
    guard !exited else { return }
    exited = true
    telemetry.event(skipped ? "onboarding_skipped" : "onboarding_finished", properties: properties)
    finish()
  }

  func changePage(_ next: OnboardingPage) {
    if reduceMotion { page = next }
    else { withAnimation { page = next } }
  }
}

// Centred text set at the narrowest width that keeps the lines the column gives it, so they come out near-equal rather
// than ending on a stub; its height, and so every size the page takes from it, stays the column's. The width never goes
// below the text's widest word, which the second subview measures, so balancing splits no word the column leaves whole.
struct BalancedLines: Layout {
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    subviews.first?.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil)) ?? .zero
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    guard let text = subviews.first else { return }
    let widestWord = subviews.dropFirst().first?.sizeThatFits(.unspecified).width ?? 0
    let width = Self.narrowest(column: bounds.width, widestWord: widestWord) { text.sizeThatFits(ProposedViewSize(width: $0, height: nil)).height }
    text.place(at: CGPoint(x: bounds.midX, y: bounds.minY), anchor: .top, proposal: ProposedViewSize(width: width, height: bounds.height))
  }

  // The text one word a line, unseen: as wide as its widest word. A no-break space or hyphen keeps its words one.
  static func widestWord(of text: LocalizedStringResource) -> some View {
    Text(String(localized: text).replacing(" ", with: "\n")).hidden().accessibilityHidden(true)
  }

  // A binary search, between the column and the wider of half the column and the widest word, for the narrowest width
  // at which the text stands as tall as at the column itself, to within half a point.
  static func narrowest(column: CGFloat, widestWord: CGFloat, height: (CGFloat) -> CGFloat) -> CGFloat {
    let lines = height(column)
    var wide = column, narrow = max(column / 2, widestWord)
    while wide - narrow > 0.5 {
      let middle = (wide + narrow) / 2
      if height(middle) > lines + 0.5 { narrow = middle } else { wide = middle }
    }
    return wide
  }
}

// The native control also supplies an adjustable VoiceOver element after the picture.
struct OnboardingPageControl: UIViewRepresentable {
  @Binding var page: OnboardingPage
  let change: (OnboardingPage) -> Void
  func makeUIView(context: Context) -> UIPageControl {
    let control = UIPageControl()
    control.numberOfPages = 4
    control.addTarget(context.coordinator, action: #selector(Coordinator.changed(_:)), for: .valueChanged)
    control.accessibilityIdentifier = "onboarding-page-control"
    return control
  }
  func updateUIView(_ control: UIPageControl, context: Context) {
    control.currentPage = page.rawValue
    control.currentPageIndicatorTintColor = UIColor(ShellPalette.ink)
    control.pageIndicatorTintColor = UIColor(ShellPalette.inkResting)
    control.accessibilityLabel = String(localized: "Page \(page.rawValue + 1) of 4", locale: .app, comment: "The introduction's page control: Page 2 of 4")
    context.coordinator.change = change
  }
  func makeCoordinator() -> Coordinator { Coordinator(change: change) }
  final class Coordinator: NSObject {
    var change: (OnboardingPage) -> Void
    init(change: @escaping (OnboardingPage) -> Void) { self.change = change }
    @objc func changed(_ sender: UIPageControl) { if let page = OnboardingPage(rawValue: sender.currentPage) { change(page) } }
  }
}

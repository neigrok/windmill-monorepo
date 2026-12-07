import SwiftUI
import UIKit
import SyncEngine
import SyncStore

nonisolated enum OnboardingPage: Int, CaseIterable {
  case windmill, roadmap, journal, gym
  var name: String { ["windmill", "roadmap", "journal", "gym"][rawValue] }
  var eyebrow: LocalizedStringResource? { [nil, "Roadmap", "Journal", "Gym"][rawValue] }
  var title: LocalizedStringResource { ["Three ways to grow.", "Map what you're learning.", "A page a night.", "Log the set."][rawValue] }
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
  static let floor: CGFloat = 220
  static let accessiblePicture: CGFloat = 260

  // Nothing cuts a sentence: the picture takes the height the text block leaves it, from full down to a 220 pt floor and never
  // wider than the column, and at the accessibility sizes stands at 260 pt after the text; a page that still does not fit scrolls.
  static func layout(width: CGFloat, height: CGFloat, textBlock: CGFloat, accessible: Bool) -> (picture: CGFloat, scrolls: Bool) {
    let column = width - 2 * gutter
    let room = height - topInset - gap - textBlock - foot
    if accessible { return (min(column, accessiblePicture), room < accessiblePicture) }
    return (min(fullPicture, column, max(floor, room)), room < floor)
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
  @State var pageHeight = CGFloat.infinity
  @State var textBlocks: [OnboardingPage: CGFloat] = [:]
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @Environment(\.dynamicTypeSize) var typeSize
  var properties: [String: String] { ["page": page.name, "presentation": replay ? "replay" : "first_launch"] }

  var body: some View {
    GeometryReader { geometry in
      VStack(spacing: 0) {
        HStack {
          if page == .windmill {
            HStack(spacing: 10) {
              Image("OnboardingBrandMark").resizable().frame(width: 42.45, height: 44).accessibilityHidden(true)
              Text("Windmill").font(.system(size: 30, weight: .bold)).foregroundStyle(ShellPalette.brand).accessibilityHidden(true)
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
        }.frame(minHeight: RoomSpace.controlHeight).padding(.horizontal, 24).padding(.top, 4)
        VStack(spacing: 0) {
          TabView(selection: $page) {
            ForEach(OnboardingPage.allCases, id: \.self) { item in
              let layout = OnboardingPage.layout(width: geometry.size.width, height: pageHeight, textBlock: textBlocks[item] ?? 0,
                                                 accessible: typeSize.isAccessibilitySize)
              ScrollView {
                VStack(spacing: OnboardingPage.gap) {
                  if !typeSize.isAccessibilitySize { picture(item, size: layout.picture) }
                  VStack(spacing: 10) {
                    if let eyebrow = item.eyebrow {
                      HStack(spacing: 8) {
                        Circle().fill(item == .roadmap ? RoadmapPalette.kind("terracotta") : item == .journal ? JournalPalette.lamp : GymPalette.accent).frame(width: 7, height: 7).accessibilityHidden(true)
                        Text(String(localized: eyebrow).uppercased(with: .app)).font(ShellType.caption).foregroundStyle(ShellPalette.inkDim)
                          .accessibilityIdentifier("onboarding-eyebrow").accessibilitySortPriority(70)
                      }
                    }
                    Text(item.title).font(ShellType.display).tracking(0.2).foregroundStyle(ShellPalette.ink).multilineTextAlignment(.center)
                      .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-title").accessibilityAddTraits(.isHeader).accessibilitySortPriority(60)
                    Text(item.message).font(ShellType.body).tracking(-0.3).foregroundStyle(ShellPalette.inkDim).multilineTextAlignment(.center)
                      .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-body").accessibilitySortPriority(50)
                    if let location = item.location {
                      Text(location.label).font(ShellType.caption).foregroundStyle(location.ink).multilineTextAlignment(.center)
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(location.ground, in: Capsule())
                        .overlay(Capsule().stroke(location.edge, lineWidth: 1))
                        .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-tag").accessibilitySortPriority(40)
                    }
                  }.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { textBlocks[item] = $0 }
                  if typeSize.isAccessibilitySize { picture(item, size: layout.picture) }
                }.frame(maxWidth: .infinity)
                  .padding(.horizontal, OnboardingPage.gutter).padding(.top, OnboardingPage.topInset).padding(.bottom, OnboardingPage.foot)
              }.scrollDisabled(!layout.scrolls).scrollBounceBehavior(.basedOnSize).modifier(SoftEdge(.bottom, active: layout.scrolls))
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { pageHeight = $0 }
                .tag(item).accessibilityElement(children: .contain).accessibilitySortPriority(60)
            }
          }.tabViewStyle(.page(indexDisplayMode: .never))
            .indexViewStyle(.page(backgroundDisplayMode: .never))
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

  // The picture clipped round under a 3 pt lead rim, which covers its outer edge so no canvas shows between them. At the
  // standard sizes it leads the page; at the accessibility sizes it follows the words, which open each page.
  func picture(_ item: OnboardingPage, size: CGFloat) -> some View {
    Image(item.picture, label: Text(item.scene)).resizable()
      .clipShape(Circle())
      .overlay(Circle().strokeBorder(Color("onboarding/rim"), lineWidth: 3))
      .frame(width: size, height: size)
      .accessibilityIdentifier("onboarding-picture").accessibilitySortPriority(30)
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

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
    ["One account keeps them together. You can start without one.",
     "Your goal as a skill tree. Each step opens the next, and you watch it grow.",
     "Write a line or a page, in your own words. Nothing is graded or shared.",
     "Two taps a set, and next time your numbers are already there."][rawValue]
  }
  var location: LocalizedStringResource? { [nil, "On the web", "In this app", "In this app"][rawValue] }
  var example: LocalizedStringResource {
    ["Example of three rooms: Roadmap, Journal, Gym",
     "Example of a skill tree: Learn to sail, three steps open, three locked",
     "Example of a journal page: yesterday above, tonight below, mood and energy unasked",
     "Example of a set being logged: squat, 100 kilograms for 5"][rawValue]
  }

  // A page's column: its top inset, the glimpse, a 26 pt gap, the text block (eyebrow, title, body, tag) and a 16 pt foot.
  var topInset: CGFloat { self == .windmill ? 16 : 6 }
  static let gap: CGFloat = 26
  static let foot: CGFloat = 16
  static let floor: CGFloat = 220
  var glimpseHeight: CGFloat { self == .windmill ? 320 : 340 }

  // Nothing cuts a sentence: the glimpse takes the height the text block leaves it, from full down to a 220 pt floor, and
  // at the accessibility sizes stands at 260 pt after the text; a page that still does not fit scrolls.
  func layout(height: CGFloat, textBlock: CGFloat, accessible: Bool) -> (glimpse: CGFloat, scrolls: Bool) {
    let room = height - topInset - Self.gap - textBlock - Self.foot
    if accessible { return (260, room < 260) }
    return (min(glimpseHeight, max(Self.floor, room)), room < Self.floor)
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
  @State var settled: OnboardingPage?
  @State var visit = UUID()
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
              Text("Windmill").font(OnboardingSpecimenType.wordmark).foregroundStyle(ShellPalette.brand).accessibilityHidden(true)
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
              let layout = item.layout(height: pageHeight, textBlock: textBlocks[item] ?? 0, accessible: typeSize.isAccessibilitySize)
              ScrollView {
                VStack(alignment: .leading, spacing: OnboardingPage.gap) {
                  if !typeSize.isAccessibilitySize { glimpse(item, height: layout.glimpse) }
                  VStack(alignment: .leading, spacing: 10) {
                    if let eyebrow = item.eyebrow {
                      HStack(spacing: 8) {
                        Circle().fill(item == .roadmap ? OnboardingSpecimen.clayKind : item == .journal ? JournalPalette.lamp : GymPalette.accent).frame(width: 7, height: 7).accessibilityHidden(true)
                        Text(String(localized: eyebrow).uppercased(with: .app)).font(ShellType.caption).foregroundStyle(ShellPalette.inkDim)
                          .accessibilityIdentifier("onboarding-eyebrow").accessibilitySortPriority(70)
                      }
                    }
                    Text(item.title).font(ShellType.display).tracking(0.2).foregroundStyle(ShellPalette.ink)
                      .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-title").accessibilityAddTraits(.isHeader).accessibilitySortPriority(60)
                    Text(item.message).font(ShellType.body).tracking(-0.3).foregroundStyle(ShellPalette.inkDim)
                      .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-body").accessibilitySortPriority(50)
                    if let location = item.location {
                      Text(location).font(ShellType.caption).foregroundStyle(item == .journal ? ShellPalette.brand : ShellPalette.inkDim)
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(item == .journal ? ShellPalette.brandWash : ShellPalette.raised, in: Capsule())
                        .overlay(Capsule().stroke(item == .journal ? ShellPalette.brand : ShellPalette.lineStrong, lineWidth: 1))
                        .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("onboarding-tag").accessibilitySortPriority(40)
                    }
                  }.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { textBlocks[item] = $0 }
                  if typeSize.isAccessibilitySize { glimpse(item, height: layout.glimpse) }
                }.padding(.horizontal, 24).padding(.top, item.topInset).padding(.bottom, OnboardingPage.foot)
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
      .onChange(of: page, initial: true) { _, value in
        settled = nil
        telemetry.event("onboarding_screen_viewed", properties: properties)
      }
      .task(id: page) {
        do { try await Task.sleep(for: .milliseconds(320)) } catch { return }
        settled = page; visit = UUID()
      }
      .sensoryFeedback(.selection, trigger: visit)
      .onDisappear { if replay && !exited { telemetry.event("onboarding_finished", properties: properties) } }
  }

  // At the standard sizes the glimpse leads the page; at the accessibility sizes it follows the text, which opens each page.
  func glimpse(_ item: OnboardingPage, height: CGFloat) -> some View {
    OnboardingGlimpse(page: item, active: settled == item, visit: visit)
      .frame(height: height)
      .accessibilityRepresentation {
        Text(item.example).accessibilityIdentifier("onboarding-glimpse").accessibilitySortPriority(30)
      }.accessibilitySortPriority(30)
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

// The native control also supplies an adjustable VoiceOver element after the glimpse.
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

import SwiftUI
import SyncEngine

@main
struct WindmillApp: App {
  @Environment(\.scenePhase) var scenePhase
  @State var model: AppModel?
  @State var failure: String?
  // The URLs the system handed the app before the model was ready, or that the launch named, which the model opens once it
  // is. SwiftUI hands an address the app claims on the site to `onOpenURL` as a URL, and Handoff from Safari hands one as
  // a browsing activity; both come to the one door a URL opens, as the Live Activity's workout does.
  @State var handed: [URL]
  // The locale every view formats in, read again when the phone's region or clock changes.
  @State var locale = Locale.app
  @UIApplicationDelegateAdaptor(AppDelegate.self) var appDelegate
  var launch: OnboardingLaunch { .current }
  let settings: AppSettings
  let telemetry: AppTelemetry
  let suite: String?
  let preferences: UserDefaults
  init() {
    OfflineFixture.install()
    let settings = AppSettings(bundle: .main)
    self.settings = settings
    _handed = State(initialValue: settings.roadmapLink.map { [$0] } ?? [])
    suite = settings.board.map { "board-\($0)" } ?? settings.scenario.map { "scenario-\($0)" }
    preferences = suite.map { UserDefaults(suiteName: $0)! } ?? .standard
    #if DEBUG
    let debug = true
    #else
    let debug = false
    #endif
    telemetry = WorkoutActivityIntentHandler.telemetry ?? AppTelemetry(info: settings.telemetryInfo, baseURL: settings.baseURL,
                             directory: URL.applicationSupportDirectory.appending(path: "WindmillTelemetry"), debug: debug)
    WorkoutActivityIntentHandler.telemetry = telemetry
    telemetry.event("app_started")
    // An open iOS 26 menu never lets UIKit animations settle, so XCTest would stall after every menu tap.
    if settings.automated && !YearProbe.moves { UIView.setAnimationsEnabled(false) }
    YearProbe.write("motion", UIView.areAnimationsEnabled)
  }
  // A unit-test host opens no runtime and draws nothing: each test builds its own model, runtime and window.
  static let hostsUnitTests = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil

  var body: some Scene {
    WindowGroup {
      if Self.hostsUnitTests { Color.clear } else { root }
    }
  }

  var root: some View {
    Group {
      if let model {
        if launch.presenting {
          OnboardingScreen(replay: false, telemetry: telemetry, finish: launch.finish)
        } else { RootScreen(model: model) }
      } else if let failure {
        ZStack { ShellPalette.canvas.ignoresSafeArea(); Text(failure).foregroundStyle(ShellPalette.ink).padding(24) }
      } else { ShellPalette.canvas.ignoresSafeArea() }
    }.background {
      WindowChrome(tint: windowTint, style: OnboardingFixture.appearance.map(UIUserInterfaceStyle.init)
        ?? (model?.appearance ?? AppModel.Appearance(preferences: preferences)).style)
    }
    .onOpenURL { url in
      launch.doorOpened()
      if let model { model.open(url) } else { handed.append(url) }
    }
    .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
      guard let url = activity.webpageURL else { return }
      launch.doorOpened()
      if let model { model.open(url) } else { handed.append(url) }
    }
    .onChange(of: scenePhase) { _, phase in
      model?.scenePhaseChanged(phase)
      if phase == .background { telemetry.event("app_backgrounded") }
      else if phase == .active { telemetry.event("app_foregrounded") }
    }
    .modifier(AppStartup(model: model))
    .modifier(StoreKitMessagesModifier(enabled: !settings.automated))
    // Every view formats its numbers, dates and plurals in the app's language, not the phone's, and in its calendar.
    .environment(\.locale, locale).environment(\.calendar, locale.calendar)
    .onReceive(NotificationCenter.default.publisher(for: NSLocale.currentLocaleDidChangeNotification)) { _ in locale = .readApp() }
    .task(id: scenePhase) {
      guard scenePhase == .active, model == nil else { return }
      await Task.yield()
      guard !Task.isCancelled else { return }
      do {
        let runtime = try WorkoutActivityIntentHandler.model?.runtime ?? OfflineFixture.runtime(settings: settings, telemetry: telemetry) ?? AppRuntime(settings: settings, telemetry: telemetry)
        if !settings.restoreBoard, let suite { preferences.removePersistentDomain(forName: suite) }
        AiServicesFixture.prepare(settings, preferences: preferences)
        let authenticationTime = settings.appleFixture == "hello-failure" ? Date() : nil
        let created = try WorkoutActivityIntentHandler.model ?? AppModel(runtime: runtime, preferences: preferences, telemetry: telemetry,
          authRetryNow: { authenticationTime ?? Date() })
        WorkoutActivityIntentHandler.model = created
        if let owed = created.discardOwed { _ = await created.discard(owed) }
        created.gym.startWorkoutActivity()
        if let board = settings.board, !settings.restoreBoard, !OnboardingFixture.prepare(board, model: created),
           await !ShellFixture.prepare(board, model: created) { await BoardFixture.prepare(board, model: created) }
        try await OfflineFixture.prepare(created)
        await CoachFixture.prepare(created.gym, signIn: true)
        if settings.board == nil && settings.scenario == nil || OnboardingFixture.decides(settings.board) { launch.decide(preferences: preferences) }
        await YearProbe.prepare(created, restored: settings.restoreBoard)
        for url in handed { created.open(url) }
        handed = []
        WorkoutActivityIntentHandler.present(created)
        QuickActionHandler.present(created)
        model = created
      } catch {
        failure = String(localized: "Couldn't open the journal on this phone. \(error.localizedDescription)",
                         comment: "The app could not start; the system's description of the error follows")
      }
    }
  }
}

extension WindmillApp {
  // The front room's accent: the shell's brand while You, Keep or Where to start? is in front.
  var windowTint: UIColor {
    guard let model, !launch.presenting, !model.welcome, model.sheet == nil else { return ShellPalette.uiBrand }
    switch model.selectedRoom {
    case .journal: return JournalPalette.uiLamp
    case .gym: return GymPalette.uiAccent
    case .roadmap: return RoadmapPalette.uiAccent
    }
  }
}

extension AppModel.Appearance {
  var style: UIUserInterfaceStyle {
    switch self {
    case .light: .light
    case .dark: .dark
    case .system: .unspecified
    }
  }
}

// The keyboard, selection, share sheet and status bar take the window's tint and appearance, outside the SwiftUI tree.
struct WindowChrome: UIViewRepresentable {
  let tint: UIColor
  let style: UIUserInterfaceStyle
  func makeUIView(context: Context) -> ChromeView { ChromeView() }
  func updateUIView(_ view: ChromeView, context: Context) {
    view.tint = tint; view.style = style
    view.apply()
  }
  final class ChromeView: UIView {
    var tint: UIColor?
    var style = UIUserInterfaceStyle.unspecified
    override func didMoveToWindow() { super.didMoveToWindow(); apply() }
    func apply() {
      guard let window else { return }
      if window.tintColor != tint { window.tintColor = tint }
      if window.overrideUserInterfaceStyle != style { window.overrideUserInterfaceStyle = style }
    }
  }
}

// Plain UIKit over whatever is in front: a view controller in the tree joins SwiftUI's focus graph and cycles on focus.
// The alert waits its turn behind a transition or another alert, and is recorded once it is on screen.
enum UpdateRequiredAlert {
  static func present(for model: AppModel) {
    guard model.updateAlert, let window = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).flatMap(\.windows)
            .first(where: \.isKeyWindow), var front = window.rootViewController else { return }
    while let next = front.presentedViewController, !next.isBeingDismissed { front = next }
    if let transition = front.transitionCoordinator {
      transition.animate(alongsideTransition: nil) { _ in present(for: model) }
      return
    }
    // An alert presents nothing and announces no dismissal, so the next look is a short wait away.
    if front is UIAlertController {
      Task { @MainActor in
        try? await Task.sleep(for: .milliseconds(250))
        present(for: model)
      }
      return
    }
    let alert = UIAlertController(title: String(localized: "Update required"), message: model.updateMessage, preferredStyle: .alert)
    alert.addAction(UIAlertAction(title: String(localized: "Keep working on this phone"), style: .cancel) { _ in model.keepWorkingWithoutUpdate() })
    let update = UIAlertAction(title: String(localized: "Get the update"), style: .default) { _ in
      model.getUpdate()
      UIApplication.shared.open(AppSettings.updateDestination) { model.updateOpened($0) }
    }
    alert.addAction(update); alert.preferredAction = update
    front.present(alert, animated: true) { model.updateAlertPresented() }
  }
}

// Scene changes may cancel launch gating, but must not interrupt account recovery.
struct AppStartup: ViewModifier {
  let model: AppModel?
  func body(content: Content) -> some View {
    content.task(id: model != nil) {
      guard let model else { return }
      await model.start()
      if model.runtime?.settings.scenario != nil { await AppScenario.run(model: model) }
    }
  }
}

struct RootScreen: View {
  @Bindable var model: AppModel
  @Environment(\.dynamicTypeSize) var typeSize
  @Environment(\.accessibilityVoiceOverEnabled) var voiceOver
  var body: some View {
    Group {
      if let restore = model.restore, !restore.opened { arrival(restore) }
      else if model.welcome { WhereToStart(model: model).onAppear { model.screenViewed("welcome") } }
      else if model.selectedRoom == .journal { if YearProbe.before { JournalScreenOf10(model: model.journal, app: model) } else { JournalScreen(model: model.journal, app: model, readAloud: voiceOver || YearProbe.aloud) } }
      else if model.selectedRoom == .roadmap, let roadmap = model.roadmap { RoadmapRoom(roadmap: roadmap, app: model) }
      else { GymRoom(gym: model.gym, app: model) }
    }
    .onChange(of: model.updateAlert, initial: true) { _, show in if show { UpdateRequiredAlert.present(for: model) } }
    .onChange(of: model.quickActions, initial: true) { _, actions in UIApplication.shared.shortcutItems = actions.map(\.shortcut) }
    .overlay(alignment: .bottom) {
      VStack(spacing: 0) {
        if model.updateOpenFailed && model.sheet == nil {
          UpdateFailure(model: model).padding(.bottom, RoomSpace.minimumTarget + 2 * RoomSpace.inset)
        }
      }.roomMotion(model.updateOpenFailed && model.sheet == nil)
    }
    .background {
      #if DEBUG && targetEnvironment(simulator)
      if model.runtime?.settings.scenario == "gym-e2e-conflict" {
        GymConflictFixtureStatus(model: model).frame(width: 1, height: 1).allowsHitTesting(false)
      }
      #endif
    }
    .sheet(isPresented: Binding(get: { model.sheet != nil && !model.roomSheetUp }, set: { if !$0 { model.closeSheet() } }), onDismiss: { model.dismissSheet() }) { AccountSheet(model: model) }
      .sheet(isPresented: Binding(get: { model.windmillOneOpen && model.account != nil && !model.authPaused && model.sheet == nil && !model.roomSheetUp }, set: { if !$0 { model.windmillOneOpen = false } })) { WindmillOneSheet(subscription: model.subscription) }
      .environment(\.dynamicTypeSize, model.runtime?.settings.board?.contains("AX3") == true ? .accessibility3 : typeSize)
  }
}

extension RootScreen {
  // 02c: one plain row a room, its real count climbing as records land, until the room last written to opens.
  func arrival(_ restore: SignInRestore) -> some View {
    GeometryReader { geo in
      List {
        Section {
          ForEach(restore.rooms, id: \.self) { room in
            LabeledContent {
              HStack(spacing: 10) {
                Text(restore.count(room)).foregroundStyle(ShellPalette.inkDim).monospacedDigit()
                if !restore.arrived.contains(room) { ProgressView().controlSize(.small) }
              }
            } label: {
              Label { Text(room.title).foregroundStyle(ShellPalette.ink) } icon: { Image(systemName: room.symbol).foregroundStyle(ShellPalette.inkDim) }
            }.accessibilityElement(children: .combine).accessibilityIdentifier("restore-" + room.rawValue)
          }
        } header: {
          VStack(alignment: .leading, spacing: 8) {
            Text(restore.eyebrow).font(ShellType.caption).foregroundStyle(ShellPalette.inkDim)
            Text("Bringing it back").font(ShellType.display).foregroundStyle(ShellPalette.ink)
            Text(restore.line).font(ShellType.body).foregroundStyle(ShellPalette.inkDim)
          }.textCase(nil).padding(.bottom, 12).accessibilityElement(children: .combine).accessibilityIdentifier("restore-head")
        }.listRowBackground(ShellPalette.card)
      }.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(ShellPalette.canvas)
        .contentMargins(.top, max(40, geo.size.height * 0.26), for: .scrollContent)
    }
  }
}

struct UpdateFailure: View {
  let model: AppModel
  var body: some View {
    RoomTransient(message: String(localized: "Couldn't open the update. Try again."), room: .shell, actionTitle: String(localized: "Dismiss"), actionSymbol: "xmark",
                  actionIdentifier: "update-failure-dismiss", action: model.dismissUpdateFailure, dismiss: model.dismissUpdateFailure)
      .accessibilityIdentifier("update-failure")
  }
}

// The room in front, drawn as its symbol and heard by its name: its menu holds every room, then You, which says under its
// name that syncing is paused while it waits on the person. It stays at the bar's size at every text size. Its label is a
// `Label`, which iOS 18 draws as a button of the bar's own; a bare image there takes a tap within 32 × 35 pt.
struct RoomMenu: View {
  @Bindable var app: AppModel
  var body: some View {
    Menu {
      Picker("Room", selection: Binding(get: { app.selectedRoom }, set: { app.switchRoom($0) })) {
        ForEach(AppModel.Room.allCases, id: \.self) { room in
          Label(room.title, systemImage: room.symbol).tag(room).accessibilityIdentifier("room-" + room.rawValue)
        }
      }.pickerStyle(.inline)
      Divider()
      Button(action: app.openYou) {
        Text("You")
        if app.syncingPaused { Text("Syncing paused") }
        Image(systemName: "person.crop.circle")
      }.heard(as: String(localized: "You"), over: app.syncingPaused ? String(localized: "Syncing paused") : nil)
        .disabled(app.gym.accountTransition).accessibilityIdentifier("you")
    } label: {
      Label(app.selectedRoom.title, systemImage: app.selectedRoom.symbol)
    }.accessibilityIdentifier("room-menu")
      .heldAtBarSize(Label(app.selectedRoom.title, systemImage: app.selectedRoom.symbol))
      .disabled(app.editorReadOnly)
  }
}

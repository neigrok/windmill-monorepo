import SwiftUI
import SyncEngine

@main
struct WindmillApp: App {
  @Environment(\.scenePhase) var scenePhase
  @State var model: AppModel?
  @State var failure: String?
  @State var introduction = false
  @State var launchLink = false
  @State var workoutLink = false
  // A roadmap's address on the site that came before the model was ready, which it follows once it is.
  @State var roadmapLink: URL?
  // The locale every view formats in, read again when the phone's region or clock changes.
  @State var locale = Locale.app
  @UIApplicationDelegateAdaptor(OnboardingLaunchDelegate.self) var launchDelegate
  let settings: AppSettings
  let telemetry: AppTelemetry
  let suite: String?
  let preferences: UserDefaults
  init() {
    OfflineFixture.install()
    let settings = AppSettings()
    self.settings = settings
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
    if settings.automated { UIView.setAnimationsEnabled(false) }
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
        if introduction {
          OnboardingScreen(replay: false, telemetry: telemetry) { introduction = false }
        } else { RootScreen(model: model) }
      } else if let failure {
        ZStack { ShellPalette.canvas.ignoresSafeArea(); Text(failure).foregroundStyle(ShellPalette.ink).padding(24) }
      } else { ShellPalette.canvas.ignoresSafeArea() }
    }.background {
      WindowChrome(tint: windowTint, style: OnboardingFixture.appearance.map(UIUserInterfaceStyle.init)
        ?? (model?.appearance ?? AppModel.Appearance(preferences: preferences)).style)
    }
    .onOpenURL { url in
      launchLink = true; introduction = false
      if url.scheme == "windmill", url.host == "workout" { workoutLink = true; model?.openActivityWorkout() }
    }
    .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
      launchLink = true; introduction = false
      guard let url = activity.webpageURL else { return }
      if let model { model.open(roadmapLink: url) } else { roadmapLink = url }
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
    .onReceive(NotificationCenter.default.publisher(for: NSLocale.currentLocaleDidChangeNotification)) { _ in locale = .app }
    .task(id: scenePhase) {
      guard scenePhase == .active, model == nil else { return }
      await Task.yield()
      guard !Task.isCancelled else { return }
      do {
        let runtime = try WorkoutActivityIntentHandler.model?.runtime ?? OfflineFixture.runtime(settings: settings, telemetry: telemetry) ?? AppRuntime(settings: settings, telemetry: telemetry)
        if !settings.restoreBoard, let suite { preferences.removePersistentDomain(forName: suite) }
        let authenticationTime = settings.appleFixture == "hello-failure" ? Date() : nil
        let created = try WorkoutActivityIntentHandler.model ?? AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime, telemetry: telemetry,
          authRetryNow: { authenticationTime ?? Date() })
        WorkoutActivityIntentHandler.model = created
        if let owed = created.discardOwed { _ = await created.discard(owed) }
        created.gym.startWorkoutActivity()
        var onboardingFixture = false
        if let board = settings.board, !settings.restoreBoard {
          onboardingFixture = OnboardingFixture.prepare(board, model: created)
          if !onboardingFixture, await !ShellFixture.prepare(board, model: created) { await BoardFixture.prepare(board, model: created) }
        }
        try await OfflineFixture.prepare(created)
        await CoachFixture.prepare(created.gym, signIn: true)
        if settings.board == nil && settings.scenario == nil || onboardingFixture {
          introduction = OnboardingLaunch.shouldPresent(preferences: created.preferences, deepLink: launchLink || launchDelegate.deepLink)
        }
        if workoutLink { created.openActivityWorkout() }
        if let roadmapLink { created.open(roadmapLink: roadmapLink) }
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
    guard let model, !introduction, !model.welcome, model.sheet == nil else { return ShellPalette.uiBrand }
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
  var body: some View {
    Group {
      if let restore = model.restore, !restore.opened { arrival(restore) }
      else if model.welcome { welcome.onAppear { model.screenViewed("welcome") } }
      else if model.selectedRoom == .journal { JournalScreen(model: model.journal, app: model) }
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
    .sheet(isPresented: Binding(get: { model.sheet != nil && !model.roomSheetUp }, set: { if !$0 { model.cancelAuthentication(); model.sheet = nil } }), onDismiss: { model.dismissSheet() }) { AccountSheet(model: model) }
      .sheet(isPresented: Binding(get: { model.buyWindmillOneSheet && model.account != nil && !model.authPaused && model.sheet == nil && !model.roomSheetUp }, set: { if !$0 { model.buyWindmillOneSheet = false } })) { WindmillOneBuySheet(subscription: model.subscription) }
      .environment(\.dynamicTypeSize, model.runtime?.settings.board?.contains("AX3") == true ? .accessibility3 : typeSize)
  }

  // With the Roadmap door the heading stands higher and names all three rooms (Shell 02a).
  var welcome: some View {
    let roadmapDoor = model.roadmap != nil
    return GeometryReader { geo in
      ZStack {
        ShellPalette.canvas.ignoresSafeArea()
        ScrollView {
          VStack(alignment: .leading, spacing: 0) {
            Color.clear.frame(height: max(40, geo.size.height * (roadmapDoor ? 0.10 : 0.18)))
            Text("WINDMILL").font(ShellType.caption).foregroundStyle(ShellPalette.inkDim).padding(.bottom, 8)
            Text("Where to start?").font(ShellType.display).foregroundStyle(ShellPalette.ink).padding(.bottom, 8)
            Text(roadmapDoor ? "Your roadmap, journal and training, no account needed." : "Your journal and training, no account needed.")
              .font(ShellType.body).foregroundStyle(ShellPalette.inkDim).padding(.bottom, roadmapDoor ? 62 : 24)
            VStack(spacing: 12) {
              RoomDoor(room: .journal, line: "Write tonight’s page") { model.openJournal() }
              RoomDoor(room: .gym, line: "Log today’s sets") { model.openRoom(.gym) }
              if roadmapDoor { RoomDoor(room: .roadmap, line: "See what’s up next") { model.openRoom(.roadmap) } }
            }.padding(.horizontal, -8)
            if model.canSignIn { Button("Sign in") { model.choose("keep", screen: "welcome"); model.sheet = .keep }.font(ShellType.action).foregroundStyle(ShellPalette.inkDim).frame(maxWidth: .infinity, minHeight: RoomSpace.controlHeight).padding(.top, 10) }
            if model.keptWork {
              Text("Changes you kept will return when you sign in to the same account.").font(ShellType.meta).foregroundStyle(ShellPalette.inkDim).padding(.top, 8)
            }
          }.padding(.horizontal, 24).padding(.bottom, 30).frame(minHeight: geo.size.height, alignment: .top)
        }
      }
    }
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

struct RoomDoor: View {
  let room: AppModel.Room
  let line: LocalizedStringResource
  let open: () -> Void
  var body: some View {
    let door = Colors(room)
    Button(action: open) {
      HStack {
        VStack(alignment: .leading, spacing: 6) {
          Image(systemName: room.symbol).foregroundStyle(door.accent).accessibilityHidden(true)
          Text(room.title).font(ShellType.title).foregroundStyle(door.ink)
          Text(line).font(ShellType.subheadline).foregroundStyle(door.inkDim)
        }
        Spacer()
        Image(systemName: "arrow.right").foregroundStyle(door.accent).frame(width: 40, height: 40).background(door.glow, in: Circle())
      }.padding(24).frame(maxWidth: .infinity, alignment: .leading).frame(minHeight: 140)
        .background {
          ZStack { door.ground; LinearGradient(colors: [.clear, door.glow], startPoint: .topLeading, endPoint: .bottomTrailing) }
            .clipShape(RoundedRectangle(cornerRadius: 28))
        }
        .overlay(RoundedRectangle(cornerRadius: 28).stroke(door.line, lineWidth: 1))
    }.buttonStyle(.plain).accessibilityIdentifier("open-" + room.rawValue)
  }

  // A door is drawn in its room's own colours: its ground and the line around it, its inks, and its accent with the glow.
  struct Colors {
    let ground: Color, line: Color, ink: Color, inkDim: Color, accent: Color, glow: Color

    init(_ room: AppModel.Room) {
      switch room {
      case .journal:
        (ground, line, ink, inkDim) = (JournalPalette.canvas, JournalPalette.line, JournalPalette.ink, JournalPalette.inkDim)
        (accent, glow) = (JournalPalette.lamp, JournalPalette.lampSoft)
      case .gym:
        (ground, line, ink, inkDim) = (GymPalette.card, GymPalette.line, GymPalette.ink, GymPalette.inkDim)
        (accent, glow) = (GymPalette.accent, GymPalette.accentSoft)
      case .roadmap:
        (ground, line, ink, inkDim) = (RoadmapPalette.canvas, RoadmapPalette.line, RoadmapPalette.ink, RoadmapPalette.inkDim)
        (accent, glow) = (RoadmapPalette.accent, RoadmapPalette.accentSoft)
      }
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

struct RoomMenu: View {
  @Bindable var app: AppModel
  var inkEnabled = false
  var inkFrames: Binding<[String: CGRect]> = .constant([:])
  var body: some View {
    Menu {
      Picker("Room", selection: Binding(get: { app.selectedRoom }, set: { app.switchRoom($0) })) {
        ForEach(app.rooms, id: \.self) { room in
          Label(room.title, systemImage: room.symbol).tag(room).accessibilityIdentifier("room-" + room.rawValue)
        }
      }.pickerStyle(.inline)
    } label: {
      HStack(spacing: 6) {
        Text(app.selectedRoom.title).font(.body.weight(.semibold))
        Image(systemName: "chevron.down").font(.caption.weight(.semibold))
      }.inkAnchor("title", enabled: inkEnabled, frames: inkFrames)
    }.accessibilityLabel(app.selectedRoom.title).accessibilityIdentifier("room-menu")
      .disabled(app.editorReadOnly)
  }
}

extension View {
  // Records a control's frame for the first-run ink notes while they are up.
  func inkAnchor(_ name: String, enabled: Bool, frames: Binding<[String: CGRect]>) -> some View {
    onGeometryChange(for: CGRect.self) { geometry in
      enabled ? geometry.frame(in: .global) : .zero
    } action: { frame in
      if enabled { frames.wrappedValue[name] = frame }
    }
  }
}

struct RoomAccountButton: View {
  let action: () -> Void
  var inkEnabled = false
  var inkFrames: Binding<[String: CGRect]> = .constant([:])
  var body: some View {
    Button(action: action) {
      Image(systemName: "person.crop.circle")
        .inkAnchor("you", enabled: inkEnabled, frames: inkFrames)
    }.accessibilityLabel("You and settings").accessibilityIdentifier("you")
  }
}

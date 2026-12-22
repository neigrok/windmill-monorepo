import SwiftUI
import SyncReplica

// You (Shell · iOS S.1–S.6): whose rooms these are and what waits on the person, Windmill One, then the four rows that open
// signed in or out. Signing a paused account in again rises over it (S.5).
struct YouSheet: View {
  enum Page: Hashable { case account, windmillOne, aiServices, connectedTools, deleteAccount }

  let model: AppModel
  @State private var path: [Page] = []
  @State private var tools: CoachConnections
  @State private var aboutWindmill = false
  @State private var confirmSignOut = false
  @State private var answeringSignOut = false
  @Environment(\.openURL) private var openURL

  init(model: AppModel) {
    self.model = model
    _tools = State(initialValue: CoachConnections(gym: model.gym))
  }

  var body: some View {
    NavigationStack(path: $path) {
      List {
        if model.signInPending { finishSigningIn }
        person
        settings
      }
      .listStyle(.insetGrouped).scrollContentBackground(.hidden).background(ShellPalette.canvas).listRowSeparatorTint(ShellPalette.line)
      .safeAreaInset(edge: .bottom) {
        VStack(spacing: 0) { if model.updateOpenFailed { UpdateFailure(model: model) } }.roomMotion(model.updateOpenFailed)
      }
      .navigationTitle("You").navigationBarTitleDisplayMode(.inline).toolbarBackground(ShellPalette.canvas, for: .navigationBar)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          SheetClose(word: "Close") { model.choose("close", screen: "you"); model.closeSheet() }
        }
      }.roomBar(.shell)
      .navigationDestination(for: Page.self) { page in
        Group {
          switch page {
          case .account: AccountScreen(model: model) { path.append(.deleteAccount) }
          case .windmillOne: WindmillOneScreen(subscription: model.subscription)
          case .aiServices: AiServicesView(services: model.aiServices)
          case .connectedTools: ConnectedLogScreen(gym: model.gym, connections: tools)
          case .deleteAccount: DeleteAccountScreen(model: model) { path = model.account == nil ? [] : [.account] }
          }
        }.environment(\.coachOpenAccount, { path = []; model.openYou() })
      }
      .sheet(isPresented: $aboutWindmill) { introduction }
    }
    .tint(ShellPalette.brand)
    .presentationDetents([.large])
    .presentationBackground(ShellPalette.canvas)
    .disabled(answeringSignOut)
    .sheet(isPresented: Binding(get: { model.signingInAgain }, set: { if !$0 { model.closeSignInAgain() } }), onDismiss: { model.signInFor = nil }) {
      SignInSheet(model: model)
    }
    .task(id: model.sheet) {
      guard model.sheet == .you else { return }
      async let methods: Void = model.loadSignInMethods()
      if model.account != nil, !model.authPaused { await model.subscription.refresh(quietly: true) }
      await methods
    }
    .task(id: "\(model.gym.account ?? ""):\(model.gym.authPaused):\(model.gym.accountTransition)") { await tools.load() }
    .onChange(of: model.signOutSession.map(ObjectIdentifier.init)) { _, session in confirmSignOut = session != nil }
    .alert("Sign out?", isPresented: $confirmSignOut) {
      if model.signOutChanges == 0 {
        Button("Sign out", role: .destructive) { answerSignOut { await model.finishSignOut(.keep) } }
      } else {
        Button("Keep") { answerSignOut { await model.finishSignOut(.keep) } }
        Button("Discard", role: .destructive) { answerSignOut { await model.finishSignOut(.discard) } }
      }
      Button("Cancel", role: .cancel) { answerSignOut { await model.cancelSignOut() } }
    } message: {
      Text(AppModel.signOutMessage(unsent: model.signOutChanges))
    }
  }

  // The alert never rises again by itself: an answer the sign-out could not carry out leaves its reason under Sign out.
  private func answerSignOut(_ answer: @escaping () async -> Void) {
    guard model.signOutSession != nil, !model.accountTransition, !answeringSignOut else { return }
    answeringSignOut = true
    Task {
      await answer()
      answeringSignOut = false
    }
  }
}

extension YouSheet {
  // A verified sign-in the engine has not finished stands above everything the phone still offers.
  private var finishSigningIn: some View {
    Section {
      Text(model.updateRequired ? "Your sign-in finishes once Windmill is updated." : "Sign-in needs a connection. Your pages are safe on this phone.")
        .foregroundStyle(ShellPalette.inkDim)
      if !model.updateRequired {
        Button("Try again") { model.choose("retry", screen: "auth_pending"); model.performAuthentication { await model.retryAuthenticatedSignIn() } }
          .foregroundStyle(ShellPalette.brand).accessibilityIdentifier("auth-retry")
      }
      Button("Cancel sign-in", role: .destructive) { Task { await model.cancelSignIn() } }
        .foregroundStyle(ShellPalette.danger).accessibilityIdentifier("auth-cancel")
    } header: { Text("Finish signing in").foregroundStyle(ShellPalette.inkDim) } footer: {
      if let error = model.error { Text(error).foregroundStyle(ShellPalette.danger).accessibilityIdentifier("auth-error") }
    }.listRowBackground(ShellPalette.card).onAppear { model.screenViewed("auth_pending") }
  }

  var signsIn: Bool { model.canSignIn && !model.signInPending && (model.account == nil || model.authPaused) }

  // The account, or this phone while signed out; then the one act that syncing or the phone's work waits for; then Windmill One.
  private var person: some View {
    Section {
      if model.account == nil {
        identity { Image(systemName: "iphone").font(.largeTitle).foregroundStyle(ShellPalette.inkDim) }.listRowSeparator(signsIn ? .hidden : .automatic)
        if signsIn {
          AppleDoor(model: model).listRowSeparator(.hidden)
          EmailDoor(model: model).listRowSeparator(.hidden)
        }
      } else {
        NavigationLink(value: Page.account) {
          identity {
            Text(model.identityTitle.prefix(1).uppercased()).font(ShellType.title).foregroundStyle(ShellPalette.onBrand)
              .frame(maxWidth: .infinity, maxHeight: .infinity).background(ShellPalette.brand, in: Circle())
          }
        }.accessibilityIdentifier("you-account")
        if signsIn {
          Button("Sign in again") { model.signInAgain() }.foregroundStyle(ShellPalette.brand).accessibilityIdentifier("sign-in-again")
        }
      }
      if model.updateRequired { getUpdate }
      if model.account != nil, !model.authPaused {
        NavigationLink(value: Page.windmillOne) {
          WindmillOneRow(line: WindmillOneLine(WindmillOneState(model.subscription, nowMs: Int64(Date().timeIntervalSince1970 * 1000)),
                                               paysTwice: model.subscription.subscription?.paysTwice == true))
        }.accessibilityIdentifier("account-plan")
      }
    } footer: {
      if signsIn, model.account == nil, model.offline { Text("Sign-in needs a connection.").foregroundStyle(ShellPalette.inkDim) }
    }.listRowBackground(ShellPalette.card)
  }

  private func identity(@ViewBuilder _ portrait: @escaping () -> some View) -> some View {
    PortraitRow(title: model.identityTitle, portrait: portrait) {
      if let status = model.identityStatus { Text(status) }
    }.roomMotion(model.identityStatus)
  }

  private var getUpdate: some View {
    Button {
      model.getUpdate()
      openURL(AppSettings.updateDestination) { model.updateOpened($0) }
    } label: {
      HStack { Text("Get the update"); Spacer(); Image(systemName: "arrow.up.forward").accessibilityHidden(true) }
        .foregroundStyle(ShellPalette.brand).contentShape(Rectangle())
    }.buttonStyle(.plain).accessibilityIdentifier("get-update")
  }

  private var settings: some View {
    Section {
      Picker(selection: Binding(get: { model.appearance }, set: { model.chooseAppearance($0) })) {
        ForEach(AppModel.Appearance.allCases, id: \.self) { Text($0.title).tag($0) }
      } label: { Text("Appearance").foregroundStyle(ShellPalette.ink) }.pickerStyle(.menu).tint(ShellPalette.inkDim).accessibilityIdentifier("appearance")
      NavigationLink(value: Page.aiServices) { SettingRow(title: "AI services", values: [model.aiServices.answers.summary]) }
        .accessibilityIdentifier("settings-ai-services")
      NavigationLink(value: Page.connectedTools) { SettingRow(title: "Connected tools", values: tools.summary) }
        .accessibilityIdentifier("settings-connected-tools")
      Button {
        model.telemetry.event("onboarding_replayed", properties: ["presentation": "replay"])
        aboutWindmill = true
      } label: {
        HStack { Text("About Windmill").foregroundStyle(ShellPalette.ink); Spacer(); DoorChevron(room: .shell) }.contentShape(Rectangle())
      }.buttonStyle(.plain).accessibilityIdentifier("about-windmill")
    }.listRowBackground(ShellPalette.card)
  }

  // The introduction once more.
  private var introduction: some View {
    NavigationStack {
      OnboardingScreen(replay: true, telemetry: model.telemetry) { aboutWindmill = false }
        .navigationTitle("About Windmill")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(ShellPalette.canvas, for: .navigationBar)
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { aboutWindmill = false }.accessibilityIdentifier("onboarding-exit")
          }
        }
    }.presentationDetents([.large]).presentationDragIndicator(.hidden)
  }
}

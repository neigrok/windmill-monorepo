import StoreKit
import SwiftUI
import UIKit

nonisolated enum PlanFormat {
  static let termsURL = URL(string: "https://windmill.works/terms.html")!
  static let privacyURL = URL(string: "https://windmill.works/privacy.html")!
  static let appStoreManageURL = URL(string: "https://apps.apple.com/account/subscriptions")!
  static let appleRefundURL = URL(string: "https://reportaproblem.apple.com")!

  static func storeName(_ store: String) -> String {
    switch store {
    case "app_store": String(localized: "App Store")
    case "play_store": String(localized: "Google Play")
    case "paddle": String(localized: "Paddle")
    default: store
    }
  }

  static func periodSuffix(_ period: StoreProduct.Period?) -> String {
    guard let period, period.value > 0 else { return "" }
    switch (period.unit, period.value) {
    case (.day, 1): return String(localized: "/ day")
    case (.week, 1): return String(localized: "/ week")
    case (.month, 1): return String(localized: "/ month")
    case (.year, 1): return String(localized: "/ year")
    case (.day, let count): return String(localized: "/ \(count) days", locale: .copy)
    case (.week, let count): return String(localized: "/ \(count) weeks", locale: .copy)
    case (.month, let count): return String(localized: "/ \(count) months", locale: .copy)
    case (.year, let count): return String(localized: "/ \(count) years", locale: .copy)
    case (.unknown, _): return ""
    }
  }

  static func shortDate(_ epochMs: Int64, locale: Locale = .autoupdatingCurrent, timeZone: TimeZone = .autoupdatingCurrent) -> String {
    let date = Date(timeIntervalSince1970: Double(epochMs) / 1000.0)
    var style = Date.FormatStyle(locale: locale).month(.abbreviated).day()
    style.timeZone = timeZone
    return date.formatted(style)
  }

  static func fullDate(_ epochMs: Int64, locale: Locale = .autoupdatingCurrent, timeZone: TimeZone = .autoupdatingCurrent) -> String {
    let date = Date(timeIntervalSince1970: Double(epochMs) / 1000.0)
    var style = Date.FormatStyle(locale: locale).month(.abbreviated).day().year()
    style.timeZone = timeZone
    return date.formatted(style)
  }

  static func money(_ money: SubscriptionMoney, locale: Locale = .autoupdatingCurrent) -> String {
    let trimmed = money.amount.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, let value = Decimal(string: trimmed, locale: Locale(identifier: "en_US_POSIX")) else {
      return "\(money.amount) \(money.currency)"
    }
    return value.formatted(.currency(code: money.currency).locale(locale))
  }

  static func allowanceLeft(_ allowance: AiAllowance, locale: Locale = .autoupdatingCurrent) -> String? {
    guard allowance.configured, let limitString = allowance.limit else { return nil }
    let remainingTrimmed = allowance.remaining.trimmingCharacters(in: .whitespacesAndNewlines)
    let limitTrimmed = limitString.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let remaining = Decimal(string: remainingTrimmed, locale: Locale(identifier: "en_US_POSIX")),
          let limit = Decimal(string: limitTrimmed, locale: Locale(identifier: "en_US_POSIX")) else {
      return nil
    }
    let leftText = remaining.formatted(.currency(code: allowance.currency).locale(locale))
    let totalText = limit.formatted(.currency(code: allowance.currency).locale(locale))
    return String(localized: "\(leftText) of \(totalText)", locale: .copy)
  }

  static func stateLabel(_ state: SubscriptionState) -> String {
    switch state {
    case .active: String(localized: "Active")
    case .grace: String(localized: "Payment problem")
    case .onHold: String(localized: "On hold")
    case .paused: String(localized: "Paused")
    case .expired: String(localized: "Ended")
    case .revoked: String(localized: "Refunded")
    case .unknown(let raw): raw
    }
  }

  static func isRenewalSlack(
    governing: SubscriptionRecord,
    response: SubscriptionResponse,
    allowance: AiAllowance?,
    nowMs: Int64
  ) -> Bool {
    guard governing.state == .active, governing.autoRenew else { return false }
    let renewsAt = governing.nextChargeAt ?? governing.currentPeriod.end
    if renewsAt <= nowMs { return true }
    if response.windmillOne, let allowance, allowance.configured, allowance.tier != "windmill_one" {
      return true
    }
    return false
  }
}

enum PlanPagePresentation: Equatable {
  case loading
  case unavailable
  case confirming
  case activeRenewing(renewsOn: Int64, nextCharge: SubscriptionMoney?, store: String, sandbox: Bool, renewalSlack: Bool)
  case activeEnds(endsOn: Int64, store: String, sandbox: Bool)
  case grace(accessUntil: Int64, store: String, sandbox: Bool)
  case onHold(store: String, sandbox: Bool)
  case paused(store: String, sandbox: Bool)
  case ended(endedOn: Int64, canSubscribeAgain: Bool)
  case refunded(refundedOn: Int64, canSubscribeAgain: Bool)
  case ownerActive
  case free(canSubscribe: Bool)

  static func resolve(
    readState: SubscriptionModel.ReadState,
    activityState: SubscriptionModel.ActivityState,
    allowance: AiAllowance?,
    canBuyAppStore: Bool,
    nowMs: Int64
  ) -> PlanPagePresentation {
    if activityState == .confirming || activityState == .confirmingDelayed || activityState == .claimUnavailable {
      return .confirming
    }
    switch readState {
    case .idle, .loading:
      return .loading
    case .unavailable:
      return .unavailable
    case .loaded(let response):
      let sandbox = response.environment == "sandbox"
      guard let governing = response.governing else {
        return response.windmillOne ? .ownerActive : .free(canSubscribe: canBuyAppStore)
      }
      switch governing.state {
      case .active:
        if governing.autoRenew {
          let slack = PlanFormat.isRenewalSlack(
            governing: governing,
            response: response,
            allowance: allowance,
            nowMs: nowMs
          )
          let renewsOn = governing.nextChargeAt ?? governing.currentPeriod.end
          return .activeRenewing(
            renewsOn: renewsOn,
            nextCharge: governing.nextCharge,
            store: governing.store,
            sandbox: sandbox,
            renewalSlack: slack
          )
        }
        let endsOn = governing.accessUntil ?? response.accessUntil ?? governing.currentPeriod.end
        return .activeEnds(endsOn: endsOn, store: governing.store, sandbox: sandbox)
      case .grace:
        let until = governing.graceEndsAt ?? governing.accessUntil ?? response.accessUntil ?? governing.currentPeriod.end
        return .grace(accessUntil: until, store: governing.store, sandbox: sandbox)
      case .onHold:
        return .onHold(store: governing.store, sandbox: sandbox)
      case .paused:
        return .paused(store: governing.store, sandbox: sandbox)
      case .expired:
        let endedOn = governing.endedAt ?? governing.currentPeriod.end
        return .ended(endedOn: endedOn, canSubscribeAgain: canBuyAppStore)
      case .revoked:
        let refundedOn = governing.endedAt ?? governing.currentPeriod.end
        return .refunded(refundedOn: refundedOn, canSubscribeAgain: canBuyAppStore)
      case .unknown:
        return response.windmillOne ? .ownerActive : .free(canSubscribe: canBuyAppStore)
      }
    }
  }
}

@MainActor
enum StoreKitActions {
  static var activeWindowScene: UIWindowScene? {
    UIApplication.shared.connectedScenes
      .compactMap { $0 as? UIWindowScene }
      .first { $0.activationState == .foregroundActive }
      ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
  }

  static func manageSubscriptions(
    store: String,
    manageURL: URL?,
    subscription: SubscriptionModel,
    openURL: OpenURLAction
  ) async {
    if store == SubscriptionWire.appStore, let scene = activeWindowScene {
      do {
        try await AppStore.showManageSubscriptions(in: scene)
        subscription.recordManageOpened(store: store)
        return
      } catch {
        // Fall through to Apple's subscriptions URL if the in-app sheet fails to present.
      }
    }
    if let url = manageURL ?? (store == SubscriptionWire.appStore ? PlanFormat.appStoreManageURL : nil) {
      subscription.recordManageOpened(store: store)
      openURL(url)
    }
  }

  static func requestRefund(subscription: SubscriptionModel, openURL: OpenURLAction) async {
    if let txID = await subscription.latestTransactionID(), let scene = activeWindowScene {
      do {
        _ = try await Transaction.beginRefundRequest(for: txID, in: scene)
        return
      } catch {
        // Fall through to reportaproblem.apple.com if the StoreKit sheet cannot open.
      }
    }
    openURL(PlanFormat.appleRefundURL)
  }
}

// 31a–31j, 32a–32c: Buy and restore Windmill One in the App Store.
struct WindmillOneBuySheet: View {
  @Bindable var subscription: SubscriptionModel
  @State private var recordedBuyShown = false
  @Environment(\.dismiss) private var dismiss
  @Environment(\.openURL) private var openURL

  private var isSignedIn: Bool {
    subscription.sessionProvider()?.token != nil && subscription.activityState != .signedOut
  }

  private var showingBuyControl: Bool {
    guard isSignedIn, case .loaded = subscription.productState, subscription.canBuyAppStore else { return false }
    switch subscription.activityState {
    case .idle, .cancelled, .storeUnavailable, .restoreNothingFound: return true
    default: return false
    }
  }

  var body: some View {
    NavigationStack {
      ZStack {
        ShellPalette.canvas.ignoresSafeArea()
        content
      }
      .navigationTitle("Windmill One")
      .navigationBarTitleDisplayMode(.inline)
      .toolbarBackground(ShellPalette.canvas, for: .navigationBar)
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
            .disabled(subscription.isBusy)
            .accessibilityIdentifier("buy-sheet-done")
        }
      }
      .roomBar(.shell)
    }
    .tint(ShellPalette.brand)
    .presentationDetents([.large])
    .presentationBackground(ShellPalette.canvas)
    .interactiveDismissDisabled(subscription.isBusy)
    .onChange(of: isSignedIn, initial: true) { _, signedIn in
      if !signedIn { dismiss() }
    }
    .onChange(of: showingBuyControl, initial: true) { _, showing in
      if showing, !recordedBuyShown {
        recordedBuyShown = true
        subscription.recordBuyControlShown()
      }
    }
    .task {
      guard isSignedIn else { return }
      if subscription.product == nil {
        if subscription.subscription == nil {
          await subscription.refresh()
        } else {
          await subscription.loadProduct()
        }
      }
    }
    .onDisappear {
      subscription.clearActivityState()
    }
  }

  @ViewBuilder
  private var content: some View {
    switch subscription.activityState {
    case .purchasing, .claiming:
      progressView(title: String(localized: "Confirming…"), identifier: "buy-state-confirming")
    case .restoring:
      progressView(title: String(localized: "Restoring…"), identifier: "buy-state-restoring")
    case .bought, .restored:
      outcomeView(symbol: "checkmark.circle", title: String(localized: "Active"), identifier: "buy-state-active")
    case .pending:
      outcomeView(symbol: "clock", title: String(localized: "Waiting for approval"), identifier: "buy-state-pending")
    case .confirming, .confirmingDelayed, .claimUnavailable:
      outcomeView(symbol: "checkmark.circle", title: String(localized: "Purchase received"), identifier: "buy-state-received")
    case .boundToAnotherAccount:
      outcomeView(symbol: "person.crop.circle.badge.exclamationmark", title: String(localized: "Linked to another account"), identifier: "buy-state-bound-elsewhere")
    case .claimFailed:
      claimFailedView
    case .idle, .cancelled, .storeUnavailable, .restoreNothingFound, .signedOut:
      offerView
    }
  }

  private var offerView: some View {
    VStack(spacing: 0) {
      Spacer()
      VStack(spacing: RoomSpace.related) {
        if case .loaded(let product) = subscription.productState {
          HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(product.displayPrice)
              .font(ShellType.display)
              .foregroundStyle(ShellPalette.ink)
              .accessibilityIdentifier("buy-sheet-price")
            let suffix = PlanFormat.periodSuffix(product.subscriptionPeriod)
            if !suffix.isEmpty {
              Text(suffix)
                .font(ShellType.title)
                .foregroundStyle(ShellPalette.inkDim)
                .accessibilityIdentifier("buy-sheet-period")
            }
          }
        } else if subscription.productState == .loading || subscription.readState == .loading {
          ProgressView()
            .tint(ShellPalette.brand)
            .accessibilityIdentifier("buy-sheet-loading")
        } else {
          Text("Unavailable")
            .font(ShellType.title)
            .foregroundStyle(ShellPalette.inkDim)
            .accessibilityIdentifier("buy-sheet-unavailable")
        }

        if subscription.activityState == .storeUnavailable {
          Text("Purchase failed")
            .font(ShellType.subheadline)
            .foregroundStyle(ShellPalette.inkDim)
            .accessibilityIdentifier("buy-state-failed")
        } else if subscription.activityState == .restoreNothingFound {
          Text("Nothing to restore")
            .font(ShellType.subheadline)
            .foregroundStyle(ShellPalette.inkDim)
            .accessibilityIdentifier("buy-state-restore-empty")
        }
      }
      .multilineTextAlignment(.center)
      .padding(.horizontal, RoomSpace.inset)
      Spacer()
      VStack(spacing: RoomSpace.related) {
        if case .loaded = subscription.productState, subscription.canBuyAppStore {
          Button {
            Task { await subscription.buy() }
          } label: {
            Text(subscription.activityState == .storeUnavailable ? "Try again" : "Subscribe")
              .frame(maxWidth: .infinity)
          }
          .font(ShellType.action)
          .buttonStyle(RoomPrimaryStyle(room: .shell))
          .accessibilityIdentifier("buy-sheet-subscribe")
        } else if subscription.productState == .failed || subscription.readState == .unavailable {
          Button {
            Task {
              await subscription.refresh()
              if subscription.product == nil { await subscription.loadProduct() }
            }
          } label: {
            Text("Try again").frame(maxWidth: .infinity)
          }
          .font(ShellType.action)
          .buttonStyle(RoomPrimaryStyle(room: .shell))
          .accessibilityIdentifier("buy-sheet-retry")
        }

        if isSignedIn {
          Button("Restore purchase") {
            Task { await subscription.restore() }
          }
          .font(ShellType.secondaryAction)
          .foregroundStyle(ShellPalette.brand)
          .frame(minHeight: RoomSpace.minimumTarget)
          .accessibilityIdentifier("buy-sheet-restore")
        }

        HStack(spacing: 24) {
          Link("Terms", destination: PlanFormat.termsURL)
            .font(ShellType.meta)
            .foregroundStyle(ShellPalette.inkDim)
            .frame(minHeight: RoomSpace.minimumTarget)
            .accessibilityIdentifier("buy-sheet-terms")
          Link("Privacy", destination: PlanFormat.privacyURL)
            .font(ShellType.meta)
            .foregroundStyle(ShellPalette.inkDim)
            .frame(minHeight: RoomSpace.minimumTarget)
            .accessibilityIdentifier("buy-sheet-privacy")
        }
      }
      .padding(.horizontal, RoomSpace.inset)
      .padding(.bottom, 8)
    }
  }

  private func progressView(title: String, identifier: String) -> some View {
    VStack(spacing: RoomSpace.related) {
      Spacer()
      ProgressView().tint(ShellPalette.brand)
      Text(title)
        .font(ShellType.title)
        .foregroundStyle(ShellPalette.ink)
        .accessibilityIdentifier(identifier)
      Spacer()
    }
    .padding(.horizontal, RoomSpace.inset)
  }

  private func outcomeView(symbol: String, title: String, identifier: String) -> some View {
    VStack(spacing: RoomSpace.related) {
      Spacer()
      Image(systemName: symbol)
        .font(.largeTitle)
        .foregroundStyle(ShellPalette.ink)
        .accessibilityHidden(true)
      Text(title)
        .font(ShellType.title)
        .foregroundStyle(ShellPalette.ink)
        .multilineTextAlignment(.center)
        .accessibilityIdentifier(identifier)
      Spacer()
      Button { dismiss() } label: { Text("Done").frame(maxWidth: .infinity) }
        .font(ShellType.action)
        .buttonStyle(RoomPrimaryStyle(room: .shell))
        .accessibilityIdentifier("buy-sheet-outcome-done")
    }
    .padding(.horizontal, RoomSpace.inset)
    .padding(.bottom, 8)
  }

  private var claimFailedView: some View {
    VStack(spacing: RoomSpace.related) {
      Spacer()
      Image(systemName: "exclamationmark.circle")
        .font(.largeTitle)
        .foregroundStyle(ShellPalette.ink)
        .accessibilityHidden(true)
      Text("Not confirmed")
        .font(ShellType.title)
        .foregroundStyle(ShellPalette.ink)
        .accessibilityIdentifier("buy-state-not-confirmed")
      Spacer()
      Button {
        Task {
          await StoreKitActions.requestRefund(subscription: subscription, openURL: openURL)
          await subscription.refresh()
        }
      } label: {
        Text("Request a refund").frame(maxWidth: .infinity)
      }
      .font(ShellType.action)
      .buttonStyle(RoomPrimaryStyle(room: .shell))
      .accessibilityIdentifier("buy-sheet-refund")

      Button("Done") { dismiss() }
        .font(ShellType.secondaryAction)
        .foregroundStyle(ShellPalette.brand)
        .frame(minHeight: RoomSpace.minimumTarget)
        .accessibilityIdentifier("buy-sheet-not-confirmed-done")
    }
    .padding(.horizontal, RoomSpace.inset)
    .padding(.bottom, 8)
  }
}

// 33a–33h, 33a′, 34a–34c: Plan page pushed from You.
struct PlanScreen: View {
  @Bindable var subscription: SubscriptionModel
  let openBuySheet: () -> Void
  @State private var updating = false
  @Environment(\.openURL) private var openURL

  private var presentation: PlanPagePresentation {
    PlanPagePresentation.resolve(
      readState: subscription.readState,
      activityState: subscription.activityState,
      allowance: subscription.allowance,
      canBuyAppStore: subscription.canBuyAppStore,
      nowMs: Int64(Date().timeIntervalSince1970 * 1000)
    )
  }

  var body: some View {
    Form {
      if updating {
        Section {
          HStack(spacing: 10) {
            ProgressView().tint(ShellPalette.brand)
            Text("Updating…").foregroundStyle(ShellPalette.inkDim)
          }
          .accessibilityIdentifier("plan-updating")
        }
        .listRowBackground(ShellPalette.card)
      }

      contentSections

      let others = subscription.liveOtherSubscriptions
      if !others.isEmpty {
        Section("Other subscriptions") {
          ForEach(others, id: \.subscriptionId) { record in
            LabeledContent {
              Text(PlanFormat.stateLabel(record.state)).foregroundStyle(ShellPalette.inkDim)
            } label: {
              Text(PlanFormat.storeName(record.store)).foregroundStyle(ShellPalette.ink)
            }
            if record.store == SubscriptionWire.appStore {
              Button {
                Task { await openManage(store: record.store, url: PlanFormat.appStoreManageURL) }
              } label: {
                HStack {
                  Text("Manage subscription").foregroundStyle(ShellPalette.brand)
                  Spacer()
                  DoorChevron(room: .shell)
                }
              }
              .buttonStyle(.plain)
            }
          }
        }
        .listRowBackground(ShellPalette.card)
      }
    }
    .scrollContentBackground(.hidden)
    .background(ShellPalette.canvas)
    .foregroundStyle(ShellPalette.ink)
    .navigationTitle("Windmill One")
    .navigationBarTitleDisplayMode(.inline)
    .safeAreaInset(edge: .bottom) { bottomAction }
    .task {
      await reload()
    }
    .onChange(of: subscription.windmillOne) { oldValue, newValue in
      guard oldValue != newValue, newValue != nil else { return }
      Task { await subscription.refreshAllowance() }
    }
  }

  @ViewBuilder
  private var contentSections: some View {
    switch presentation {
    case .loading:
      Section {
        HStack(spacing: 10) {
          ProgressView().tint(ShellPalette.brand)
          Text("Loading…").foregroundStyle(ShellPalette.inkDim)
        }
        .accessibilityIdentifier("plan-loading")
      }
      .listRowBackground(ShellPalette.card)

    case .unavailable:
      Section {
        Button {
          Task { await openManage(store: SubscriptionWire.appStore, url: PlanFormat.appStoreManageURL) }
        } label: {
          HStack {
            Text("Manage subscription").foregroundStyle(ShellPalette.ink)
            Spacer()
            DoorChevron(room: .shell)
          }
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("plan-manage")
      } header: {
        statusHeader(symbol: "exclamationmark.circle", title: String(localized: "Couldn’t load"), sandbox: false)
      }
      .listRowBackground(ShellPalette.card)

    case .confirming:
      Section {
        EmptyView()
      } header: {
        statusHeader(symbol: "checkmark.circle", title: String(localized: "Purchase received"), sandbox: false)
      }

    case .activeRenewing(let renewsOn, let nextCharge, let store, let sandbox, let renewalSlack):
      Section {
        row(String(localized: "Renews"), value: renewalSlack ? String(localized: "Renewing") : PlanFormat.fullDate(renewsOn))
        if let nextCharge {
          row(String(localized: "Next charge"), value: PlanFormat.money(nextCharge))
        }
        if renewalSlack {
          row(String(localized: "AI allowance"), value: String(localized: "Free until renewed"))
        } else if let allowance = subscription.allowance, let left = PlanFormat.allowanceLeft(allowance) {
          row(String(localized: "AI left"), value: left)
        }
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        statusHeader(symbol: "checkmark.circle", title: String(localized: "Active"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: store == SubscriptionWire.appStore)

    case .activeEnds(let endsOn, let store, let sandbox):
      Section {
        if let allowance = subscription.allowance, let left = PlanFormat.allowanceLeft(allowance) {
          row(String(localized: "AI left"), value: left)
        }
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        let day = PlanFormat.shortDate(endsOn)
        statusHeader(symbol: "calendar", title: String(localized: "Ends \(day)"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: store == SubscriptionWire.appStore)

    case .grace(let accessUntil, let store, let sandbox):
      Section {
        row(String(localized: "Access until"), value: PlanFormat.fullDate(accessUntil))
        row(String(localized: "AI allowance"), value: String(localized: "Free until paid"))
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        statusHeader(symbol: "exclamationmark.circle", title: String(localized: "Payment problem"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: false)

    case .onHold(let store, let sandbox):
      Section {
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        statusHeader(symbol: "pause.circle", title: String(localized: "On hold"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: false)

    case .paused(let store, let sandbox):
      Section {
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        statusHeader(symbol: "pause.circle", title: String(localized: "Paused"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: false)

    case .ended(let endedOn, _):
      Section {
        EmptyView()
      } header: {
        let day = PlanFormat.shortDate(endedOn)
        statusHeader(symbol: "xmark.circle", title: String(localized: "Ended \(day)"), sandbox: false)
      }

    case .refunded(let refundedOn, _):
      Section {
        EmptyView()
      } header: {
        let day = PlanFormat.shortDate(refundedOn)
        statusHeader(symbol: "arrow.uturn.backward.circle", title: String(localized: "Refunded \(day)"), sandbox: false)
      }

    case .ownerActive:
      Section {
        if let allowance = subscription.allowance, let left = PlanFormat.allowanceLeft(allowance) {
          row(String(localized: "AI left"), value: left)
        }
      } header: {
        statusHeader(symbol: "checkmark.circle", title: String(localized: "Active"), sandbox: false)
      }
      .listRowBackground(ShellPalette.card)

    case .free:
      Section {
        if let allowance = subscription.allowance, let left = PlanFormat.allowanceLeft(allowance) {
          row(String(localized: "AI left"), value: left)
        }
      } header: {
        statusHeader(symbol: "sparkles", title: String(localized: "Free"), sandbox: false)
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  @ViewBuilder
  private func manageSection(store: String, showRefund: Bool) -> some View {
    let manageURL = subscription.manageURL(for: store)
    let hasManage = store == SubscriptionWire.appStore || manageURL != nil
    if hasManage || showRefund {
      Section {
        if hasManage {
          Button {
            Task { await openManage(store: store, url: manageURL) }
          } label: {
            HStack {
              Text("Manage subscription").foregroundStyle(ShellPalette.ink)
              Spacer()
              DoorChevron(room: .shell)
            }
          }
          .buttonStyle(.plain)
          .accessibilityIdentifier("plan-manage")
        }
        if showRefund {
          Button {
            Task { await openRefund() }
          } label: {
            HStack {
              Text("Request a refund").foregroundStyle(ShellPalette.ink)
              Spacer()
              DoorChevron(room: .shell)
            }
          }
          .buttonStyle(.plain)
          .accessibilityIdentifier("plan-refund")
        }
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  @ViewBuilder
  private var bottomAction: some View {
    switch presentation {
    case .grace(_, let store, _), .onHold(let store, _):
      let manageURL = subscription.manageURL(for: store)
      if store == SubscriptionWire.appStore || manageURL != nil {
        primaryFooter(title: String(localized: "Update payment"), identifier: "plan-update-payment") {
          Task { await openManage(store: store, url: manageURL) }
        }
      }
    case .ended(_, true), .refunded(_, true):
      primaryFooter(title: String(localized: "Subscribe again"), identifier: "plan-subscribe-again", action: openBuySheet)
    case .free(true):
      primaryFooter(title: String(localized: "Subscribe"), identifier: "plan-subscribe", action: openBuySheet)
    case .unavailable:
      primaryFooter(title: String(localized: "Try again"), identifier: "plan-try-again") {
        Task { await reload() }
      }
    default:
      EmptyView()
    }
  }

  private func primaryFooter(title: String, identifier: String, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Text(title).frame(maxWidth: .infinity)
    }
    .font(ShellType.action)
    .buttonStyle(RoomPrimaryStyle(room: .shell))
    .accessibilityIdentifier(identifier)
    .padding(.horizontal, RoomSpace.inset)
    .padding(.top, 12)
    .padding(.bottom, 8)
    .background(ShellPalette.canvas)
  }

  private func statusHeader(symbol: String, title: String, sandbox: Bool) -> some View {
    HStack(spacing: 10) {
      Image(systemName: symbol)
        .font(.title2.weight(.semibold))
        .foregroundStyle(ShellPalette.ink)
        .accessibilityHidden(true)
      Text(title)
        .font(.title.weight(.bold))
        .foregroundStyle(ShellPalette.ink)
        .accessibilityIdentifier("plan-status-title")
      if sandbox {
        Text("Sandbox")
          .font(ShellType.caption)
          .foregroundStyle(ShellPalette.inkDim)
          .padding(.horizontal, 8)
          .padding(.vertical, 3)
          .background(ShellPalette.card, in: Capsule())
          .accessibilityIdentifier("plan-sandbox-tag")
      }
    }
    .textCase(nil)
    .padding(.leading, -RoomSpace.inset)
    .padding(.bottom, 10)
  }

  private func row(_ label: String, value: String) -> some View {
    LabeledContent {
      Text(value).foregroundStyle(ShellPalette.inkDim)
    } label: {
      Text(label).foregroundStyle(ShellPalette.ink)
    }
  }

  private func reload() async {
    await subscription.refresh()
    await subscription.refreshAllowance()
  }

  private func openManage(store: String, url: URL?) async {
    await StoreKitActions.manageSubscriptions(store: store, manageURL: url, subscription: subscription, openURL: openURL)
    updating = true
    defer { updating = false }
    await reload()
  }

  private func openRefund() async {
    await StoreKitActions.requestRefund(subscription: subscription, openURL: openURL)
    updating = true
    defer { updating = false }
    await reload()
  }
}

// 34d: Display StoreKit billing messages (such as billing issue banners) when Apple sends them.
struct StoreKitMessagesModifier: ViewModifier {
  let enabled: Bool

  func body(content: Content) -> some View {
    content.task(id: enabled) {
      guard enabled else { return }
      for await message in StoreKit.Message.messages {
        guard !Task.isCancelled else { break }
        if let scene = StoreKitActions.activeWindowScene {
          try? message.display(in: scene)
        }
      }
    }
  }
}

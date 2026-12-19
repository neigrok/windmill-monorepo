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
    case (.day, let count): return String(localized: "/ \(count) days", locale: .app)
    case (.week, let count): return String(localized: "/ \(count) weeks", locale: .app)
    case (.month, let count): return String(localized: "/ \(count) months", locale: .app)
    case (.year, let count): return String(localized: "/ \(count) years", locale: .app)
    case (.unknown, _): return ""
    }
  }

  static func shortDate(_ epochMs: Int64, locale: Locale = .app, timeZone: TimeZone = .autoupdatingCurrent) -> String {
    let date = Date(timeIntervalSince1970: Double(epochMs) / 1000.0)
    return date.formatted(.app(locale, in: timeZone).month(.abbreviated).day())
  }

  // A short date that ends in its own period closes the sentence with it, so a line that ends on the date never carries two.
  static func closing(_ line: String, on date: String) -> String {
    date.hasSuffix(".") ? line.replacingOccurrences(of: date + ".", with: date) : line
  }

  static func fullDate(_ epochMs: Int64, locale: Locale = .app, timeZone: TimeZone = .autoupdatingCurrent) -> String {
    let date = Date(timeIntervalSince1970: Double(epochMs) / 1000.0)
    return date.formatted(.app(locale, in: timeZone).month(.abbreviated).day().year())
  }

  static func money(_ money: SubscriptionMoney, locale: Locale = .app) -> String {
    let trimmed = money.amount.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, let value = Decimal(string: trimmed, locale: Locale(identifier: "en_US_POSIX")) else {
      return "\(money.amount) \(money.currency)"
    }
    return value.formatted(.currency(code: money.currency).locale(locale))
  }

  static func allowanceLeft(_ allowance: AiAllowance, locale: Locale = .app) -> String? {
    guard let limitString = allowance.limit else { return nil }
    let remainingTrimmed = allowance.remaining.trimmingCharacters(in: .whitespacesAndNewlines)
    let limitTrimmed = limitString.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let remaining = Decimal(string: remainingTrimmed, locale: Locale(identifier: "en_US_POSIX")),
          let limit = Decimal(string: limitTrimmed, locale: Locale(identifier: "en_US_POSIX")) else {
      return nil
    }
    let leftText = remaining.formatted(.currency(code: allowance.currency).locale(locale))
    let totalText = limit.formatted(.currency(code: allowance.currency).locale(locale))
    return String(localized: "\(leftText) of \(totalText)", locale: .app)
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
}

enum PlanPagePresentation: Equatable {
  case loading
  case unavailable
  case confirming
  case activeRenewing(renewsOn: Int64, periodEnd: Int64, nextCharge: SubscriptionMoney?, store: String, sandbox: Bool, renewalSlack: Bool, funded: Bool)
  case activeEnds(endsOn: Int64, store: String, sandbox: Bool)
  case grace(store: String, sandbox: Bool, funded: Bool)
  case onHold(store: String, sandbox: Bool, accessOff: Bool)
  case paused(store: String, sandbox: Bool)
  case ended(endedOn: Int64, reason: String?, store: String, canSubscribeAgain: Bool)
  case refunded(refundedOn: Int64, canSubscribeAgain: Bool)
  case ownerActive(withoutSubscription: Bool)
  case free(canSubscribe: Bool)
  case notAdded

  static func resolve(
    readState: SubscriptionModel.ReadState,
    activityState: SubscriptionModel.ActivityState,
    allowance: AiAllowance?,
    canBuyAppStore: Bool,
    nowMs: Int64
  ) -> PlanPagePresentation {
    if activityState.isBeingAdded {
      return .confirming
    }
    if activityState == .claimStopped {
      return .notAdded
    }
    switch readState {
    case .idle, .loading:
      return .loading
    case .unavailable:
      return .unavailable
    case .loaded(let response):
      let sandbox = response.environment == "sandbox"
      // AI runs on the free allowance only in production, and only while the allowance does not read tier one: sandbox access is funded as the owner's is.
      let funded = response.environment != "production" || allowance?.tier == "one"
      guard let governing = response.governing else {
        return response.windmillOne ? .ownerActive(withoutSubscription: true) : .free(canSubscribe: canBuyAppStore)
      }
      switch governing.state {
      case .active:
        if governing.autoRenew {
          let renewsOn = governing.nextChargeAt ?? governing.currentPeriod.end
          // Renewal slack (subscriptions §3.3): the period has ended and the store has not yet reported its renewal, access
          // held on for RENEWAL_SLACK. Never before the period ends.
          return .activeRenewing(
            renewsOn: renewsOn,
            periodEnd: governing.currentPeriod.end,
            nextCharge: governing.nextCharge,
            store: governing.store,
            sandbox: sandbox,
            renewalSlack: renewsOn <= nowMs,
            funded: funded
          )
        }
        let endsOn = governing.accessUntil ?? response.accessUntil ?? governing.currentPeriod.end
        return .activeEnds(endsOn: endsOn, store: governing.store, sandbox: sandbox)
      case .grace:
        return .grace(store: governing.store, sandbox: sandbox, funded: funded)
      case .onHold:
        return .onHold(store: governing.store, sandbox: sandbox, accessOff: !response.windmillOne)
      case .paused:
        return .paused(store: governing.store, sandbox: sandbox)
      // An account that holds Windmill One by itself keeps it when its subscription has ended.
      case .expired where response.windmillOne, .revoked where response.windmillOne:
        return .ownerActive(withoutSubscription: true)
      case .expired:
        let endedOn = governing.endedAt ?? governing.currentPeriod.end
        return .ended(endedOn: endedOn, reason: governing.endReason, store: governing.store, canSubscribeAgain: canBuyAppStore)
      case .revoked:
        let refundedOn = governing.endedAt ?? governing.currentPeriod.end
        return .refunded(refundedOn: refundedOn, canSubscribeAgain: canBuyAppStore)
      case .unknown:
        return response.windmillOne ? .ownerActive(withoutSubscription: false) : .free(canSubscribe: canBuyAppStore)
      }
    }
  }

  // 33a′–33g: the lines under the status title. A sentence that names Apple is said of an App Store subscription alone.
  var statusLines: [String] {
    func billed(by store: String, sandbox: Bool, apple sentence: String? = nil) -> [String] {
      [sandbox ? String(localized: "Test purchase. No money is taken.") : nil, store == SubscriptionWire.appStore ? sentence : nil]
        .compactMap { $0 }
    }
    switch self {
    case .loading, .unavailable, .ownerActive, .free:
      return []
    case .confirming:
      return [String(localized: "Windmill is still adding it to your account. You won’t pay twice.")]
    case .notAdded:
      return [String(localized: "It isn’t on your account yet. You won’t pay twice.")]
    case .activeRenewing(_, _, _, let store, let sandbox, let renewalSlack, let funded):
      return billed(by: store, sandbox: sandbox, apple: renewalSlack && !funded
        ? String(localized: "Waiting for Apple to confirm the renewal. Until then, AI runs on the free allowance.") : nil)
    case .activeEnds(_, let store, let sandbox):
      return billed(by: store, sandbox: sandbox, apple: String(localized: "Renewal is off, so Apple won’t charge again."))
    case .grace(let store, let sandbox, let funded):
      return billed(by: store, sandbox: sandbox, apple: funded
        ? nil : String(localized: "Apple is retrying the payment. Until it goes through, AI runs on the free allowance and Talk waits."))
    case .onHold(let store, let sandbox, let accessOff):
      return billed(by: store, sandbox: sandbox, apple: accessOff
        ? String(localized: "Apple couldn’t charge your payment method. Windmill One comes back when a charge goes through.") : nil)
    case .paused(let store, let sandbox):
      return billed(by: store, sandbox: sandbox)
    case .ended(_, let reason, let store, _):
      let keeps = String(localized: "Everything you made stays, and AI is back on the free allowance.")
      switch reason {
      case "cancelled": return [String(localized: "Renewal was turned off.") + " " + keeps]
      case "billing" where store == SubscriptionWire.appStore: return [String(localized: "Apple couldn’t charge your payment method.") + " " + keeps]
      default: return [keeps]
      }
    case .refunded:
      return [String(localized: "Windmill One and the AI that was left ended then.")]
    }
  }

  // 33a, 33b: the Manage section's footer, said of an App Store subscription alone and left out during renewal slack.
  func manageFooter(locale: Locale = .app, timeZone: TimeZone = .autoupdatingCurrent) -> String? {
    switch self {
    case .activeRenewing(_, let periodEnd, _, SubscriptionWire.appStore, _, false, _):
      let date = PlanFormat.shortDate(periodEnd, locale: locale, timeZone: timeZone)
      return PlanFormat.closing(String(localized: "Cancel anytime in the App Store. Windmill One stays on until \(date)."), on: date)
    case .activeEnds(_, SubscriptionWire.appStore, _):
      return String(localized: "To keep Windmill One, turn renewal back on in the App Store.")
    case .loading, .unavailable, .confirming, .activeRenewing, .activeEnds, .grace, .onHold, .paused, .ended, .refunded, .ownerActive,
         .free, .notAdded:
      return nil
    }
  }
}

// 31a–31j, 32a–32c: where a purchase or a restore stands, as the buy sheet shows it.
enum BuySheetPresentation: Equatable {
  case offer, purchaseFailed, nothingToRestore, couldNotRestore, notEntitled, restoring, adding, pending, received, notAdded,
       notConfirmed, on, boundElsewhere

  // What a state's Try again does again. A failed restore restores again and never buys.
  enum Retry {
    case purchase, restore, claim
  }

  init(_ activity: SubscriptionModel.ActivityState) {
    self = switch activity {
    case .idle, .cancelled, .signedOut: .offer
    case .purchaseFailed: .purchaseFailed
    case .restoreFailed(.nothingFound): .nothingToRestore
    case .restoreFailed(.storeUnreachable): .couldNotRestore
    case .restoreFailed(.notEntitled): .notEntitled
    case .restoring: .restoring
    case .purchasing, .claiming: .adding
    case .pending: .pending
    case .confirming, .confirmingDelayed, .claimUnavailable: .received
    case .claimStopped: .notAdded
    case .claimFailed: .notConfirmed
    case .bought, .restored: .on
    case .boundToAnotherAccount: .boundElsewhere
    }
  }

  // The states the offer, with its buy control, stays under.
  var offersBuying: Bool {
    switch self {
    case .offer, .purchaseFailed, .nothingToRestore, .couldNotRestore, .notEntitled: true
    case .restoring, .adding, .pending, .received, .notAdded, .notConfirmed, .on, .boundElsewhere: false
    }
  }

  // 31a, 31h: the picture stands over the offer alone, at its first sight and on its return after a cancelled purchase. A
  // failure, a wait and an outcome stand without it.
  var showsPicture: Bool {
    switch self {
    case .offer: true
    case .purchaseFailed, .nothingToRestore, .couldNotRestore, .notEntitled, .restoring, .adding, .pending, .received, .notAdded,
         .notConfirmed, .on, .boundElsewhere: false
    }
  }

  var retry: Retry? {
    switch self {
    case .purchaseFailed: .purchase
    case .couldNotRestore: .restore
    case .notAdded: .claim
    case .offer, .nothingToRestore, .notEntitled, .restoring, .adding, .pending, .received, .notConfirmed, .on, .boundElsewhere: nil
    }
  }

  // The label a state stands under; the offer and the two waits have none.
  var title: String? {
    switch self {
    case .offer, .restoring, .adding: nil
    case .purchaseFailed: String(localized: "Purchase failed")
    case .nothingToRestore: String(localized: "Nothing to restore")
    case .couldNotRestore, .notEntitled: String(localized: "Couldn’t restore your purchase")
    case .pending: String(localized: "Waiting for approval")
    case .received: String(localized: "Purchase received")
    case .notAdded: String(localized: "Couldn’t add your purchase")
    case .notConfirmed: String(localized: "Couldn’t confirm the purchase")
    case .on: String(localized: "Windmill One is on")
    case .boundElsewhere: String(localized: "Linked to another account")
    }
  }

  var sentence: String? {
    switch self {
    case .offer: nil
    case .purchaseFailed: String(localized: "The purchase didn’t go through.")
    case .nothingToRestore: String(localized: "No Windmill One purchase was found for this Apple Account.")
    case .couldNotRestore: String(localized: "Windmill couldn’t reach the App Store.")
    case .notEntitled: String(localized: "The purchase doesn’t turn on Windmill One for this account.")
    case .restoring: String(localized: "Checking your Apple Account…")
    case .adding: String(localized: "Adding Windmill One to your account…")
    case .pending: String(localized: "Windmill One starts once the purchase is approved.")
    case .received: String(localized: "Windmill is still adding it to your account. You won’t pay twice.")
    case .notAdded: String(localized: "It isn’t on your account yet. You won’t pay twice.")
    case .notConfirmed: String(localized: "It isn’t on your account. If Apple charged you, request a refund.")
    case .on: String(localized: "Manage or cancel it anytime in You › Plan.")
    case .boundElsewhere:
      String(localized: "This Apple Account pays for Windmill One on a different Windmill account. Sign in to that one to use it.")
    }
  }
}

// 35a: Delete account's first fact (subscriptions §6.4): what deleting the account does not cancel, read from the plan.
// Delete waits while the plan is read, so no one deletes before the app knows what keeps charging.
enum DeletionPlanFact: Equatable {
  case reading
  case unknown
  case charging([ChargingSubscription])
  case renewalOff

  // A subscription the store goes on charging once the account is deleted, and the page of that store that cancels it.
  struct ChargingSubscription: Equatable {
    let store: String
    let manageURL: URL?

    var line: String {
      guard store != SubscriptionWire.appStore else { return String(localized: "Apple keeps charging until you cancel.") }
      let name = PlanFormat.storeName(store)
      return String(localized: "\(name) keeps charging until you cancel.", comment: "A store that bills Windmill One: Google Play or Paddle")
    }

    var canManage: Bool {
      store == SubscriptionWire.appStore || manageURL != nil
    }
  }

  // Every live subscription that renews, of any environment, so App Review sees on a sandbox purchase what a buyer will.
  init?(readState: SubscriptionModel.ReadState) {
    switch readState {
    case .idle, .loading:
      self = .reading
    case .unavailable:
      self = .unknown
    case .loaded(let response):
      let charging = ([response.governing].compactMap { $0 } + response.others)
        .filter { $0.state.isLive && $0.autoRenew }
        .map { record in
          ChargingSubscription(store: record.store, manageURL: response.manage.flatMap { $0.store == record.store ? URL(string: $0.url) : nil })
        }
      if !charging.isEmpty {
        self = .charging(charging)
        return
      }

      guard let governing = response.governing,
            governing.store == SubscriptionWire.appStore,
            governing.state == .active,
            !governing.autoRenew else { return nil }
      self = .renewalOff
    }
  }

  var holdsDelete: Bool {
    switch self {
    case .reading: true
    case .unknown, .charging, .renewalOff: false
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
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var isSignedIn: Bool {
    subscription.sessionProvider()?.token != nil && subscription.activityState != .signedOut
  }

  private var showingBuyControl: Bool {
    guard isSignedIn, case .loaded = subscription.productState, subscription.canBuyAppStore else { return false }
    return presentation.offersBuying
  }

  private var showingPicture: Bool { showingBuyControl && presentation.showsPicture }

  private var presentation: BuySheetPresentation { BuySheetPresentation(subscription.activityState) }

  var body: some View {
    NavigationStack {
      GeometryReader { sheet in
        ScrollView {
          VStack(spacing: RoomSpace.panel) {
            switch presentation {
            case .on: outcome(symbol: "checkmark.circle", identifier: "buy-state-active")
            case .boundElsewhere: outcome(symbol: "person.crop.circle.badge.exclamationmark", identifier: "buy-state-bound-elsewhere")
            case .offer, .purchaseFailed, .nothingToRestore, .couldNotRestore, .notEntitled, .restoring, .adding, .pending, .received,
                 .notAdded, .notConfirmed:
              offer
            }
            band
          }
          .padding(.horizontal, RoomSpace.inset)
          .padding(.bottom, RoomSpace.related)
          .frame(minHeight: sheet.size.height)
        }
        .scrollBounceBehavior(.basedOnSize)
      }
      .background(ShellPalette.canvas)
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

  // The offer stays under every state but 31f and 32c. Its allowance row waits for the offer the server names. Its picture
  // comes with the price, fading in while the words ease down to make room on the room's spring; with Reduce Motion it only
  // fades, and the words stand at once.
  private var offer: some View {
    let rows = [
      subscription.subscription?.offer.map { Text("\(PlanFormat.money($0.aiAllowance)) of AI each month for Coach and Talk") },
      Text("Talk, which writes what you say into Journal"),
      Text("On every device you sign in to"),
      Text("By hand or with your own AI, Windmill stays free"),
    ].compactMap { $0 }
    return OfferColumn {
      if showingPicture {
        Roundel(picture: Image(decorative: OfferColumn.picture))
          .transition(.opacity.animation(.easeOut(duration: 0.25)))
      }
      VStack(alignment: .leading, spacing: OfferColumn.gap) {
        Text("More of Windmill’s AI")
          .font(.title2.weight(.semibold))
          .foregroundStyle(ShellPalette.ink)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityAddTraits(.isHeader)
          .accessibilityIdentifier("buy-sheet-heading")
        VStack(alignment: .leading, spacing: 0) {
          ForEach(rows.indices, id: \.self) { index in
            if index > 0 { Divider().overlay(ShellPalette.line).padding(.leading, RoomSpace.inset) }
            rows[index]
              .font(ShellType.body)
              .foregroundStyle(ShellPalette.ink)
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(.horizontal, RoomSpace.inset)
              .padding(.vertical, 14)
          }
        }
        .fixedSize(horizontal: false, vertical: true)
        .background(ShellPalette.card, in: .card)
      }
    }
    .animation(reduceMotion ? nil : .spring, value: showingPicture)
    .padding(.top, RoomSpace.related)
  }

  // 31f, 32c: the purchase's end, alone on the sheet.
  private func outcome(symbol: String, identifier: String) -> some View {
    VStack(spacing: RoomSpace.related) {
      Spacer(minLength: RoomSpace.panel)
      Image(systemName: symbol)
        .font(.largeTitle)
        .foregroundStyle(ShellPalette.ink)
        .accessibilityHidden(true)
      if let title = presentation.title {
        Text(title)
          .font(ShellType.title)
          .foregroundStyle(ShellPalette.ink)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier(identifier)
      }
      if let sentence = presentation.sentence {
        Text(sentence)
          .font(ShellType.body)
          .foregroundStyle(ShellPalette.inkDim)
          .fixedSize(horizontal: false, vertical: true)
      }
      Spacer(minLength: RoomSpace.panel)
    }
    .multilineTextAlignment(.center)
    .frame(maxWidth: .infinity)
  }

  // The price with its renewal line, the state's label and sentence beside the control they speak of, the action, the links.
  private var band: some View {
    VStack(spacing: RoomSpace.related) {
      switch presentation {
      case .offer, .purchaseFailed, .nothingToRestore, .couldNotRestore, .notEntitled, .restoring:
        price
        if presentation == .purchaseFailed { status(identifier: "buy-state-failed") }
        buyAction
        if presentation == .nothingToRestore { status(identifier: "buy-state-restore-empty") }
        if presentation == .couldNotRestore { status(identifier: "buy-state-restore-failed") }
        if presentation == .notEntitled { status(identifier: "buy-state-restore-not-entitled") }
        if presentation == .restoring {
          progress(identifier: "buy-state-restoring")
        } else if isSignedIn {
          Button(presentation.retry == .restore ? "Try again" : "Restore purchase") {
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
      case .adding:
        progress(identifier: "buy-state-confirming")
      case .pending:
        status(symbol: "clock", identifier: "buy-state-pending")
        doneAction
      case .received:
        status(symbol: "checkmark.circle", identifier: "buy-state-received")
        doneAction
      case .notAdded:
        status(symbol: "exclamationmark.circle", identifier: "buy-state-not-added")
        Button {
          subscription.claimAgain()
        } label: {
          Text("Try again").frame(maxWidth: .infinity)
        }
        .font(ShellType.action)
        .buttonStyle(RoomPrimaryStyle(room: .shell))
        .accessibilityIdentifier("buy-sheet-claim-again")
        Button("Done") { dismiss() }
          .font(ShellType.secondaryAction)
          .foregroundStyle(ShellPalette.brand)
          .frame(minHeight: RoomSpace.minimumTarget)
          .accessibilityIdentifier("buy-sheet-not-added-done")
      case .notConfirmed:
        status(symbol: "exclamationmark.circle", identifier: "buy-state-not-confirmed")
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
      case .on, .boundElsewhere:
        doneAction
      }
    }
    .multilineTextAlignment(.center)
    .fixedSize(horizontal: false, vertical: true)
    .frame(maxWidth: .infinity)
  }

  @ViewBuilder
  private var price: some View {
    if case .loaded(let product) = subscription.productState {
      let amount = Text(product.displayPrice)
        .font(ShellType.display)
        .foregroundStyle(ShellPalette.ink)
        .accessibilityIdentifier("buy-sheet-price")
      let period = Text(PlanFormat.periodSuffix(product.subscriptionPeriod))
        .font(ShellType.title)
        .foregroundStyle(ShellPalette.inkDim)
        .accessibilityIdentifier("buy-sheet-period")
      ViewThatFits(in: .horizontal) {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
          amount
          period
        }
        VStack(spacing: 0) {
          amount
          period
        }
      }
      Text("Renews monthly until you cancel in the App Store.")
        .font(ShellType.meta)
        .foregroundStyle(ShellPalette.inkDim)
        .accessibilityIdentifier("buy-sheet-renews")
    } else if subscription.productState == .loading || subscription.readState == .loading {
      ProgressView()
        .tint(ShellPalette.brand)
        .accessibilityIdentifier("buy-sheet-loading")
    } else {
      Text("Unavailable")
        .font(ShellType.title)
        .foregroundStyle(ShellPalette.inkDim)
        .accessibilityIdentifier("buy-sheet-unavailable")
      if subscription.productState == .failed {
        Text("Couldn’t reach the App Store.")
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.inkDim)
      }
    }
  }

  @ViewBuilder
  private var buyAction: some View {
    if case .loaded = subscription.productState, subscription.canBuyAppStore {
      Button {
        Task { await subscription.buy() }
      } label: {
        Text(presentation.retry == .purchase ? "Try again" : "Subscribe")
          .frame(maxWidth: .infinity)
      }
      .font(ShellType.action)
      .buttonStyle(RoomPrimaryStyle(room: .shell))
      .disabled(subscription.isBusy)
      .accessibilityIdentifier("buy-sheet-subscribe")
    } else if subscription.productState == .failed || subscription.readState == .unavailable, presentation.retry != .restore {
      // After a failed restore its own Try again is the one shown, and it restores.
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
      .disabled(subscription.isBusy)
      .accessibilityIdentifier("buy-sheet-retry")
    }
  }

  private var doneAction: some View {
    Button { dismiss() } label: { Text("Done").frame(maxWidth: .infinity) }
      .font(ShellType.action)
      .buttonStyle(RoomPrimaryStyle(room: .shell))
      .accessibilityIdentifier("buy-sheet-outcome-done")
  }

  // The state's label with its sentence under it; an outcome that holds the band leads with its symbol.
  private func status(symbol: String? = nil, identifier: String) -> some View {
    VStack(spacing: RoomSpace.small) {
      if let symbol {
        Image(systemName: symbol)
          .font(.title2)
          .foregroundStyle(ShellPalette.ink)
          .accessibilityHidden(true)
      }
      if let title = presentation.title {
        Text(title)
          .font(symbol == nil ? ShellType.subheadline : ShellType.action)
          .foregroundStyle(ShellPalette.ink)
          .accessibilityIdentifier(identifier)
      }
      if let sentence = presentation.sentence {
        Text(sentence)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.inkDim)
      }
    }
  }

  private func progress(identifier: String) -> some View {
    HStack(spacing: RoomSpace.related) {
      ProgressView().tint(ShellPalette.brand)
      if let sentence = presentation.sentence {
        Text(sentence)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.inkDim)
          .accessibilityIdentifier(identifier)
      }
    }
    .frame(minHeight: RoomSpace.minimumTarget)
  }
}

// 31a, 31h: the offer's column, its words (the heading and the rows) over the room the sheet leaves free below them, standing
// as a stack with a spacer at its foot would. The offer's picture, given before the words, takes that room above them where
// it holds the picture at 86 pt or more, 16 pt over the heading, and is left out where it doesn't. The column is as tall with
// the picture as without it, so the picture never moves the price or makes the sheet scroll.
struct OfferColumn: Layout {
  static let picture = "windmill-one/offer"
  static let gap = RoomSpace.inset

  // The picture's diameter in the room free under the words, F: min(240, the column's width, F − 16) in whole points, or none
  // under 86, where its people turn to specks.
  static func pictureDiameter(free: CGFloat, width: CGFloat) -> CGFloat? {
    let diameter = min(240, width, free - gap).rounded(.down)
    return diameter >= 86 ? diameter : nil
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let words = subviews.last else { return .zero }
    let wordsSize = words.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
    let least = wordsSize.height + Self.gap
    return CGSize(width: proposal.width ?? wordsSize.width, height: max(proposal.height ?? least, least))
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    guard let words = subviews.last else { return }
    let wordsHeight = words.sizeThatFits(ProposedViewSize(width: bounds.width, height: nil)).height
    let wordsProposal = ProposedViewSize(width: bounds.width, height: wordsHeight)
    let free = bounds.height - wordsHeight - Self.gap
    let topCentre = CGPoint(x: bounds.midX, y: bounds.minY)

    guard let picture = subviews.dropLast().first, let diameter = Self.pictureDiameter(free: free, width: bounds.width) else {
      subviews.dropLast().first?.place(at: topCentre, anchor: .top, proposal: .zero)
      words.place(at: bounds.origin, anchor: .topLeading, proposal: wordsProposal)
      return
    }

    picture.place(at: topCentre, anchor: .top, proposal: ProposedViewSize(width: diameter, height: diameter))
    words.place(at: CGPoint(x: bounds.minX, y: bounds.minY + diameter + Self.gap), anchor: .topLeading, proposal: wordsProposal)
  }
}

// 33a–33j, 33a′, 34a–34c: Plan page pushed from You.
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

      // 33j: the live subscriptions beside the governing one, under "You’re paying twice" when two are charged real money.
      let others = subscription.liveOtherSubscriptions
      let twice = subscription.subscription?.paysTwice == true
      if !others.isEmpty {
        Section {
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
        } header: {
          if twice { Text("You’re paying twice").textCase(nil) } else { Text("Other subscriptions") }
        } footer: {
          if twice {
            footer(String(localized: "Two subscriptions pay for Windmill One. Keep one and cancel the other where it’s billed."))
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
        statusHeader(symbol: "exclamationmark.circle", title: String(localized: "Couldn’t load your plan"), sandbox: false)
      }
      .listRowBackground(ShellPalette.card)

    case .confirming:
      Section {
        EmptyView()
      } header: {
        statusHeader(symbol: "checkmark.circle", title: String(localized: "Purchase received"), sandbox: false)
      }

    case .notAdded:
      Section {
        EmptyView()
      } header: {
        statusHeader(symbol: "exclamationmark.circle", title: String(localized: "Couldn’t add your purchase"), sandbox: false)
      }

    case .activeRenewing(let renewsOn, _, let nextCharge, let store, let sandbox, let renewalSlack, let funded):
      Section {
        row(String(localized: "Renews"), value: renewalSlack ? String(localized: "Renewing") : PlanFormat.fullDate(renewsOn))
        if let nextCharge {
          row(String(localized: "Next charge"), value: PlanFormat.money(nextCharge))
        }
        if renewalSlack, !funded {
          row(String(localized: "AI allowance"), value: String(localized: "Free until renewed"))
        } else {
          allowanceLeft
        }
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        statusHeader(symbol: "checkmark.circle", title: String(localized: "Active"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: store == SubscriptionWire.appStore)

    case .activeEnds(let endsOn, let store, let sandbox):
      Section {
        allowanceLeft
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        let day = PlanFormat.shortDate(endsOn)
        statusHeader(symbol: "calendar", title: String(localized: "Ends \(day)"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: store == SubscriptionWire.appStore)

    case .grace(let store, let sandbox, let funded):
      Section {
        if funded {
          allowanceLeft
        } else {
          row(String(localized: "AI allowance"), value: String(localized: "Free until paid"))
        }
        row(String(localized: "Billed by"), value: PlanFormat.storeName(store))
      } header: {
        statusHeader(symbol: "exclamationmark.circle", title: String(localized: "Payment problem"), sandbox: sandbox)
      }
      .listRowBackground(ShellPalette.card)

      manageSection(store: store, showRefund: false)

    case .onHold(let store, let sandbox, _):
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

    case .ended(let endedOn, _, _, _):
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

    case .ownerActive(let withoutSubscription):
      Section {
        allowanceLeft
      } header: {
        statusHeader(symbol: "checkmark.circle", title: String(localized: "Active"), sandbox: false)
      } footer: {
        if withoutSubscription {
          footer(String(localized: "This account has Windmill One without a subscription. Nothing is charged."))
        }
      }
      .listRowBackground(ShellPalette.card)

    case .free:
      Section {
        allowanceLeft
      } header: {
        statusHeader(symbol: "sparkles", title: String(localized: "Free"), sandbox: false)
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  @ViewBuilder
  private var allowanceLeft: some View {
    if let allowance = subscription.allowance, let left = PlanFormat.allowanceLeft(allowance) {
      row(String(localized: "AI left"), value: left)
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
              VStack(alignment: .leading, spacing: RoomSpace.small) {
                Text("Request a refund").foregroundStyle(ShellPalette.ink)
                Text("Apple decides. A refund ends Windmill One and the AI that’s left.")
                  .font(ShellType.subheadline)
                  .foregroundStyle(ShellPalette.inkDim)
              }
              Spacer()
              DoorChevron(room: .shell)
            }
          }
          .buttonStyle(.plain)
          .accessibilityIdentifier("plan-refund")
        }
      } footer: {
        if let line = presentation.manageFooter() { footer(line) }
      }
      .listRowBackground(ShellPalette.card)
    }
  }

  @ViewBuilder
  private var bottomAction: some View {
    switch presentation {
    case .grace(let store, _, _), .onHold(let store, _, _):
      let manageURL = subscription.manageURL(for: store)
      if store == SubscriptionWire.appStore || manageURL != nil {
        primaryFooter(title: String(localized: "Update payment"), identifier: "plan-update-payment") {
          Task { await openManage(store: store, url: manageURL) }
        }
      }
    case .ended(_, _, _, true), .refunded(_, true):
      primaryFooter(title: String(localized: "Subscribe again"), identifier: "plan-subscribe-again", action: openBuySheet)
    case .free(true):
      primaryFooter(title: String(localized: "Subscribe"), identifier: "plan-subscribe", action: openBuySheet)
    case .unavailable:
      primaryFooter(title: String(localized: "Try again"), identifier: "plan-try-again") {
        Task { await reload() }
      }
    case .notAdded:
      primaryFooter(title: String(localized: "Try again"), identifier: "plan-claim-again") {
        subscription.claimAgain()
      }
    case .loading, .confirming, .activeRenewing, .activeEnds, .paused, .ended, .refunded, .ownerActive, .free:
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
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      HStack(spacing: 10) {
        Image(systemName: symbol)
          .font(.title2.weight(.semibold))
          .foregroundStyle(ShellPalette.ink)
          .accessibilityHidden(true)
        Text(title)
          .font(.title.weight(.bold))
          .foregroundStyle(ShellPalette.ink)
          .fixedSize(horizontal: false, vertical: true)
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
      ForEach(presentation.statusLines, id: \.self) { line in
        Text(line)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.inkDim)
          .fixedSize(horizontal: false, vertical: true)
      }
    }
    .textCase(nil)
    .padding(.leading, -RoomSpace.inset)
    .padding(.bottom, 10)
  }

  private func footer(_ line: String) -> some View {
    Text(line)
      .font(ShellType.meta)
      .foregroundStyle(ShellPalette.inkDim)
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

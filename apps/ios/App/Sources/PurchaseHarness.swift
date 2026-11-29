#if DEBUG
import Foundation
import Observation
import SwiftUI
import UIKit

enum PurchaseHarness {
  static let launchArgument = "-windmill-one-purchase-harness"
  static let productID = SubscriptionModel.productID

  nonisolated enum AccountProblem: Error, Equatable {
    case signedOut
    case invalidUUID(String)

    var message: String {
      switch self {
      case .signedOut:
        "Signed out. Sign in to a Windmill account before purchasing."
      case .invalidUUID(let raw):
        "Account ID is not a valid UUID: \(raw)"
      }
    }
  }

  static func isEnabled(arguments: [String] = RelaunchArguments.current) -> Bool {
    arguments.contains(launchArgument)
  }

  static func parseAccountID(_ raw: String?) -> Result<UUID, AccountProblem> {
    guard let raw, !raw.isEmpty else { return .failure(.signedOut) }
    guard let uuid = UUID(uuidString: raw) else { return .failure(.invalidUUID(raw)) }
    return .success(uuid)
  }

  static func formatPeriod(_ period: StoreProduct.Period?) -> String {
    guard let period else { return "None" }
    let unit: String = switch period.unit {
    case .day: period.value == 1 ? "day" : "days"
    case .week: period.value == 1 ? "week" : "weeks"
    case .month: period.value == 1 ? "month" : "months"
    case .year: period.value == 1 ? "year" : "years"
    case .unknown: "period"
    }
    return "\(period.value) \(unit)"
  }
}

@Observable @MainActor
final class PurchaseHarnessModel {
  let subscription: SubscriptionModel
  let printJWS: (String) -> Void
  var lastVerifiedTransaction: StoreVerifiedTransaction?
  var copiedJWS = false

  init(
    subscription: SubscriptionModel,
    printJWS: @escaping (String) -> Void = { print("[PurchaseHarness] verified JWS:\n\($0)") }
  ) {
    self.subscription = subscription
    self.printJWS = printJWS
    subscription.onVerifiedTransaction = { [weak self] transaction in
      guard let self else { return }
      self.lastVerifiedTransaction = transaction
      self.copiedJWS = false
      self.printJWS(transaction.jwsRepresentation)
    }
  }

  var accountState: Result<UUID, PurchaseHarness.AccountProblem> {
    PurchaseHarness.parseAccountID(subscription.sessionProvider()?.accountId)
  }

  var hasSessionToken: Bool {
    subscription.sessionProvider()?.token != nil
  }

  var canPurchase: Bool {
    subscription.canBuyAppStore && !subscription.isBusy
  }

  var canRestore: Bool {
    guard case .success = accountState, hasSessionToken, !subscription.isBusy else { return false }
    return true
  }

  var buyBlockedReason: String? {
    if case .failure(let problem) = accountState { return problem.message }
    if !hasSessionToken { return "Session token unavailable. Sign in again." }
    switch subscription.readState {
    case .idle, .loading:
      return "Refresh GET /v1/subscription first."
    case .unavailable:
      return "Subscription read is unavailable."
    case .loaded(let response):
      if subscription.activityState == .confirming {
        return "Purchase is being finished on the server."
      }
      if !response.isAppStorePurchasable {
        return "Backend purchasable does not include app_store."
      }
      if subscription.isSandboxBuild != false && !response.allowlisted {
        return "Sandbox build requires an allowlisted account (INV-12)."
      }
      return nil
    }
  }

  func resetForAccountChange() {
    lastVerifiedTransaction = nil
    copiedJWS = false
    subscription.accountChanged(to: subscription.sessionProvider()?.accountId)
  }

  func refresh() async {
    await subscription.refresh()
  }

  func purchase() async {
    await subscription.buy()
  }

  func restore() async {
    await subscription.restore()
  }

  func reclaimUnfinished() async {
    await subscription.reclaimUnfinishedTransactions()
  }

  func printCurrentJWS() {
    guard let transaction = lastVerifiedTransaction else { return }
    printJWS(transaction.jwsRepresentation)
  }
}

struct PurchaseHarnessView: View {
  @Bindable var harness: PurchaseHarnessModel
  let canSignIn: Bool
  let close: () -> Void
  let signIn: () -> Void

  var body: some View {
    NavigationStack {
      List {
        accountSection
        subscriptionSection
        productSection
        actionsSection
        outcomeSection
      }
      .listStyle(.insetGrouped)
      .scrollContentBackground(.hidden)
      .background(ShellPalette.canvas)
      .tint(ShellPalette.brand)
      .navigationTitle("Windmill One Harness")
      .navigationBarTitleDisplayMode(.inline)
      .toolbarBackground(ShellPalette.canvas, for: .navigationBar)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close", action: close)
        }
      }
    }
    .task {
      await harness.refresh()
    }
  }

  var accountSection: some View {
    Section("Account") {
      switch harness.accountState {
      case .success(let uuid):
        LabeledContent("Account UUID") {
          Text(uuid.uuidString)
            .font(ShellType.caption.monospaced())
            .foregroundStyle(ShellPalette.ink)
            .multilineTextAlignment(.trailing)
        }
        LabeledContent("Session token", value: harness.hasSessionToken ? "Present" : "Missing")
      case .failure(let problem):
        Text(problem.message)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.danger)
        if case .signedOut = problem, canSignIn {
          Button("Sign in", action: signIn)
            .font(ShellType.action)
            .foregroundStyle(ShellPalette.brand)
        }
      }
    }.listRowBackground(ShellPalette.card)
  }

  var subscriptionSection: some View {
    Section("Subscription (GET /v1/subscription)") {
      switch harness.subscription.readState {
      case .idle:
        LabeledContent("Read", value: "Idle")
      case .loading:
        HStack(spacing: 10) {
          ProgressView()
          Text("Reading subscription...")
            .font(ShellType.subheadline)
            .foregroundStyle(ShellPalette.inkDim)
        }
      case .unavailable:
        LabeledContent("Read") {
          Text("Unavailable")
            .foregroundStyle(ShellPalette.danger)
        }
      case .loaded(let response):
        LabeledContent("windmillOne", value: response.windmillOne ? "true" : "false")
        LabeledContent("Environment", value: response.environment)
        LabeledContent("Allowlisted", value: response.allowlisted ? "true" : "false")
        LabeledContent("Purchasable", value: response.purchasable.isEmpty ? "None" : response.purchasable.joined(separator: ", "))
        LabeledContent("Governing", value: response.governing?.state.rawValue ?? "None")
        LabeledContent("Sandbox build", value: harness.subscription.isSandboxBuild.map { $0 ? "true" : "false" } ?? "Unknown")
        LabeledContent("canBuyAppStore", value: harness.subscription.canBuyAppStore ? "true" : "false")
      }
      Button("Refresh subscription") {
        Task { await harness.refresh() }
      }
      .disabled(harness.subscription.readState == .loading)
      .foregroundStyle(ShellPalette.brand)
    }.listRowBackground(ShellPalette.card)
  }

  var productSection: some View {
    Section("Product") {
      LabeledContent("Product ID") {
        Text(PurchaseHarness.productID)
          .font(ShellType.caption.monospaced())
          .foregroundStyle(ShellPalette.inkDim)
      }
      switch harness.subscription.productState {
      case .idle:
        Text(harness.subscription.canBuyAppStore ? "Not loaded yet." : "Gated off by INV-12 until purchasable.")
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.inkDim)
      case .loading:
        HStack(spacing: 10) {
          ProgressView()
          Text("Loading from StoreKit...")
            .font(ShellType.subheadline)
            .foregroundStyle(ShellPalette.inkDim)
        }
      case .loaded(let product):
        LabeledContent("Display name", value: product.displayName)
        LabeledContent("Price", value: product.displayPrice)
        LabeledContent("Period", value: PurchaseHarness.formatPeriod(product.subscriptionPeriod))
      case .failed:
        Text("StoreKit could not load the product.")
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.danger)
      }
    }.listRowBackground(ShellPalette.card)
  }

  var actionsSection: some View {
    Section("Actions") {
      Button {
        Task { await harness.purchase() }
      } label: {
        HStack {
          Spacer()
          if harness.subscription.activityState == .purchasing || harness.subscription.activityState == .claiming {
            ProgressView().padding(.trailing, 6)
            Text(harness.subscription.activityState == .claiming ? "Claiming..." : "Purchasing...")
          } else {
            Text("Purchase Windmill One")
          }
          Spacer()
        }
        .font(ShellType.action)
        .foregroundStyle(harness.canPurchase ? ShellPalette.onBrand : ShellPalette.inkDim)
        .frame(minHeight: RoomSpace.minimumTarget)
        .background(harness.canPurchase ? ShellPalette.brand : ShellPalette.raised, in: RoundedRectangle(cornerRadius: 12))
      }
      .buttonStyle(.plain)
      .disabled(!harness.canPurchase)
      .accessibilityIdentifier("purchase-harness-buy")

      if let reason = harness.buyBlockedReason {
        Text(reason)
          .font(ShellType.caption)
          .foregroundStyle(ShellPalette.inkDim)
      }

      Button("Restore purchases") {
        Task { await harness.restore() }
      }
      .disabled(!harness.canRestore)
      .foregroundStyle(ShellPalette.brand)
      .accessibilityIdentifier("purchase-harness-restore")

      Button("Re-claim unfinished transactions") {
        Task { await harness.reclaimUnfinished() }
      }
      .disabled(!harness.canRestore)
      .foregroundStyle(ShellPalette.brand)
      .accessibilityIdentifier("purchase-harness-reclaim")
    }.listRowBackground(ShellPalette.card)
  }

  @ViewBuilder var outcomeSection: some View {
    if harness.subscription.activityState != .idle || harness.lastVerifiedTransaction != nil {
      Section("Outcome") {
        LabeledContent("Model state", value: Self.activityLabel(harness.subscription.activityState))
        if let transaction = harness.lastVerifiedTransaction {
          LabeledContent("Environment", value: transaction.environment)
          LabeledContent("Transaction ID", value: String(transaction.id))
          LabeledContent("Original ID", value: String(transaction.originalID))
          LabeledContent("appAccountToken") {
            Text(transaction.appAccountToken?.uuidString ?? "None")
              .font(ShellType.caption.monospaced())
              .foregroundStyle(ShellPalette.inkDim)
              .multilineTextAlignment(.trailing)
          }
          VStack(alignment: .leading, spacing: 6) {
            Text("Signed JWS (\(transaction.jwsRepresentation.utf8.count) bytes, printed to stdout)")
              .font(ShellType.caption)
              .foregroundStyle(ShellPalette.inkDim)
            Text(Self.previewJWS(transaction.jwsRepresentation))
              .font(ShellType.caption.monospaced())
              .foregroundStyle(ShellPalette.ink)
              .textSelection(.enabled)
          }
          Button(harness.copiedJWS ? "Copied JWS" : "Copy JWS") {
            UIPasteboard.general.string = transaction.jwsRepresentation
            harness.copiedJWS = true
          }.foregroundStyle(ShellPalette.brand)
          Button("Print JWS to console") {
            harness.printCurrentJWS()
          }.foregroundStyle(ShellPalette.brand)
        }
      }.listRowBackground(ShellPalette.card)
    }
  }

  static func activityLabel(_ state: SubscriptionModel.ActivityState) -> String {
    switch state {
    case .idle: "Idle"
    case .purchasing: "Purchasing"
    case .claiming: "Claiming"
    case .confirming: "Confirming (202 copy behind)"
    case .confirmingDelayed: "Confirming delayed (refresh to re-check)"
    case .restoring: "Restoring"
    case .bought: "Bought"
    case .restored: "Restored"
    case .pending: "Pending approval"
    case .cancelled: "User cancelled"
    case .boundToAnotherAccount: "Bound to another account (409)"
    case .restoreNothingFound: "Restore found nothing"
    case .signedOut: "Signed out (401)"
    case .claimFailed: "Claim failed (400 / unverified)"
    case .claimUnavailable: "Claim unavailable (kept unfinished)"
    case .storeUnavailable: "StoreKit unavailable"
    }
  }

  static func previewJWS(_ jws: String) -> String {
    guard jws.count > 72 else { return jws }
    return "\(jws.prefix(36))...\(jws.suffix(24))"
  }
}

struct PurchaseHarnessModifier: ViewModifier {
  let model: AppModel?
  @Binding var presented: Bool
  @Binding var introduction: Bool
  @State var harness: PurchaseHarnessModel?
  @State var openSignInOnDismiss = false

  func body(content: Content) -> some View {
    if PurchaseHarness.isEnabled() {
      content
        .onChange(of: model != nil, initial: true) { _, ready in
          if ready, harness == nil, let model {
            harness = PurchaseHarnessModel(subscription: model.subscription)
          }
        }
        .onChange(of: model?.account) { _, _ in
          harness?.resetForAccountChange()
          if presented, let harness {
            Task { await harness.refresh() }
          }
        }
        .overlay(alignment: .bottomTrailing) {
          if harness != nil, !presented {
            Button("Purchase harness") { presented = true }
              .font(ShellType.secondaryAction)
              .foregroundStyle(ShellPalette.onBrand)
              .padding(.horizontal, 14)
              .padding(.vertical, 10)
              .background(ShellPalette.brand, in: Capsule())
              .padding(.trailing, 16)
              .padding(.bottom, 16)
              .accessibilityIdentifier("purchase-harness-reopen")
          }
        }
        .sheet(isPresented: Binding(get: { harness != nil && presented }, set: { presented = $0 }), onDismiss: {
          guard openSignInOnDismiss else { return }
          openSignInOnDismiss = false
          introduction = false
          if let model, model.canSignIn { model.sheet = .keep }
        }) {
          if let model, let harness {
            PurchaseHarnessView(harness: harness, canSignIn: model.canSignIn, close: { presented = false }, signIn: {
              openSignInOnDismiss = true
              presented = false
            })
          }
        }
    } else {
      content
    }
  }
}

extension View {
  func purchaseHarness(model: AppModel?, presented: Binding<Bool>, introduction: Binding<Bool>) -> some View {
    modifier(PurchaseHarnessModifier(model: model, presented: presented, introduction: introduction))
  }
}
#endif

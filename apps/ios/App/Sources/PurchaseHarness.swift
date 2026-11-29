#if DEBUG
import Foundation
import Observation
import StoreKit
import SwiftUI
import UIKit

enum PurchaseHarness {
  static let launchArgument = "-windmill-one-purchase-harness"
  static let productID = "works.windmill.app.one.monthly"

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
}

nonisolated enum PurchaseHarnessError: LocalizedError, Equatable {
  case productNotFound(String)

  var errorDescription: String? {
    switch self {
    case .productNotFound(let id):
      "StoreKit returned no product for \(id)."
    }
  }
}

struct HarnessProduct: Equatable {
  let id: String
  let displayName: String
  let displayPrice: String
  let periodDescription: String
}

struct VerifiedPurchase {
  let productID: String
  let environment: String
  let transactionID: String
  let originalID: String
  let appAccountToken: UUID?
  let jws: String
  let finish: @MainActor () async -> Void
}

enum HarnessPurchaseOutcome {
  case verified(VerifiedPurchase)
  case unverified(String)
  case userCancelled
  case pending
  case failed(String)
}

protocol PurchaseHarnessStore {
  func loadProduct(id: String) async throws -> HarnessProduct
  func purchase(productID: String, appAccountToken: UUID) async throws -> HarnessPurchaseOutcome
}

final class StoreKitPurchaseHarnessStore: PurchaseHarnessStore {
  var cachedProducts: [String: Product] = [:]

  func fetchProduct(id: String) async throws -> Product {
    let products = try await Product.products(for: [id])
    guard let product = products.first(where: { $0.id == id }) else {
      throw PurchaseHarnessError.productNotFound(id)
    }
    cachedProducts[id] = product
    return product
  }

  func loadProduct(id: String) async throws -> HarnessProduct {
    let product = try await fetchProduct(id: id)
    return HarnessProduct(
      id: product.id,
      displayName: product.displayName,
      displayPrice: product.displayPrice,
      periodDescription: Self.formatPeriod(product.subscription?.subscriptionPeriod)
    )
  }

  func purchase(productID: String, appAccountToken: UUID) async throws -> HarnessPurchaseOutcome {
    let product: Product
    if let cached = cachedProducts[productID] {
      product = cached
    } else {
      product = try await fetchProduct(id: productID)
    }
    let result = try await product.purchase(options: [.appAccountToken(appAccountToken)])
    switch result {
    case .success(let verification):
      switch verification {
      case .verified(let transaction):
        return .verified(VerifiedPurchase(
          productID: transaction.productID,
          environment: transaction.environment.rawValue,
          transactionID: String(transaction.id),
          originalID: String(transaction.originalID),
          appAccountToken: transaction.appAccountToken,
          jws: verification.jwsRepresentation,
          finish: { await transaction.finish() }
        ))
      case .unverified(_, let error):
        return .unverified(error.localizedDescription)
      }
    case .userCancelled:
      return .userCancelled
    case .pending:
      return .pending
    @unknown default:
      return .failed("Unknown StoreKit purchase result.")
    }
  }

  static func formatPeriod(_ period: Product.SubscriptionPeriod?) -> String {
    guard let period else { return "None" }
    let unit: String
    switch period.unit {
    case .day: unit = period.value == 1 ? "day" : "days"
    case .week: unit = period.value == 1 ? "week" : "weeks"
    case .month: unit = period.value == 1 ? "month" : "months"
    case .year: unit = period.value == 1 ? "year" : "years"
    @unknown default: unit = "period"
    }
    return "\(period.value) \(unit)"
  }
}

@Observable @MainActor
final class PurchaseHarnessModel {
  enum ProductState: Equatable {
    case idle
    case loading
    case loaded(HarnessProduct)
    case failed(String)
  }

  enum PurchaseState {
    case idle
    case purchasing
    case verified(VerifiedPurchase, finished: Bool, finishing: Bool)
    case unverified(String)
    case cancelled
    case pending
    case refused(String)
    case failed(String)
  }

  let store: any PurchaseHarnessStore
  let accountID: () -> String?
  let printJWS: (String) -> Void
  var productState: ProductState = .idle
  var purchaseState: PurchaseState = .idle
  var copiedJWS = false
  @ObservationIgnored var accountEpoch = 0

  init(
    store: any PurchaseHarnessStore = StoreKitPurchaseHarnessStore(),
    accountID: @escaping () -> String?,
    printJWS: @escaping (String) -> Void = { print("[PurchaseHarness] verified JWS:\n\($0)") }
  ) {
    self.store = store
    self.accountID = accountID
    self.printJWS = printJWS
  }

  var accountState: Result<UUID, PurchaseHarness.AccountProblem> {
    PurchaseHarness.parseAccountID(accountID())
  }

  var isPurchasing: Bool {
    if case .purchasing = purchaseState { return true }
    return false
  }

  var isFinishing: Bool {
    if case .verified(_, _, finishing: true) = purchaseState { return true }
    return false
  }

  var canPurchase: Bool {
    guard case .loaded = productState, case .success = accountState, !isPurchasing, !isFinishing else { return false }
    return true
  }

  func resetForAccountChange() {
    accountEpoch += 1
    copiedJWS = false
    if !isPurchasing { purchaseState = .idle }
  }

  func loadProduct() async {
    guard productState != .loading else { return }
    productState = .loading
    do {
      let product = try await store.loadProduct(id: PurchaseHarness.productID)
      productState = .loaded(product)
    } catch {
      productState = .failed(error.localizedDescription)
    }
  }

  func purchase() async {
    guard !isPurchasing, !isFinishing else { return }
    guard case .loaded(let product) = productState else {
      purchaseState = .refused("Product is not loaded.")
      return
    }
    let accountUUID: UUID
    switch accountState {
    case .success(let uuid):
      accountUUID = uuid
    case .failure(let problem):
      purchaseState = .refused(problem.message)
      return
    }
    let epoch = accountEpoch
    copiedJWS = false
    purchaseState = .purchasing
    do {
      let outcome = try await store.purchase(productID: product.id, appAccountToken: accountUUID)
      guard accountEpoch == epoch, case .success(let currentUUID) = accountState, currentUUID == accountUUID else {
        purchaseState = .idle
        return
      }
      switch outcome {
      case .verified(let purchase):
        printJWS(purchase.jws)
        purchaseState = .verified(purchase, finished: false, finishing: false)
      case .unverified(let reason):
        purchaseState = .unverified(reason)
      case .userCancelled:
        purchaseState = .cancelled
      case .pending:
        purchaseState = .pending
      case .failed(let message):
        purchaseState = .failed(message)
      }
    } catch {
      guard accountEpoch == epoch, case .success(let currentUUID) = accountState, currentUUID == accountUUID else {
        purchaseState = .idle
        return
      }
      purchaseState = .failed(error.localizedDescription)
    }
  }

  func finishTransaction() async {
    guard case .verified(let purchase, finished: false, finishing: false) = purchaseState else { return }
    let epoch = accountEpoch
    purchaseState = .verified(purchase, finished: false, finishing: true)
    await purchase.finish()
    guard accountEpoch == epoch,
          case .verified(let current, finished: false, finishing: true) = purchaseState,
          current.transactionID == purchase.transactionID else { return }
    purchaseState = .verified(purchase, finished: true, finishing: false)
  }

  func printCurrentJWS() {
    guard case .verified(let purchase, _, _) = purchaseState else { return }
    printJWS(purchase.jws)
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
        productSection
        purchaseSection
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
      if harness.productState == .idle { await harness.loadProduct() }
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

  var productSection: some View {
    Section("Product") {
      LabeledContent("Product ID") {
        Text(PurchaseHarness.productID)
          .font(ShellType.caption.monospaced())
          .foregroundStyle(ShellPalette.inkDim)
      }
      switch harness.productState {
      case .idle, .loading:
        HStack(spacing: 10) {
          ProgressView()
          Text("Loading from StoreKit...")
            .font(ShellType.subheadline)
            .foregroundStyle(ShellPalette.inkDim)
        }
      case .loaded(let product):
        LabeledContent("Display name", value: product.displayName)
        LabeledContent("Price", value: product.displayPrice)
        LabeledContent("Period", value: product.periodDescription)
      case .failed(let message):
        Text(message)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.danger)
      }
      Button("Reload product") {
        Task { await harness.loadProduct() }
      }
      .disabled(harness.productState == .loading)
      .foregroundStyle(ShellPalette.brand)
    }.listRowBackground(ShellPalette.card)
  }

  var purchaseSection: some View {
    Section("Purchase") {
      Button {
        Task { await harness.purchase() }
      } label: {
        HStack {
          Spacer()
          if harness.isPurchasing {
            ProgressView().padding(.trailing, 6)
            Text("Purchasing...")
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
    }.listRowBackground(ShellPalette.card)
  }

  @ViewBuilder var outcomeSection: some View {
    switch harness.purchaseState {
    case .idle:
      EmptyView()
    case .purchasing:
      Section("Outcome") {
        HStack(spacing: 10) {
          ProgressView()
          Text("Waiting for StoreKit...")
            .font(ShellType.subheadline)
            .foregroundStyle(ShellPalette.inkDim)
        }
      }.listRowBackground(ShellPalette.card)
    case .verified(let purchase, let finished, let finishing):
      Section("Outcome") {
        LabeledContent("Status") {
          Text(finished ? "Verified (finished)" : "Verified (unfinished)")
            .font(ShellType.secondaryAction)
            .foregroundStyle(ShellPalette.brand)
        }
        LabeledContent("Environment", value: purchase.environment)
        LabeledContent("Transaction ID", value: purchase.transactionID)
        LabeledContent("Original ID", value: purchase.originalID)
        LabeledContent("appAccountToken") {
          Text(purchase.appAccountToken?.uuidString ?? "None")
            .font(ShellType.caption.monospaced())
            .foregroundStyle(ShellPalette.inkDim)
            .multilineTextAlignment(.trailing)
        }
        VStack(alignment: .leading, spacing: 6) {
          Text("Signed JWS (\(purchase.jws.utf8.count) bytes, printed to stdout)")
            .font(ShellType.caption)
            .foregroundStyle(ShellPalette.inkDim)
          Text(Self.previewJWS(purchase.jws))
            .font(ShellType.caption.monospaced())
            .foregroundStyle(ShellPalette.ink)
            .textSelection(.enabled)
        }
        Button(harness.copiedJWS ? "Copied JWS" : "Copy JWS") {
          UIPasteboard.general.string = purchase.jws
          harness.copiedJWS = true
        }.foregroundStyle(ShellPalette.brand)
        Button("Print JWS to console") {
          harness.printCurrentJWS()
        }.foregroundStyle(ShellPalette.brand)
        if !finished {
          Button {
            Task { await harness.finishTransaction() }
          } label: {
            if finishing {
              HStack(spacing: 8) {
                ProgressView()
                Text("Finishing transaction...")
              }
            } else {
              Text("Finish transaction")
            }
          }
          .disabled(finishing)
          .font(ShellType.action)
          .foregroundStyle(ShellPalette.brand)
          .accessibilityIdentifier("purchase-harness-finish")
        }
      }.listRowBackground(ShellPalette.card)
    case .unverified(let reason):
      Section("Outcome") {
        LabeledContent("Status", value: "Unverified")
        Text(reason)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.danger)
      }.listRowBackground(ShellPalette.card)
    case .cancelled:
      Section("Outcome") {
        LabeledContent("Status", value: "User cancelled")
      }.listRowBackground(ShellPalette.card)
    case .pending:
      Section("Outcome") {
        LabeledContent("Status", value: "Pending")
      }.listRowBackground(ShellPalette.card)
    case .refused(let reason):
      Section("Outcome") {
        LabeledContent("Status", value: "Refused")
        Text(reason)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.danger)
      }.listRowBackground(ShellPalette.card)
    case .failed(let message):
      Section("Outcome") {
        LabeledContent("Status", value: "Error")
        Text(message)
          .font(ShellType.subheadline)
          .foregroundStyle(ShellPalette.danger)
      }.listRowBackground(ShellPalette.card)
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
            harness = PurchaseHarnessModel(store: StoreKitPurchaseHarnessStore(), accountID: { model.account })
          }
        }
        .onChange(of: model?.account) { _, _ in
          harness?.resetForAccountChange()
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

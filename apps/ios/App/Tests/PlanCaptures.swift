import Foundation
import SwiftUI
import Testing
import UIKit
import DomainKit
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
@testable import Windmill

// Every state of the Windmill One screen, over a room and pushed from You, of its row in You, and of Delete account's subscription fact, as PNGs. README: Design captures.
@Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["WM_PLAN_CAPTURE"] != nil, "the Windmill One captures run under WM_PLAN_CAPTURE=<folder>"))
@MainActor struct PlanCaptures {
  private nonisolated struct PlayedStore: SubscriptionStore {
    var price: String?
    var sandbox = false
    var purchase: @Sendable () async throws -> StorePurchaseResult = { .userCancelled }
    var sync: @Sendable () async throws -> Void = {}
    var entitlement: StoreVerifiedTransaction?

    func isSandboxBuild() async -> Bool? { sandbox }
    func loadProduct(id: String) async throws -> StoreProduct {
      guard let price else { throw SubscriptionStoreError.unavailable }
      return StoreProduct(id: id, displayName: "Windmill One", displayPrice: price, subscriptionPeriod: .init(unit: .month, value: 1))
    }
    func purchase(productID: String, appAccountToken: UUID) async throws -> StorePurchaseResult { try await purchase() }
    func syncAppStore() async throws { try await sync() }
    func currentEntitlements() async -> [StoreVerifiedTransaction] { entitlement.map { [$0] } ?? [] }
    func unfinishedTransactions() async -> [StoreVerifiedTransaction] { [] }
    func transactionUpdates() -> AsyncStream<StoreVerifiedTransaction> { AsyncStream { $0.finish() } }
    func latestTransactionID(for productID: String) async -> UInt64? { nil }
  }

  private nonisolated struct PlayedService: SubscriptionTransport {
    var response: SubscriptionResponse?
    var claim = AppStoreClaimOutcome.unavailable
    var answersLate = false
    let claimed = SyncBox<SubscriptionResponse?>(nil)

    // An accepted claim is what the account holds from then on.
    func fetchSubscription(token: SessionToken) async throws -> SubscriptionResponse {
      if answersLate { try await Task.sleep(for: .seconds(60)) }
      guard let response = claimed.withLock({ $0 }) ?? response else { throw URLError(.notConnectedToInternet) }
      return response
    }
    func claimAppStoreTransaction(_ request: AppStoreClaimRequest, token: SessionToken) async throws -> AppStoreClaimOutcome {
      if case .accepted(let response) = claim { claimed.withLock { $0 = response } }
      return claim
    }
  }

  private func record(_ state: SubscriptionState, id: String = "sub_1", store: String = SubscriptionWire.appStore, renews: Bool = true,
                      charge: SubscriptionMoney? = SubscriptionMoney(amount: "12.00", currency: "USD"), periodEndsIn days: Int64 = 20,
                      endReason: String? = nil) -> SubscriptionRecord {
    let day: Int64 = 86_400_000, end = Int64(Date().timeIntervalSince1970 * 1000) + days * day, charges = renews && state == .active
    return SubscriptionRecord(
      subscriptionId: id, store: store, state: state, startedAt: end - 30 * day, currentPeriod: SubscriptionPeriod(start: end - 30 * day, end: end),
      accessUntil: state == .active ? end : nil, autoRenew: renews, nextChargeAt: charges ? end : nil, nextCharge: charges ? charge : nil,
      nextProductId: nil, cancelRequestedAt: nil, paymentFailedAt: nil, graceEndsAt: nil, pauseScheduledFor: nil, pausedAt: nil, resumesAt: nil,
      offerKind: nil, offerEndsAt: nil, endedAt: state.isLive ? nil : end, endReason: endReason)
  }

  private func response(_ governing: SubscriptionRecord? = nil, one: Bool = true, environment: String = "production",
                        others: [SubscriptionRecord] = [], canBuy: Bool = false) -> SubscriptionResponse {
    SubscriptionResponse(
      windmillOne: one, environment: environment, plan: one ? "one" : nil, accessUntil: governing?.accessUntil,
      governing: governing, others: others, manage: nil, purchasable: canBuy ? [SubscriptionWire.appStore] : [],
      offer: canBuy ? SubscriptionOffer(aiAllowance: SubscriptionMoney(amount: "7.00", currency: "USD")) : nil)
  }

  private func subscription(_ service: PlayedService, store: PlayedStore, account: UUID = UUID(),
                            claimRetryDelays: [Duration] = SubscriptionModel.defaultClaimRetryDelays) async -> SubscriptionModel {
    let model = SubscriptionModel(store: store, transport: service,
                                  session: { SubscriptionSession(accountId: account.uuidString.lowercased(), token: SessionToken("tok-1")) },
                                  claimRetryDelays: claimRetryDelays)
    await model.refresh()
    return model
  }

  private func transaction(for account: UUID) -> StoreVerifiedTransaction {
    StoreVerifiedTransaction(id: 101, originalID: 101, productID: SubscriptionWire.productID, environment: "production",
                             appAccountToken: account, jwsRepresentation: "header.payload.sig", finish: {})
  }

  private func verified(for account: UUID) -> StorePurchaseResult {
    .verified(transaction(for: account))
  }

  // The You sheet's stack, with the screen pushed as You pushes it.
  private func pushed(@ViewBuilder _ screen: @escaping () -> some View) -> some View {
    NavigationStack(path: .constant([0])) {
      ShellPalette.canvas.ignoresSafeArea()
        .toolbarBackground(ShellPalette.canvas, for: .navigationBar).roomBar(.shell)
        .navigationDestination(for: Int.self) { _ in screen() }
    }
    .tint(ShellPalette.brand)
    .presentationBackground(ShellPalette.canvas)
  }

  private func wait(_ what: String, for condition: () -> Bool) async throws {
    for _ in 0..<100 where !condition() { try await Task.sleep(for: .milliseconds(50)) }
    try #require(condition(), "\(what) within 5 s")
  }

  // WM_PLAN_CAPTURE_LOOK picks the look: dark when unset, daylight, or ax5, which also draws a window tall enough to hold the scroll.
  private func capture(_ state: String, until ready: () -> Bool = { true }, @ViewBuilder screen: () -> some View) async throws {
    let environment = ProcessInfo.processInfo.environment
    let folder = URL(fileURLWithPath: try #require(environment["WM_PLAN_CAPTURE"])), look = environment["WM_PLAN_CAPTURE_LOOK"] ?? "dark"
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.overrideUserInterfaceStyle = look == "daylight" ? .light : .dark
    if look == "ax5" { window.traitOverrides.preferredContentSizeCategory = .accessibilityExtraExtraExtraLarge }
    let shown = screen().environment(\.locale, .app)
    window.rootViewController = UIHostingController(rootView: ShellPalette.canvas.ignoresSafeArea().sheet(isPresented: .constant(true)) { shown })
    UIView.setAnimationsEnabled(false)
    defer {
      window.rootViewController?.dismiss(animated: false)
      window.isHidden = true; window.rootViewController = nil
      UIView.setAnimationsEnabled(true)
    }
    window.isHidden = false
    try await wait("the sheet of \(state)") { window.rootViewController?.presentedViewController != nil }
    try await wait(state, for: ready)
    for suffix in look == "dark" ? [""] : look == "ax5" ? ["-ax5", "-ax5-whole"] : ["-\(look)"] {
      if suffix.hasSuffix("-whole") { window.frame.size.height = 2600 }
      window.layoutIfNeeded()
      try await Task.sleep(for: .milliseconds(400))
      let format = UIGraphicsImageRendererFormat()
      format.scale = scene.screen.scale
      let image = UIGraphicsImageRenderer(size: window.bounds.size, format: format).image { _ in
        #expect(window.drawHierarchy(in: window.bounds, afterScreenUpdates: true))
      }
      try #require(image.pngData()).write(to: folder.appending(path: "\(state)\(suffix).png"))
    }
  }

  @Test func theScreenOverARoomInEveryPurchaseState() async throws {
    let account = UUID(), bought = verified(for: account)
    let price = PlanFormat.money(SubscriptionMoney(amount: "12.00", currency: "USD"))
    let free = response(one: false, canBuy: true), one = response(record(.active))
    func sheet(_ state: String, _ store: PlayedStore, claim: AppStoreClaimOutcome = .unavailable, claimRetryDelays: [Duration] = [.seconds(60)],
               after act: (SubscriptionModel) async -> Void = { _ in }, until ready: (SubscriptionModel) -> Bool = { _ in true }) async throws {
      let model = await subscription(PlayedService(response: free, claim: claim), store: store, account: account, claimRetryDelays: claimRetryDelays)
      defer { model.stop() }
      await act(model)
      try await capture(state, until: { ready(model) }) { WindmillOneSheet(subscription: model) }
    }
    try await sheet("buy-offer", PlayedStore(price: price), until: { $0.product != nil })
    try await sheet("buy-product-failed", PlayedStore(), until: { $0.productState == .failed })
    try await sheet("buy-pending", PlayedStore(price: price, purchase: { .pending }), after: { await $0.buy() })
    try await sheet("buy-adding", PlayedStore(price: price, purchase: { try await Task.sleep(for: .seconds(20)); return .userCancelled }),
                    after: { model in Task { await model.buy() } }, until: { $0.activityState == .purchasing })
    try await sheet("buy-on", PlayedStore(price: price, purchase: { bought }), claim: .accepted(one), after: { await $0.buy() })
    try await sheet("buy-received", PlayedStore(price: price, purchase: { bought }), after: { await $0.buy() })
    try await sheet("buy-not-added", PlayedStore(price: price, purchase: { bought }), claimRetryDelays: [], after: { await $0.buy() },
                    until: { $0.activityState == .claimStopped })
    try await sheet("buy-purchase-failed", PlayedStore(price: price, purchase: { throw SubscriptionStoreError.unavailable }), after: { await $0.buy() })
    try await sheet("buy-not-confirmed", PlayedStore(price: price, purchase: { .unverified }), after: { await $0.buy() })
    try await sheet("buy-restoring", PlayedStore(price: price, sync: { try await Task.sleep(for: .seconds(20)) }),
                    after: { model in Task { await model.restore() } }, until: { $0.activityState == .restoring })
    try await sheet("buy-nothing-to-restore", PlayedStore(price: price), after: { await $0.restore() })
    try await sheet("buy-restore-failed", PlayedStore(price: price, sync: { throw SubscriptionStoreError.unavailable }), after: { await $0.restore() })
    try await sheet("buy-restore-failed-no-price", PlayedStore(sync: { throw SubscriptionStoreError.unavailable }), after: { await $0.restore() },
                    until: { $0.productState == .failed })
    try await sheet("buy-restore-not-entitled", PlayedStore(price: price, entitlement: transaction(for: account)), claim: .accepted(free),
                    after: { await $0.restore() })
    try await sheet("buy-linked-elsewhere", PlayedStore(price: price, purchase: { bought }), claim: .boundToAnotherAccount, after: { await $0.buy() })
  }

  @Test func theScreenPushedFromYouInEveryStanding() async throws {
    func page(_ state: String, _ response: SubscriptionResponse?, sandbox: Bool = false) async throws {
      let model = await subscription(PlayedService(response: response), store: PlayedStore(sandbox: sandbox))
      try await capture(state, until: { model.readState != .loading }) { pushed { WindmillOneScreen(subscription: model) } }
    }
    let ended = { (reason: String) in response(record(.expired, renews: false, periodEndsIn: -3, endReason: reason), one: false, canBuy: true) }
    try await page("plan-renewing", response(record(.active)))
    try await page("plan-renewal-awaited", response(record(.active, periodEndsIn: 0)))
    try await page("plan-renewal-off", response(record(.active, renews: false)))
    try await page("plan-grace", response(record(.grace)))
    try await page("plan-on-hold", response(record(.onHold), one: false))
    try await page("plan-ended-renewal-off", ended("cancelled"))
    try await page("plan-ended-billing", ended("billing"))
    try await page("plan-ended", ended("unknown"))
    try await page("plan-refunded", response(record(.revoked, renews: false, periodEndsIn: -3, endReason: "refunded"), one: false, canBuy: true))
    try await page("plan-unavailable", nil)
    try await page("plan-owner", response())
    try await page("plan-free", response(one: false))
    try await page("plan-paying-twice", response(record(.active), others: [record(.active, id: "sub_2", store: "play_store")]))
    try await page("plan-sandbox", response(record(.active), environment: "sandbox"), sandbox: true)
    try await page("plan-sandbox-grace", response(record(.grace), environment: "sandbox"), sandbox: true)
    try await page("plan-other-store", response(record(.active, store: "play_store")))

    let account = UUID(), bought = verified(for: account)
    let received = await subscription(PlayedService(response: response(one: false, canBuy: true)),
                                      store: PlayedStore(price: "", purchase: { bought }), account: account, claimRetryDelays: [.seconds(60)])
    defer { received.stop() }
    await received.buy()
    try await capture("plan-received") { pushed { WindmillOneScreen(subscription: received) } }

    let notAdded = await subscription(PlayedService(response: response(one: false, canBuy: true)),
                                      store: PlayedStore(price: "", purchase: { bought }), account: account, claimRetryDelays: [])
    await notAdded.buy()
    try await capture("plan-not-added", until: { notAdded.activityState == .claimStopped }) { pushed { WindmillOneScreen(subscription: notAdded) } }
  }

  // Windmill One's row as You draws it, every line it can say in one card (Shell · iOS S.13).
  @Test func theRowOfYouInEveryLine() async throws {
    let lines: [WindmillOneLine] = [.gives(on: true), .gives(on: false), .stands("Ends Jan 14"), .stands("Renewing"), .stands("Paused"),
                                    .stands("Confirming"), .needsYou("Payment didn’t go through"), .needsYou("Couldn’t add your purchase"),
                                    .needsYou("You’re paying twice"), .plan("Free"), .plan(nil), .plan("Couldn’t load")]
    try await capture("S.13-windmill-one-row") {
      NavigationStack {
        List {
          Section {
            ForEach(lines.indices, id: \.self) { index in NavigationLink(value: index) { WindmillOneRow(line: lines[index]) } }
          }.listRowBackground(ShellPalette.card)
        }.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(ShellPalette.canvas).listRowSeparatorTint(ShellPalette.line)
      }
    }
  }

  @Test func deleteAccountInEveryState() async throws {
    let states: [(String, PlayedService)] = [
      ("delete-renewing", PlayedService(response: response(record(.active)))),
      ("delete-retrying", PlayedService(response: response(record(.grace)))),
      ("delete-two-charging", PlayedService(response: response(record(.active), others: [record(.active, id: "sub_2", store: "play_store")]))),
      ("delete-sandbox", PlayedService(response: response(record(.active), environment: "sandbox"))),
      ("delete-renewal-off", PlayedService(response: response(record(.active, renews: false)))),
      ("delete-unknown", PlayedService(response: nil)),
      ("delete-loading", PlayedService(response: response(record(.active)), answersLate: true)),
    ]
    for (state, service) in states {
      let server = JournalModelTransport(), tokens = InMemoryTokenStore(), binding = GymBinding()
      let store = try Store.inMemory(registry: SyncSchema.registry, crashPoints: .none,
                                     deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
      let engine = try SyncEngine(config: EngineConfig(appVersion: "test", surface: .ios), bindings: [binding], store: store, transport: server,
                                  tokens: tokens, forkGuard: InMemoryForkGuardStore(), clock: .system, random: SeededRandomSource(seed: 17),
                                  connectivity: SwitchedConnectivity(), telemetry: NoopTelemetry())
      let runner = ActionRunner(replica: engine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
      let runtime = AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"], bundle: .tests), engine: engine,
                               auth: NativeAuth(baseURL: nil, fake: server), runner: runner, revocations: InMemoryTokenStore(),
                               telemetry: NoopTelemetry(), gymBinding: binding)
      let model = try AppModel(runner: runner, preferences: UserDefaults(suiteName: UUID().uuidString)!, runtime: runtime,
                               subscriptionStore: PlayedStore(), subscriptionTransport: service)
      defer { model.gym.stop() }
      try await model.signIn(server.identity(email: "sam@example.com"))
      let read = Task { await model.subscription.refresh() }
      defer { read.cancel() }
      if service.answersLate {
        try await capture(state, until: { model.subscription.readState == .loading }) { pushed { DeleteAccountScreen(model: model) {} } }
        continue
      }
      await read.value
      try await capture(state, until: { model.subscription.readState != .loading }) { pushed { DeleteAccountScreen(model: model) {} } }
    }
  }
}

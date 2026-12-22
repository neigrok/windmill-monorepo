import StoreKit
import SwiftUI
import UIKit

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

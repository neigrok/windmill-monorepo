import SwiftUI
import Testing
import UIKit
@testable import Windmill

@MainActor struct OpenFormsTests {
  // A swipe sends a sheet away until its form holds words.
  @Test func aFormThatHoldsWordsIsNotSwipedAway() async throws {
    var held: [Bool] = []
    for changed in [false, true] {
      let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      let window = UIWindow(windowScene: scene)
      defer { window.isHidden = true; window.rootViewController = nil }
      window.rootViewController = UIHostingController(rootView: Color.clear.sheet(isPresented: .constant(true)) {
        Text("Big set").holdsWords(changed, discard: {})
      })
      window.makeKeyAndVisible()

      let deadline = ContinuousClock.now + .seconds(5)
      while window.rootViewController?.presentedViewController?.viewIfLoaded?.window == nil, ContinuousClock.now < deadline {
        try await Task.sleep(for: .milliseconds(20))
      }
      try await Task.sleep(for: .milliseconds(200))
      held.append(try #require(window.rootViewController?.presentedViewController).isModalInPresentation)
    }
    #expect(held == [false, true])
  }
}

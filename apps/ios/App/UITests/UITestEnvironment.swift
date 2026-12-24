import XCTest

// What the stack a case runs on tells it by its environment, in the order named. Where any of it is missing the case skips,
// and the skip names the stack's script and what was missing, which a stack's run prints (tools/local-stack/suite_log.py).
func stackVariables(_ names: String..., from stack: String) throws -> [String] {
  let environment = ProcessInfo.processInfo.environment
  let missing = names.filter { environment[$0] == nil }
  guard missing.isEmpty else { throw XCTSkip("requires \(stack) for \(missing.joined(separator: ", "))") }
  return names.compactMap { environment[$0] }
}

@objc(UITestEnvironment)
final class UITestEnvironment: NSObject, XCTestObservation {
  override init() {
    super.init()
    XCTestObservationCenter.shared.addTestObserver(self)
  }

  func testBundleWillStart(_ testBundle: Bundle) {
    let prepare: @MainActor @Sendable () -> Void = {
      XCUIDevice.shared.press(.home)
      let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
      springboard.activate()
      precondition(springboard.wait(for: .runningForeground, timeout: 30),
        "SpringBoard must reach the foreground before UI tests begin")
      precondition(springboard.icons["Safari"].wait(for: \.isHittable, toEqual: true, timeout: 30),
        "The Home screen must accept a native hit before UI tests begin")
    }
    if Thread.isMainThread {
      MainActor.assumeIsolated { prepare() }
      return
    }
    DispatchQueue.main.sync { prepare() }
  }
}

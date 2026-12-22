import Foundation
import Testing
@testable import Windmill

// A test's own stub named for the Objective-C runtime, with no module in its name, as `@objc(Name)` gives one.
@objc(CanaryStub) nonisolated final class CanaryStub: URLProtocol, @unchecked Sendable {
  override class func canInit(with request: URLRequest) -> Bool { false }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
  override func startLoading() {}
  override func stopLoading() {}
}

// The guard every test runs under (`TestEnvironment`), pinned without a request: the run that relies on it records no
// issue of it when it holds, and none when it is gone.
struct LoopbackGuardTests {
  // It refuses every web host but the loopback, sits first in every session a test makes from `default` or `ephemeral`,
  // naming the test, and after the test's and the app's own protocol classes, whatever their runtime names.
  @Test func theGuardRefusesAllButTheLoopbackInEverySessionATestMakesAfterItsOwnStubs() throws {
    let asked = ["https://windmill.works/v1/me", "wss://windmill.works/v1/live", "http://127.0.0.1:1/v1/me", "http://localhost:8089/", "file:///tmp/page"]
    let refused = try asked.map { LoopbackGuard.canInit(with: URLRequest(url: try #require(URL(string: $0)))) }
    #expect(refused == [true, true, false, false, false])

    let made = [URLSessionConfiguration.default, URLSessionConfiguration.ephemeral]
    let test = try #require(Test.current)
    #expect(made.map { $0.protocolClasses?.first.map(NSStringFromClass) } == ["WindmillTests.LoopbackGuard", "WindmillTests.LoopbackGuard"])
    #expect(made.map { $0.httpAdditionalHeaders?[LoopbackGuard.testHeader] as? String } == ["\(test.id)", "\(test.id)"])

    let stubbed = URLSessionConfiguration.ephemeral
    stubbed.protocolClasses = [NoNetworkLoader.self, CanaryStub.self]
    #expect(stubbed.protocolClasses?.map(NSStringFromClass) == ["Windmill.NoNetworkLoader", "CanaryStub", "WindmillTests.LoopbackGuard"])
  }
}

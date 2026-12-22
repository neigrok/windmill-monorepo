import Foundation
import ObjectiveC
import Testing

// The test bundle's principal class (`NSPrincipalClass`): before any test runs, every request a test makes is held to the
// loopback, or the run does not start.
@objc(TestEnvironment) nonisolated final class TestEnvironment: NSObject {
  override init() {
    super.init()
    LoopbackGuard.install()
  }
}

extension Bundle {
  // The test bundle, whose Info names no server: settings read from it point every door at none.
  static let tests = Bundle(for: TestEnvironment.self)
}

// A request to any host but the loopback is refused before it leaves, and fails the run with an issue naming the test
// whose session asked, so no test reaches a real server, production least of all, by leaving a setting out. The issue is
// recorded on the URL loading system's thread, outside any test's task: XCTest fails the test, Swift Testing files it
// under no test and fails the run. The guard answers after the protocol classes a test or the app sets, which still
// answer their fake hosts, and before the system's, which would send. A background session's requests leave from the
// system's daemon, which no protocol class sees: the guard cannot hold them, so a test makes none.
nonisolated final class LoopbackGuard: URLProtocol, @unchecked Sendable {
  // The test that made a session, on every request of it: a configuration does not know the hosts its session will ask,
  // and the guard, which reads it on a request it refuses, runs on no test's task.
  static let testHeader = "X-Windmill-Test"

  // Every session's configuration lists the guard: one made from `default` or `ephemeral` names the test that made it,
  // and protocol classes set on one keep the guard after the test's and the app's own, told apart by the bundle each
  // comes from; `URLSession.shared` asks the registered classes. A method it cannot replace stops the test run.
  static func install() {
    URLProtocol.registerClass(LoopbackGuard.self)

    let setter = NSSelectorFromString("setProtocolClasses:")
    guard let method = class_getInstanceMethod(URLSessionConfiguration.self, setter) else {
      fatalError("The loopback guard cannot install: URLSessionConfiguration has no setProtocolClasses:, so no test may run")
    }
    typealias Setter = @convention(c) (AnyObject, Selector, NSArray?) -> Void
    let original = unsafeBitCast(method_getImplementation(method), to: Setter.self)
    let guarded: @convention(block) (AnyObject, NSArray?) -> Void = { configuration, classes in
      let given = ((classes as? [AnyClass]) ?? []).filter { $0 != LoopbackGuard.self }
      let ourBundles = [Bundle.tests, Bundle.main]
      let ours = given.filter { ourBundles.contains(Bundle(for: $0)) }
      let system = given.filter { !ourBundles.contains(Bundle(for: $0)) }
      original(configuration, setter, (ours + [LoopbackGuard.self] + system) as NSArray)
    }
    method_setImplementation(method, imp_implementationWithBlock(guarded))

    for name in ["defaultSessionConfiguration", "ephemeralSessionConfiguration"] {
      let selector = NSSelectorFromString(name)
      guard let method = class_getClassMethod(URLSessionConfiguration.self, selector) else {
        fatalError("The loopback guard cannot install: URLSessionConfiguration has no \(name), so no test may run")
      }
      typealias Getter = @convention(c) (AnyClass, Selector) -> URLSessionConfiguration
      let original = unsafeBitCast(method_getImplementation(method), to: Getter.self)
      let named: @convention(block) (AnyClass) -> URLSessionConfiguration = { type in
        let configuration = original(type, selector)
        configuration.protocolClasses = configuration.protocolClasses ?? []
        var headers = configuration.httpAdditionalHeaders ?? [:]
        headers[testHeader] = Test.current.map { "\($0.id)" } ?? "no test"
        configuration.httpAdditionalHeaders = headers
        return configuration
      }
      method_setImplementation(method, imp_implementationWithBlock(named))
    }
  }

  override class func canInit(with request: URLRequest) -> Bool {
    guard let host = request.url?.host?.lowercased(), let scheme = request.url?.scheme?.lowercased() else { return false }
    guard ["http", "https", "ws", "wss"].contains(scheme) else { return false }
    return !["127.0.0.1", "localhost", "::1", "[::1]"].contains(host)
  }

  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    let test = request.value(forHTTPHeaderField: Self.testHeader) ?? Test.current.map { "\($0.id)" } ?? "a session made outside any test"
    let asked = "\(request.httpMethod ?? "GET") \(request.url?.absoluteString ?? "")"
    Issue.record("\(test) left the loopback: \(asked)")
    client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
  }

  override func stopLoading() {}
}

import Foundation
import ObjectiveC
import Testing

// The test bundle's principal class (`NSPrincipalClass`): before any test runs, every request a test makes is held to the
// loopback.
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

// A request to any host but the loopback is refused before it leaves and records an issue naming the test whose session
// asked, so no test reaches a real server, production least of all, by leaving a setting out. It answers after a test's
// own stub protocols, which still answer their fake hosts, and before the system's, which would send.
nonisolated final class LoopbackGuard: URLProtocol, @unchecked Sendable {
  static let testHeader = "X-Windmill-Test"

  // Every session's configuration lists the guard: one made from `default` or `ephemeral` names the test that made it,
  // and protocol classes a test sets keep the guard after its own; `URLSession.shared` asks the registered classes.
  static func install() {
    URLProtocol.registerClass(LoopbackGuard.self)

    let setter = NSSelectorFromString("setProtocolClasses:")
    if let method = class_getInstanceMethod(URLSessionConfiguration.self, setter) {
      typealias Setter = @convention(c) (AnyObject, Selector, NSArray?) -> Void
      let original = unsafeBitCast(method_getImplementation(method), to: Setter.self)
      let guarded: @convention(block) (AnyObject, NSArray?) -> Void = { configuration, classes in
        let given = ((classes as? [AnyClass]) ?? []).filter { $0 != LoopbackGuard.self }
        let stubs = given.filter { NSStringFromClass($0).contains(".") }
        let system = given.filter { !NSStringFromClass($0).contains(".") }
        original(configuration, setter, (stubs + [LoopbackGuard.self] + system) as NSArray)
      }
      method_setImplementation(method, imp_implementationWithBlock(guarded))
    }

    for name in ["defaultSessionConfiguration", "ephemeralSessionConfiguration"] {
      let selector = NSSelectorFromString(name)
      guard let method = class_getClassMethod(URLSessionConfiguration.self, selector) else { continue }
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

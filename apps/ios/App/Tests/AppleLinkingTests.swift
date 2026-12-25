import Foundation
import SwiftUI
import Testing
import UIKit
import JournalDomain
import SyncReplica
import Synchronization
@testable import Windmill

@Suite @MainActor struct AppleLinkingTests {
  func fixture(_ server: ModelBackend, authRetryNow: @escaping () -> Date = Date.init) throws -> AppModel {
    try LineageFlowTests().fixture(server, authRetryNow: authRetryNow)
  }

  @Test(arguments: [nil, false, true] as [Bool?])
  func confirmationDismissalRunsItsActionExactlyOnce(coordinatorAccepts: Bool?) {
    let controller = ConfirmationController()
    controller.coordinator = coordinatorAccepts.map(ConfirmationTransition.init)
    let presenter = AccountConfirmation.Presenter()
    var actions = 0
    presenter.afterDismissal(of: controller) { actions += 1 }
    #expect(actions == 0)
    #expect(controller.dismissals == (coordinatorAccepts == true ? 0 : 1))
    controller.dismissalCompletion?()
    #expect(actions == (coordinatorAccepts == true ? 0 : 1))
    controller.coordinator?.completion?(controller.coordinator!)
    #expect(actions == 1)
    controller.dismissalCompletion?()
    controller.coordinator?.completion?(controller.coordinator!)
    #expect(actions == 1)
  }

  final class ConfirmationController: UIViewController {
    var coordinator: ConfirmationTransition?
    var dismissals = 0
    var dismissalCompletion: (() -> Void)?
    override var transitionCoordinator: (any UIViewControllerTransitionCoordinator)? { coordinator }
    override func dismiss(animated flag: Bool, completion: (() -> Void)? = nil) {
      dismissals += 1; dismissalCompletion = completion
    }
  }

  final class ConfirmationTransition: NSObject, UIViewControllerTransitionCoordinator {
    typealias Completion = (any UIViewControllerTransitionCoordinatorContext) -> Void
    let accepts: Bool
    var completion: Completion?
    init(accepts: Bool) { self.accepts = accepts }
    func animate(alongsideTransition animation: Completion?, completion: Completion?) -> Bool {
      self.completion = completion; return accepts
    }
    func animateAlongsideTransition(in view: UIView?, animation: Completion?, completion: Completion?) -> Bool {
      animate(alongsideTransition: animation, completion: completion)
    }
    func notifyWhenInteractionChanges(_ handler: @escaping Completion) {}
    func notifyWhenInteractionEnds(_ handler: @escaping Completion) {}
    func viewController(forKey key: UITransitionContextViewControllerKey) -> UIViewController? { nil }
    func view(forKey key: UITransitionContextViewKey) -> UIView? { nil }
    let isAnimated = true, initiallyInteractive = false, isInterruptible = true, isInteractive = false, isCancelled = false
    let presentationStyle = UIModalPresentationStyle.overFullScreen
    let transitionDuration: TimeInterval = 0
    let percentComplete: CGFloat = 1, completionVelocity: CGFloat = 0
    let completionCurve = UIView.AnimationCurve.easeInOut
    let containerView = UIView(), targetTransform = CGAffineTransform.identity
  }

  @Test func ticketCreatesNothingAndDismissalPreservesLocalWriting() async throws {
    let server = ModelBackend(), model = try fixture(server)
    model.journal.type("Local page"); model.journal.done(); model.sheet = .keep
    let before = server.state.withLock(\.tables)
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    #expect(model.sheet == .appleQuestion && model.account == nil && model.signInSession == nil)
    #expect(model.appleTicket != nil && model.journal.document.body == "Local page")
    #expect(server.state.withLock { $0.emails.isEmpty && $0.sessions.isEmpty && $0.appleDoors.isEmpty && $0.tables == before })
    let ticket = try #require(model.appleTicket)
    #expect(!server.state.withLock { $0.tickets.keys.contains(ticket.secret) })
    model.closeAppleStep()
    #expect(model.sheet == .keep && model.appleTicket == nil && model.journal.document.body == "Local page")
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    #expect(model.appleTicket?.secret != ticket.secret)
    model.dismissSheet()
    #expect(model.appleTicket == nil)
  }

  @Test func createConsumesTicketAndAdoptsIntoEmptyAccount() async throws {
    let server = ModelBackend(), model = try fixture(server)
    model.journal.type("Local page"); model.journal.done(); model.sheet = .keep
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    let ticket = try #require(model.appleTicket)
    await model.createAppleAccount()
    #expect(model.account == "model-apple@example.com" && model.sheet == nil && model.appleTicket == nil)
    #expect(model.journal.document.body == "Local page")
    #expect(throws: AuthRefusal.expired) { try server.createApple(ticket: ticket) }
  }

  @Test(arguments: [true, false]) func linkingUsesReceiptThenExistingAdoption(add: Bool) async throws {
    let server = ModelBackend(), existing = try fixture(server)
    try await existing.signIn(server.identity(email: "sam@example.com"))
    existing.journal.type("Account page"); existing.journal.done(); await existing.beginSignOut(); await existing.finishSignOut(.keep)
    let model = try fixture(server)
    model.journal.type("Local page"); model.journal.done(); model.sheet = .keep
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    model.useAppleAccount(); model.email = "sam@example.com"; await model.sendCode(); model.code = "482913"
    let verification = Task { await model.verifyCode() }
    for _ in 0..<100 where model.sheet != .appleAdded { try await Task.sleep(for: .milliseconds(5)) }
    #expect(model.sheet == .appleAdded && model.account == nil && model.signInSession == nil)
    #expect(model.appleReceiptEmail == "sam@example.com" && model.appleTicket == nil && model.editorReadOnly)
    await verification.value
    #expect(model.sheet == .adoption && model.signedOutWork[.journal]?.counts[Page.type] == 1)
    #expect(model.adoptionAlertMessage == "This phone has 1 journal page from before you signed in. Your account already has journal pages. Add it, or discard it from this phone.")
    if !add {
      await model.press(.discard, asked: model.pendingAdoptions)
      #expect(model.sheet == .discardAdoption && model.adoptionAlertTitle == "Discard 1 journal page?")
      await model.press(.cancelDiscard, asked: model.pendingAdoptions)
      #expect(model.sheet == .adoption && model.account == nil && model.journal.document.body == "Local page")
      await model.press(.discard, asked: model.pendingAdoptions)
    }
    await model.press(add ? .add : .confirmDiscard, asked: model.pendingAdoptions)
    #expect(model.account == "model-sam@example.com" && model.sheet == nil)
    #expect(server.state.withLock { $0.appleDoors["fake-apple"] == "model-sam@example.com" })
  }

  @Test func refusalOrderNoAccountDoesNotCreateAndKeepsTicket() async throws {
    let server = ModelBackend()
    guard case .ticket(let ticket) = try server.apple(token: nil) else { Issue.record("Expected ticket"); return }
    try server.requestCode(email: "sam@icloud.com")
    #expect(throws: AuthRefusal.wrongCode) { try server.verifyCode(email: "sam@icloud.com", code: "123456", ticket: ticket) }
    #expect(server.state.withLock { $0.codes.contains("sam@icloud.com") && $0.emails.isEmpty })
    do { _ = try server.verifyCode(email: "sam@icloud.com", code: "482913", ticket: ticket); Issue.record("Created account") }
    catch let failure as AuthRefusal { #expect(failure.code == "no-account") }
    #expect(server.state.withLock { !$0.codes.contains("sam@icloud.com") && $0.emails.isEmpty && $0.sessions.isEmpty && $0.tickets.count == 1 })
    #expect(throws: AuthRefusal.wrongCode) { try server.verifyCode(email: "sam@icloud.com", code: "482913", ticket: ticket) }
    #expect(try server.createApple(ticket: ticket).email == "apple@example.com")
  }

  // 23e·A: wrong digits in Apple's linking code say so in their own words and keep the digits; no account is claimed missing.
  @Test func aWrongLinkingCodeKeepsItsDigitsAndSaysSo() async throws {
    let server = ModelBackend(), model = try fixture(server)
    model.journal.type("Local page"); model.journal.done(); model.sheet = .keep
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    model.useAppleAccount(); model.email = "sam@example.com"; await model.sendCode()
    model.code = "482931"; await model.verifyCode()
    #expect(model.error == "That code didn't work. Check the digits, or send a fresh one." && model.code == "482931")
    #expect(model.sheet == .code && model.account == nil && model.appleTicket != nil && model.journal.document.body == "Local page")
  }

  // 23b: only the email door says it also creates an account; the address Apple asks for opens one that exists.
  @Test func onlyTheEmailDoorSaysItAlsoCreatesAnAccount() throws {
    let model = try fixture(ModelBackend())
    model.sheet = .address
    #expect(SignInSheet(model: model).addressNote == "New here? This also creates your account.")
    model.sheet = .appleAddress
    #expect(SignInSheet(model: model).addressNote == nil)
  }

  @Test func expiredTicketIsCheckedBeforeCodeAndIsNotReportable() async throws {
    let server = ModelBackend(), recorder = TelemetryRecorder()
    let auth = NativeAuth(baseURL: nil, fake: server, telemetry: recorder)
    guard case .ticket(let ticket) = try auth.authorizeFakeApple() else { Issue.record("Expected ticket"); return }
    try server.requestCode(email: "sam@example.com")
    server.state.withLock { state in
      let digest = server.digest(ticket.secret), value = state.tickets[digest]!
      state.tickets[digest] = ModelBackend.Ticket(subject: value.subject, email: value.email, expires: Date().addingTimeInterval(-1))
    }
    do { _ = try await auth.verifyCode(email: "sam@example.com", code: "482913", appleTicket: ticket); Issue.record("Expired ticket accepted") }
    catch let failure as AuthRefusal { #expect(failure.code == "apple-ticket-expired") }
    #expect(server.state.withLock { $0.codes.contains("sam@example.com") && $0.emails.isEmpty })
    #expect(recorder.entries.withLock { $0.count == 1 && $0[0].name == "api_request_failed" && $0[0].properties["status"] == "410" })
    #expect(throws: AuthRefusal.expired) { try server.createApple(ticket: AppleTicket(secret: "unknown", expiresAt: .distantFuture)) }
  }

  @Test func offlineAndLocalExpiryRetainPagesAndNeverSignIn() async throws {
    let server = ModelBackend(), model = try fixture(server)
    model.journal.type("Local"); model.journal.done(); model.sheet = .keep
    await model.authenticateApple { _ in throw URLError(.notConnectedToInternet) }
    #expect(model.error == AuthRefusal.offline.message && model.sheet == .keep && model.appleTicket == nil && model.account == nil)
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    server.state.withLock { $0.authOnline = false }
    await model.createAppleAccount()
    #expect(model.error == AuthRefusal.offline.message && model.sheet == .appleQuestion && model.account == nil)
    let ticket = try #require(model.appleTicket)
    model.appleTicket = AppleTicket(secret: ticket.secret, expiresAt: .distantPast)
    #expect(model.expireAppleTicket())
    #expect(model.sheet == .appleExpired && model.appleTicket == nil && model.journal.document.body == "Local")
  }

  @Test(arguments: [false, true]) func signedInAttachMovesOnlyEmptyOwner(withData: Bool) async throws {
    let server = ModelBackend(), caller = server.identity(email: "sam@example.com"), owner = server.identity(email: "other@example.com")
    server.state.withLock {
      $0.appleDoors["fake-apple"] = owner.account
      if withData { $0.dataAccounts.insert(owner.account) }
    }
    if withData {
      #expect(throws: AuthRefusal.identityTaken) { try server.apple(token: caller.token) }
      #expect(server.state.withLock { $0.sessions[owner.token.value] == owner.account && $0.appleDoors["fake-apple"] == owner.account })
    } else {
      guard case .attached = try server.apple(token: caller.token) else { Issue.record("Expected attach"); return }
      #expect(server.state.withLock { $0.sessions[owner.token.value] == nil && $0.emails["other@example.com"] == nil && $0.appleDoors["fake-apple"] == caller.account })
      #expect(try server.signInMethods(token: caller.token) == [SignInMethod(kind: "email", email: "sam@example.com"), SignInMethod(kind: "apple", email: "apple@example.com")])
      try server.removeApple(token: caller.token)
      #expect(try server.signInMethods(token: caller.token) == [SignInMethod(kind: "email", email: "sam@example.com")])
      #expect(server.state.withLock { $0.sessions[caller.token.value] == caller.account })
    }
  }

  @Test func raceCannotMoveAnAlreadyBoundSubjectDuringCodeVerification() throws {
    let server = ModelBackend()
    guard case .ticket(let ticket) = try server.apple(token: nil) else { Issue.record("Expected ticket"); return }
    _ = server.identity(email: "sam@example.com"); let other = server.identity(email: "other@example.com")
    server.state.withLock { $0.appleDoors["fake-apple"] = other.account }
    try server.requestCode(email: "sam@example.com")
    #expect(throws: AuthRefusal.identityTaken) { try server.verifyCode(email: "sam@example.com", code: "482913", ticket: ticket) }
    #expect(server.state.withLock { $0.appleDoors["fake-apple"] == other.account && $0.tickets.count == 1 })
  }

  @Test func subjectAndVerifiedEmailMatchesBypassQuestion() throws {
    let server = ModelBackend(), existing = server.identity(email: "apple@example.com")
    guard case .signedIn(let emailMatch) = try server.apple(token: nil) else { Issue.record("Expected sign-in"); return }
    #expect(emailMatch.account == existing.account)
    server.state.withLock { $0.appleEmail = "different@privaterelay.appleid.com" }
    guard case .signedIn(let subjectMatch) = try server.apple(token: nil) else { Issue.record("Expected sign-in"); return }
    #expect(subjectMatch.account == existing.account && server.state.withLock { $0.tickets.isEmpty })
  }

  // Sign in again closed while a verified sign-in still attaches Apple: You says the sign-in waits, and its Try again
  // attaches Apple and leaves You standing.
  @Test func signInAgainClosedBeforeAppleIsAttachedLeavesItToTryAgain() async throws {
    let server = ModelBackend(), model = try fixture(server)
    let identity = server.identity(email: "sam@example.com")
    try await model.signIn(identity)
    let runtime = try #require(model.runtime)
    try await runtime.auth.logout(token: identity.token); await runtime.replicas.start()
    for _ in 0..<100 where !model.authPaused { try await Task.sleep(for: .milliseconds(20)) }
    model.sheet = .you; model.signInAgain()

    var attaches = 0
    await model.authenticateApple { token in
      if token != nil { attaches += 1 }
      if attaches == 1 { try await Task.sleep(for: .seconds(20)) }
      return try runtime.auth.authorizeFakeApple(token: token)
    }
    #expect(model.sheet == .appleAddress && model.signingInAgain)
    await model.sendCode(); model.code = "482913"
    model.performAuthentication { await model.verifyCode() }
    for _ in 0..<200 where attaches == 0 { try await Task.sleep(for: .milliseconds(20)) }

    model.closeSignInAgain()
    #expect(attaches == 1 && model.sheet == .you && model.signInPending && !model.signingInAgain)
    await model.retryAuthenticatedSignIn()
    #expect(attaches == 2 && model.sheet == .you && !model.signInPending && model.account == identity.account)
    await model.loadSignInMethods()
    #expect(model.signInMethods.map(\.kind) == ["email", "apple"])
  }

  // A sign-in that takes its time shows that it works, and leaves You as it stands.
  @Test func aSignInThatTakesItsTimeShowsThatItWorksAndLeavesYouAsItStands() async throws {
    let server = ModelBackend(), recorder = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, telemetry: recorder)
    let identity = server.identity(email: "apple@example.com"), runtime = try #require(model.runtime)
    model.sheet = .you

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: YouSheet(model: model))
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }

    var answered = false
    model.performAuthentication {
      await model.authenticateApple { token in
        for _ in 0..<500 where !answered { try await Task.sleep(for: .milliseconds(20)) }
        return try runtime.auth.authorizeFakeApple(token: token)
      }
    }
    for _ in 0..<200 where model.signInTry != .slow { try await Task.sleep(for: .milliseconds(20)) }
    #expect(model.signInTry == .slow)

    answered = true
    await model.authTask?.value
    #expect(model.account == identity.account && model.signInTry == .none)
    #expect(recorder.entries.withLock { $0.filter { $0.properties["screen"] == "auth_pending" }.count } == 0)
  }

  // Only a try to sign in shows that it works, or a slow resend would look like a code being checked, and a slow sign-out like a sign-in.
  @Test func aSlowStepThatSignsNobodyInShowsNoSpinner() async throws {
    let server = ModelBackend(), model = try LineageFlowTests().fixture(server)
    try await model.signIn(server.identity(email: "sam@example.com"))
    model.email = "sam@example.com"
    let steps: [(name: String, sheet: AppModel.Sheet, step: @MainActor () async -> Void)] = [
      ("a code sent again", .code, { await model.sendCode() }), ("a sign-out", .you, { await model.beginSignOut() }),
    ]

    for (name, sheet, step) in steps {
      let held = Task { try? await Task.sleep(for: .seconds(10)) }
      model.sheet = sheet
      model.performAuthentication { await step(); await held.value }
      try await Task.sleep(for: .seconds(1))
      #expect(model.authTask != nil && model.signInTry == .none, "\(name)")
      held.cancel()
      await model.authTask?.value
    }
    #expect(model.codeSentAt != nil && model.signOutSession != nil)
  }

  // Making the account takes as long as a sign-in, and shows in the button that began it, after Apple's question and where no
  // account answers at the email.
  @Test func anAccountInTheMakingShowsInItsButton() async throws {
    for sheet in [AppModel.Sheet.appleQuestion, .appleNoAccount] {
      let transport = RecoveryTransport(), model = try LineageFlowTests().fixture(transport.base, syncTransport: transport)
      let runtime = try #require(model.runtime)
      await transport.hold()
      model.sheet = .keep
      await model.authenticateApple { token in try runtime.auth.authorizeFakeApple(token: token) }
      #expect(model.sheet == .appleQuestion && model.appleTicket != nil)
      model.sheet = sheet

      let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      let window = UIWindow(windowScene: scene)
      window.frame = scene.screen.bounds
      window.rootViewController = UIHostingController(rootView: SignInSheet(model: model))
      window.makeKeyAndVisible()
      defer { window.isHidden = true; window.rootViewController = nil }
      func spinners(_ view: UIView) -> Int { (view is UIActivityIndicatorView ? 1 : 0) + view.subviews.map(spinners).reduce(0, +) }
      window.layoutIfNeeded()
      #expect(spinners(window) == 0)

      model.performAuthentication { await model.createAppleAccount() }
      for _ in 0..<200 where spinners(window) == 0 { try await Task.sleep(for: .milliseconds(20)) }
      #expect(spinners(window) == 1 && model.sheet == sheet, "\(sheet)")

      await transport.release()
      await model.authTask?.value
      #expect(model.account != nil && model.signInTry == .none)
    }
  }

  // You says that a verified sign-in waits only once a try to finish it has ended short: here, as its steps are closed.
  @Test func youSaysThatASignInWaitsOnceATryHasEndedShort() async throws {
    let server = ModelBackend(), recorder = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, telemetry: recorder)
    let identity = server.identity(email: "sam@example.com"), runtime = try #require(model.runtime)
    try await model.signIn(identity)
    try await runtime.auth.logout(token: identity.token); await runtime.replicas.start()
    for _ in 0..<100 where !model.authPaused { try await Task.sleep(for: .milliseconds(20)) }
    model.sheet = .you; model.signInAgain()

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    window.rootViewController = UIHostingController(rootView: YouSheet(model: model))
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }
    func waits() -> Int { recorder.entries.withLock { $0.filter { $0.properties["screen"] == "auth_pending" }.count } }

    var attaching = false
    await model.authenticateApple { token in
      if token != nil { attaching = true; try await Task.sleep(for: .seconds(20)) }
      return try runtime.auth.authorizeFakeApple(token: token)
    }
    await model.sendCode(); model.code = "482913"
    model.performAuthentication { await model.verifyCode() }
    for _ in 0..<200 where !attaching || model.signInTry != .slow { try await Task.sleep(for: .milliseconds(20)) }
    #expect(attaching && model.signInTry == .slow && model.signInPending && waits() == 0)
    model.useEmail()
    #expect(model.sheet == .code, "No other door opens until the verified sign-in is finished, as its steps would do nothing")

    model.closeSignInAgain()
    for _ in 0..<200 where waits() == 0 { try await Task.sleep(for: .milliseconds(20)) }
    #expect(waits() == 1)
  }

  @Test func pausedAccountSkipsQuestionWithItsAddressAndKeepsReplica() async throws {
    let server = ModelBackend(), model = try fixture(server)
    let identity = server.identity(email: "sam@example.com")
    try await model.signIn(identity); model.journal.type("Account writing"); model.journal.done()
    let runtime = try #require(model.runtime), replica = try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica }
    try await runtime.auth.logout(token: identity.token); await runtime.replicas.start()
    #expect(model.authPaused)
    model.sheet = .you
    await model.authenticateApple { token in try runtime.auth.authorizeFakeApple(token: token) }
    #expect(model.sheet == .appleAddress && model.email == "sam@example.com")
    model.email = "other@example.com"; await model.sendCode()
    #expect(model.sheet == .appleAddress && model.error != nil)
    model.email = "sam@example.com"; await model.sendCode(); model.code = "482913"; await model.verifyCode()
    #expect(model.sheet == nil && model.account == identity.account)
    #expect(try runtime.replicas.primary.store.read { try $0.device().activeReplica.meta.replica } == replica)
  }

  // Account is one screen: reading its sign-in methods, linking Apple and removing it record no screen of their own.
  @Test func signInMethodsRecordNoScreenOfTheirOwn() async throws {
    let server = ModelBackend(), recorder = TelemetryRecorder()
    let model = try LineageFlowTests().fixture(server, telemetry: recorder)
    try await model.signIn(server.identity(email: "sam@example.com"))
    model.sheet = .you; await model.loadSignInMethods()
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    await model.removeApple()
    #expect(recorder.entries.withLock { $0.filter { $0.name == "first_run_screen_viewed" }.map(\.properties) } == [])
    #expect(model.signInMethods == [SignInMethod(kind: "email", email: "sam@example.com")])
  }

  // Apple's promise in the footer of How you sign in stands only for an email alone, where this build offers Apple.
  @Test func theSignInFooterPromisesAppleOnlyWhereAppleIsOfferedAndMissing() {
    let email = SignInMethod(kind: "email", email: "sam@example.com"), apple = SignInMethod(kind: "apple", email: "apple@example.com")
    let off = AppSettings(arguments: ["app"], bundle: .tests), on = AppSettings(arguments: ["app", "-model-server"], bundle: .tests)
    #expect(!off.appleEnabled && on.appleEnabled)
    #expect(off.signInFooter([email]) == nil)
    #expect(on.signInFooter([email]) == "Apple will open this same account.")
    #expect(on.signInFooter([email, apple]) == nil)
  }

  @Test func telemetryAllowsBoardsAndLinkedButRejectsSecrets() throws {
    for screen in ["account", "23a", "23b", "23c", "24c", "24d"] {
      #expect(TelemetryPrivacy.properties(["screen": screen, "ticket": "secret", "email": "private", "subject": "secret", "token": "secret"]) == ["screen": .label(screen)])
    }
    #expect(TelemetryPrivacy.properties(["method": "apple", "outcome": "linked"]) == ["method": .label("apple"), "outcome": .label("linked")])
  }

  @Test(arguments: [false, true]) func authenticatedHelloFailureRetriesWithoutConsumedTicket(link: Bool) async throws {
    let server = ModelBackend()
    if link {
      let existing = try fixture(server)
      try await existing.signIn(server.identity(email: "sam@example.com"))
      existing.journal.type("Account page"); existing.journal.done(); await existing.beginSignOut(); await existing.finishSignOut(.keep)
    }
    let now = Date(timeIntervalSince1970: 1_790_424_000)
    let model = try fixture(server, authRetryNow: { now })
    model.journal.type("Local page"); model.journal.done(); model.sheet = .keep
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    let ticket = try #require(model.appleTicket)
    server.state.withLock { $0.helloOnline = false }
    if link {
      model.useAppleAccount(); model.email = "sam@example.com"; await model.sendCode(); model.code = "482913"; await model.verifyCode()
    } else { await model.createAppleAccount() }
    #expect(model.sheet == .you && model.account == nil && model.appleTicket == nil && model.pendingSignIn != nil && model.editorReadOnly)
    #expect(model.authRetryAt == now.addingTimeInterval(5))
    #expect(model.journal.document.body == "Local page")
    #expect(throws: AuthRefusal.expired) { try server.createApple(ticket: ticket) }
    let sessions = server.state.withLock { $0.sessions }
    await model.retryAuthenticatedSignIn()
    #expect(model.sheet == .you && server.state.withLock { $0.sessions == sessions })
    server.state.withLock { $0.helloOnline = true; $0.authOnline = false }
    await model.retryAuthenticatedSignIn()
    #expect(model.pendingSignIn == nil && server.state.withLock { $0.sessions == sessions })
    if link {
      #expect(model.sheet == .adoption && model.signedOutWork[.journal]?.counts[Page.type] == 1)
      await model.adopt(.add, asked: model.pendingAdoptions)
    }
    #expect(model.account == (link ? "model-sam@example.com" : "model-apple@example.com") && model.sheet == nil)
    await model.runtime?.replicas.start(); try await AppScenario.backedUp(model)
    #expect(model.journal.document.body == (link ? "Account page\n\nLocal page" : "Local page"))
  }

  @Test func pendingEngineSignInRestoresAndTimerRecoversWithoutAuth() async throws {
    let server = ModelBackend(), model = try fixture(server)
    model.journal.type("Survives the failed hello"); model.journal.done(); model.sheet = .keep
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    server.state.withLock { $0.helloOnline = false }
    await model.createAppleAccount()
    let runtime = try #require(model.runtime), sessions = server.state.withLock { $0.sessions }
    let recorder = TelemetryRecorder()
    let restored = try AppModel(runtime: runtime, preferences: model.preferences, telemetry: recorder)
    #expect(restored.pendingSignIn != nil && restored.sheet == .you && restored.appleTicket == nil)
    server.state.withLock { $0.helloOnline = true; $0.authOnline = false }
    await restored.start()
    defer { restored.timerTask?.cancel(); restored.observationTask?.cancel() }
    for _ in 0..<200 where restored.pendingSignIn != nil { try await Task.sleep(for: .milliseconds(10)) }
    #expect(restored.pendingSignIn == nil && restored.account == "model-apple@example.com" && restored.sheet == nil)
    #expect(restored.journal.document.body == "Survives the failed hello" && server.state.withLock { $0.sessions == sessions })
    #expect(recorder.entries.withLock { $0.filter { $0.name == "auth_signed_in" }.map(\.properties) } == [["method": "apple", "outcome": "ok"]])
    #expect(restored.preferences.string(forKey: "pendingAuthMethod") == nil && !restored.restoringSignIn)
  }

  @Test func lostRemovalResponseThen404ClearsStaleAppleRow() async throws {
    let server = ModelBackend(), model = try fixture(server)
    try await model.signIn(server.identity(email: "sam@example.com"))
    model.journal.type("Account page"); model.journal.done(); model.sheet = .you
    await model.authenticateApple { [auth = model.runtime!.auth] token in try auth.authorizeFakeApple(token: token) }
    #expect(model.signInMethods.contains { $0.kind == "apple" })
    server.state.withLock { $0.loseRemovalResponse = true }
    await model.removeApple()
    #expect(model.error != nil && model.signInMethods.contains { $0.kind == "apple" })
    #expect(server.state.withLock { $0.appleDoors.isEmpty })
    await model.removeApple()
    #expect(model.signInMethods == [SignInMethod(kind: "email", email: "sam@example.com")] && model.error == nil)
    #expect(model.account == "model-sam@example.com" && model.journal.document.body == "Account page")
  }
}

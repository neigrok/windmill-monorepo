import SwiftUI
import Testing
import UIKit
@testable import Windmill

// The keyboard goes from field to field: whoever holds it leaves only when the next one has it.
@Suite(.serialized) @MainActor struct SignInSheetTests {
  // A pressed button's light fades as the next step is drawn, and SwiftUI draws a step in another order along with a fade.
  @MainActor @Observable final class Press { var fading = false }

  // A sheet in a window of its own, and what its fields and the keyboard do there.
  @MainActor final class Shown {
    // Both fields as one hands the keyboard to the next: the page that was left still stands.
    struct Handover { let seen: [String], touched: [String], height: CGFloat }
    let window: UIWindow
    private let press = Press()
    private(set) var timesGone = 0
    private(set) var handover: Handover?
    var between: (() -> Void)?
    private var tokens: [any NSObjectProtocol] = []

    init<Sheet: View>(_ sheet: Sheet) throws {
      let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
      window = UIWindow(windowScene: scene)
      window.frame = scene.screen.bounds
      let press = press
      window.rootViewController = UIHostingController(rootView: sheet.overlay { Color.red.frame(width: 1, height: 1).opacity(press.fading ? 0.01 : 0.02) })
      tokens = [
        NotificationCenter.default.addObserver(forName: UIResponder.keyboardWillHideNotification, object: nil, queue: nil) { [weak self] _ in
          MainActor.assumeIsolated { self?.timesGone += 1 }
        },
        NotificationCenter.default.addObserver(forName: UITextField.textDidEndEditingNotification, object: nil, queue: nil) { [weak self] _ in
          MainActor.assumeIsolated { self?.look() }
        },
      ]
      window.makeKeyAndVisible()
    }

    func close() {
      tokens.forEach(NotificationCenter.default.removeObserver)
      window.isHidden = true; window.rootViewController = nil
    }

    func fields(in view: UIView? = nil) -> [UITextField] { (view ?? window).subviews.flatMap { ($0 as? UITextField).map { [$0] } ?? fields(in: $0) } }
    var names: [String] { fields().compactMap(\.placeholder) }
    var writing: UITextField? { fields().first(where: \.isFirstResponder) }
    var height: CGFloat { sequence(first: fields().last as UIView?) { $0?.superview }.lazy.compactMap { $0 as? UIScrollView }.first?.contentSize.height ?? 0 }

    // The tap on what iOS suggests over the keyboard, by the keyboard's own way in: no test can have iOS read an email.
    func tapSuggestion(_ words: String) throws {
      func answer(_ owner: AnyObject?, _ name: String, _ given: Any? = nil) throws -> AnyObject {
        let owner = try #require(owner), selector = NSSelectorFromString(name)
        try #require(owner.responds(to: selector), "\(name) is gone from this iOS")
        return try #require(owner.perform(selector, with: given)?.takeUnretainedValue())
      }
      let suggestion = try answer(NSClassFromString("UITextSuggestion"), "textSuggestionWithInputText:", words)
      let candidate = try answer(suggestion, "_keyboardCandidate")
      let keyboard = try answer(NSClassFromString("UIKeyboardImpl"), "activeInstance")
      let state = try answer(keyboard, "keyboardStateManager"), insert = NSSelectorFromString("insertTextSuggestionCandidate:")
      try #require(state.responds(to: insert))
      _ = state.perform(insert, with: candidate)
    }

    // One step as its button takes it, until the next field alone stands and has the keyboard.
    func step(to field: String, _ act: () -> Void) async throws {
      withAnimation(.easeOut(duration: 0.4)) { press.fading.toggle() }
      try await Task.sleep(for: .milliseconds(40))
      act()
      try await writes(field)
    }

    func writes(_ field: String) async throws {
      for _ in 0..<500 where writing?.placeholder != field || names != [field] { try await Task.sleep(for: .milliseconds(10)) }
      try #require(writing?.placeholder == field && names == [field], "\(names), written in \(writing?.placeholder ?? "none")")
      try await Task.sleep(for: .milliseconds(500))
    }

    private func look() {
      func seen(_ view: UIView) -> Bool { sequence(first: view, next: \.superview).allSatisfy { !$0.isHidden && $0.alpha > 0 } }
      func touched(_ view: UIView) -> Bool { window.hitTest(view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: window), with: nil)?.isDescendant(of: view) == true }
      guard fields().count > 1 else { return }
      handover = Handover(seen: fields().filter(seen).compactMap(\.placeholder), touched: fields().filter(touched).compactMap(\.placeholder), height: height)
      between?()
    }
  }

  @Test func theKeyboardStaysFromEachFieldToTheNext() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.email = "john.doe@example.com"; model.sheet = .address
    let shown = try Shown(SignInSheet(model: model))
    defer { shown.close() }
    try await shown.writes("Email address")

    let ways: [(name: String, field: String, act: () -> Void)] = [
      ("a code sent", "6-digit code", { model.performAuthentication { await model.sendCode() } }),
      ("the address changed", "Email address", { model.sheet = .address }),
      ("a code sent again", "6-digit code", { model.performAuthentication { await model.sendCode() } }),
      ("a link instead", "Sign-in link or token", { model.code = ""; model.sheet = .link }),
      ("the email after all", "Email address", { model.sheet = .address }),
    ]
    var gone: [String] = []
    for _ in 0..<3 {
      for way in ways {
        let before = shown.timesGone
        try await shown.step(to: way.field, way.act)
        if shown.timesGone != before { gone.append(way.name) }
      }
    }
    #expect(gone == [])
  }

  @Test func whatIOSSuggestsOverTheKeyboardIsTaken() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.sheet = .address
    let shown = try Shown(SignInSheet(model: model))
    defer { shown.close() }
    try await shown.writes("Email address")

    try shown.tapSuggestion("john.doe@example.com")
    #expect(model.email == "john.doe@example.com")

    try await shown.step(to: "6-digit code") { model.performAuthentication { await model.sendCode() } }
    try shown.tapSuggestion("482913")
    for _ in 0..<500 where model.account == nil { try await Task.sleep(for: .milliseconds(10)) }
    #expect(model.code == "482913" && model.account != nil, "The code signs in as it lands")
  }

  @Test func thePageLeftIsNobodysPage() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.email = "john.doe@example.com"; model.sheet = .address
    let shown = try Shown(SignInSheet(model: model))
    defer { shown.close() }
    try await shown.writes("Email address")

    let address = try #require(shown.writing)
    try await shown.step(to: "6-digit code") { model.sheet = .code; address.insertText("7") }
    #expect(model.email == "john.doe@example.com" && model.code == "", "A letter typed on as the code's page comes changes neither")

    let handover = try #require(shown.handover)
    #expect(handover.seen == ["6-digit code"])
    #expect(handover.touched == ["6-digit code"])
    #expect(handover.height == shown.height, "The page left adds no height to the new one")
  }

  @Test func thePageLeftGoesWithTheStepsThatHaveFields() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.email = "john.doe@example.com"; model.sheet = .address
    let shown = try Shown(SignInSheet(model: model))
    defer { shown.close() }
    try await shown.writes("Email address")

    shown.between = { model.sheet = .keep }
    model.sheet = .code
    for _ in 0..<500 where !shown.names.isEmpty || model.sheet != .keep { try await Task.sleep(for: .milliseconds(10)) }
    #expect(shown.names == [] && model.sheet == .keep, "A step without a field ends the wait of the page left")
  }

  @Test func thePageLeftGoesWithTheKeyboardWhereTheNextFieldIsRefusedIt() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.sheet = .address
    let shown = try Shown(Refusing(model: model))
    defer { shown.close() }
    try await shown.writes("address")

    model.sheet = .code
    for _ in 0..<500 where shown.names != ["address", "code"] { try await Task.sleep(for: .milliseconds(10)) }
    #expect(shown.names == ["address", "code"] && shown.writing?.placeholder == "address")

    shown.window.endEditing(true)
    for _ in 0..<500 where shown.names != ["code"] { try await Task.sleep(for: .milliseconds(10)) }
    #expect(shown.names == ["code"])
  }

  struct Refusing: View {
    let model: AppModel
    var body: some View {
      if let step = model.sheet {
        FieldPages(step: step) { page in
          TextField(page.rawValue, text: .constant("")).modifier(TakesKeyboard(asks: step == page)).disabled(page == .code)
        }
      }
    }
  }

  @Test func eachFieldKeepsWhatIsItsOwn() async throws {
    let model = try LineageFlowTests().fixture(ModelBackend())
    model.sheet = .address
    let sheet = SignInSheet(model: model), shown = try Shown(sheet)
    defer { shown.close() }
    try await shown.writes("Email address")
    var told: [String] = []
    func tell(_ step: String) { told.append("\(step): field \(shown.writing?.text ?? "none"), email \(model.email), code \(model.code)") }

    shown.writing?.insertText("john.doe@example.com")
    try await shown.step(to: "6-digit code") { model.performAuthentication { await model.sendCode() } }
    tell("sent")

    shown.writing?.insertText("111 111")
    for _ in 0..<500 where model.error == nil { try await Task.sleep(for: .milliseconds(10)) }
    tell("a wrong code pasted")

    try await shown.step(to: "Email address") { sheet.goBack() }
    tell("back")

    shown.writing?.insertText(".org")
    try await shown.step(to: "6-digit code") { model.performAuthentication { await model.sendCode() } }
    tell("sent to another address")

    try await shown.step(to: "Sign-in link or token") { model.code = ""; model.sheet = .link }
    shown.writing?.insertText("https://windmill.works/#token=abc")
    tell("a link pasted")

    try await shown.step(to: "Email address") { model.sheet = .address }
    tell("the email after all")

    #expect(told == [
      "sent: field , email john.doe@example.com, code ",
      "a wrong code pasted: field 111111, email john.doe@example.com, code 111111",
      "back: field john.doe@example.com, email john.doe@example.com, code 111111",
      "sent to another address: field , email john.doe@example.com.org, code ",
      "a link pasted: field https://windmill.works/#token=abc, email john.doe@example.com.org, code ",
      "the email after all: field john.doe@example.com.org, email john.doe@example.com.org, code ",
    ])
  }
}

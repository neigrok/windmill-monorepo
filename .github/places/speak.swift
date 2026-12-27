// speak.swift, a probe: what the system would give Speak Screen of four canvases. It asks by private names, so it is never the app's.
import SwiftUI
import UIKit

struct Words: UIViewRepresentable {
  let text: String
  func makeUIView(context: Context) -> UITextView { let view = UITextView(); view.isEditable = false; view.isScrollEnabled = false; view.font = .systemFont(ofSize: 18); view.text = text; return view }
  func updateUIView(_ view: UITextView, context: Context) {}
  func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? { let width = proposal.width ?? 390; return CGSize(width: width, height: uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height) }
}

let pages = 40
func text(_ page: Int) -> String { "Page \(page) begins. " + String(repeating: "Then it rained for an hour. ", count: 12) }

struct Canvas: View {
  let kind: String
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 40) {
        switch kind {
        case "lazy": LazyVStack(alignment: .leading, spacing: 40) { ForEach(0..<pages, id: \.self) { page($0) } }
        case "near": Color.clear.frame(height: CGFloat(pages - 4) * 340); ForEach(pages - 4..<pages, id: \.self) { page($0) }
        case "near and texts":
          ForEach(0..<pages - 4, id: \.self) { number in
            Color.clear.frame(height: 300).accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityLabel("Page \(number)").accessibilityValue(text(number))
          }
          ForEach(pages - 4..<pages, id: \.self) { page($0) }
        default: ForEach(0..<pages, id: \.self) { page($0) }
        }
        Words(text: "Today. The evening came slowly.")
      }.padding(.horizontal, 24)
    }.defaultScrollAnchor(.bottom)
  }
  func page(_ number: Int) -> some View {
    VStack(alignment: .leading) { Text("Date \(number)"); Words(text: text(number)) }.accessibilityElement(children: .contain)
  }
}

@MainActor func said(_ thing: Any) -> String {
  if let string = thing as? String { return string }
  if let object = thing as? NSObject { return object.accessibilityValue ?? object.accessibilityLabel ?? String(describing: type(of: object)) }
  return "\(thing)"
}

final class Scene: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
    guard let scene = scene as? UIWindowScene else { return }
    setvbuf(stdout, nil, _IONBF, 0)
    DispatchQueue.global().asyncAfter(deadline: .now() + 60) { print("out of time"); exit(3) }
    let window = UIWindow(windowScene: scene); self.window = window
    window.rootViewController = UIViewController(); window.makeKeyAndVisible()
    typealias Sets = @convention(c) (Int32) -> Void
    let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW)
    for name in ["_AXSSetAutomationEnabled", "_AXSApplicationAccessibilitySetEnabled", "_AXSSpeakThisSetEnabled"] {
      if let found = dlsym(library, name) { unsafeBitCast(found, to: Sets.self)(1) } else { print("no \(name)") }
    }
    Task { @MainActor in
      try? await Task.sleep(for: .seconds(3))
      print("system \(UIDevice.current.systemVersion), Speak Screen on \(UIAccessibility.isSpeakScreenEnabled)")
      for kind in ["all text views", "lazy", "near", "near and texts"] {
        window.rootViewController = UIHostingController(rootView: Canvas(kind: kind))
        try? await Task.sleep(for: .seconds(2))
        for name in ["_accessibilitySpeakThisElementsAndStrings", "_accessibilityFirstElementsForSpeakThis"] {
          let ask = NSSelectorFromString(name), app = UIApplication.shared
          guard app.responds(to: ask) else { print("\(kind): doesn't answer \(name)"); continue }
          let answer = app.perform(ask)?.takeUnretainedValue()
          let things = (answer as? [Any]) ?? [answer as Any]
          let first = things.map { ($0 as? [Any]).map { $0.map { said($0) }.joined(separator: "/") } ?? said($0) }
          print("\(kind), \(name): \(things.count); " + first.map { String($0.prefix(16)) }.joined(separator: " | "))
        }
      }
      exit(0)
    }
  }
}

@main final class Program: UIResponder, UIApplicationDelegate {
  func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: nil, sessionRole: session.role); configuration.delegateClass = Scene.self; return configuration
  }
}

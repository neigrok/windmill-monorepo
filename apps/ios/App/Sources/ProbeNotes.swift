#if DEBUG
import UIKit

// For a probe alone, never merged: with `-probe-notes <path>` the app writes there when each touch ended and when it was handled,
// and where the caret stands once the text has rested.
@MainActor final class ProbeNotes: NSObject {
  static let shared = ProbeNotes()
  private var path: String?
  private var resting: Task<Void, Never>?

  static func install() {
    guard let path = UserDefaults.standard.string(forKey: "probe-notes"),
          let sent = class_getInstanceMethod(UIWindow.self, #selector(UIWindow.sendEvent(_:))),
          let noted = class_getInstanceMethod(UIWindow.self, #selector(UIWindow.probeSendEvent(_:))) else { return }
    shared.path = path
    method_exchangeImplementations(sent, noted)
    NotificationCenter.default.addObserver(shared, selector: #selector(textChanged(_:)), name: UITextView.textDidChangeNotification, object: nil)
  }

  func note(_ line: String) {
    guard let path else { return }
    if !FileManager.default.fileExists(atPath: path) { _ = FileManager.default.createFile(atPath: path, contents: nil) }
    guard let file = FileHandle(forWritingAtPath: path) else { return }
    _ = try? file.seekToEnd()
    try? file.write(contentsOf: Data((line + "\n").utf8))
    try? file.close()
  }

  @objc private func textChanged(_ notification: Notification) {
    guard let text = notification.object as? UITextView else { return }
    resting?.cancel()
    resting = Task {
      try? await Task.sleep(for: .milliseconds(700))
      guard !Task.isCancelled, let end = text.selectedTextRange?.end else { return }
      let caret = text.convert(text.caretRect(for: end), to: nil)
      note("CARET \(caret.minY) \(caret.maxY)")
    }
  }
}

extension UIWindow {
  @objc fileprivate func probeSendEvent(_ event: UIEvent) {
    for touch in event.allTouches ?? [] where touch.phase == .ended && touch.window === self {
      let place = touch.location(in: nil)
      ProbeNotes.shared.note("TOUCH \(touch.timestamp) \(ProcessInfo.processInfo.systemUptime) \(place.x) \(place.y)")
    }
    probeSendEvent(event)
  }
}
#endif

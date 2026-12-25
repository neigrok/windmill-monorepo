import Foundation
import Observation
import SwiftUI
import Synchronization
import Testing
import UIKit
@testable import Windmill

// The app's models tell their readers of a change once it is stored (`DidSetRegistrar`), so none is left with the value
// before, though an older change still waits for its frame.
@Suite(.serialized) @MainActor struct ToldOnceStoredTests {
  final class Drawn { var sheets = ["", "", ""] }

  struct Reader: View {
    let app: AppModel
    let drawn: Drawn
    let place: Int

    var body: some View {
      let sheet = app.sheet?.rawValue ?? "none"
      let _ = { drawn.sheets[place] = sheet }()
      Text(verbatim: sheet)
    }
  }

  // The older change. What it draws asks for a further animated change, so SwiftUI draws the reader told first before it
  // tells the others.
  struct Older: View {
    let app: AppModel
    @State private var further = 0

    var body: some View {
      Text(verbatim: "\(app.journal.inkVisible) \(further)").onChange(of: app.journal.inkVisible) { withAnimation { further += 1 } }
    }
  }

  @Test(.timeLimit(.minutes(1))) func everyReaderDrawsTheChangeWhileAnOlderOneStillWaits() async throws {
    let (_, app) = try JournalModelTests().fixture()
    let drawn = Drawn()
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.rootViewController = UIHostingController(rootView: VStack {
      ForEach(0..<3, id: \.self) { Reader(app: app, drawn: drawn, place: $0) }
      Older(app: app)
    })
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }

    func drawing(_ sheets: [String]) async throws -> [String] {
      let end = ContinuousClock.now + .seconds(5)
      while drawn.sheets != sheets, .now < end { try await Task.sleep(for: .milliseconds(20)) }
      return drawn.sheets
    }
    try #require(try await drawing(["none", "none", "none"]) == ["none", "none", "none"])

    var asked: [[String]] = []
    for sheet in [AppModel.Sheet.you, .keep, .you] {
      DispatchQueue.main.async { withAnimation { app.journal.inkVisible.toggle() } }
      DispatchQueue.main.async { app.sheet = sheet }
      asked.append(try await drawing([sheet.rawValue, sheet.rawValue, sheet.rawValue]))
    }

    #expect(asked == [["you", "you", "you"], ["keep", "keep", "keep"], ["you", "you", "you"]])
  }

  // The macro writes the calls a class makes of its registrar, so this holds what it writes to the app's own classes.
  @Test func aReaderToldOfAChangeReadsTheNewValue() throws {
    let (_, app) = try JournalModelTests().fixture()
    func told(of change: () -> Void, reading value: @escaping @MainActor @Sendable () -> String) -> [String] {
      let read = Mutex<[String]>([])
      withObservationTracking { _ = value() } onChange: {
        let now = MainActor.assumeIsolated { value() }
        read.withLock { $0.append(now) }
      }
      change()
      return read.withLock { $0 }
    }

    #expect(told(of: { app.sheet = .you }, reading: { app.sheet?.rawValue ?? "none" }) == ["you"])
    #expect(told(of: { app.signInMethods.append(SignInMethod(kind: "email", email: "ada@example.com")) },
                 reading: { app.signInMethods.map(\.kind).joined(separator: ", ") }) == ["email"])
    #expect(told(of: { app.journal.inkVisible = true }, reading: { "\(app.journal.inkVisible)" }) == ["true"])
  }
}

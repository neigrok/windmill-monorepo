import Observation
import SwiftUI
import SyncObservation
import Testing
import UIKit

// For the probe alone, never merged. The case of `everyReaderDrawsTheChangeWhileAnOlderOneStillWaits` with models that name no
// registrar and so take the standard library's, beside the same models with the app's. It prints what each reader drew and
// judges nothing: a reader left behind says that this system needs the app's registrar.
@MainActor protocol ProbeSheet: AnyObject, Sendable { var sheet: String { get set } }
@MainActor protocol ProbeInk: AnyObject, Sendable { var visible: Bool { get set } }

@Observable @MainActor final class ProbeSheetToldBefore: ProbeSheet { var sheet = "none" }
@Observable @MainActor final class ProbeInkToldBefore: ProbeInk { var visible = false }

@Observable @MainActor final class ProbeSheetToldOnceStored: ProbeSheet {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  var sheet = "none"
}

@Observable @MainActor final class ProbeInkToldOnceStored: ProbeInk {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  var visible = false
}

@Suite(.serialized) @MainActor struct ProbeToldBeforeTests {
  final class Drawn { var sheets = ["", "", ""] }

  struct Reader<Sheet: ProbeSheet>: View {
    let app: Sheet
    let drawn: Drawn
    let place: Int

    var body: some View {
      let sheet = app.sheet
      let _ = { drawn.sheets[place] = sheet }()
      Text(verbatim: sheet)
    }
  }

  struct Older<Ink: ProbeInk>: View {
    let journal: Ink
    @State private var further = 0

    var body: some View {
      Text(verbatim: "\(journal.visible) \(further)").onChange(of: journal.visible) { withAnimation { further += 1 } }
    }
  }

  @Test(.timeLimit(.minutes(3))) func whatEachReaderDrawsWithTheStandardRegistrar() async throws {
    try await ask("standard", app: ProbeSheetToldBefore(), journal: ProbeInkToldBefore())
  }

  @Test(.timeLimit(.minutes(3))) func whatEachReaderDrawsWithTheAppsRegistrar() async throws {
    try await ask("ours", app: ProbeSheetToldOnceStored(), journal: ProbeInkToldOnceStored())
  }

  func ask<Sheet: ProbeSheet, Ink: ProbeInk>(_ registrar: String, app: Sheet, journal: Ink) async throws {
    let drawn = Drawn()
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.rootViewController = UIHostingController(rootView: VStack {
      ForEach(0..<3, id: \.self) { Reader(app: app, drawn: drawn, place: $0) }
      Older(journal: journal)
    })
    window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }

    func drawing(_ sheet: String) async throws -> [String] {
      let end = ContinuousClock.now + .seconds(2)
      while drawn.sheets != [sheet, sheet, sheet], .now < end { try await Task.sleep(for: .milliseconds(20)) }
      return drawn.sheets
    }
    try #require(try await drawing("none") == ["none", "none", "none"])

    var changes = 0, readers = 0
    for round in 1...20 {
      let sheet = round.isMultiple(of: 2) ? "keep" : "you"
      DispatchQueue.main.async { withAnimation { journal.visible.toggle() } }
      DispatchQueue.main.async { app.sheet = sheet }
      let shown = try await drawing(sheet)
      let left = shown.count { $0 != sheet }
      changes += left == 0 ? 0 : 1
      readers += left
      print("TOLD \(registrar) \(round): asked \(sheet), drawn \(shown.joined(separator: " "))")
    }
    print("TOLD \(registrar) on \(UIDevice.current.systemVersion): a reader kept the old value in \(changes) of 20 changes, \(readers) of 60 readers")
  }
}

import SwiftUI
import Testing
import UIKit
@testable import Windmill

@Suite(.serialized) @MainActor struct CoachTranscriptTests {
  nonisolated struct Piece: Equatable, Identifiable, Sendable { let id: String }

  // The app's phase as the system would set it, and what the transcript drew under it.
  @Observable final class Scene {
    var phase = ScenePhase.active
    @ObservationIgnored var phases: [ScenePhase] = []
    @ObservationIgnored var drawn = 0
  }

  struct Room: View {
    let scene: Scene
    let reader = TranscriptReader()

    var body: some View {
      let _ = scene.phases.append(scene.phase)
      let rows = (0..<4).map { TranscriptRow.piece(Piece(id: "card-\($0)")) }
      CoachTranscript(content: TranscriptContent(conversation: "chat", asked: nil, rows: rows, links: .none), style: .roadmap, reader: reader, live: { nil },
                      openReceipt: { _ in }) { piece in
        let _ = scene.drawn += 1
        Text(piece.id)
      }.environment(\.scenePhase, scene.phase)
    }
  }

  @Test func leavingTheAppDrawsNoRow() async throws {
    let scene = Scene()
    let screen = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: screen)
    window.rootViewController = UIHostingController(rootView: Room(scene: scene))
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    window.layoutIfNeeded()
    #expect(scene.drawn >= 4)

    let drawn = scene.drawn
    for phase in [ScenePhase.inactive, .background, .active] {
      scene.phase = phase
      for _ in 0..<100 where scene.phases.last != phase { try await Task.sleep(for: .milliseconds(20)) }
      window.layoutIfNeeded()
    }

    #expect(scene.phases.suffix(3) == [.inactive, .background, .active])
    #expect(scene.drawn - drawn == 0)
  }
}

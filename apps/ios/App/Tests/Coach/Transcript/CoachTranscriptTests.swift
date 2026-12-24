import SwiftUI
import Synchronization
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

  // A colour that counts how often it is asked for: once and more for each drawing of a text in it.
  nonisolated final class CountedInk: Sendable {
    let asked = Mutex(0)

    var color: UIColor {
      UIColor { _ in
        self.asked.withLock { $0 += 1 }
        return .black
      }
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

  // Headings alone take the room's ink here, and every one of them stands above the paragraph that grows.
  @Test func aHundredWordsDrawNoBlockAboveTheirOwn() async throws {
    let ink = CountedInk()
    let style = TranscriptStyle(room: RoomColors(ink: Color(uiColor: ink.color), inkDim: .gray, accent: .orange, onAccent: .white), prose: .black, bubble: .white, band: .white,
                                line: .gray, identifier: "stage")
    let setting = TranscriptSetting(typeSize: .large, appearance: .light, locale: Locale(identifier: "en_US"), scale: 3)
    let controller = TranscriptController<Piece>(style: style, reader: TranscriptReader(), setting: setting,
                                                 doors: TranscriptDoors(openReceipt: { _ in }, openLink: { _ in .handled })) { _ in AnyView(EmptyView()) }
    let screen = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: screen)
    window.rootViewController = controller
    window.makeKeyAndVisible()
    defer { window.isHidden = true }

    var text = "## First step\n\n## Second step\n\nThen "
    let show = { (text: String) in
      let rows = [TranscriptRow<Piece>.answer(id: "answer", text: text, growing: true)]
      controller.show(TranscriptContent(conversation: "chat", asked: nil, rows: rows, links: .none), in: setting)
    }
    show(text)
    try await Task.sleep(for: .milliseconds(500))
    let list = try #require(controller.view.subviews.compactMap { $0 as? UICollectionView }.first)
    let height = list.contentSize.height
    let asked = ink.asked.withLock { $0 }

    for _ in 0..<100 {
      text += "words "
      show(text)
      try await Task.sleep(for: .milliseconds(10))
    }
    try await Task.sleep(for: .milliseconds(500))

    #expect(asked >= 2)
    #expect(list.contentSize.height > height + 100)
    #expect(ink.asked.withLock { $0 } - asked == 0)
  }

  // A row that comes takes its height in the cell it is seen in.
  @Test func aRowThatComesIsDrawnOnce() throws {
    var drawn: [String] = []
    let setting = TranscriptSetting(typeSize: .large, appearance: .light, locale: Locale(identifier: "en_US"), scale: 3)
    let controller = TranscriptController<Piece>(style: .roadmap, reader: TranscriptReader(), setting: setting,
                                                 doors: TranscriptDoors(openReceipt: { _ in }, openLink: { _ in .handled })) { piece in
      drawn.append(piece.id)
      return AnyView(Text("A card").frame(height: 200))
    }
    let screen = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: screen)
    window.rootViewController = controller
    window.makeKeyAndVisible()
    defer { window.isHidden = true }

    let question = TranscriptRow<Piece>.question(id: "question", text: "What next?")
    controller.show(TranscriptContent(conversation: "chat", asked: nil, rows: [question], links: .none), in: setting)
    window.layoutIfNeeded()
    controller.show(TranscriptContent(conversation: "chat", asked: nil, rows: [question, .piece(Piece(id: "card"))], links: .none), in: setting)
    window.layoutIfNeeded()

    #expect(drawn == ["card"])
  }
}

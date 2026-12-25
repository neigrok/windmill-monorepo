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

  // Bengali signs hang under their line, as a selection's lower handle does: a row still growing hides them, and one shown whole does not.
  @Test func aRowIsCutAtItsEdgeOnlyWhileItGrows() async throws {
    let setting = TranscriptSetting(typeSize: .large, appearance: .light, locale: Locale(identifier: "bn"), scale: 3)
    let controller = TranscriptController<Piece>(style: .roadmap, reader: TranscriptReader(), setting: setting,
                                                 doors: TranscriptDoors(openReceipt: { _ in }, openLink: { _ in .handled })) { _ in AnyView(EmptyView()) }
    let screen = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: screen)
    window.rootViewController = controller
    window.makeKeyAndVisible()
    defer { window.isHidden = true }

    let question = TranscriptRow<Piece>.question(id: "question", text: "What next?")
    let answer = TranscriptRow<Piece>.answer(id: "answer", text: "# পৃথিবী", growing: false)
    controller.show(TranscriptContent(conversation: "chat", asked: nil, rows: [question], links: .none), in: setting)
    window.layoutIfNeeded()
    controller.show(TranscriptContent(conversation: "chat", asked: nil, rows: [question, answer], links: .none), in: setting)
    window.layoutIfNeeded()

    let list = try #require(controller.view.subviews.compactMap { $0 as? UICollectionView }.first)
    let inkAsItComes = try inkUnderLastRow(of: list)
    try await Task.sleep(for: .seconds(1))
    let inkAtRest = try inkUnderLastRow(of: list)

    #expect(inkAsItComes == 0)
    #expect(inkAtRest > 0)
  }

  // The pixels drawn under the last row's lower edge, as far down as a whole heading would reach.
  private func inkUnderLastRow(of list: UICollectionView) throws -> Int {
    let row = IndexPath(item: list.numberOfItems(inSection: 0) - 1, section: 0)
    let place = try #require(list.layoutAttributesForItem(at: row)).frame
    let edge = ((place.maxY - list.contentOffset.y) * 3).rounded(.up) / 3
    let format = UIGraphicsImageRendererFormat()
    format.scale = 3
    format.preferredRange = .standard

    let band = CGRect(x: 0, y: edge, width: list.bounds.width, height: 60)
    let picture = UIGraphicsImageRenderer(bounds: band, format: format).image { _ in
      #expect(list.drawHierarchy(in: CGRect(origin: .zero, size: list.bounds.size), afterScreenUpdates: true))
    }

    let image = try #require(picture.cgImage)
    let bytes = try #require(image.dataProvider?.data) as Data
    let pixels = (0..<image.height).flatMap { y in
      (0..<image.width).map { x in bytes[y * image.bytesPerRow + x * 4..<y * image.bytesPerRow + x * 4 + 4] }
    }
    return pixels.count { $0 != pixels[0] }
  }
}

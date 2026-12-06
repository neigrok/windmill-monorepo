import Foundation
import SwiftUI
import Testing
import UIKit
import RoadmapLayout
@testable import Windmill

// The surface as a window of the app shows it, three pixels a point: on a screen a Canvas draws inside its own frame,
// where an offscreen renderer lets it draw past it, so only a window shows what a held pinch puts outside the surface.
@Suite @MainActor struct GraphSurfaceTests {
  // The window's backdrop, a colour no part of the Graph is drawn in, and *Tie a bowline*'s Up next disc, the one disc of
  // its colour in *Learn to sail*.
  static let backdrop: UInt32 = 0x0000FF
  static let tieDisc: UInt32 = 0x9DAF5C
  // A surface 300 by 400 points in the middle of a 402 by 640 window.
  static let window = CGSize(width: 402, height: 640)
  static let frame = CGRect(x: 51, y: 120, width: 300, height: 400)

  // *Learn to sail* as the layout's shared fixture holds it, three steps done, found by walking up from this file.
  func learnToSail(from file: String = #filePath) async throws -> GraphPicture {
    struct Fixture: Decodable {
      struct Roadmap: Decodable {
        struct Step: Decodable {
          let id: String
          let label: String
          let ord: String
          let color: String
          let follows: [String]
        }

        let steps: [Step]
        let done: [String]
      }

      let roadmap: Roadmap
    }
    var directory = URL(fileURLWithPath: file).deletingLastPathComponent()
    while directory.path != "/" && !FileManager.default.fileExists(atPath: directory.appending(path: "packages/api-contract/roadmap/layout/learn-to-sail.json").path) {
      directory = directory.deletingLastPathComponent()
    }
    let roadmap = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: directory.appending(path: "packages/api-contract/roadmap/layout/learn-to-sail.json"))).roadmap
    return try await GraphPicture(GraphPicture.Steps(
      seated: roadmap.steps.map { (step: Fixture.Roadmap.Step) -> GraphPicture.Seated in
        GraphPicture.Seated(id: UTF16Text(step.id), label: UTF16Text(step.label), ord: UTF16Text(step.ord), born: .unset,
                            follows: step.follows.map { UTF16Text($0) }, hue: UTF16Text(step.color))
      },
      done: roadmap.steps.map { roadmap.done.contains($0.id) }))
  }

  // What a window of `size` shows of `view` over the backdrop, each pixel's colour as 0xRRGGBB, row after row, three
  // pixels a point. The window has the screen's safe areas where asked, as the room's has.
  func shown(_ view: some View, in size: CGSize, safeAreas: Bool = false) throws -> [UInt32] {
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = CGRect(origin: .zero, size: size)
    let host = UIHostingController(rootView: view.frame(maxWidth: .infinity, maxHeight: .infinity).background(Color(red: 0, green: 0, blue: 1))
      .ignoresSafeArea().environment(\.colorScheme, .dark))
    if !safeAreas { host.safeAreaRegions = [] }
    window.rootViewController = host
    defer { window.isHidden = true; window.rootViewController = nil }
    window.isHidden = false
    host.view.frame = window.bounds
    host.view.layoutIfNeeded()
    let format = UIGraphicsImageRendererFormat()
    (format.scale, format.opaque) = (3, true)
    let image = try #require(UIGraphicsImageRenderer(size: size, format: format).image { _ in
      _ = host.view.drawHierarchy(in: CGRect(origin: .zero, size: size), afterScreenUpdates: true)
    }.cgImage)
    let colours = try #require(CGColorSpace(name: CGColorSpace.sRGB))
    let bitmap = try #require(CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4,
                                       space: colours, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    bitmap.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    let bytes = try #require(bitmap.data).assumingMemoryBound(to: UInt8.self)
    return (0..<image.width * image.height).map { pixel in
      UInt32(bytes[pixel * 4]) << 16 | UInt32(bytes[pixel * 4 + 1]) << 8 | UInt32(bytes[pixel * 4 + 2])
    }
  }

  // A pinch the surface holds: from twice the opening zoom about *Tie a bowline*, where the picture runs past the
  // surface's edges, one and a fifth times about its middle, so the stop it holds is where it began and its drawing is
  // scaled up by a fifth.
  func heldPinch() async throws -> (picture: GraphPicture, start: GraphCamera, camera: GraphCamera, about: CGPoint) {
    let picture = try await learnToSail()
    let opening = GraphCamera(framing: picture.model.bounds, in: Viewport(width: 300, height: 400), under: Insets())
    let tie = picture.model.nodes[try #require(picture.placeOf[UTF16Text("tie")])]
    var start = opening
    start.zoom(by: 2, about: opening.screen(tie.x, tie.y))
    let about = CGPoint(x: 150, y: 200)
    var camera = start
    camera.zoom(by: 1.2, about: about)
    return (picture, start, camera, about)
  }

  // The point at the middle of a pixel of a window's picture, three pixels a point.
  func point(_ pixel: Int, across width: Double) -> CGPoint {
    let columns = Int(width * 3)
    return CGPoint(x: (Double(pixel % columns) + 0.5) / 3, y: (Double(pixel / columns) + 0.5) / 3)
  }

  // Roadmap on iOS §5: while a pinch holds the picture the surface scales its last drawing to the camera, and nothing of
  // it shows outside the surface's frame, as nothing does of a picture drawn anew there. In Coach's review the surface
  // stands between the Graph and Changes picker and the legend.
  @Test func aHeldPinchDrawsNothingOutsideTheSurfacesFrame() async throws {
    let (picture, start, camera, about) = try await heldPinch()
    let outside = { (pinched: GraphCamera.Pinched?) throws -> Int in
      let pixels = try shown(GraphSurface(picture: picture, camera: camera, captions: [], selected: nil, pinched: pinched, crowd: 0) { _ in }
        .frame(width: Self.frame.width, height: Self.frame.height), in: Self.window)
      return pixels.indices.count { pixels[$0] != Self.backdrop && !Self.frame.contains(point($0, across: Self.window.width)) }
    }
    let heldThenAnew: [Int] = [try outside(GraphCamera.Pinched(from: start, about: about)), try outside(nil)]
    #expect(heldThenAnew == [0, 0])
  }

  // The held drawing is carried to the camera: *Tie a bowline*'s disc stands at its seat under the camera, as it does in
  // the picture drawn anew there, a fifth of the way further from the pinch's point than its seat under the stop held.
  @Test func aHeldPinchIsCarriedToWhereTheCameraSeesItsSteps() async throws {
    let (picture, start, camera, about) = try await heldPinch()
    let tie = picture.model.nodes[try #require(picture.placeOf[UTF16Text("tie")])]
    let seat = { (camera: GraphCamera) -> CGPoint in
      CGPoint(x: camera.screen(tie.x, tie.y).x + Self.frame.minX, y: camera.screen(tie.x, tie.y).y + Self.frame.minY)
    }
    let disc = { (pinched: GraphCamera.Pinched?) throws -> CGPoint in
      let pixels = try shown(GraphSurface(picture: picture, camera: camera, captions: [], selected: nil, pinched: pinched, crowd: 0) { _ in }
        .frame(width: Self.frame.width, height: Self.frame.height), in: Self.window)
      let points = pixels.indices.filter { pixels[$0] == Self.tieDisc }.map { point($0, across: Self.window.width) }
      return CGPoint(x: points.map(\.x).reduce(0, +) / Double(points.count), y: points.map(\.y).reduce(0, +) / Double(points.count))
    }
    let apart = { (one: CGPoint, other: CGPoint) -> Double in hypot(one.x - other.x, one.y - other.y) }
    let (held, anew) = (try disc(GraphCamera.Pinched(from: start, about: about)), try disc(nil))
    #expect([apart(held, seat(camera)) < 0.25, apart(anew, seat(camera)) < 0.25, apart(seat(start), seat(camera)) > 10] == [true, true, true],
            "held \(held), drawn anew \(anew), the seat \(seat(camera)), under the stop \(seat(start))")
  }

  // Away from a crowd's pinch the surface is the bare drawing: at rest, and while a pinch moves no more than `crowd`
  // steps, a surface over the whole screen, under the room's bars as the room runs it, shows what the canvas of the
  // camera's drawing shows alone. Its clip then cuts nothing of the picture the room, a cover or the bench shows.
  @Test func awayFromACrowdsPinchTheSurfaceIsTheBareDrawing() async throws {
    let picture = try await learnToSail()
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let screen = scene.screen.bounds.size
    let opening = GraphCamera(framing: picture.model.bounds, in: Viewport(width: screen.width, height: screen.height), under: Insets(top: 158, bottom: 140))
    let about = CGPoint(x: screen.width / 2, y: screen.height / 2)
    var start = opening
    start.zoom(by: 2.5, about: about)
    var camera = start
    camera.zoom(by: 1.2, about: about)
    let bare = try shown(GraphSurface.Layer(drawing: GraphDrawing(picture: picture, camera: camera, captions: [], selected: nil), drew: { _ in })
      .ignoresSafeArea(), in: screen, safeAreas: true)
    let differing = { (pinched: GraphCamera.Pinched?, crowd: Int) throws -> Int in
      let pixels = try shown(GraphSurface(picture: picture, camera: camera, captions: [], selected: nil, pinched: pinched, crowd: crowd) { _ in }
        .ignoresSafeArea(), in: screen, safeAreas: true)
      return zip(pixels, bare).count { $0 != $1 }
    }
    let drawnUnder = { (rows: Range<Double>) -> Bool in bare.indices.contains { bare[$0] != Self.backdrop && rows.contains(point($0, across: screen.width).y) } }
    #expect([drawnUnder(0..<158), drawnUnder(screen.height - 140..<screen.height)] == [true, true])
    let atRestThenBelowTheCrowd: [Int] = [try differing(nil, 0), try differing(GraphCamera.Pinched(from: start, about: about), 8)]
    #expect(atRestThenBelowTheCrowd == [0, 0])
  }
}

import QuartzCore
import SwiftUI
import RoadmapLayout

// The Graph's picture on one Canvas, under a camera (Roadmap · iOS 04.1, 04.2, 04.4). The canvas draws again only when
// its drawing differs, and is carried from the camera its drawing stands at to the camera a person sees: while a pinch,
// a finger's or a glide's, moves more than `crowd` steps in view, the drawing holds at the pinch's stops and the canvas
// is scaled between them in place of a draw (Roadmap on iOS §5); at any other camera the two are one. The surface shows
// nothing past its frame, as a canvas drawn anew shows nothing past its own: a scaled-up drawing would otherwise cover
// what stands beside the surface, Coach's review the picker and the legend.
struct GraphSurface: View {
  let picture: GraphPicture?
  let camera: GraphCamera?
  let captions: [Caption]
  // The selected step, by its place.
  let selected: Int?
  // The steps that open a roadmap, with the line under each caption.
  var opened: [UTF16Text: String] = [:]
  // What a proposal's review draws over the picture.
  var marks: GraphMarks = .none
  let pinched: GraphCamera.Pinched?
  let crowd: Int
  // Told each time the canvas has drawn the picture, with the moment that draw began.
  let drew: (CFTimeInterval) -> Void

  var body: some View {
    let drawing = picture.flatMap { (picture: GraphPicture) -> GraphDrawing? in
      camera.map { GraphDrawing(picture: picture, camera: $0, captions: captions, selected: selected, opened: opened, marks: marks, pinched: pinched, crowd: crowd) }
    }
    Layer(drawing: drawing, drew: drew).equatable()
      .transformEffect(drawing.flatMap { camera?.carries(from: $0.camera) } ?? .identity)
      .clipped()
  }

  // The canvas of one drawing, equal to another of the same drawing whoever is told of its draws.
  struct Layer: View, Equatable {
    let drawing: GraphDrawing?
    let drew: (CFTimeInterval) -> Void

    nonisolated static func == (one: Layer, other: Layer) -> Bool { one.drawing == other.drawing }

    var body: some View {
      Canvas { context, _ in
        guard let drawing else { return }
        let began = CACurrentMediaTime()
        drawing.draw(in: &context)
        drew(began)
      }
    }
  }
}

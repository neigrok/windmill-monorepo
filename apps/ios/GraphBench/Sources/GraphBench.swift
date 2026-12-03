import Observation
import QuartzCore
import SwiftUI
import UIKit
import RoadmapLayout
import SyncCore

// The Roadmap room's own Graph, `RoadmapGraph`, showing the layout's 5,000-step handbook on the room's own canvas,
// `RoadmapGraphCanvas`, with a script's finger where the room has a person's. The Graph measures itself as it does in
// the room (`RoadmapGraph.Measure`): the first frame from the moment it is opened, and the frames each pan and pinch are
// given with the main actor's work in each. The bench reads those measures against the budget (Roadmap on iOS §5) on the
// device it runs on, and prints each as one `bench` line on standard output; the screen shows them all once the run is
// done.
@Observable @MainActor
final class GraphBench: GraphRoom {
  // The script pans in a circle of this radius, in points, and pinches to this many times the camera's zoom and back;
  // each lasts `seconds`, a turn of either `period`.
  static let radius = 60.0
  static let pinch = 2.0
  static let seconds = 3.0
  static let period = 1.5
  // A stretch is owed nine tenths of its frames at 60 a second: a display link that fires less often hides the frames
  // that would have been late. The rest of the budget is the Graph's own (`RoadmapGraph`).
  static let frameMs = 1_000.0 / 60
  static let owedFrames = Int(seconds * 60)

  enum Stopped: Error {
    case noSteps
    case noSuchPinch
    case theCanvasNeverDrew
    case theGraphMeasuredNoFrames
  }

  // What the launch asks for: `-steps <count>` takes the first steps of the handbook's order where the whole is 5,000,
  // `-pinch <way>` names how the canvas keeps a pinch's frames where the room's own way is the default, `-short YES`
  // runs the first two cameras alone, and `-quits YES` ends the process once the run has said it is done.
  let steps: Int?
  // None where the launch names a way that is none of `GraphPinch`'s.
  let pinch: GraphPinch?
  let short: Bool
  let quits: Bool
  let graph: RoadmapGraph
  // What the Graph measured of itself, in the order it measured it.
  @ObservationIgnored let measures: AsyncStream<RoadmapGraph.Measure>
  @ObservationIgnored let finger = ScriptedFinger()
  // The run's lines, once it is done.
  private(set) var said: [String]?
  @ObservationIgnored var lines: [String] = []
  @ObservationIgnored var tag = "bench graph · "

  // No step is ever selected, and Fit never stands.
  var selected: String? { nil }
  func select(_ step: String?) {}
  func unfit() {}

  init(asked: UserDefaults = .standard) {
    steps = asked.object(forKey: "steps").map { _ in asked.integer(forKey: "steps") }
    pinch = asked.string(forKey: "pinch").map { GraphPinch(rawValue: $0) } ?? .room
    short = asked.bool(forKey: "short")
    quits = asked.bool(forKey: "quits")
    let (measures, measured) = AsyncStream.makeStream(of: RoadmapGraph.Measure.self)
    self.measures = measures
    graph = RoadmapGraph(measured: { measured.yield($0) }, pinch: pinch ?? .room)
  }

  func say(_ line: String) {
    lines.append(tag + line)
    print(tag + line)
  }

  // The whole run: the first frame, and the cameras in turn.
  func run() async {
    setvbuf(stdout, nil, _IOLBF, 0)
    UIApplication.shared.isIdleTimerDisabled = true
    let thermal = { () -> String in ["nominal", "fair", "serious", "critical"][ProcessInfo.processInfo.thermalState.rawValue] }
    let lowPower = { () -> String in ProcessInfo.processInfo.isLowPowerModeEnabled ? "on" : "off" }
    var measured = measures.makeAsyncIterator()
    do {
      // The launch's own work is over before anything is timed.
      _ = await finger.drive { $0 < 1 }
      let handbook = try GraphPicture.Steps(handbook: Data(contentsOf: Bundle.main.bundleURL.appending(path: "handbook.json")), first: steps)
      guard !handbook.seated.isEmpty else { throw Stopped.noSteps }
      guard let pinch else { throw Stopped.noSuchPinch }
      var system = utsname()
      uname(&system)
      let machine = withUnsafeBytes(of: &system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
      let model = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"].map { "simulator \($0)" } ?? machine
      tag = "bench [\(model)] graph · steps=\(handbook.seated.count) pinch=\(pinch.rawValue) · "
      let screen = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen }.first
      say(String(format: "the run: ios=%@ screen=%.0fx%.0f@%.0fx maximum=%dHz lowPower=%@ thermal=%@", UIDevice.current.systemVersion,
                 Double(screen?.bounds.width ?? 0), Double(screen?.bounds.height ?? 0), Double(screen?.scale ?? 0), screen?.maximumFramesPerSecond ?? 0,
                 lowPower(), thermal()))

      // The first frame, as the room times it from the tap that shows the Graph: the picture laid out off the main
      // actor, then the canvas's first draw of it.
      graph.opened()
      graph.show(.steps(handbook), of: "handbook")
      _ = await finger.drive { elapsed in self.graph.opening != nil && elapsed < 10 }
      guard graph.opening == nil, case .firstFrame(let firstMs, let layoutMs, _)? = await measured.next(),
            let picture = graph.picture, let opening = graph.camera, let viewport = graph.viewport else { throw Stopped.theCanvasNeverDrew }
      say(String(format: "the picture: laid=%.1fms engine=%@", layoutMs, picture.engine.rawValue))
      say(String(format: "the first frame: ms=%.1f | budget ≤ %.0fms → %@, %.0f%% of it", firstMs, RoadmapGraph.firstFrameBudgetMs,
                 firstMs > RoadmapGraph.firstFrameBudgetMs ? "OVER" : "under", firstMs / RoadmapGraph.firstFrameBudgetMs * 100))
      say(String(format: "the canvas: viewport=%.0fx%.0f insets top=%.0f bottom=%.0f", viewport.width, viewport.height, graph.insets.top, graph.insets.bottom))

      // The whole roadmap as the layout frames it; then the step in the middle of the roadmap's order brought under the
      // centre of the canvas, at three zooms and at the pinch ceiling. A short run stops after the first of those. The
      // finger brings the camera to each at once: a drag and a pinch within one frame, which the Graph measures nothing of.
      let centre = CGPoint(x: viewport.width / 2, y: viewport.height / 2)
      let seat = picture.model.nodes[picture.model.nodes.count / 2]
      let closer = [0.011, 0.085, 0.65, GraphCamera.pinchCeiling].map { (zoom: Double) -> (String, Double?) in
        (zoom == GraphCamera.pinchCeiling ? "the pinch ceiling" : String(format: "zoom %g", zoom), zoom)
      }
      for (name, zoom) in ([("the whole roadmap", nil)] + closer).prefix(short ? 2 : 5) {
        if let zoom, let at = graph.camera {
          let from = at.screen(seat.x, seat.y)
          graph.pan(by: CGSize(width: centre.x - from.x, height: centre.y - from.y))
          graph.zoom(by: zoom / at.frame.zoom, about: centre)
          graph.rest()
        }
        // The captions' waits pass before the camera moves.
        _ = await finger.drive { $0 < 0.5 }
        let start = graph.camera ?? opening
        let held = start.holds()
        let threaded = GraphDrawing.connector * start.frame.zoom / Theme.phoneWorkingZoom >= GraphDrawing.thinnestConnector
        say(String(format: "%@: zoom=%.5f stepsInView=%d linksInView=%d captions=%d", name, start.frame.zoom, picture.steps(in: held),
                   threaded ? picture.bows.count { $0.box.maxX >= held.minX && $0.box.minX <= held.maxX && $0.box.maxY >= held.minY && $0.box.minY <= held.maxY } : 0,
                   graph.captions.count { $0.shown }))

        // A finger pans in a circle; then two part and come back, or at the ceiling close and part again. Each gesture
        // runs from its first move to the fingers' leaving, when the Graph measures its frames.
        var reached = CGSize.zero
        let panning = { (elapsed: TimeInterval) in
          let angle = 2 * Double.pi * elapsed / Self.period
          let at = CGSize(width: Self.radius * (cos(angle) - 1), height: Self.radius * sin(angle))
          self.graph.pan(by: CGSize(width: at.width - reached.width, height: at.height - reached.height))
          reached = at
        }
        var spread = 1.0
        let inward = start.frame.zoom * Self.pinch <= GraphCamera.pinchCeiling ? 1.0 : -1.0
        let pinching = { (elapsed: TimeInterval) in
          let to = pow(Self.pinch, inward * (1 - cos(2 * Double.pi * elapsed / Self.period)) / 2)
          self.graph.zoom(by: to / spread, about: centre)
          spread = to
        }
        for (motion, move) in [("pan", panning), ("pinch", pinching)] {
          let stretch = await finger.drive { elapsed in
            guard elapsed < Self.seconds else {
              self.graph.rest()
              return false
            }
            move(elapsed)
            return true
          }
          guard case .frames(let gapsMs, let workMs, _, _)? = await measured.next() else { throw Stopped.theGraphMeasuredNoFrames }
          let (given, late) = (gapsMs.count, gapsMs.count { $0 > RoadmapGraph.lateFrameMs })
          say(String(format: "%@ · %@ · frame gaps: frames=%d of %d p50=%.2fms p95=%.2fms p99=%.2fms max=%.2fms late=%d link=%.1fHz | budget frames ≥ nine tenths, late ≤ a tenth → %@",
                     name, motion, given, Self.owedFrames, gapsMs.at(0.5), gapsMs.at(0.95), gapsMs.at(0.99), gapsMs.at(1), late, stretch.linkHz,
                     given * 10 < Self.owedFrames * 9 || RoadmapGraph.misses(gapsMs) ? "OVER" : "under"))
          say(String(format: "%@ · %@ · main actor: work p50=%.2fms p95=%.2fms max=%.2fms · move p50=%.2fms p95=%.2fms max=%.2fms | budget work p50 ≤ %.1fms → %@, %.0f%% of it",
                     name, motion, workMs.at(0.5), workMs.at(0.95), workMs.at(1), stretch.moveMs.at(0.5), stretch.moveMs.at(0.95), stretch.moveMs.at(1),
                     Self.frameMs, workMs.at(0.5) > Self.frameMs ? "OVER" : "under", workMs.at(0.5) / Self.frameMs * 100))
        }
      }
    } catch {
      say("failed: \(error)")
    }
    say("done: lowPower=\(lowPower()) thermal=\(thermal()) active=\(UIApplication.shared.applicationState == .active ? "yes" : "no")")
    said = lines
    // The lines stand on the screen for a moment before a launch that asked for it ends.
    _ = await finger.drive { $0 < 1 }
    if quits { exit(0) }
  }
}

// The script's finger: a display link that moves the Graph's camera each frame to where a finger would have brought it
// by then, as the room's gestures move it, and times each move on the main actor. The frames themselves are the
// Graph's to measure (`GraphFrames`).
@MainActor
final class ScriptedFinger: NSObject {
  struct Stretch {
    // What each frame's move took, in milliseconds: the camera moved and the captions placed.
    let moveMs: [Double]
    // The rate the link was ticking at when the stretch ended.
    let linkHz: Double
  }

  var link: CADisplayLink?
  var move: ((TimeInterval) -> Bool)?
  var ended: CheckedContinuation<Stretch, Never>?
  var began: CFTimeInterval?
  var moves: [Double] = []

  // Runs the link until `move` says the stretch is over. Each frame `move` is given the seconds since the stretch's
  // first frame.
  func drive(_ move: @escaping (TimeInterval) -> Bool) async -> Stretch {
    await withCheckedContinuation { (ended: CheckedContinuation<Stretch, Never>) in
      (self.move, self.ended, began, moves) = (move, ended, nil, [])
      link = CADisplayLink(target: self, selector: #selector(tick))
      link?.add(to: .main, forMode: .common)
    }
  }

  @objc func tick(_ link: CADisplayLink) {
    let began = CACurrentMediaTime()
    let first = self.began ?? link.timestamp
    self.began = first
    let moving = move?(link.timestamp - first) ?? false
    moves.append((CACurrentMediaTime() - began) * 1_000)
    guard !moving else { return }
    link.invalidate()
    self.link = nil
    // The last tick ended the gesture and is no move of it.
    ended?.resume(returning: Stretch(moveMs: Array(moves.dropLast()), linkHz: 1 / (link.targetTimestamp - link.timestamp)))
    (move, ended) = (nil, nil)
  }
}

// The handbook as the layout's fixture holds it (`packages/api-contract/roadmap/layout/handbook.json`), or the first
// `count` steps of its order, each following what it follows among them.
extension GraphPicture.Steps {
  init(handbook: Data, first count: Int?) throws {
    struct Fixture: Decodable {
      struct Roadmap: Decodable {
        struct Step: Decodable {
          let id: String
          let label: String
          let ord: String
          let born: String
          let color: String
          let follows: [String]
        }

        let steps: [Step]
        let done: [String]
      }

      let roadmap: Roadmap
    }
    let roadmap = try JSONDecoder().decode(Fixture.self, from: handbook).roadmap
    let steps = roadmap.steps.prefix(count ?? roadmap.steps.count)
    let among = Set(steps.map(\.id))
    let done = Set(roadmap.done)
    self.init(
      seated: try steps.map { (step: Fixture.Roadmap.Step) -> GraphPicture.Seated in
        GraphPicture.Seated(id: UTF16Text(step.id), label: UTF16Text(step.label), ord: UTF16Text(step.ord), born: try Stamp(step.born),
                            follows: step.follows.filter { among.contains($0) }.map { UTF16Text($0) }, hue: UTF16Text(step.color))
      },
      done: steps.map { done.contains($0.id) })
  }
}

// A measure's samples read at a share of their order: the median at a half, the largest at the whole.
extension [Double] {
  func at(_ share: Double) -> Double {
    isEmpty ? .nan : sorted()[Swift.min(count - 1, Int(Double(count) * share))]
  }
}

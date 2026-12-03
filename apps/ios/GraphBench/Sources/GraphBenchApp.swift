import SwiftUI

@main
struct GraphBenchApp: App {
  @State private var bench = GraphBench()

  var body: some Scene {
    WindowGroup { GraphBenchScreen(bench: bench) }
  }
}

// The room's own canvas, `RoadmapGraphCanvas`, alone on the screen over the room's ground: it runs under the screen's
// edges where the room has its bars, and takes its size and what covers it from them. The run's lines stand over it
// once the run is done.
struct GraphBenchScreen: View {
  let bench: GraphBench

  var body: some View {
    RoadmapGraphCanvas(roadmap: bench, progress: "")
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .overlay {
        if let said = bench.said {
          ScrollView {
            Text(verbatim: said.joined(separator: "\n\n")).font(.caption2.monospaced()).foregroundStyle(RoadmapPalette.ink)
              .frame(maxWidth: .infinity, alignment: .leading).padding()
          }.background(RoadmapPalette.canvas)
        }
      }
      .task { await bench.run() }
  }
}

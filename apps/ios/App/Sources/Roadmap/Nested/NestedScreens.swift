import SwiftUI

// A roadmap gone into (Roadmap · iOS F.35), pushed on the room's stack: its Board or its Graph over the room's foot, in a
// room of its own. Its bar has the system's Back, which names the roadmap gone in from, the roadmap's name over its
// progress, whose menu finds a step, selects several, shares it where it is a root of the person's and opens its Details,
// and the one button for the other view. Switching to another roadmap is the root's. One the phone has yet to read waits
// with a spinner, or with no connection says it is not on this iPhone, as a cover does (09.11); the room's first read is
// the root's alone to tell.
struct RoadmapInside: View {
  let roadmap: RoadmapModel
  let app: AppModel

  var body: some View {
    content
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        if let selection = roadmap.selection, let open = roadmap.shown { BoardSelectionBar(roadmap: roadmap, selection: selection, open: open) }
      }.roomBar(.roadmap)
  }

  @ViewBuilder var content: some View {
    switch roadmap.phase {
    case .open(let open): RoadmapViews(roadmap: roadmap, open: open)
    case .unread, .empty:
      if roadmap.root.links?.sources.online() == false {
        ContentUnavailableView {
          Label { Text("Needs a connection").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "wifi.slash").foregroundStyle(RoadmapPalette.inkDim) }
        } description: {
          Text("This roadmap isn’t on this iPhone.").foregroundStyle(RoadmapPalette.inkDim)
        }
      } else {
        ProgressView().controlSize(.large).tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-inside-reading")
      }
    case .failed: RoadmapRoom.FailedRead(roadmap: roadmap)
    }
  }
}

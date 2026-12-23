import SwiftUI
import RoadmapDomain

// A shared roadmap's cover (Roadmap · iOS F.37, F.38, 09.7 to 09.11): a full-screen cover with its own stack, so another
// person's roadmap never enters the room's. Its bar holds the close button, the roadmap's name over *Shared roadmap* and
// its progress, whose menu finds a step and hands out the share's address, and the button for the other view; under it
// stand the Board and the Graph in the reader's role, a group's list, a step's page and its History pushed on the cover's
// stack, and Fork at the foot. Before the roadmap is read the cover is its close button alone, with a spinner; a roadmap
// the phone can neither read nor hold, one it holds no copy of with no connection, and a copy it could not read, say so.
// A sign-in the cover asks for stands over it, the shell's own sheet. Every screen on the cover's stack finds the cover
// in its environment.
struct RoadmapCoverScreen: View {
  let cover: RoadmapCover
  let app: AppModel

  var body: some View {
    NavigationStack(path: Binding(get: { cover.room.stack }, set: { cover.room.stack = $0 })) {
      content
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { RoadmapPalette.canvas.ignoresSafeArea() }
        .tint(RoadmapPalette.accent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .topBarLeading) {
            if #available(iOS 26.0, *) { Button(role: .close) { cover.close(.closed) }.accessibilityIdentifier("roadmap-cover-close") }
            else { Button("Close", systemImage: "xmark") { cover.close(.closed) }.accessibilityIdentifier("roadmap-cover-close") }
          }
        }.roomBar(.roadmap)
        .navigationDestination(for: RoadmapModel.Stacked.self) { stacked in
          switch stacked.visit {
          case .group(let group): GroupList(roadmap: cover.room, group: group)
          case .step(let step, _): RoadmapStepPage(roadmap: cover.room, step: step)
          case .history(let step): StepHistory(roadmap: cover.room, step: step)
          case .roadmaps, .note, .attach, .roadmap: EmptyView()
          }
        }
    }.environment(cover)
    // The shell's sign-in, which Fork and Sign In open signed out, stands over the cover while the room's waits.
    .onAppear { app.roomSheetUp = true }
    .onDisappear { app.roomSheetUp = false }
    .sheet(isPresented: Binding(get: { app.sheet != nil }, set: { if !$0 { app.closeSheet() } }),
           onDismiss: { app.dismissSheet() }) { AccountSheet(model: app) }
    .onChange(of: cover.signingIn) { _, asked in
      if let asked { app.signIn(for: asked == .fork ? .fork : .link) }
    }
    .onChange(of: app.sheet == nil) { _, closed in if closed { cover.signInEnded() } }
    // Another account, or none, reads another copy, which follows the roadmap anew.
    .onChange(of: cover.signedIn) { _, _ in cover.accountChanged() }
  }

  @ViewBuilder var content: some View {
    switch cover.state {
    case .reading:
      ProgressView().controlSize(.large).tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-cover-reading")
    case .open:
      if let open = cover.room.shown { RoadmapViews(roadmap: cover.room, open: open, link: cover.shared) }
    // 09.10a, 09.10b: the roadmap is private, gone or never was; signed out it may be the person's own, so Sign In.
    case .unopenable:
      ContentUnavailableView {
        Label { Text("This roadmap can’t be opened").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "map").foregroundStyle(RoadmapPalette.inkDim) }
      } description: {
        Text("It may be private, or it may have moved.").foregroundStyle(RoadmapPalette.inkDim)
      } actions: {
        if !cover.signedIn {
          Button("Sign In") { cover.signInToOpen() }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).accessibilityIdentifier("roadmap-cover-sign-in")
        }
      }
    // 09.11: no connection and no copy on the phone.
    case .needsConnection:
      ContentUnavailableView {
        Label { Text("Needs a connection").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "wifi.slash").foregroundStyle(RoadmapPalette.inkDim) }
      } description: {
        Text("This roadmap isn’t on this iPhone.").foregroundStyle(RoadmapPalette.inkDim)
      } actions: {
        Button("Try Again") { cover.retry() }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).accessibilityIdentifier("roadmap-cover-try-again")
      }
    // 01.5c in the reader's role: the phone's copy of the roadmap could not be read.
    case .failed:
      ContentUnavailableView {
        Label { Text("Couldn’t load this roadmap").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "map").foregroundStyle(RoadmapPalette.inkDim) }
      } description: {
        Text("The copy on this iPhone couldn’t be read.").foregroundStyle(RoadmapPalette.inkDim)
      } actions: {
        Button("Try Again") { cover.retry() }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).accessibilityIdentifier("roadmap-cover-try-again")
      }
    }
  }
}

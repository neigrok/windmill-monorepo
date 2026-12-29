import SwiftUI
import UIKit
import RoadmapDomain

// The Roadmap room (Roadmap · iOS F.1 to F.6, F.10, F.18, 01.5, 01.5b, 01.5c, 10.5b): one stack, the open roadmap under
// its name, its Board or its Graph, with one button in the bar for the other, and at the foot Coach and New Step. All
// Roadmaps, a folder's page, a group's list, a step's page and its History, the list a roadmap is attached from, and each
// roadmap gone into with its own screens are pushed on the stack, and so is a chat with Coach; New Roadmap, Move, a
// folder's guide, Share, Set Aside, Paste Steps, New Step, a step's Details, Kinds over either, Roadmap Details and the
// review of a proposal are its sheets, the alert that names a folder stands over them, and a reader's cover of a roadmap someone else shared stands over it full screen.
// What the band says is announced once, whichever screen stands over it, and the room offers the band a change of theirs
// that met one made elsewhere only while it stands before them, on screen in the foreground with no sheet of the shell's
// over it. While several steps are selected the bar and the bottom toolbar are the selection's.
struct RoadmapRoom: View {
  @Bindable var roadmap: RoadmapModel
  let app: AppModel
  @Environment(\.scenePhase) private var scenePhase
  @State private var onScreen = false
  @Namespace private var chatZoom

  var body: some View {
    NavigationStack(path: Binding(get: { roadmap.stack }, set: { roadmap.stack = $0 })) {
      content
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { RoadmapPalette.canvas.ignoresSafeArea() }
        .tint(RoadmapPalette.accent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
          if let selection = roadmap.selection, let open = roadmap.shown {
            BoardSelectionBar(roadmap: roadmap, selection: selection, open: open)
          } else {
            ToolbarItem(placement: .topBarLeading) { RoomMenu(app: app) }
          }
        }.roomBar(.roadmap)
        .navigationDestination(for: RoadmapModel.Stacked.self) { stacked in RoadmapScreen(root: roadmap, stacked: stacked, app: app) }
    }.onAppear {
      onScreen = true
      roadmap.roomOpened()
    }
      .onDisappear { onScreen = false }
      .onChange(of: onScreen && scenePhase == .active && app.sheet == nil, initial: true) { _, faces in roadmap.faces = faces }
      .environment(app).environment(\.chatZoom, chatZoom)
      .modifier(FolderNameAlert(folders: roadmap.folders, overMove: false))
      .sheet(item: Binding(get: { roadmap.newRoadmap }, set: { if $0 == nil { roadmap.newRoadmap?.cancel() } })) { NewRoadmap(draft: $0) }
      .sheet(item: Binding(get: { roadmap.folders.moving }, set: { roadmap.folders.moving = $0 })) { MoveRoadmap(folders: roadmap.folders, roadmap: $0.roadmap) }
      .sheet(item: Binding(get: { roadmap.folders.guide }, set: { if $0 == nil { roadmap.folders.closeGuide() } })) {
        FolderGuide(folders: roadmap.folders, sheet: $0, signedIn: app.account != nil)
      }
      .sheet(item: Binding(get: { roadmap.share }, set: { roadmap.share = $0 })) { RoadmapShare(share: $0, app: app) }
      .sheet(isPresented: Binding(get: { roadmap.landed.listOpen }, set: { roadmap.landed.listOpen = $0 })) { SetAsideSheet(roadmap: roadmap) }
      .modifier(RoomSheets(roadmap: roadmap.deepest, app: app))
      .sheet(isPresented: Binding(get: { roadmap.coach?.reviewing != nil }, set: { if !$0 { roadmap.coach?.closeReview() } })) {
        if let coach = roadmap.coach { CoachReviewSheet(coach: coach, roadmap: roadmap).presentationDetents([.large]) }
      }
      .fullScreenCover(item: Binding(get: { roadmap.links?.cover }, set: { if $0 == nil { roadmap.links?.cover?.close(.closed) } })) { cover in
        RoadmapCoverScreen(cover: cover, app: app)
      }
  }

  @ViewBuilder var content: some View {
    switch roadmap.phase {
    case .unread: FirstRead(roadmap: roadmap)
    case .open(let open): RoadmapViews(roadmap: roadmap, open: open)
    // 01.5: the room with no roadmap. Where it holds folders, All Roadmaps leads to them.
    case .empty:
      ContentUnavailableView {
        Label { Text("No roadmaps yet").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "map").foregroundStyle(RoadmapPalette.inkDim) }
      } description: {
        Text("Plan a goal as steps that unlock each other.").foregroundStyle(RoadmapPalette.inkDim)
      } actions: {
        Button("New Roadmap") { roadmap.nameRoadmap(from: .empty) }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).accessibilityIdentifier("roadmap-new")
        if roadmap.listsFoldersAlone {
          Button("All Roadmaps") { roadmap.path = [.roadmaps] }.buttonStyle(.borderless).tint(RoadmapPalette.accent)
            .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier("roadmap-all")
        }
      }.roadmapFoot(roadmap) {}
    case .failed: FailedRead(roadmap: roadmap)
    }
  }

  // 01.5c: the read of the phone's own copy failed, which asks no server, so the sentence names the phone. Try Again asks
  // the root's room for every view anew, a roadmap gone into reading what the root's then holds.
  struct FailedRead: View {
    let roadmap: RoadmapModel

    var body: some View {
      ContentUnavailableView {
        Label { Text("Couldn’t load this roadmap").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "map").foregroundStyle(RoadmapPalette.inkDim) }
      } description: {
        Text("The copy on this iPhone couldn’t be read.").foregroundStyle(RoadmapPalette.inkDim)
      } actions: {
        Button("Try Again") { roadmap.root.retry() }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).accessibilityIdentifier("roadmap-try-again")
      }
    }
  }

  // 01.5b: before the first read of the phone's copy the room is its bar alone, and a large spinner shows only once the
  // read has run half a second, so a quick read never flashes one. A spinner shown is told, and how its wait ended. A
  // read that ends as the half second does takes the view away before its wait resumes, which then tells nothing.
  struct FirstRead: View {
    let roadmap: RoadmapModel
    @State private var waited = false

    var body: some View {
      ZStack {
        if waited { ProgressView().controlSize(.large).tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-first-read") }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
        .task {
          guard (try? await Task.sleep(for: .milliseconds(500))) != nil, !Task.isCancelled else { return }
          waited = true
          roadmap.firstReadWaits()
        }
        .onDisappear { if waited { roadmap.firstReadEnded() } }
    }
  }
}

// One screen pushed on the room's stack, in the room it was pushed in, the root's or a roadmap's gone into, and for a
// roadmap gone into, that roadmap's own room. The screen keeps the room it last found, so one that leaves with its room,
// as Back lets a roadmap gone into go, shows that room's last read while it slides away.
struct RoadmapScreen: View {
  // The room the screen last found. A generic class here crashes the Release optimizer of Swift 6.2, the compiler CI
  // builds with, as the step page's `LastRead` says.
  final class LastRoom {
    private(set) var room: RoadmapModel?

    func read(_ now: RoadmapModel?) -> RoadmapModel? {
      if let now { room = now }
      return room
    }
  }

  let root: RoadmapModel
  let stacked: RoadmapModel.Stacked
  let app: AppModel
  @State private var last = LastRoom()

  var body: some View {
    let found = root.room(at: stacked.depth).flatMap { (room: RoadmapModel) -> RoadmapModel? in stacked.visit.roadmap == nil ? room : room.inside }
    if let roadmap = last.read(found) { screen(in: roadmap) }
  }

  @ViewBuilder func screen(in roadmap: RoadmapModel) -> some View {
    switch stacked.visit {
    case .roadmaps: RoadmapsList(roadmap: roadmap)
    case .folder(let folder): FolderPage(roadmap: roadmap, id: folder)
    case .group(let group): GroupList(roadmap: roadmap, group: group)
    case .step(let step, _): RoadmapStepPage(roadmap: roadmap, step: step)
    case .history(let step): StepHistory(roadmap: roadmap, step: step)
    case .attach(let step): AttachRoadmap(roadmap: roadmap, step: step)
    case .roadmap: RoadmapInside(roadmap: roadmap, app: app)
    case .coach(let about, let page):
      if let coach = roadmap.coach {
        RoadmapCoachPage(coach: coach, roadmap: roadmap, chat: coach.chat(about: about))
          .modifier(GrowsFromFoot(foot: ChatFoot(depth: stacked.depth, step: page)))
      }
    case .coachHistory: if let coach = roadmap.coach { CoachHistoryView(coach: coach, roadmap: roadmap) }
    case .coachRead(let message): if let coach = roadmap.coach { WhatCoachRead(coach: coach, roadmap: roadmap, message: message) }
    }
  }
}

// The open roadmap in the view the room shows of it (Roadmap · iOS F.1, F.2, F.35, F.37), in the root's room, in a roadmap
// gone into and on a reader's cover alike: its Board, which asks for the first step of a roadmap with none under either
// choice (04.7), or its Graph; its name in the bar over its menu; the bar's one button, whose symbol is the other view; and
// the foot.
struct RoadmapViews: View {
  let roadmap: RoadmapModel
  let open: RoadmapModel.OpenRoadmap
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let graph = roadmap.view(of: open) == .graph
    Group {
      if graph { RoadmapGraphCanvas(roadmap: roadmap, progress: open.board.overall.progress) }
      else { RoadmapBoard(roadmap: roadmap, open: open) }
    }.modifier(RoomFoot(roadmap: roadmap, open: open, graph: graph))
      .modifier(RoadmapTitle(roadmap: roadmap, open: open))
      .toolbar {
        if roadmap.selection == nil {
          ToolbarItem(placement: .topBarTrailing) {
            let title = graph ? String(localized: "Show Board") : String(localized: "Show Graph")
            let symbol = graph ? "list.bullet" : "point.3.connected.trianglepath.dotted"
            Button { roadmap.show(graph ? .board : .graph) } label: {
              Label(title, systemImage: symbol).contentTransition(RoomMotion.symbol(reduceMotion: reduceMotion))
            }.disabled(open.board.overall.total == 0).heldAtBarSize(Label(title, systemImage: symbol)).accessibilityIdentifier("roadmap-view")
          }
        }
      }.roomBar(.roadmap)
  }
}

// The sheets the room on top of the stack raises over its screens, the root's or the deepest roadmap's gone into: Paste
// Steps, New Step, a step's Details and Roadmap Details. They stand on the stack, not on a screen, so a screen pushed over a roadmap gone
// into raises them too. What the stack's one band says is announced once, and an act the room shows where it stands is felt
// once, whichever screen stands over it.
struct RoomSheets: ViewModifier {
  let roadmap: RoadmapModel
  let app: AppModel

  func body(content: Content) -> some View {
    content
      .sheet(item: Binding(get: { roadmap.pasting }, set: { if $0 == nil { roadmap.pasting?.cancel() } })) { PasteStepsSheet(pasted: $0) }
      .sheet(item: Binding(get: { roadmap.creating }, set: { if $0 == nil { roadmap.creating?.cancel() } })) {
        NewStep(roadmap: roadmap, editor: $0).environment(app)
      }
      .sheet(item: Binding(get: { roadmap.stepDetails }, set: { if $0 == nil { roadmap.closeStepDetails() } })) {
        StepDetails(roadmap: roadmap, editor: $0).environment(app)
      }
      .sheet(item: Binding(get: { roadmap.details }, set: { if $0 == nil { roadmap.details?.close() } }), onDismiss: { roadmap.detailsClosed() }) {
        RoadmapDetails(details: $0, signedIn: app.account != nil)
      }
      .sensoryFeedback(trigger: roadmap.root.felt) { _, felt in
        switch felt?.touch {
        case .success: .success
        case .impact: .impact
        case nil: nil
        }
      }
      .onChange(of: roadmap.root.said) { _, said in
        guard let said else { return }
        // It is heard whole, over what VoiceOver reads of the row it stands on.
        var words = AttributedString(said.words)
        words.accessibilitySpeechAnnouncementPriority = .high
        AccessibilityNotification.Announcement(words).post()
      }
      // A landing line is announced as its band is drawn (`RoadmapModel.drew`), which may be later than it stands.
      .onChange(of: roadmap.band) { _, band in
        guard let band else { return }
        if case .landed = band { return }
        UIAccessibility.post(notification: .announcement, argument: band.words)
      }
  }
}

// The bar's title over the Board and the Graph (Roadmap · iOS F.18, F.31, F.35, F.37, 10.1, 10.5a): the roadmap's name
// over its progress, with its menu. While several steps are selected the title counts them, with no progress and no menu.
// The title stands on a view of its own behind the screen, which changes with it, so the screen under the title is not
// made anew as a selection starts and ends.
struct RoadmapTitle: ViewModifier {
  let roadmap: RoadmapModel
  let open: RoadmapModel.OpenRoadmap
  // The cover the title stands on, for a reader; none in the person's own room.
  @Environment(RoadmapCover.self) private var cover: RoadmapCover?

  func body(content: Content) -> some View {
    content.background {
      if let selection = roadmap.selection { SelectedTitle(selection: selection) }
      else { Color.clear.roomTitle(open.listed.name, subtitle: roadmap.subtitle(of: open)).toolbarTitleMenu { menu } }
    }
  }

  // The person's own room lists the two roadmaps opened last before this one, by name, and All Roadmaps…; the changes set
  // aside take the second one's row while there are any. Then the Board's two verbs, and what the roadmap is given out and
  // changed by. A reader finds a step and shares the address.
  @ViewBuilder var menu: some View {
    if roadmap.owns && roadmap.root === roadmap {
      let setAside = roadmap.landed.setAside
      ForEach(roadmap.roadmaps.filter { $0.id != open.listed.id }.prefix(setAside.groups.isEmpty ? 2 : 1), id: \.id) { listed in
        Button(listed.name) { roadmap.open(listed.id, from: .menu) }
      }
      if !setAside.groups.isEmpty {
        Button(String(localized: "\(setAside.changes.count) Set Aside", locale: .app, comment: "The title menu while changes are set aside: how many"),
               systemImage: "tray.full") { roadmap.openSetAside() }.tint(RoadmapPalette.ink)
      }
      Button("All Roadmaps…") { roadmap.path = [.roadmaps] }
      Divider()
    }
    Group {
      Button("Find a Step", systemImage: "magnifyingglass") { roadmap.find() }
      if roadmap.owns {
        Button("Select Steps", systemImage: "checkmark.circle") { roadmap.startSelecting(nil, from: .title) }
      }
    }.tint(RoadmapPalette.ink).disabled(open.board.overall.total == 0)
    Divider()
    if let cover, cover.shared != nil {
      Button("Share", systemImage: "square.and.arrow.up") { cover.share() }.tint(RoadmapPalette.ink)
    }
    if roadmap.shares {
      Button("Share", systemImage: "square.and.arrow.up") { roadmap.openShare() }.tint(RoadmapPalette.ink)
    }
    if roadmap.owns {
      Button("Roadmap Details", systemImage: "info.circle") { roadmap.openDetails() }.tint(RoadmapPalette.ink)
    }
  }

  // The title while several steps are selected, which reads the steps chosen on its own, so a tap on a row redraws it
  // alone.
  struct SelectedTitle: View {
    let selection: BoardSelection

    var body: some View {
      Color.clear.navigationTitle(String(localized: "\(selection.steps.count) Selected", locale: .app,
                                         comment: "The bar while several steps are selected: how many"))
    }
  }
}

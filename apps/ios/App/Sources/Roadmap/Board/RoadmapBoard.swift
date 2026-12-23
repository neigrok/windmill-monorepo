import SwiftUI
import UIKit
import RoadmapDomain

// A roadmap's Board (Roadmap · iOS F.1, F.5, F.6, F.21 to F.25, 01.1, 01.12): one list of the domain's groups, as the
// Board's reading keeps them. Up next stands first and whole, on the one card; Locked is quiet under it, its five nearest
// steps and Show All for the rest; and Done is one line that opens its list. Find lists every group with a match whole,
// under how many match, and before anything is looked for the kinds in use to narrow by; its field stands at the foot.
// With no step yet, or with every step done, the Board says so. A step an act made is brought into view once the list
// holds it, and again as it moves to another section: an Apply's step can be read before the links that lock it (11.12).
// A proposal's goes to the top, over the conversation sheet standing at the Board's foot; while Coach's sheet stands the
// list keeps room under its last row for the half the sheet covers, so a row behind it can be brought above it. While
// several steps are selected the list is in the system's edit mode, its circles in the accent, and holds every step. On a
// reader's cover the same list offers no act.
struct RoadmapBoard: View {
  // A step just added that the list brings into view, with the section it stands in, which the scroll follows.
  struct Made: Equatable {
    let brought: BoardReading.Brought
    let section: BoardRead.Column.Name?
  }

  let roadmap: RoadmapModel
  let open: RoadmapModel.OpenRoadmap
  // The height the Board stands in, half of which Coach's sheet covers at medium.
  @State private var height: CGFloat = 0

  var body: some View {
    if open.board.overall.total == 0 && !roadmap.owns {
      ContentUnavailableView {
        Label { Text("No steps yet").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "map").foregroundStyle(RoadmapPalette.inkDim) }
      }
    } else if open.board.overall.total == 0 {
      ContentUnavailableView {
        Label { Text("Your first step").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "map").foregroundStyle(RoadmapPalette.inkDim) }
      } description: {
        Text("Give your roadmap a place to start.").foregroundStyle(RoadmapPalette.inkDim)
      } actions: {
        Button("New Step") { roadmap.newStep(from: .empty) }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).accessibilityIdentifier("roadmap-first-step")
      }
    } else {
      // Where Find's kinds stand over the Board, VoiceOver finds them alone.
      let listsKinds = roadmap.reading.listsKinds(of: open.legend)
      board(roadmap.reading.shown(in: open)).accessibilityHidden(listsKinds)
        .overlay { if listsKinds { FindKinds(reading: roadmap.reading, legend: open.legend) } }
        // Why Delete N Steps cannot delete. The popover of a bar's button grows out of its glass and covers it, so the words
        // stand on the Board, over the middle of the button.
        .overlay(alignment: .bottomTrailing) {
          Color.clear.frame(width: 1, height: 1).modifier(RefusedHere(roadmap: roadmap, control: .deletedSteps)).padding(.trailing, 90)
        }
        .modifier(FindField(reading: roadmap.reading, legend: open.legend))
    }
  }

  @ViewBuilder func board(_ shown: BoardReading.Shown) -> some View {
    if shown.groups.isEmpty && shown.finding { nothingMatches }
    else { list(shown) }
  }

  func list(_ shown: BoardReading.Shown) -> some View {
    let made = roadmap.reading.brought.map { (brought: BoardReading.Brought) -> Made in
      Made(brought: brought, section: shown.groups.first { $0.rows.contains { $0.id == brought.step } }?.id)
    }
    let selection = roadmap.selection
    let chosen = selection.map { (selection: BoardSelection) -> Binding<Set<String>> in
      Binding(get: { selection.steps }, set: { selection.steps = $0 })
    }
    // While several are selected, a step the Board stops showing is chosen no longer.
    let kept = selection == nil ? Set<String>() : Set(shown.groups.flatMap { (group: RoadmapModel.Group) -> [String] in group.rows.map(\.id) })
    let whole = shown.finding || selection != nil
    return ScrollViewReader { list in
      List(selection: chosen) {
        if shown.everyStepDone && roadmap.owns { Section {} header: { everyStepDone(shown.open.board.overall.total) } }
        ForEach(shown.groups) { group in section(group, of: shown, whole: whole) }
      }.listStyle(.insetGrouped).scrollContentBackground(.hidden)
        .contentMargins(.bottom, roadmap.root.coach.map { $0.sheet || $0.reviewing != nil } == true ? height / 2 : 0, for: .scrollContent)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        .environment(\.editMode, .constant(selection == nil ? .inactive : .active)).tint(RoadmapPalette.accent)
        .roomMotion(shown.groups.map { (group: RoadmapModel.Group) -> [String] in group.rows.map(\.id) })
        .onChange(of: kept) { _, shown in selection?.keep(shown) }
        .onAppear { roadmap.boardFrames.appeared(steps: open.board.overall.total) }
        .onScrollPhaseChange { _, phase in roadmap.boardFrames.scroll(moving: phase.isScrolling, steps: open.board.overall.total) }
        .onChange(of: made, initial: true) { _, made in
          guard let made else { return }
          withAnimation { list.scrollTo(made.brought.step, anchor: made.brought.place == .top ? .top : .center) }
        }
    }
  }

  // A group at rest, or `whole`: every step of it, as Find and selecting list it.
  @ViewBuilder func section(_ group: RoadmapModel.Group, of shown: BoardReading.Shown, whole: Bool) -> some View {
    switch group.id {
    case .upNext:
      Section { rows(group.rows, of: shown) } header: { GroupHeader(group: group.id, count: group.count) }
    case .locked:
      Section {
        rows(whole ? group.rows : roadmap.reading.nearest(of: group), of: shown)
        if !whole && group.rows.count > BoardReading.nearest {
          more(.locked) { Text("Show All").padding(.leading, 36) }.accessibilityIdentifier("roadmap-show-all")
        }
      } header: {
        GroupHeader(group: group.id, count: group.count)
      }
    case .done where whole || shown.everyStepDone:
      Section { rows(group.rows, of: shown) } header: { GroupHeader(group: group.id, count: group.count) }
    case .done:
      Section { more(.done) { Text(group.id.title) }.accessibilityIdentifier("roadmap-done") }
    }
  }

  func rows(_ rows: [RoadmapModel.Row], of shown: BoardReading.Shown) -> some View {
    ForEach(rows) { row in BoardRow(roadmap: roadmap, open: shown.open, row: row) }
  }

  // A line that opens a group's own list.
  func more(_ group: BoardRead.Column.Name, @ViewBuilder _ words: () -> some View) -> some View {
    NavigationLink(value: roadmap.stacked(.group(group))) {
      words().font(.subheadline.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim)
    }.listRowBackground(Color.clear).listRowSeparator(.hidden)
  }

  // 01.12: what heads the list once nothing is Up next or Locked, with Share where the title menu offers it.
  func everyStepDone(_ steps: Int) -> some View {
    VStack(spacing: 0) {
      Image(systemName: "checkmark.circle.fill").font(.largeTitle).imageScale(.large).foregroundStyle(RoadmapPalette.act)
        .accessibilityHidden(true)
      Text("All \(steps) steps done").font(.title2.bold()).foregroundStyle(RoadmapPalette.ink).padding(.top, 12)
      Text("Add a step whenever you’re ready.").font(.subheadline).foregroundStyle(RoadmapPalette.inkDim).padding(.top, RoomSpace.small)
      if roadmap.shares {
        Button("Share") { roadmap.openShare() }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).fontWeight(.semibold).padding(.top, RoomSpace.inset)
          .accessibilityIdentifier("roadmap-share")
      }
    }.frame(maxWidth: .infinity).multilineTextAlignment(.center).textCase(nil)
  }

  // 02.6: Find's words match no step, which offers a new step of that name. The subtitle still counts the whole roadmap.
  var nothingMatches: some View {
    let words = roadmap.reading.needle
    return ContentUnavailableView {
      Label {
        Text(words.isEmpty ? String(localized: "No steps match") : String(localized: "No steps match “\(words)”", comment: "Find matched no step: the words looked for"))
          .foregroundStyle(RoadmapPalette.ink)
      } icon: {
        Image(systemName: "magnifyingglass").foregroundStyle(RoadmapPalette.inkDim)
      }
    } actions: {
      if roadmap.owns && !words.isEmpty {
        Button(String(localized: "New Step “\(words)”", comment: "Find matched no step: a new step named as the words looked for")) {
          roadmap.newStep(from: .find, named: words)
        }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true)).modifier(RefusedHere(roadmap: roadmap, control: .foundStep)).accessibilityIdentifier("roadmap-find-new-step")
      }
    }
  }
}

// A group's header: Up next is the Board's own title, and the quiet groups wear a small one, each beside how many steps it
// counts.
struct GroupHeader: View {
  let group: BoardRead.Column.Name
  let count: Int

  var body: some View {
    let leads = group == .upNext
    HStack(alignment: .firstTextBaseline, spacing: RoomSpace.related) {
      Text(group.title).font(leads ? .title2.bold() : .subheadline.weight(.semibold)).foregroundStyle(leads ? RoadmapPalette.ink : RoadmapPalette.inkDim)
      Text(count, format: .number.locale(.app)).font(leads ? .title2 : .subheadline).foregroundStyle(RoadmapPalette.inkDim)
    }.textCase(nil).accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
      .accessibilityIdentifier("roadmap-group-" + group.rawValue)
  }
}

// Every step of a group the Board keeps short (Roadmap · iOS F.7, F.23), pushed over it: Done, the last completed first,
// whose rows slide and press for Reset; or Locked, the nearest to Up next first. Its bar names the group over the roadmap,
// and it has no foot.
struct GroupList: View {
  let roadmap: RoadmapModel
  let group: BoardRead.Column.Name

  var body: some View {
    List {
      if let shown = roadmap.shown.map({ (open: RoadmapModel.OpenRoadmap) -> BoardReading.Shown in roadmap.reading.shown(in: open) }) {
        ForEach(shown.groups.first { $0.id == group }?.rows ?? []) { row in
          BoardRow(roadmap: roadmap, open: shown.open, row: row, list: .group(group))
        }
      }
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden).contentMargins(.top, RoomSpace.related, for: .scrollContent)
      .onScrollPhaseChange { _, phase in
        roadmap.boardFrames.scroll(moving: phase.isScrolling, steps: roadmap.shown?.board.overall.total ?? 0)
      }
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      .roomTitle(group.title, subtitle: roadmap.shown?.listed.name).navigationBarTitleDisplayMode(.inline)
      .roomBar(.roadmap)
  }
}

// Find (Roadmap · iOS F.21, F.22): while Find is up the Board takes the system's search, whose field stands at the foot
// above the keyboard and keeps the bar, each kind it narrows by a token in it. Its close ends Find, and the search key
// tells the search. The search stands on a view of its own behind the Board, so the list is not made anew, nor scrolled
// back to its top, as Find opens and closes.
struct FindField: ViewModifier {
  @Bindable var reading: BoardReading
  let legend: RoadmapLegend

  func body(content: Content) -> some View {
    let kinds = Binding(get: { reading.kinds.compactMap { hue in legend.inUse.first { $0.hue == hue } } }, set: { reading.kinds = $0.map(\.hue) })
    content.background {
      if reading.finds {
        Color.clear.searchable(text: $reading.finding, tokens: kinds, isPresented: $reading.finds, prompt: Text("Find a step")) { kind in
          Label { Text(kind.name) } icon: { Image.kindDisc(kind.hue) }
        }
          .searchPresentationToolbarBehavior(.avoidHidingContent)
          .onSubmit(of: .search) { reading.searched() }
      }
    }
  }
}

// F.21: the kinds in use, over the Board while Find looks for nothing yet (`BoardReading.listsKinds`). A kind picked joins
// the field as a token.
struct FindKinds: View {
  let reading: BoardReading
  let legend: RoadmapLegend
  @ScaledMetric(relativeTo: .body) private var disc = 22.0

  var body: some View {
    List(legend.inUse) { kind in
      Button { reading.find(kind: kind.hue) } label: {
        HStack(spacing: 12) {
          Circle().fill(RoadmapPalette.kind(kind.hue)).frame(width: disc, height: disc).accessibilityHidden(true)
          Text(kind.name).foregroundStyle(RoadmapPalette.ink).frame(maxWidth: .infinity, alignment: .leading)
        }.contentShape(Rectangle())
      }.buttonStyle(.plain).listRowBackground(RoadmapPalette.card).accessibilityIdentifier("roadmap-find-kind")
    }.listStyle(.insetGrouped).scrollContentBackground(.hidden).contentMargins(.top, RoomSpace.related, for: .scrollContent)
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
  }
}

// The bar and the bottom toolbar while several steps are selected (Roadmap · iOS F.29, F.31, F.32): Select All, or Deselect
// All once every step shown is chosen; the checkmark that ends it; Recolor with the six kinds, under how many steps and
// which kinds it would change; and Delete N Steps, which asks on itself, or says there why it cannot while the choice holds
// every starting step. The title counts the steps chosen (`RoadmapTitle`). Each item reads the choice in its own view, so a
// tap on a row redraws the items and nothing of the room around them.
struct BoardSelectionBar: ToolbarContent {
  let roadmap: RoadmapModel
  let selection: BoardSelection
  let open: RoadmapModel.OpenRoadmap

  var body: some ToolbarContent {
    ToolbarItem(placement: .topBarLeading) { SelectAll(selection: selection) }
    ToolbarItem(placement: .topBarTrailing) {
      Button("Done", systemImage: "checkmark") { roadmap.endSelecting(via: .done) }.labelStyle(.iconOnly).modifier(SelectionDone())
        .accessibilityIdentifier("roadmap-select-done")
    }
    ToolbarItemGroup(placement: .bottomBar) {
      SelectionActions(roadmap: roadmap, selection: selection, choices: open.legend.choices)
    }
  }

  struct SelectAll: View {
    let selection: BoardSelection

    var body: some View {
      Button(selection.holdsEveryKept ? String(localized: "Deselect All") : String(localized: "Select All")) { selection.selectAll() }
        .accessibilityIdentifier("roadmap-select-all")
    }
  }

  struct SelectionActions: View {
    let roadmap: RoadmapModel
    let selection: BoardSelection
    let choices: [RoadmapLegend.Choice]

    var body: some View {
      // A bar's item shows its symbol alone; these name their act beside it, as the board words them.
      Menu {
        Section(Self.changes(steps: selection.steps.count, kinds: selection.kinds)) {
          ForEach(choices) { choice in
            Button { selection.recolor(choice.hue) } label: { Label { Text(choice.name) } icon: { Image.kindDisc(choice.hue) } }
          }
        }
      } label: {
        HStack(spacing: 6) {
          Image(systemName: "paintpalette")
          Text("Recolor")
        }
      }.menuOrder(.fixed).disabled(selection.steps.isEmpty).accessibilityIdentifier("roadmap-recolor")
      Spacer()
      Button { selection.askDelete() } label: {
        HStack(spacing: 6) {
          Image(systemName: "trash")
          Text(DeleteStepsQuestion.delete(selection.steps.count))
        }
      }.disabled(selection.steps.isEmpty)
        .modifier(DeleteStepsQuestion(roadmap: roadmap)).accessibilityIdentifier("roadmap-delete-steps")
    }

    // What Recolor would change: how many steps, and the one kind they wear or how many kinds.
    static func changes(steps: Int, kinds: [String]) -> String {
      let count = String(localized: "\(steps) steps", locale: .app, comment: "How many steps: beside Opens on a step's page, and Activity's row of the steps added within one minute")
      if kinds.count == 1 { return "\(count) · \(kinds[0])" }
      let worn = String(localized: "\(kinds.count) kinds", locale: .app, comment: "Recolor's menu, after how many steps are chosen: how many kinds they wear")
      return "\(count) · \(worn)"
    }
  }
}

// The checkmark that ends selecting: the system's prominent glass, tinted, as an active edit button draws it on iOS 26.
struct SelectionDone: ViewModifier {
  @ViewBuilder func body(content: Content) -> some View {
    if #available(iOS 26.0, *) { content.buttonStyle(.glassProminent).tint(RoadmapPalette.accent) }
    else { content.fontWeight(.semibold) }
  }
}

extension Image {
  // A kind's disc where a menu lists it: a menu draws a template symbol in its own ink, so the colour is the image's own.
  static func kindDisc(_ hue: String) -> Image {
    Image(uiImage: (UIImage(systemName: "circle.fill") ?? UIImage()).withTintColor(UIColor(RoadmapPalette.kind(hue)), renderingMode: .alwaysOriginal))
  }
}

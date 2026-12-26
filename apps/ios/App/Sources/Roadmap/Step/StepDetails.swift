import SwiftUI
import UIKit
import DomainKit
import RoadmapDomain

// A step's Details (Roadmap · iOS S.12): its name and where it sits, on plain rows, over the step's page or the Board. A
// pick is written at once, since another pick reverses it; the name waits for the check over the keyboard, or for the bar's,
// which closes.
struct StepDetails: View {
  let roadmap: RoadmapModel
  let editor: StepEditor
  @State private var height = StepSheetHeight(rows: 264)
  @State private var path: [StepPlace] = []
  @FocusState private var focused: Bool
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let name = editor.draft.base.fields.label
    let isRenamed = editor.name != name
    NavigationStack(path: $path) {
      List {
        Group {
          LabeledContent {
            HeldField(prompt: "Name this step", text: Bindable(editor).name) { focused = false }
              .multilineTextAlignment(typeSize.isAccessibilitySize ? .leading : .trailing).foregroundStyle(RoadmapPalette.inkDim)
              .focused($focused).accessibilityIdentifier("roadmap-step-details-name")
          } label: {
            Text("Name").foregroundStyle(RoadmapPalette.ink)
          }
          StepPlaces(roadmap: roadmap, editor: editor)
        }.modifier(PlainRow())
      }.modifier(StepSheetList(height: $height))
        .navigationTitle("Details").navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            SheetCheck {
              Keyboard.resign()
              if TextSpec.isBlank(editor.name) { editor.name = name }
              guard !isRenamed || editor.take(.name) else { return }
              roadmap.closeStepDetails()
            }
          }
        }.roomBar(.roadmap)
        .reachBand {
          if focused || isRenamed {
            EditBar(editor: editor, saves: !TextSpec.isBlank(editor.name)) {
              Keyboard.resign()
              editor.name = name
            } save: {
              Keyboard.resign()
              editor.take(.name)
            }
          } else {
            UnsavedLine(editor: editor)
          }
        }
        .navigationDestination(for: StepPlace.self) { place in StepPlaceList(roadmap: roadmap, editor: editor, place: place) }
    }.modifier(StepSheet(roadmap: roadmap, height: height, isTyping: focused, showsList: !path.isEmpty))
  }
}

// What a step's place is set by, each with a list of its own but the kind, whose row is a menu.
enum StepPlace: Hashable {
  case requires, opens, roadmap, links
}

// The five rows that say where a step sits, the same in Details and under New Step's line (S.12, S.14).
struct StepPlaces: View {
  let roadmap: RoadmapModel
  let editor: StepEditor
  @ScaledMetric(relativeTo: .body) private var disc = 18.0

  var body: some View {
    kind
    row(.requires, "Requires", value: listed(.requires)).disabled(!editor.offersSteps).accessibilityIdentifier("roadmap-place-requires")
    row(.opens, "Opens", value: listed(.opens)).disabled(!editor.offersSteps).accessibilityIdentifier("roadmap-place-opens")
    opened.accessibilityIdentifier("roadmap-place-roadmap")
    row(.links, "Links", value: links == 0 ? Self.none : links.formatted(.number.locale(.app))).accessibilityIdentifier("roadmap-place-links")
  }

  static var none: String {
    String(localized: "None", comment: "Nothing chosen: no step in a step's Requires or Opens, no roadmap in its Roadmap row or the attach list, and no link in its Links row")
  }

  func row(_ place: StepPlace, _ title: LocalizedStringResource, value: String) -> some View {
    NavigationLink(value: place) {
      LabeledContent {
        Text(value).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1)
      } label: {
        Text(title).foregroundStyle(RoadmapPalette.ink)
      }
    }
  }

  // The six kinds in a menu of the row's own, the chosen one checked, and Edit Kinds… last.
  var kind: some View {
    LabeledContent {
      Menu {
        Picker("Kind", selection: Binding(get: { editor.fields.color }, set: { editor.take(.kind($0)) })) {
          ForEach(editor.kinds) { kind in
            // A menu draws a template symbol in its own ink, so the kind's colour is the image's own.
            Label { Text(kind.name) } icon: {
              Image(uiImage: (UIImage(systemName: "circle.fill") ?? UIImage()).withTintColor(UIColor(RoadmapPalette.kind(kind.hue)), renderingMode: .alwaysOriginal))
            }.tag(kind.hue)
          }
        }.pickerStyle(.inline)
        Divider()
        Button("Edit Kinds…") { roadmap.editKinds() }.accessibilityIdentifier("roadmap-edit-kinds")
      } label: {
        HStack(spacing: RoomSpace.related) {
          Circle().fill(RoadmapPalette.kind(editor.fields.color)).frame(width: disc, height: disc)
          Text(editor.kinds.first { $0.hue == editor.fields.color }?.name ?? "").foregroundStyle(RoadmapPalette.inkDim)
          Image(systemName: "chevron.up.chevron.down").font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkFaint)
        }.frame(minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())
      }.accessibilityLabel(Text("Kind")).accessibilityValue(editor.kinds.first { $0.hue == editor.fields.color }?.name ?? "")
        .accessibilityIdentifier("roadmap-place-kind")
    } label: {
      Text("Kind").foregroundStyle(RoadmapPalette.ink)
    }
  }

  func listed(_ side: StepDraftFields.Side) -> String {
    let names = editor.names(side)
    return names.isEmpty ? Self.none : names.formatted(.list(type: .and, width: .narrow).locale(.app))
  }

  // Shared and private together (S.12).
  var links: Int { editor.fields.links.count + editor.workspace.links.count }

  // The roadmap the step opens. A step that owns a subtree names it, and the row leads nowhere, as nothing changes a
  // subtree.
  @ViewBuilder var opened: some View {
    if let opening = editor.opening, opening.owned {
      LabeledContent {
        Text(opening.name).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1)
      } label: {
        Text("Roadmap").foregroundStyle(RoadmapPalette.ink)
      }
    } else {
      row(.roadmap, "Roadmap", value: editor.draft.held.roadmap.map { roadmap.name(of: $0) ?? RoadmapModel.Opened.notFound } ?? Self.none)
    }
  }
}

// The list one of the rows pushes.
struct StepPlaceList: View {
  let roadmap: RoadmapModel
  let editor: StepEditor
  let place: StepPlace

  var body: some View {
    Group {
      switch place {
      case .requires: StepChoices(editor: editor, side: .requires)
      case .opens: StepChoices(editor: editor, side: .opens)
      case .roadmap: AttachRoadmap(roadmap: roadmap, step: editor.step.description, editor: editor)
      case .links: StepLinks(roadmap: roadmap, editor: editor)
      }
    }.background { RoadmapPalette.canvas.ignoresSafeArea() }
  }
}

// Requires and Opens (S.15): a tap takes or drops the check in place. The steps chosen as the list opened come first, then
// Up next, Locked and Done, each symbol saying where its step stands. The steps that would close a loop are one line that
// unfolds at the end. Search stands at the foot once the steps pass one screen.
struct StepChoices: View {
  let editor: StepEditor
  let side: StepDraftFields.Side
  @State private var first: [String]
  @State private var query = ""
  @State private var isLong = false
  @State private var showsBlocked = false

  init(editor: StepEditor, side: StepDraftFields.Side) {
    self.editor = editor
    self.side = side
    _first = State(initialValue: editor.fields.chosen(side))
  }

  var body: some View {
    let choices = editor.choices(of: side, first: first, finding: query)
    let list = List {
      Group {
        ForEach(choices.offered) { row in
          let isChosen = editor.fields.chosen(side).contains { $0.utf8.elementsEqual(row.id.utf8) }
          Button { editor.toggle(row, in: side) } label: {
            HStack(spacing: 12) {
              ChoiceName(row: row)
              if isChosen { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(RoadmapPalette.accent).accessibilityHidden(true) }
            }.contentShape(Rectangle())
          }.buttonStyle(.plain).accessibilityAddTraits(isChosen ? .isSelected : []).accessibilityIdentifier("roadmap-choice")
        }
        if !choices.blocked.isEmpty {
          DisclosureGroup(isExpanded: $showsBlocked) {} label: {
            Text(blocked(choices.blocked.count)).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim).padding(.leading, StepLine.wordsInset)
          }.tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-choices-blocked")
          if showsBlocked { ForEach(choices.blocked) { ChoiceName(row: $0) } }
        }
      }.modifier(PlainRow())
    }.listStyle(.plain).environment(\.defaultMinListRowHeight, RoomSpace.minimumTarget).scrollContentBackground(.hidden)
      .overlay { if !query.isEmpty && choices.offered.isEmpty && choices.blocked.isEmpty { ContentUnavailableView.search(text: query) } }
      .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height > $0.visibleRect.height } action: { _, passes in if passes { isLong = true } }
    Group {
      if isLong { list.searchable(text: $query, prompt: "Find a step") } else { list }
    }.reachBand { UnsavedLine(editor: editor) }.navigationTitle(side == .requires ? Text("Requires") : Text("Opens")).navigationBarTitleDisplayMode(.inline).roomBar(.roadmap)
  }

  // Why the last steps cannot be chosen.
  func blocked(_ steps: Int) -> String {
    switch side {
    case .requires:
      String(localized: "\(steps) come after this", locale: .app, comment: "Requires, a step's list of prerequisites: how many steps cannot be required, as they come after the step")
    case .opens:
      String(localized: "\(steps) come before this", locale: .app, comment: "Opens, a step's list of what it leads to: how many steps cannot be opened, as they come before the step")
    }
  }
}

// A step in Requires or Opens: where it stands, and its name, quieter once it is done.
struct ChoiceName: View {
  let row: RoadmapModel.Row

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 12) {
      Image(systemName: row.card.column.symbol).foregroundStyle(RoadmapPalette.kind(row.step.color)).modifier(SymbolColumn())
        .accessibilityLabel(row.card.column.title)
      Text(row.name).foregroundStyle(row.card.column == .done ? RoadmapPalette.inkDim : RoadmapPalette.ink).frame(maxWidth: .infinity, alignment: .leading)
    }.accessibilityElement(children: .combine)
  }
}

// Links, the ones the step shares, each opening its address, renamed where it stands or deleted, and a place for a new one
// at the end; under them the ones that are the person's alone. A line being written on the step's card stays there, and this
// list takes none beside it.
struct StepLinks: View {
  let roadmap: RoadmapModel
  let editor: StepEditor
  @State private var starts: StepField?
  @FocusState private var focused: StepField?

  var body: some View {
    let takesLine = editor.draft.line.map { $0.kind == .shared } ?? true
    List {
      Group {
        ForEach(Array(editor.fields.links.enumerated()), id: \.offset) { link in
          if editor.renames(linkAt: link.offset) {
            LineField(editor: editor, kind: .shared, focused: $focused, starts: $starts)
          } else {
            shared(link.element)
          }
        }
        if takesLine, editor.draft.line?.renames == nil, editor.takesLink { LineField(editor: editor, kind: .shared, focused: $focused, starts: $starts) }
        if !editor.workspace.links.isEmpty {
          StepSectionHeader(title: "Only you").frame(maxHeight: .infinity, alignment: .bottom)
          ForEach(editor.workspace.links) { link in
            StepLinkRow(title: link.title, opens: link.address.url).modifier(LineActs { roadmap.remove(link) })
          }
        }
      }.modifier(PlainRow())
    }.listStyle(.plain).environment(\.defaultMinListRowHeight, RoomSpace.minimumTarget).scrollContentBackground(.hidden)
      .navigationTitle("Links").navigationBarTitleDisplayMode(.inline).roomBar(.roadmap)
      .reachBand {
        if takesLine, focused == .line || editor.writesLine {
          EditBar(editor: editor, saves: !editor.writesLine || editor.draft.line?.isReady == true) {
            Keyboard.resign()
            editor.dropLine()
          } save: {
            Keyboard.resign()
            editor.take(.line)
          }
        } else {
          UnsavedLine(editor: editor)
        }
      }
      .onChange(of: focused) { left, now in
        if left == .line, !editor.writesLine { editor.dropLine() }
        if now != nil { starts = nil }
      }
      .onDisappear { editor.leaveLine() }
  }

  func shared(_ link: RoadmapDomain.Step.Link) -> some View {
    let address = LinkAddress(link.url)
    let title = link.label.nilIfEmpty ?? address?.host ?? link.url
    return Group {
      if let address { StepLinkRow(title: title, opens: address.url) }
      else { Text(title).foregroundStyle(RoadmapPalette.inkDim) }
    }.modifier(LineActs(rename: {
      guard !editor.writesLine else { return }
      starts = .line
      editor.rename(link.url, .shared, called: link.label)
    }) { editor.take(.dropLink(link)) }).accessibilityIdentifier("roadmap-place-link")
  }
}

// MARK: - The sheet Details and New Step stand in

// Plain rows on the sheet's own background, with no lines between them.
struct PlainRow: ViewModifier {
  func body(content: Content) -> some View {
    content.listRowBackground(Color.clear).listRowSeparator(.hidden)
      .listRowInsets(EdgeInsets(top: 0, leading: RoomSpace.panel, bottom: 0, trailing: RoomSpace.panel))
  }
}

// How tall a step's sheet stands: its bar, its rows and what is held under them, each measured where it is drawn. It opens on
// the heights they have at the default text size.
struct StepSheetHeight: Equatable {
  var bar: CGFloat = 70
  var rows: CGFloat
  var foot: CGFloat = 0

  var whole: CGFloat { bar + rows + foot }
}

// The list a step's sheet is as tall as. While the sheet comes up, and again as the keyboard does, the list is laid out once
// with no rows or under no bar, which says nothing of their heights: a sheet that asked for less by one of them, even for that
// pass, stands so from then on, with its last row under its foot.
struct StepSheetList: ViewModifier {
  @Binding var height: StepSheetHeight

  func body(content: Content) -> some View {
    content.listStyle(.plain).environment(\.defaultMinListRowHeight, RoomSpace.minimumTarget).scrollContentBackground(.hidden)
      .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height } action: { _, rows in
        if rows > 0 { height.rows = rows }
      }
      .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { bar in
        if bar > 0 { height.bar = bar }
      }
  }
}

// The sheet itself: as tall as its rows, or the whole screen, over which Kinds rises from the Kind row's menu. While one of
// its own fields has the keyboard it stands only as tall as its rows, since the system takes the tallest size it is given.
// A list pushed over Details' rows takes the whole screen, since its last rows are places a person would not look for under
// the sheet's edge, and Back gives the rows their own height again.
struct StepSheet: ViewModifier {
  let roadmap: RoadmapModel
  let height: StepSheetHeight
  let isTyping: Bool
  var showsList = false
  @State private var isWhole = false
  @Environment(\.dynamicTypeSize) private var typeSize

  func body(content: Content) -> some View {
    let rows = PresentationDetent.height(height.whole), isTyping = isTyping && KeyboardProbe.ours
    let isLarge = typeSize.isAccessibilitySize || isWhole && !isTyping
    content.tint(RoadmapPalette.accent)
      .presentationDetents(typeSize.isAccessibilitySize ? [.large] : isTyping ? [rows] : [rows, .large],
                           selection: Binding(get: { isLarge ? .large : rows }, set: { isWhole = $0 == .large }))
      .presentationDragIndicator(.visible).onChange(of: showsList) { isWhole = showsList }
      .presentationBackground(RoadmapPalette.canvas)
      .sheet(item: Binding(get: { roadmap.kinds }, set: { if $0 == nil { roadmap.closeKinds() } })) { RoadmapKinds(sheet: $0) }
  }
}

// The check that closes a sheet whose choices are written already.
struct SheetCheck: View {
  let action: () -> Void

  var body: some View {
    Group {
      if #available(iOS 26.0, *) {
        Button(role: .confirm, action: action) { Image(systemName: "checkmark").foregroundStyle(RoadmapPalette.onAccent) }
          .buttonStyle(.glassProminent).tint(RoadmapPalette.accent).accessibilityLabel(Text("Done"))
      } else {
        Button("Done", action: action).fontWeight(.semibold).tint(RoadmapPalette.accent)
      }
    }.accessibilityIdentifier("roadmap-step-details-done")
  }
}

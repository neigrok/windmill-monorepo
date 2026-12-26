import SwiftUI
import RoadmapDomain

// A step's page (Roadmap · iOS S.1 to S.11): what everyone reads of the step, its name, one line on where it stands, its
// description and the links it shares, and under it one card of the person's own (`StepCard`). The line names the step's kind
// and what finishing the step opens, or what the step waits for, and unfolds in place into the steps it requires and opens,
// each row going to its step; a Locked step keeps the ones it waits for in view. A tap on a text edits it where it stands:
// nothing is written until the check over the keyboard, and what is typed stays on this device until then, whatever takes
// the person away. The foot has Complete, or the roadmap the step opens, with Coach beside it, and Ask Coach alone where
// there is nothing to complete. What is done rarely stands in the … menu. A reader's page holds what everyone reads, over
// Fork.
struct RoadmapStepPage: View {
  typealias Read = (step: RoadmapModel.OpenStep, open: RoadmapModel.OpenRoadmap)

  // What the page last read of its step, which it goes on showing while it leaves the stack once the step is gone, and while
  // it holds words of a step deleted elsewhere. A generic class here crashes the Release optimizer of Swift 6.2, the
  // compiler CI builds with.
  final class LastRead {
    private(set) var page: Read?

    func read(_ now: Read?) -> Read? {
      if let now { page = now }
      return page
    }
  }

  // How many of the steps a Locked one waits for stand under its line before *2 more*, and how many lines a description
  // holds at rest.
  static let waitsShown = 3
  static let descriptionLines = 8

  let roadmap: RoadmapModel
  let step: String
  @State private var last = LastRead()
  @State private var nameHeight = 0.0
  @State private var nameScrolledAway = false
  @State private var unfolded = false
  @State private var waitsUnfolded = false
  @State private var fold = TextFold()
  @State private var starts: StepField?
  // The stack shows this page. Another of the same step may stand under it, whose editor is this one's, and only the page
  // shown asks what the editor asks.
  @State private var isShown = false
  @FocusState private var focused: StepField?
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    let read = roadmap.shown.flatMap { (open: RoadmapModel.OpenRoadmap) -> Read? in open.page(of: step).map { (step: $0, open: open) } }
    return last.read(read).map { content($0.step, in: $0.open) }
  }

  func content(_ page: RoadmapModel.OpenStep, in open: RoadmapModel.OpenRoadmap) -> some View {
    let row = page.row
    let editor = roadmap.editor(of: step)
    let isGone = editor?.isGone == true
    let asks = editor?.draft.asksBeforeGoing == true
    return List {
      Section {
        name(of: row, by: editor)
        if isGone {
          Text(CannotLand.Reason.stepDeleted.words).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim)
            .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier("roadmap-step-gone")
        } else {
          line(page, in: open)
          related(page)
          landed(on: row)
        }
        description(of: row, by: editor)
        links(of: row, by: editor)
        if !isGone, let opening = row.opening { OpenedRow(opening: opening, notes: opening.notes(on: row, in: open, detaches: roadmap.owns)) }
      }.listRowBackground(Color.clear).listRowSeparator(.hidden)
        .listRowInsets(EdgeInsets(top: 0, leading: RoomSpace.small, bottom: 0, trailing: RoomSpace.small))
      if let editor {
        StepCard(roadmap: roadmap, editor: editor, workspace: isGone ? StepWorkspace() : page.workspace, isShown: isShown, focused: $focused, starts: $starts)
      }
    }.listStyle(.insetGrouped).listSectionSpacing(RoomSpace.related).scrollContentBackground(.hidden).contentMargins(.top, 0, for: .scrollContent)
      // The rows bring their own 44 pt, which a heading over the steps under the line does without.
      .environment(\.defaultMinListRowHeight, 0)
      .scrollDismissesKeyboard(.interactively)
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      .roomMotion(row.card.column)
      // The name has scrolled away once the list has moved by the name's height.
      .onScrollGeometryChange(for: Bool.self) { nameHeight > 0 && $0.contentOffset.y + $0.contentInsets.top >= nameHeight } action: {
        nameScrolledAway = $1
      }
      .modifier(ScrolledTitle(title: row.name, isShown: nameScrolledAway)).navigationBarTitleDisplayMode(.inline)
      // Back asks before a description or a note goes unsaved, which holds the system's swipe while one is.
      .navigationBarBackButtonHidden(asks)
      .toolbar {
        if let editor, asks {
          ToolbarItem(placement: .topBarLeading) {
            Button("Back", systemImage: "chevron.backward") {
              Keyboard.resign()
              editor.cancel(goesBack: true)
            }.modifier(DiscardQuestion(editor: editor, goesBack: true, isShown: isShown) { dismiss() }).accessibilityIdentifier("roadmap-step-back")
          }
        }
        if roadmap.owns && !isGone {
          ToolbarItem(placement: .topBarTrailing) { StepMenu(roadmap: roadmap, offers: page.offers) }
        }
      }.roomBar(.roadmap)
      .roadmapFoot(roadmap, typing: focused != nil) {
        if let editor, KeyboardProbe.swaps && focused != nil || editor.draft.isChanged {
          EditBar(editor: editor, saves: editor.draft.isReady) {
            cancel(editor)
          } save: {
            Keyboard.resign()
            editor.confirm()
          } between: {
            if focused == .line, let line = editor.draft.line, line.kind != .shared, line.renames == nil {
              LineKinds(editor: editor) { starts = .note }
            }
          }.modifier(DiscardQuestion(editor: editor, isShown: isShown)).modifier(DeleteNoteQuestion(editor: editor, saves: true, isShown: isShown))
        } else if roadmap.owns {
          StepFoot(roadmap: roadmap, row: row)
        }
      }
      .onAppear { isShown = true }.onDisappear { isShown = false }
      .onChange(of: focused) { left, now in
        if left == nil, now != nil { editor?.began() }
        if now != nil { starts = nil }
        if left == .line, now != .line, editor?.writesLine == false { editor?.dropLine() }
      }
  }

  // The cross drops the line being written alone, and else lets the whole draft go.
  func cancel(_ editor: StepEditor) {
    let isLine = focused == .line
    Keyboard.resign()
    if isLine { editor.dropLine() } else { editor.cancel() }
  }

  @ViewBuilder func name(of row: RoadmapModel.Row, by editor: StepEditor?) -> some View {
    Group {
      if let editor {
        HeldField(prompt: "Name this step", text: Bindable(editor).name) { focused = .description }.focused($focused, equals: .name)
      } else {
        Text(row.name).frame(maxWidth: .infinity, alignment: .leading)
      }
    }.font(.largeTitle.bold()).foregroundStyle(RoadmapPalette.ink).accessibilityAddTraits(.isHeader).accessibilityIdentifier("roadmap-step-name")
      .onGeometryChange(for: Double.self) { $0.size.height } action: { nameHeight = $0 }
  }

  // Where the step stands (S.1 to S.5): the state's symbol in the kind's colour, the kind, and the step's reason. Its
  // chevron stands while it has a step to show that the page does not show already.
  @ViewBuilder func line(_ page: RoadmapModel.OpenStep, in open: RoadmapModel.OpenRoadmap) -> some View {
    let label = StepLine(row: page.row, words: Self.words(of: page, in: open))
    Group {
      if page.requires.count + page.opens.count > page.waits.count {
        DisclosureGroup(isExpanded: $unfolded.animation(.spring)) {} label: { label }.tint(RoadmapPalette.inkDim)
      } else {
        label
      }
    }.accessibilityIdentifier("roadmap-step-status")
  }

  // Under the line, the steps a Locked one waits for, the first to do first; unfolded, every step it requires and opens
  // (S.3, S.7).
  @ViewBuilder func related(_ page: RoadmapModel.OpenStep) -> some View {
    if unfolded {
      side(page.waits + page.requires.filter { $0.card.column == .done }, under: "Requires", identifier: "roadmap-step-requires")
      side(page.opens, under: "Opens", identifier: "roadmap-step-opens")
    } else {
      let waits = page.waits
      ForEach(waitsUnfolded ? waits : Array(waits.prefix(Self.waitsShown))) { RoadmapStepRow(roadmap: roadmap, row: $0) }
      if !waitsUnfolded, waits.count > Self.waitsShown {
        Button {
          withAnimation { waitsUnfolded = true }
        } label: {
          Text(String(localized: "\(waits.count - Self.waitsShown) more", locale: .app, comment: "Under a Locked step's line: how many more steps it waits for"))
            .font(.subheadline).foregroundStyle(RoadmapPalette.inkDim).padding(.leading, StepLine.wordsInset)
            .frame(minHeight: RoomSpace.minimumTarget)
        }.accessibilityIdentifier("roadmap-step-waits")
      }
    }
  }

  @ViewBuilder func side(_ rows: [RoadmapModel.Row], under title: LocalizedStringResource, identifier: String) -> some View {
    if !rows.isEmpty {
      StepSectionHeader(title: title).padding(.vertical, RoomSpace.small).accessibilityIdentifier(identifier)
      ForEach(rows) { RoadmapStepRow(roadmap: roadmap, row: $0) }
    }
  }

  // 10.3, 10.4: what the room tells once of the step, sentence after sentence, which tells it where the band has not.
  @ViewBuilder func landed(on row: RoadmapModel.Row) -> some View {
    let landed = roadmap.lines(on: row.id)
    if !landed.isEmpty {
      Text(landed.map(\.footer).joined(separator: " ")).font(.footnote).foregroundStyle(RoadmapPalette.inkDim)
        .accessibilityIdentifier("roadmap-step-landed").onAppear { roadmap.pageShows(landed) }
    }
  }

  // The description, a field where it stands; one longer than the page holds at rest is its first lines until *More* or a
  // tap opens it. A step with none has a place for one only while the keyboard is up.
  @ViewBuilder func description(of row: RoadmapModel.Row, by editor: StepEditor?) -> some View {
    let text = editor?.description ?? row.step.description
    let isBlank = text.allSatisfy(\.isWhitespace)
    let isEdited = focused == .description || starts == .description
    Group {
      if let editor, isEdited || !fold.isFolded, !isBlank || focused != nil {
        HeldField(prompt: "Description", text: Bindable(editor).description).focused($focused, equals: .description)
          .task { if starts == .description { focused = .description } }
          .modifier(TextFold.Measure(text: AttributedString(text), lines: Self.descriptionLines, fold: $fold))
      } else if !isBlank {
        FoldedText(text: AttributedString(text), lines: Self.descriptionLines, fold: $fold, edit: editor == nil ? nil : { starts = .description })
      }
    }.foregroundStyle(RoadmapPalette.ink).padding(.vertical, RoomSpace.small).frame(minHeight: RoomSpace.minimumTarget)
      .accessibilityIdentifier("roadmap-step-description")
  }

  // The links the step shares whose address the page opens, and the line of one that Details left unconfirmed: a new one
  // last, or one renamed in its place.
  @ViewBuilder func links(of row: RoadmapModel.Row, by editor: StepEditor?) -> some View {
    ForEach(Array(row.step.links.enumerated()), id: \.offset) { link in
      if let editor, editor.renames(linkAt: link.offset) {
        LineField(editor: editor, kind: .shared, focused: $focused, starts: $starts)
      } else if let address = LinkAddress(link.element.url) {
        StepLinkRow(title: link.element.label.nilIfEmpty ?? address.host ?? link.element.url, opens: address.url).accessibilityIdentifier("roadmap-step-link")
      }
    }
    if let editor, let line = editor.draft.line, line.kind == .shared, line.renames == nil {
      LineField(editor: editor, kind: .shared, focused: $focused, starts: $starts)
    }
  }

  // The line's words: the kind's name, or the hue's where no kind names it, then what the step waits for, what finishing it
  // opens, or what it opened.
  static func words(of page: RoadmapModel.OpenStep, in open: RoadmapModel.OpenRoadmap) -> String {
    let row = page.row
    let reason: String? = switch row.card.column {
    case .locked: row.card.needs.map { needs in
      needs.extra == 0 ? needing(open.name(of: needs.first)) : needing(needs.extra + 1)
    }
    case .upNext: row.card.unlocks.map { unlocks in
      unlocks.extra == 0
        ? String(localized: "Unlocks \(open.name(of: unlocks.first))", comment: "An Up next step's reason: the step that finishing it unlocks")
        : String(localized: "Unlocks \(unlocks.extra + 1) steps", locale: .app, comment: "An Up next step's reason: how many steps finishing it unlocks")
    }
    case .done:
      switch page.opens.count {
      case 0: nil
      case 1: String(localized: "Opened \(page.opens[0].name)", comment: "A Done step's line: the step that finishing it opened")
      default: String(localized: "Opened \(page.opens.count) steps", locale: .app, comment: "A Done step's line: how many steps finishing it opened")
      }
    }
    return [row.colour ?? row.card.column.title, reason].compactMap { $0 }.joined(separator: " · ")
  }

  // What a step waits for: the one step by its name, or how many.
  static func needing(_ step: String) -> String {
    String(localized: "Needs \(step)", comment: "What a Locked step waits for: the one step it needs, by its name")
  }

  static func needing(_ steps: Int) -> String {
    String(localized: "Needs \(steps) steps", locale: .app, comment: "What a Locked step waits for: how many steps it needs")
  }
}

extension RoadmapModel.OpenStep {
  // The steps a Locked one waits for, the ones that can be done now first.
  var waits: [RoadmapModel.Row] {
    guard row.card.column == .locked else { return [] }
    return requires.filter { $0.card.column == .upNext } + requires.filter { $0.card.column == .locked }
  }
}

// The one line that says where a step stands, or where a new one will land (S.1, S.13).
struct StepLine: View {
  // Where the words start, the symbol's column before them.
  static let wordsInset: CGFloat = 36

  let symbol: String
  let state: String
  let color: String
  let words: String

  init(row: RoadmapModel.Row, words: String) {
    self.init(column: row.card.column, color: row.step.color, words: words)
  }

  init(column: BoardRead.Column.Name, color: String, words: String) {
    symbol = column.symbol
    state = column.title
    self.color = color
    self.words = words
  }

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 12) {
      Image(systemName: symbol).foregroundStyle(RoadmapPalette.kind(color)).contentTransition(RoomMotion.symbol(reduceMotion: reduceMotion))
        .modifier(SymbolColumn()).accessibilityLabel(state)
      Text(words).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim).contentTransition(.opacity)
        .frame(maxWidth: .infinity, alignment: .leading)
    }.frame(minHeight: RoomSpace.minimumTarget).accessibilityElement(children: .combine)
  }
}

// The roadmap the step opens, or the subtree it owns (S.6): its name and how far it is, over the bar that shows it, and what
// stands in its way where something does. It is no door: the foot goes in, and Details change it.
struct OpenedRow: View {
  let opening: RoadmapModel.Opened
  let notes: String?

  var body: some View {
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) {
          name.lineLimit(1)
          Spacer(minLength: 0)
          count
        }
        VStack(alignment: .leading, spacing: RoomSpace.small) {
          name
          count
        }
      }
      if opening.total > 0 { ProgressView(value: Double(opening.done), total: Double(opening.total)).tint(RoadmapPalette.accent).accessibilityHidden(true) }
      if let notes { Text(notes).font(.footnote).foregroundStyle(RoadmapPalette.inkDim) }
    }.padding(.vertical, RoomSpace.related).accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-step-roadmap")
  }

  var name: some View {
    HStack(spacing: 12) {
      Image(systemName: "square.stack.3d.up").foregroundStyle(RoadmapPalette.inkDim).modifier(SymbolColumn()).accessibilityHidden(true)
      if opening.face == .unread && opening.title == nil { ProgressView().controlSize(.small) }
      else { Text(opening.name).foregroundStyle(RoadmapPalette.ink) }
    }
  }

  @ViewBuilder var count: some View {
    if opening.leads, let line = opening.line { Text(line).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim) }
  }
}

// The step page's … menu (S.4, S.11): what a person does to a step once in a while. A Done step has Reset with what it
// costs, a step other people can see the copy of its address, and every step but the one the roadmap keeps its delete.
// It reads nothing of the phone's copy: a menu drawn anew under a finger lets the press go, and the page is drawn anew at
// every reading of the copy. An act takes the step as it is by then.
struct StepMenu: View {
  let roadmap: RoadmapModel
  let offers: RoadmapModel.OpenStep.Offers

  var body: some View {
    let step = offers.step
    Menu("More", systemImage: "ellipsis") {
      if let relocks = offers.resetRelocks {
        let cost = relocks > 0
          ? String(localized: "Returns \(relocks) steps to Locked", locale: .app, comment: "Under Reset in a Done step's menu: how many steps it locks again")
          : nil
        Button { roadmap.reset(step, by: .page) } label: {
          Text("Reset")
          if let cost { Text(cost) }
          Image(systemName: "arrow.counterclockwise")
        }.heard(as: String(localized: "Reset"), over: cost).accessibilityIdentifier("roadmap-reset")
      }
      Button("Add Next Step", systemImage: "plus") { roadmap.newStep(from: .page, after: step) }.accessibilityIdentifier("roadmap-add-next")
      Button("Edit Details", systemImage: "pencil") { roadmap.edit(step, from: .page) }.accessibilityIdentifier("roadmap-step-details")
      Button("Open in Graph", systemImage: "point.3.connected.trianglepath.dotted") { roadmap.openInGraph(step, from: .page) }
      Button("History", systemImage: "clock.arrow.circlepath") { roadmap.path.append(.history(of: step)) }.accessibilityIdentifier("roadmap-step-history")
      if offers.isPublic {
        Button("Copy Link", systemImage: "link") { roadmap.copyLink(of: step) }
      }
      if offers.deletes {
        Divider()
        DestructiveItem(word: "Delete Step") { roadmap.askDelete(step, by: .page) }
      }
    }.modifier(DeleteQuestion(roadmap: roadmap, step: step, by: [.page])).accessibilityIdentifier("roadmap-step-more")
  }
}

// The step page's foot (S.1, S.3 to S.6): Complete, or the way into the roadmap the step opens, with Coach in the circle
// beside it. A step just completed offers Reset in Complete's place for the moment the Board keeps its row, and then Ask
// Coach takes the whole row, as it does where there is nothing to complete. At the accessibility sizes the act has a row of
// its own.
struct StepFoot: View {
  let roadmap: RoadmapModel
  let row: RoadmapModel.Row
  @Namespace private var glass
  @AccessibilityFocusState private var heard: Bool
  @Environment(\.dynamicTypeSize) private var typeSize

  // What leads the row.
  enum Act {
    case complete, takeBack, open(RoadmapModel.Opened)
  }

  var act: Act? {
    if roadmap.reading.settling.completed[row.id] != nil { return .takeBack }
    if row.completes { return .complete }
    guard row.card.column == .upNext, let opening = row.opening, !opening.leads || roadmap.goesIn(to: opening) else { return nil }
    return .open(opening)
  }

  var body: some View {
    let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .trailing, spacing: RoomSpace.related))
      : AnyLayout(HStackLayout(spacing: RoomSpace.related))
    let act = act
    let rests = act == nil
    GlassRow {
      layout {
        if let act { button(act).modifier(FootGlass(id: "lead", in: glass)) }
        if let coach = roadmap.coach {
          AskCoach(coach: coach, roadmap: roadmap, about: row, from: .step, fills: rests).modifier(FootGlass(id: rests ? "lead" : "end", in: glass))
        }
      }
    }.fontWeight(.semibold).padding(.horizontal, CapsuleLayout.margin(isTyping: false)).padding(.vertical, 6).roomMotion(rests)
      .onChange(of: heard) { _, heard in
        let settling = roadmap.reading.settling
        if heard { settling.heard = row.id } else if settling.heard == row.id { settling.heard = nil }
      }
  }

  @ViewBuilder func button(_ act: Act) -> some View {
    switch act {
    case .complete:
      Button("Complete") { roadmap.complete(row, by: .page) }.buttonStyle(FootCapsule(fill: RoadmapPalette.accent))
        .foregroundStyle(RoadmapPalette.onAccent).accessibilityIdentifier("roadmap-complete")
    case .takeBack:
      Button("Reset") { roadmap.takeBack(row, by: .page) }.buttonStyle(FootCapsule()).foregroundStyle(RoadmapPalette.ink)
        .accessibilityFocused($heard).accessibilityIdentifier("roadmap-take-back")
    case .open(let opening):
      Button(opening.primary) {
        if opening.leads { roadmap.goIn(row, by: .foot) } else { roadmap.path.append(.attach(to: row.id)) }
      }.buttonStyle(FootCapsule(fill: RoadmapPalette.accent)).foregroundStyle(RoadmapPalette.onAccent)
        .accessibilityIdentifier("roadmap-open-roadmap")
    }
  }
}

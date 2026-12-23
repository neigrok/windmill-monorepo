import SwiftUI
import DomainKit
import RoadmapDomain

// A step's row on the Board and in its groups' lists (Roadmap · iOS F.1, F.5 to F.8, F.22 to F.25, F.27, F.31): two
// controls, the symbol of the step's state and the link to its page. An Up next step's symbol is a ring in its kind's
// colour, a button that completes it, and once filled takes the mark back while the row still stands in its place; its
// name, quiet once completed, stands over what finishing it unlocks. A step that opens a roadmap wears the stack in place
// of the ring, over how far that roadmap is. Locked and Done are quiet: a small lock and how many steps are to go, or a
// check and the day it was completed. At the accessibility sizes the symbol leads the name alone, and the rest of the row
// takes its full width below. While VoiceOver stands on any part of the row, completed, it stays in its place, and each
// part offers Reset. While Find looks for words that the description alone holds, the row shows them there. While
// several steps are selected the symbol gives way to a dot of the step's kind, and the row slides and presses for nothing,
// as it does on a reader's cover.
struct BoardRow: View {
  // What VoiceOver stands on in the row: the symbol, the link to the step's page, and at the accessibility sizes the line
  // under them, which the link does not hold there.
  enum Part {
    case symbol, link, line
  }

  let roadmap: RoadmapModel
  let open: RoadmapModel.OpenRoadmap
  let row: RoadmapModel.Row
  // The screen the row stands on: the Board, or a group's list pushed over it.
  var list: RoadmapModel.Visit?
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @AccessibilityFocusState private var heard: Part?

  var body: some View {
    let settling = roadmap.reading.settling
    let (completed, washed) = (settling.completed[row.id] != nil, settling.washed.contains(row.id) || asked || told)
    let selecting = roadmap.selection != nil
    let acts = roadmap.owns && !selecting && !completed
    let done = row.card.column == .done
    Group {
      if typeSize.isAccessibilitySize {
        // The row's height is its words' whole height: offered less, the list's cell cuts the name and the line short.
        VStack(alignment: .leading, spacing: 2) {
          HStack(alignment: .firstTextBaseline, spacing: 12) {
            symbol(completed: completed, selecting: selecting)
            link(completed: completed) { name(completed: completed) }
          }
          if let line { heard(.line, completed: completed) { line.font(.subheadline).foregroundStyle(RoadmapPalette.inkDim) } }
          if let trailing { Text(trailing).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim) }
        }.fixedSize(horizontal: false, vertical: true)
      } else {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
          symbol(completed: completed, selecting: selecting)
          link(completed: completed) {
            HStack(alignment: .firstTextBaseline, spacing: RoomSpace.related) {
              VStack(alignment: .leading, spacing: 2) {
                name(completed: completed).lineLimit(1)
                if let line { line.font(.subheadline).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1) }
              }.frame(maxWidth: .infinity, alignment: .leading)
              if let trailing { Text(trailing).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim).layoutPriority(1) }
            }
          }
        }
      }
    }.listRowInsets(EdgeInsets(top: 11, leading: RoomSpace.inset, bottom: 11, trailing: RoomSpace.inset))
      .listRowSeparator(row.card.column == .upNext ? .automatic : .hidden)
      .listRowBackground(ZStack {
        row.card.column == .upNext ? RoadmapPalette.card : Color.clear
        Rectangle().fill(RoadmapPalette.accentSoft).opacity(washed ? 1 : 0).animation(washed ? nil : .easeOut(duration: 1.2), value: washed)
      })
      .swipeActions(edge: .leading, allowsFullSwipe: false) {
        if row.completes && acts { Button("Complete", systemImage: "checkmark") { roadmap.complete(row, by: .swipe) }.tint(RoadmapPalette.act) }
        if acts, !done, let opening = row.opening, roadmap.goesIn(to: opening) {
          Button("Open", systemImage: "square.stack.3d.up") { roadmap.goIn(row, by: .swipe) }.tint(RoadmapPalette.accent)
        }
      }
      .swipeActions(edge: .trailing, allowsFullSwipe: false) {
        if row.resets && acts { Button("Reset", systemImage: "arrow.counterclockwise") { roadmap.reset(row, by: .swipe) }.tint(RoadmapPalette.act) }
        if row.deletes && acts && !done { Button("Delete", systemImage: "trash", role: .destructive) { roadmap.askDelete(row, by: .swipe) }.tint(nil) }
      }
      .contextMenu { if acts { if done { doneMenu } else { menu } } }
      .onChange(of: heard) { _, heard in
        let settling = roadmap.reading.settling
        if heard != nil { settling.heard = row.id } else if settling.heard == row.id { settling.heard = nil }
      }
      // The Board's row stands under a list pushed over it with the same step, so only the list on screen asks.
      .modifier(DeleteQuestion(roadmap: roadmap, step: row.id, by: roadmap.path.last == list ? [.swipe, .menu] : []))
  }

  // Coach is asked about the step, in the sheet over the Board (11.17).
  var asked: Bool {
    guard let coach = roadmap.root.coach, coach.focused, let about = coach.about else { return false }
    return about.treeId == open.id.description && about.step == row.id
  }

  // The foot tells of the step, which a sync has just landed or brought back (F.10).
  var told: Bool {
    guard case .landed(let line) = roadmap.band else { return false }
    return line.tree == open.id && line.step == row.id
  }

  // A part of the row VoiceOver stands on, which offers Reset while the row, completed, still stands in its place.
  func heard(_ part: Part, completed: Bool, @ViewBuilder _ view: () -> some View) -> some View {
    view().accessibilityFocused($heard, equals: part)
      .accessibilityActions { if completed { Button("Reset") { roadmap.takeBack(row) } } }
  }

  func link(completed: Bool, @ViewBuilder _ words: () -> some View) -> some View {
    heard(.link, completed: completed) {
      NavigationLink(value: roadmap.stacked(.step(row.id, by: .card))) { words() }
        .navigationLinkIndicatorVisibility(.hidden).accessibilityElement(children: .combine)
    }.accessibilityIdentifier("roadmap-step")
  }

  func name(completed: Bool) -> some View {
    Text(row.name).fontWeight(row.card.column == .upNext ? .semibold : .regular)
      .foregroundStyle(row.card.column == .upNext && !completed ? RoadmapPalette.ink : RoadmapPalette.inkDim)
      .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
  }

  // What the row says under the name: where Find's words stand in the description alone, those words; else, Up next, how
  // far the roadmap it opens is or what finishing it unlocks.
  var line: Text? {
    if let found = Self.found(roadmap.reading.needle, in: row.step) { return Text(found) }
    guard row.card.column == .upNext else { return nil }
    return (row.opening.map(\.boardLine) ?? open.reason(row.card)).map { Text($0) }
  }

  var trailing: String? {
    switch row.card.column {
    case .upNext: return nil
    case .locked:
      guard let needs = row.card.needs else { return nil }
      return String(localized: "\(needs.toGo) to go", locale: .app, comment: "A Locked step's row: how many steps stand before it")
    case .done: return roadmap.completed(row.id).map { ActivityDays.day(of: $0, now: roadmap.moment) }
    }
  }

  @ViewBuilder func symbol(completed: Bool, selecting: Bool) -> some View {
    let colour = RoadmapPalette.kind(row.step.color)
    if selecting {
      Image(systemName: "circle.fill").imageScale(.small).foregroundStyle(colour).modifier(SymbolColumn())
        .accessibilityLabel(row.colour ?? "").accessibilityHidden(row.colour == nil)
    } else if row.completes {
      heard(.symbol, completed: completed) {
        Button { completed ? roadmap.takeBack(row) : roadmap.complete(row, by: .ring) } label: {
          Image(systemName: completed ? "checkmark.circle.fill" : "circle").imageScale(.large).foregroundStyle(colour)
            .contentTransition(RoomMotion.symbol(reduceMotion: reduceMotion)).modifier(SymbolColumn())
            // The ring's target is 44 pt, over the row's own insets.
            .padding(10).contentShape(Rectangle())
        }.buttonStyle(.borderless).padding(-10)
          .accessibilityLabel(row.name)
          .accessibilityValue(completed ? BoardRead.Column.Name.done.title : row.card.column.title)
          .accessibilityHint(completed ? Text("Reset") : Text("Complete"))
      }.accessibilityIdentifier("roadmap-ring")
    } else {
      let quiet = row.card.column == .locked
      Image(systemName: row.card.column == .upNext && row.opening != nil ? "square.stack.3d.up" : row.card.column.symbol)
        .imageScale(quiet ? .small : .large).foregroundStyle(quiet ? RoadmapPalette.inkDim : colour).modifier(SymbolColumn())
        .accessibilityLabel(row.colour ?? "").accessibilityHidden(row.colour == nil)
    }
  }

  // F.8: what a long press offers.
  @ViewBuilder var menu: some View {
    if row.completes { Button("Complete", systemImage: "checkmark") { roadmap.complete(row, by: .menu) }.tint(RoadmapPalette.ink) }
    Button("Add Next Step", systemImage: "plus") { roadmap.newStep(from: .menu, after: row.id) }.tint(RoadmapPalette.ink)
      .accessibilityIdentifier("roadmap-add-next")
    if let coach = roadmap.coach {
      Button("Ask Coach", systemImage: "bubble.left.and.bubble.right") { coach.ask(in: roadmap, about: (row.id, row.step.label), from: .row) }
        .tint(RoadmapPalette.ink).accessibilityIdentifier("roadmap-row-ask-coach")
    }
    Button("Edit", systemImage: "pencil") { if let page = roadmap.shown?.page(of: row.id) { roadmap.edit(page, from: .menu) } }.tint(RoadmapPalette.ink)
    Button("Open in Graph", systemImage: "point.3.connected.trianglepath.dotted") { roadmap.openInGraph(row.id, from: .menu) }.tint(RoadmapPalette.ink)
    Button("Select", systemImage: "checkmark.circle") { roadmap.startSelecting(row.id, from: .menu) }.tint(RoadmapPalette.ink)
    if row.deletes {
      Divider()
      DestructiveItem(word: "Delete Step") { roadmap.askDelete(row, by: .menu) }
    }
  }

  // F.7: a Done step's long press.
  @ViewBuilder var doneMenu: some View {
    if row.resets { Button("Reset", systemImage: "arrow.counterclockwise") { roadmap.reset(row, by: .menu) }.tint(RoadmapPalette.ink) }
  }

  // How much of the description leads up to the words found, so they stand in sight on one line.
  static let leadsUp = 24

  // F.22: the description where Find's words stand in it and not in the name, from a word shortly before them, with the
  // words in bold.
  static func found(_ words: String, in step: RoadmapDomain.Step) -> AttributedString? {
    guard !words.isEmpty, step.label.range(of: words, options: .caseInsensitive) == nil,
          let match = step.description.range(of: words, options: .caseInsensitive) else { return nil }
    let text = step.description
    var start = text.startIndex
    if text.distance(from: start, to: match.lowerBound) > leadsUp {
      let near = text.index(match.lowerBound, offsetBy: -leadsUp)
      start = text[near..<match.lowerBound].firstIndex(where: \.isWhitespace).map { text.index(after: $0) } ?? near
    }
    let line = { (part: Substring) -> AttributedString in AttributedString(part.replacingOccurrences(of: "\n", with: " ")) }
    var bold = line(text[match])
    bold.inlinePresentationIntent = .stronglyEmphasized
    return (start == text.startIndex ? AttributedString() : AttributedString("…")) + line(text[start..<match.lowerBound]) + bold + line(text[match.upperBound...])
  }
}

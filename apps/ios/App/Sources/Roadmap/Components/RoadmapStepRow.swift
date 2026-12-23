import SwiftUI
import RoadmapDomain

// The row of a step on another step's page (Roadmap · iOS S.3, S.7): a link to the step's page, with its state's symbol in
// its kind's colour, its name, and at the end what the symbol alone does not say. At the accessibility sizes what stands at
// the end takes the row's full width under the name.
struct RoadmapStepRow: View {
  let roadmap: RoadmapModel
  let row: RoadmapModel.Row
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let state = Text(Self.state(row.card)).font(.subheadline).foregroundStyle(RoadmapPalette.inkDim)
    NavigationLink(value: roadmap.stacked(.step(row.id, by: .step))) {
      if typeSize.isAccessibilitySize {
        // The row's height is its words' whole height: offered less, the list's cell cuts the name and the line short.
        VStack(alignment: .leading, spacing: 2) {
          name
          state
        }.fixedSize(horizontal: false, vertical: true)
      } else {
        HStack(alignment: .firstTextBaseline, spacing: RoomSpace.related) {
          name.frame(maxWidth: .infinity, alignment: .leading)
          state
        }.frame(minHeight: RoomSpace.minimumTarget)
      }
    }.accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-step")
  }

  var name: some View {
    HStack(alignment: .firstTextBaseline, spacing: 12) {
      Image(systemName: row.card.column.symbol).foregroundStyle(RoadmapPalette.kind(row.step.color)).modifier(SymbolColumn())
        .accessibilityLabel(row.colour ?? "").accessibilityHidden(row.colour == nil)
      Text(row.name).foregroundStyle(RoadmapPalette.ink)
    }
  }

  // Up next and Done in the Board's words, and how many steps a Locked one still has before it.
  static func state(_ card: BoardRead.Card) -> String {
    guard let needs = card.needs else { return card.column.title }
    return String(localized: "\(needs.toGo) to go", locale: .app, comment: "A Locked step's row: how many steps stand before it")
  }
}

// The column a row's leading symbol stands in, so every row's words start on one line down the list (Roadmap · iOS 01.1,
// 03.1, 12.1, 12.2). It grows with the text, and at the accessibility sizes holds the boards' 40 pt with the symbol at
// the body's size for the largest standard text. The font is named, since a symbol on the list's default font grows
// past the cap.
struct SymbolColumn: ViewModifier {
  @ScaledMetric(relativeTo: .body) private var width = 24.0

  func body(content: Content) -> some View {
    content.font(.body).dynamicTypeSize(...DynamicTypeSize.xxxLarge).frame(width: min(width, 40))
  }
}

// The room's words for a step, the same on the Board, on a step's page and in the band.
extension RoadmapModel.Row {
  var name: String { Self.name(of: step.label) }
  // The kind's name, or the hue's own where no kind names it.
  var colour: String? { kind?.label.nilIfEmpty ?? Self.hue(step.color) }

  // A step is named by its label, and one without a label by these words.
  static func name(of label: String) -> String { label.nilIfEmpty ?? String(localized: "Untitled step") }

  // A hue's own name, said of a step whose colour no kind names; none for a hue this build does not know.
  static func hue(_ hue: String) -> String? {
    switch hue {
    case "terracotta": String(localized: "Terracotta", comment: "A step's colour, said where no kind names it")
    case "olive": String(localized: "Olive", comment: "A step's colour, said where no kind names it")
    case "gold": String(localized: "Gold", comment: "A step's colour, said where no kind names it")
    case "brick": String(localized: "Brick", comment: "A step's colour, said where no kind names it")
    case "sky": String(localized: "Sky", comment: "A step's colour, said where no kind names it")
    case "plum": String(localized: "Plum", comment: "A step's colour, said where no kind names it")
    default: nil
    }
  }
}

// A group of the Board is also the state its steps stand in: its name heads the group and a step's page, and its
// symbol leads every row of a step in it.
extension BoardRead.Column.Name {
  var title: String {
    switch self {
    case .upNext: String(localized: "Up next", comment: "The Board's group of steps that can be done now")
    case .locked: String(localized: "Locked", comment: "The Board's group of steps that still need another step")
    case .done: String(localized: "roadmap.board.done", defaultValue: "Done", comment: "The Board's group of completed steps")
    }
  }

  var symbol: String {
    switch self {
    case .upNext: "circle"
    case .locked: "lock.fill"
    case .done: "checkmark.circle.fill"
    }
  }
}

extension RoadmapModel.OpenRoadmap {
  func name(of step: String) -> String { RoadmapModel.Row.name(of: tree.step(step)?.label ?? "") }

  // What finishing an Up next step unlocks, as its Board row says it; none on any other step.
  func reason(_ card: BoardRead.Card) -> String? {
    guard let unlocks = card.unlocks else { return nil }
    let first = name(of: unlocks.first)
    if unlocks.extra == 0 { return String(localized: "Unlocks \(first)", comment: "An Up next step's reason: the step that finishing it unlocks") }
    return String(localized: "Unlocks \(first) +\(unlocks.extra)", locale: .app,
                  comment: "An Up next step's reason: the first step that finishing it unlocks, and how many more")
  }
}

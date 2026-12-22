import SwiftUI

// What a transcript takes from the room it stands in.
struct TranscriptStyle {
  let room: RoomColors
  let prose: Color
  let bubble: Color
  let band: Color
  let line: Color
  // The room's name for its parts, before `-asked`, `-answer` and `-line`.
  let identifier: String

  static let gym = TranscriptStyle(room: .gym, prose: GymPalette.prose, bubble: GymPalette.accentSoft, band: GymPalette.card, line: GymPalette.line,
                                   identifier: "coach")
  static let roadmap = TranscriptStyle(room: .roadmap, prose: RoadmapPalette.prose, bubble: RoadmapPalette.accentSoft, band: RoadmapPalette.card,
                                       line: RoadmapPalette.line, identifier: "roadmap-coach")
}

nonisolated enum TranscriptSpace {
  static let leading: CGFloat = 4.5
  static let paragraph: CGFloat = 16
  static let item: CGFloat = 8
  static let band: CGFloat = 20
  static let heading: CGFloat = 24
  static let marker: CGFloat = 20
  static let bubbleRadius: CGFloat = 18
  static let bubbleShare: CGFloat = 0.78
}

// The person's words, in a bubble at the trailing edge.
struct QuestionBubble: View {
  let text: String
  let style: TranscriptStyle

  var body: some View {
    TrailingShare(share: TranscriptSpace.bubbleShare) {
      let shape = RoundedRectangle(cornerRadius: TranscriptSpace.bubbleRadius, style: .continuous)
      Text(text).foregroundStyle(style.room.ink).accessibilityIdentifier("\(style.identifier)-asked")
        .padding(.horizontal, 16).padding(.vertical, 10).background(style.bubble, in: shape).contentShape(.contextMenuPreview, shape)
        .contextMenu { Button("Copy question", systemImage: "square.on.square") { UIPasteboard.general.string = text } }
    }.padding(.horizontal, RoomSpace.inset)
  }
}

// Its one view at the trailing edge, as wide as it needs up to a share of the row.
nonisolated struct TrailingShare: Layout {
  let share: CGFloat

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    return CGSize(width: width, height: subviews[0].sizeThatFits(ProposedViewSize(width: width * share, height: nil)).height)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let offered = ProposedViewSize(width: bounds.width * share, height: bounds.height)
    subviews[0].place(at: CGPoint(x: bounds.maxX, y: bounds.minY), anchor: .topTrailing, proposal: offered)
  }
}

// Coach's words as prose the full width of the room, a block at a time.
struct AnswerProse: View {
  let answer: StreamedAnswer
  let style: TranscriptStyle

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      ForEach(answer.blocks) { block in
        blockView(block).padding(.top, block.id == 0 ? 0 : Self.gap(above: block.kind, below: answer.blocks[block.id - 1].kind))
      }
    }
    .lineSpacing(TranscriptSpace.leading).foregroundStyle(style.prose).tint(style.room.accent)
    .frame(maxWidth: .infinity, alignment: .leading)
    .accessibilityIdentifier("\(style.identifier)-answer")
  }

  static func gap(above block: AnswerBlock.Kind, below previous: AnswerBlock.Kind) -> CGFloat {
    switch (previous, block) {
    case (_, .heading): TranscriptSpace.heading
    case (.heading, _): RoomSpace.related
    case (.item, .item): TranscriptSpace.item
    case (.code, _), (.table, _), (_, .code), (_, .table): TranscriptSpace.band
    case (.paragraph, _), (.item, _), (.quote, _), (.divider, _): TranscriptSpace.paragraph
    }
  }

  @ViewBuilder private func blockView(_ block: AnswerBlock) -> some View {
    let arrivals = answer.arrivals[block.id] ?? []
    let words = { (text: AttributedString) in ArrivingText(text: toned(text), arrivals: arrivals, holdsLines: answer.wasStreamed) }

    switch block.kind {
    case .paragraph(let text): words(text).padding(.horizontal, RoomSpace.inset)

    case .heading(let level, let text):
      words(text).font(level == 1 ? .title2.bold() : level == 2 ? .title3.weight(.semibold) : .headline).foregroundStyle(style.room.ink)
        .accessibilityAddTraits(.isHeader).padding(.horizontal, RoomSpace.inset)

    case .item(let marker, let level, let text):
      HStack(alignment: .firstTextBaseline, spacing: 10) {
        arriving(arrivals) { Text(marker).font(marker == "•" ? .body : .footnote.monospacedDigit()).foregroundStyle(style.room.inkDim) }
          .frame(minWidth: TranscriptSpace.marker, alignment: .trailing)
        words(text)
      }.padding(.leading, CGFloat(level) * TranscriptSpace.marker).padding(.horizontal, RoomSpace.inset).accessibilityElement(children: .combine)

    case .quote(let text):
      words(text).foregroundStyle(style.room.inkDim).padding(.leading, 14)
        .overlay(alignment: .leading) { Capsule().fill(style.line).frame(width: 3) }.padding(.horizontal, RoomSpace.inset)

    case .code(let text):
      arriving(arrivals) {
        band { Text(text).font(.footnote.monospaced()).lineSpacing(3).textSelection(.enabled).padding(.vertical, 12) }
      }

    case .table(let header, let rows):
      arriving(arrivals) {
        band {
          Grid(alignment: .leading, horizontalSpacing: 20, verticalSpacing: 0) {
            GridRow { cells(header, font: .footnote.weight(.semibold), ink: style.room.inkDim) }
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
              Divider().overlay(style.line)
              GridRow { cells(row, font: .subheadline.monospacedDigit(), ink: style.room.ink) }
            }
          }
        }
      }

    case .divider: arriving(arrivals) { Rectangle().fill(style.line).frame(height: 1).padding(.horizontal, RoomSpace.inset) }
    }
  }

  private func cells(_ cells: [AttributedString], font: Font, ink: Color) -> some View {
    ForEach(Array(cells.enumerated()), id: \.offset) { _, cell in
      Text(cell).font(font).foregroundStyle(ink).lineSpacing(0).padding(.vertical, 10)
    }
  }

  // Code and tables run edge to edge between hairlines, and scroll sideways when they are wider than the room.
  private func band(@ViewBuilder _ content: () -> some View) -> some View {
    ScrollView(.horizontal, showsIndicators: false) { content().padding(.horizontal, RoomSpace.inset) }
      .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
      .frame(maxWidth: .infinity, alignment: .leading).background(style.band)
      .overlay(alignment: .top) { Rectangle().fill(style.line).frame(height: 1) }
      .overlay(alignment: .bottom) { Rectangle().fill(style.line).frame(height: 1) }
  }

  // What is drawn whole fades in once, as its block arrives.
  @ViewBuilder private func arriving(_ arrivals: [TextArrival], @ViewBuilder _ content: () -> some View) -> some View {
    if answer.wasStreamed { ArrivalFade(at: arrivals.first { $0.offset == 0 }?.time ?? 0, content: content) } else { content() }
  }

  // Emphasised words take the room's whole ink over the prose's softer one.
  private func toned(_ text: AttributedString) -> AttributedString {
    var toned = text
    for run in text.runs where run.link == nil && run.inlinePresentationIntent?.contains(.stronglyEmphasized) == true {
      toned[run.range].foregroundColor = style.room.ink
    }
    return toned
  }
}

// Under an answer, in one place and one height: what Coach is doing while it works, then Copy and what it read.
struct AnswerFooter: View {
  // What Coach read for the answer, in the room's words; `opens` where there is more to see.
  nonisolated struct Receipt: Equatable, Sendable {
    let words: String
    let symbol: String
    let opens: Bool
  }

  nonisolated enum State: Equatable, Sendable {
    // The latest step in the room's words, none before the first.
    case working(String?)
    case done(copies: String, receipt: Receipt?)
  }

  let state: State
  let style: TranscriptStyle
  let openReceipt: () -> Void
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    ZStack(alignment: .leading) {
      switch state {
      case .working(let words):
        HStack(spacing: RoomSpace.related) {
          Image(systemName: "ellipsis").fontWeight(.bold).symbolEffect(.variableColor.iterative.dimInactiveLayers.nonReversing, options: .repeat(.continuous))
          if let words { Text(words).lineLimit(lines).contentTransition(.opacity).transition(.opacity) }
        }
        .foregroundStyle(style.room.inkDim).transition(.opacity)
        .accessibilityElement(children: .ignore).accessibilityLabel(words ?? String(localized: "Coach is thinking")).accessibilityIdentifier("\(style.identifier)-line")

      case .done(let copies, let receipt):
        HStack(spacing: 0) {
          if !copies.isEmpty { copy(copies) }
          if let receipt { self.receipt(receipt) }
        }.transition(.opacity)
      }
    }
    .frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading).padding(.horizontal, RoomSpace.inset)
    .animation(.easeInOut(duration: 0.34), value: state)
  }

  private var lines: Int { typeSize.isAccessibilitySize ? 3 : 1 }

  // Its target reaches into the room's margin, so the receipt stands close by it.
  private func copy(_ text: String) -> some View {
    Button("Copy answer", systemImage: "square.on.square") { UIPasteboard.general.string = text }.labelStyle(.iconOnly).font(.footnote)
      .foregroundStyle(style.room.inkDim).padding(.horizontal, 12).frame(minWidth: RoomSpace.minimumTarget, minHeight: RoomSpace.minimumTarget, alignment: .leading)
      .contentShape(Rectangle()).buttonStyle(.plain).padding(.leading, -12).accessibilityIdentifier("\(style.identifier)-copy")
  }

  @ViewBuilder private func receipt(_ receipt: Receipt) -> some View {
    let line = HStack(spacing: 5) {
      Image(systemName: receipt.symbol)
      Text(receipt.words).monospacedDigit().lineLimit(lines)
      if receipt.opens { Image(systemName: "chevron.right").imageScale(.small).fontWeight(.semibold) }
    }.font(.footnote).foregroundStyle(style.room.inkDim).frame(minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())

    if receipt.opens {
      Button(action: openReceipt) { line }.buttonStyle(.plain).accessibilityLabel(receipt.words).accessibilityIdentifier("\(style.identifier)-read")
    } else {
      line.accessibilityElement(children: .ignore).accessibilityLabel(receipt.words).accessibilityIdentifier("\(style.identifier)-read")
    }
  }
}

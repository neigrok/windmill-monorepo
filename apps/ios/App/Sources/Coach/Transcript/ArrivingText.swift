import SwiftUI

// Fades what it holds in from where its arrival's clock stands, so a cell made again never fades it twice.
struct ArrivalFade<Content: View>: View {
  let time: TimeInterval
  let content: Content
  @State private var opacity: Double

  init(at time: TimeInterval, @ViewBuilder content: () -> Content) {
    self.time = time
    self.content = content()

    let left = 1 - min(1, max(0, (CACurrentMediaTime() - time) / TextArrival.fade))
    _opacity = State(initialValue: 1 - left * left)
  }

  var body: some View {
    content.opacity(opacity).onAppear {
      let remaining = time + TextArrival.fade - CACurrentMediaTime()
      withAnimation(remaining > 0 ? .easeOut(duration: remaining) : nil) { opacity = 1 }
    }
  }
}

// Text whose newest characters fade in: every layer lays the whole text out and draws its own part, so no glyph moves.
struct ArrivingText: View {
  let text: AttributedString
  let arrivals: [TextArrival]
  // A streamed text keeps its lines: the system would pull a line's last word down to join a short last line.
  let holdsLines: Bool

  var body: some View {
    if holdsLines {
      ZStack(alignment: .topLeading) {
        Text(text.drawing(0..<0)).textSelection(.enabled)

        Text(text.drawing(0..<(arrivals.first?.offset ?? length)) + Self.lineHold).allowsHitTesting(arrivals.isEmpty && hasLinks)

        ForEach(Array(arrivals.enumerated()), id: \.element.offset) { index, arrival in
          let end = index + 1 < arrivals.count ? arrivals[index + 1].offset : length
          ArrivalFade(at: arrival.time) { Text(text.drawing(arrival.offset..<max(arrival.offset, end)) + Self.lineHold) }.allowsHitTesting(false)
        }
      }.accessibilityRepresentation { Text(text) }
    } else {
      Text(text).textSelection(.enabled)
    }
  }

  private var length: Int { text.characters.count }

  // Drawn text takes the touches of its links alone; the rest reach the text beneath it, which can be selected.
  private var hasLinks: Bool { text.runs.contains { $0.link != nil } }

  // Word joiners and zero-width spaces: enough of a last line that no word is pulled down to it.
  private static let lineHold = AttributedString(String(repeating: "\u{200B}\u{2060}", count: 6))
}

extension AttributedString {
  // The text with only these characters drawn; the rest keep their places and draw nothing.
  func drawing(_ drawn: Range<Int>) -> AttributedString {
    var text = self
    let start = text.index(text.startIndex, offsetByCharacters: drawn.lowerBound)
    let end = text.index(start, offsetByCharacters: drawn.count)
    text[text.startIndex..<start].foregroundColor = .clear
    text[end..<text.endIndex].foregroundColor = .clear
    return text
  }
}

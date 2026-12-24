import Foundation

// Text that came into a block while it was on screen: where it starts, and when it landed.
nonisolated struct TextArrival: Equatable, Sendable {
  static let fade: TimeInterval = 0.2

  let offset: Int
  let time: TimeInterval

  func isFading(at now: TimeInterval) -> Bool { now - time < Self.fade }
}

// An answer as it grows: every block knows which of its characters just arrived; one first seen whole never fades.
nonisolated struct StreamedAnswer: Equatable, Sendable {
  private(set) var blocks: [AnswerBlock] = []
  private(set) var arrivals: [Int: [TextArrival]] = [:]
  private(set) var growing = false
  private(set) var wasStreamed = false

  private var markdown = AnswerMarkdown()
  private var settled = ""
  private var settledBlocks: [AnswerBlock.Kind] = []

  // `now` is none where a conversation is opened: no words of it just arrived.
  mutating func update(_ text: String, growing: Bool, links: AnswerLinks = .none, at now: TimeInterval?) {
    let shown = blocks

    if markdown.links != links {
      settled = ""
      settledBlocks = []
    }

    markdown = AnswerMarkdown(links: links)
    self.growing = growing
    wasStreamed = wasStreamed || growing
    blocks = read(growing ? Self.wholeWords(text) : text).enumerated().map { AnswerBlock(id: $0.offset, kind: $0.element) }

    guard let now, growing || !shown.isEmpty else {
      arrivals = [:]
      return
    }
    arrivals = grownArrivals(from: shown, at: now)
  }

  // The text without a last word still arriving, which might not fit the line it began on, or a bracket that may open a link. A long
  // word is shown as it comes, and a link once its label is whole.
  static func wholeWords(_ text: String) -> String {
    let start = text.lastIndex(where: \.isWhitespace).map { text.index(after: $0) } ?? text.startIndex
    let word = text[start...]
    guard word.count < 24, !word.contains("]("), let last = word.last, last.isLetter || last.isNumber || last == "[" else { return text }
    return String(text[..<start])
  }

  // Reads the text, keeping the blocks before the last boundary the text proves.
  private mutating func read(_ text: String) -> [AnswerBlock.Kind] {
    if !text.hasPrefix(settled) {
      settled = ""
      settledBlocks = []
    }

    let tail = String(text.dropFirst(settled.count))
    guard let boundary = Self.lastBoundary(in: tail) else { return settledBlocks + markdown.blocks(in: tail, growing: growing) }

    settledBlocks += markdown.blocks(in: String(tail[..<boundary]), growing: false)
    settled += tail[..<boundary]
    return settledBlocks + markdown.blocks(in: String(tail[boundary...]), growing: growing)
  }

  // Where the last block that nothing above can change begins: an unindented line after a blank one, outside a fence.
  static func lastBoundary(in text: String) -> String.Index? {
    var boundary: String.Index?
    var fenced = false
    var afterBlank = false

    for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
      let words = line.trimmingCharacters(in: .whitespaces)
      if afterBlank, !fenced, line.first?.isWhitespace == false, line.startIndex > text.startIndex { boundary = line.startIndex }
      if words.hasPrefix(AnswerMarkdown.fence) { fenced.toggle() }
      afterBlank = words.isEmpty
    }

    return boundary
  }

  private func grownArrivals(from shown: [AnswerBlock], at now: TimeInterval) -> [Int: [TextArrival]] {
    var grown: [Int: [TextArrival]] = [:]

    for block in blocks {
      let before = shown.indices.contains(block.id) ? shown[block.id].kind : nil
      let length = block.kind.length
      let shownLength = before.map { $0.isSameShape(as: block.kind) ? $0.length : 0 } ?? 0

      let held = shownLength == 0 ? [] : arrivals[block.id] ?? []

      // A block with nothing new keeps its arrivals till the last has faded, so it is drawn once more and not once for each.
      if length == shownLength, held.contains(where: { $0.isFading(at: now) }) {
        grown[block.id] = held
        continue
      }

      var fading = held.filter { $0.isFading(at: now) && $0.offset < length }
      if length > shownLength { fading.append(TextArrival(offset: shownLength, time: now)) }
      if !fading.isEmpty { grown[block.id] = fading }
    }

    return grown
  }
}

extension AnswerBlock.Kind {
  // How many characters the block draws; one drawn whole counts its rows.
  nonisolated var length: Int {
    switch self {
    case .paragraph(let text), .heading(_, let text), .item(_, _, let text), .quote(let text): text.characters.count
    case .code(let text): text.count
    case .table(_, let rows): 1 + rows.count
    case .divider: 1
    }
  }

  nonisolated func gap(below previous: AnswerBlock.Kind) -> CGFloat {
    switch (previous, self) {
    case (_, .heading): TranscriptSpace.heading
    case (.heading, _): RoomSpace.related
    case (.item, .item): TranscriptSpace.item
    case (.code, _), (.table, _), (_, .code), (_, .table): TranscriptSpace.band
    case (.paragraph, _), (.item, _), (.quote, _), (.divider, _): TranscriptSpace.paragraph
    }
  }

  nonisolated func isSameShape(as other: AnswerBlock.Kind) -> Bool {
    switch (self, other) {
    case (.paragraph, .paragraph), (.heading, .heading), (.item, .item), (.quote, .quote), (.code, .code), (.table, .table), (.divider, .divider): true
    case (.paragraph, _), (.heading, _), (.item, _), (.quote, _), (.code, _), (.table, _), (.divider, _): false
    }
  }
}

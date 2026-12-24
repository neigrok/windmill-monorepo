import Foundation

// One block of an answer, numbered by its place, so a block keeps its identity as the answer grows under it.
nonisolated struct AnswerBlock: Equatable, Identifiable, Sendable {
  enum Kind: Equatable, Sendable {
    case paragraph(AttributedString)
    case heading(level: Int, AttributedString)
    case item(marker: String, level: Int, AttributedString)
    case quote(AttributedString)
    case code(String)
    case table(header: [AttributedString], rows: [[AttributedString]])
    case divider
  }

  let id: Int
  let kind: Kind
}

// The names an answer may say that open something in the room, each with where it leads. A place in a text is looked up by its
// first characters, so linking costs the text's length and not the number of names.
nonisolated struct AnswerLinks: Equatable, Sendable {
  struct Target: Equatable, Sendable {
    let name: String
    let address: String
  }

  // A name a text says: where it stands there, and where it leads.
  struct Mention: Equatable {
    let range: Range<AttributedString.Index>
    let address: String
  }

  // A shorter name is no link.
  static let shortest = 3
  static let none = AnswerLinks([])

  // By a name's first characters.
  private let targets: [Substring: [Target]]

  init(_ targets: [Target]) {
    self.targets = Dictionary(grouping: targets) { $0.name.prefix(Self.shortest) }.filter { $0.key.count == Self.shortest }
  }

  func linked(_ text: AttributedString) -> AttributedString {
    var linked = text
    for mention in mentions(in: text) { linked[mention.range].link = URL(string: mention.address) }
    return linked
  }

  // One walk over the text: at each place the longest name that stands there, clear of the text's own links.
  func mentions(in text: AttributedString) -> [Mention] {
    guard !targets.isEmpty else { return [] }

    let words = String(text.characters[...])
    var mentions: [Mention] = []
    var place = words.startIndex
    var offset = 0

    while let head = words.index(place, offsetBy: Self.shortest, limitedBy: words.endIndex) {
      let named = (targets[words[place..<head]] ?? []).filter { words[place...].hasPrefix($0.name) }
      var walked = 1

      for target in named.sorted(by: { $0.name.count > $1.name.count }) {
        let start = text.index(text.startIndex, offsetByCharacters: offset)
        let range = start..<text.index(start, offsetByCharacters: target.name.count)
        guard text[range].runs.allSatisfy({ $0.link == nil }) else { continue }

        mentions.append(Mention(range: range, address: target.address))
        walked = target.name.count
        break
      }

      place = words.index(place, offsetBy: walked)
      offset += walked
    }

    return mentions
  }
}

// Reads Markdown into blocks. While the text is still growing, its last block is healed and what cannot be told yet waits.
nonisolated struct AnswerMarkdown: Equatable, Sendable {
  static let fence = "```"
  static let bullets = ["- ", "* ", "• "]

  let links: AnswerLinks

  init(links: AnswerLinks = .none) {
    self.links = links
  }

  func blocks(in text: String, growing: Bool) -> [AnswerBlock.Kind] {
    let lines = Self.settledLines(text, growing: growing)
    var blocks: [AnswerBlock.Kind] = []
    var indents: [Int] = []
    var index = 0

    while index < lines.count {
      let line = lines[index].trimmingCharacters(in: .whitespaces)

      if line.isEmpty {
        index += 1
        continue
      }

      if line.hasPrefix(Self.fence) {
        let body = lines[(index + 1)...].prefix { !$0.trimmingCharacters(in: .whitespaces).hasPrefix(Self.fence) }
        if !body.isEmpty { blocks.append(.code(body.joined(separator: "\n"))) }
        index = body.endIndex + 1
        continue
      }

      if Self.isDivider(line) {
        blocks.append(.divider)
        index += 1
        continue
      }

      if let level = Self.headingLevel(line) {
        let words = line.dropFirst(level).trimmingCharacters(in: .whitespaces)
        if let text = inline(words, growing: growing && index == lines.count - 1) { blocks.append(.heading(level: level, text)) }
        index += 1
        continue
      }

      if line.hasPrefix("|") {
        let rows = lines[index...].prefix { $0.trimmingCharacters(in: .whitespaces).hasPrefix("|") }
        let cells = rows.map(Self.cells)

        if cells.count > 1, cells[1].count == cells[0].count, Self.isSeparator(cells[1]) {
          blocks.append(table(cells, growing: growing && rows.endIndex == lines.count))
          index = rows.endIndex
          continue
        }

        // A growing answer's header row waits for the separator that makes it a table, over the line's end too.
        let isLast = rows.endIndex == lines.count || rows.count == 1 && lines[rows.endIndex...] == [""]
        if growing, rows.count <= 2, isLast { break }
      }

      if line.hasPrefix(">") {
        let quoted = lines[index...].prefix { $0.trimmingCharacters(in: .whitespaces).hasPrefix(">") }
        let words = quoted.map { $0.trimmingCharacters(in: .whitespaces).dropFirst().trimmingCharacters(in: .whitespaces) }.joined(separator: "\n")
        if let text = inline(words, growing: growing && quoted.endIndex == lines.count) { blocks.append(.quote(text)) }
        index = quoted.endIndex
        continue
      }

      // A paragraph or an item runs to the next line that starts a block of its own.
      let run = lines[(index + 1)...].prefix { !Self.startsBlock($0.trimmingCharacters(in: .whitespaces)) }
      let last = growing && run.endIndex == lines.count
      index = run.endIndex

      guard let item = Self.item(line) else {
        indents.removeAll()
        let words = ([line] + run).joined(separator: "\n")
        if let text = inline(words, growing: last) { blocks.append(.paragraph(text)) }
        continue
      }

      let indent = lines[run.startIndex - 1].prefix { $0 == " " || $0 == "\t" }.reduce(0) { $0 + ($1 == "\t" ? 4 : 1) }
      while let deepest = indents.last, deepest > indent { indents.removeLast() }
      if indents.last != indent { indents.append(indent) }

      let words = ([item.words] + run.map { $0.trimmingCharacters(in: .whitespaces) }).joined(separator: "\n")
      if let text = inline(words, growing: last) { blocks.append(.item(marker: item.marker, level: min(indents.count - 1, 3), text)) }
    }

    return blocks
  }

  // The words with their emphasis and links; nil where a growing block holds nothing to draw yet.
  func inline(_ words: String, growing: Bool) -> AttributedString? {
    let whole = growing ? InlineHealing.healed(words) : words
    guard !whole.allSatisfy(\.isWhitespace) else { return nil }

    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    let parsed = (try? AttributedString(markdown: whole, options: options)) ?? AttributedString(whole)
    return links.linked(parsed)
  }

  func table(_ cells: [[String]], growing: Bool) -> AnswerBlock.Kind {
    let lastRow = cells.count - 1
    let drawn = cells.enumerated().filter { $0.offset != 1 }.map { row in
      row.element.enumerated().map { cell in
        inline(cell.element, growing: growing && row.offset == lastRow && cell.offset == row.element.count - 1) ?? AttributedString()
      }
    }
    return .table(header: drawn[0], rows: Array(drawn.dropFirst()))
  }

  // The text's lines, without a growing last line that holds only the start of a marker.
  static func settledLines(_ text: String, growing: Bool) -> [String] {
    var lines = text.replacing("\r\n", with: "\n").components(separatedBy: "\n")
    if growing, let last = lines.last, isPendingMarker(last.trimmingCharacters(in: .whitespaces)) { lines.removeLast() }
    return lines
  }

  static func isPendingMarker(_ line: String) -> Bool {
    guard let first = line.first else { return false }
    if first == "#" { return line.count <= 6 && line.allSatisfy { $0 == "#" } }
    // Three stars or underscores may still open a word; three hyphens divide.
    if "*_".contains(first) { return line.count <= 3 && line.allSatisfy { $0 == first } }
    if "`-~".contains(first) { return line.count <= 2 && line.allSatisfy { $0 == first } }
    if line == "•" || line == ">" { return true }

    let digits = line.prefix(while: \.isNumber)
    return !digits.isEmpty && digits.count <= 3 && ["", "."].contains(line.dropFirst(digits.count))
  }

  static func startsBlock(_ line: String) -> Bool {
    line.isEmpty || line.hasPrefix(fence) || line.hasPrefix(">") || line.hasPrefix("|") || headingLevel(line) != nil || isDivider(line) || item(line) != nil
  }

  // Three or more of the same `-`, `*` or `_`, spaced or not.
  static func isDivider(_ line: String) -> Bool {
    let marks = line.filter { !$0.isWhitespace }
    guard let first = marks.first, "-*_".contains(first) else { return false }
    return marks.count >= 3 && marks.allSatisfy { $0 == first }
  }

  // The hashes of a heading, which a space follows: *#114 merged* stays prose.
  static func headingLevel(_ line: String) -> Int? {
    let hashes = line.prefix { $0 == "#" }.count
    guard (1...6).contains(hashes), line.dropFirst(hashes).first?.isWhitespace == true else { return nil }
    return hashes
  }

  static func item(_ line: String) -> (marker: String, words: String)? {
    if let bullet = bullets.first(where: line.hasPrefix) { return ("•", String(line.dropFirst(bullet.count))) }

    let digits = line.prefix(while: \.isNumber)
    guard !digits.isEmpty, line.dropFirst(digits.count).hasPrefix(". ") else { return nil }
    return (digits + ".", String(line.dropFirst(digits.count + 2)))
  }

  // A row's cells; a bar escaped as `\|` stays in its cell.
  static func cells(_ row: String) -> [String] {
    var cells = [""]
    var escaped = false

    for character in row.trimmingCharacters(in: .whitespaces).dropFirst() {
      if character == "|", !escaped {
        cells.append("")
      } else {
        if character == "|" { cells[cells.count - 1].removeLast() }
        cells[cells.count - 1].append(character)
      }
      escaped = character == "\\" && !escaped
    }

    if cells.count > 1, cells.last?.allSatisfy(\.isWhitespace) == true { cells.removeLast() }
    return cells.map { $0.trimmingCharacters(in: .whitespaces) }
  }

  static func isSeparator(_ cells: [String]) -> Bool {
    cells.allSatisfy { $0.contains("-") && $0.allSatisfy { "-:".contains($0) } }
  }
}

// Closes what a half-written line leaves open, so `**bol` draws as bold and a marker with nothing after it is not drawn.
nonisolated enum InlineHealing {
  struct Opener {
    let mark: Character
    var length: Int
    let start: Int
    let end: Int
  }

  static func healed(_ text: String) -> String {
    var characters = Array(shownLabel(text))
    while characters.last?.isWhitespace == true { characters.removeLast() }

    let open = openers(in: characters)
    var closers = ""

    for opener in open.reversed() {
      if opener.end >= characters.count {
        characters.removeSubrange(opener.start...)
        while characters.last?.isWhitespace == true { characters.removeLast() }
      } else {
        closers += String(repeating: opener.mark, count: opener.length)
      }
    }

    return String(characters) + closers
  }

  // A link whose address is still arriving shows its label; an image, nothing.
  static func shownLabel(_ text: String) -> String {
    guard let unfinished = text.firstMatch(of: /(!?)\[([^\]\n]*)\]\([^)\n]*$/) else { return text }
    let label = unfinished.output.1.isEmpty ? unfinished.output.2 : ""
    return String(text[..<unfinished.range.lowerBound] + label)
  }

  // The marks still open at the end, outermost first.
  static func openers(in text: [Character]) -> [Opener] {
    var open: [Opener] = []
    var index = 0

    while index < text.count {
      let mark = text[index]

      if mark == "\\" {
        index += 2
        continue
      }

      guard "`*_~".contains(mark) else {
        index += 1
        continue
      }

      let end = text[index...].firstIndex { $0 != mark } ?? text.count
      let run = index..<end
      index = end

      if mark == "`" {
        guard let close = closingTicks(in: text, from: end, length: run.count) else {
          return open + [Opener(mark: mark, length: run.count, start: run.lowerBound, end: end)]
        }
        index = close
        continue
      }

      // One `~` is a tilde, as in *~5 kg*.
      if mark == "~", run.count != 2 { continue }

      let before = run.lowerBound > 0 ? text[run.lowerBound - 1] : " "
      let after = end < text.count ? text[end] : " "
      let insideWord = mark == "_" && before.isLetter && after.isLetter
      var left = run.count

      if !before.isWhitespace, !insideWord {
        while left > 0, let match = open.lastIndex(where: { $0.mark == mark }) {
          open.removeSubrange((match + 1)...)
          let closed = min(left, open[match].length)
          left -= closed
          open[match].length -= closed
          if open[match].length == 0 { open.removeLast() }
        }
      }

      // At the very end a mark after a space may still open; hidden until its word comes.
      let opens = end == text.count ? before.isWhitespace : !after.isWhitespace
      if left > 0, opens, !insideWord { open.append(Opener(mark: mark, length: left, start: end - left, end: end)) }
    }

    return open
  }

  static func closingTicks(in text: [Character], from start: Int, length: Int) -> Int? {
    var index = start
    while let tick = text[index...].firstIndex(of: "`") {
      let end = text[tick...].firstIndex { $0 != "`" } ?? text.count
      if end - tick == length { return end }
      index = end
    }
    return nil
  }
}

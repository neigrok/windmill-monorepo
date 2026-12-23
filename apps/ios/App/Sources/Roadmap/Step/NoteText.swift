import SwiftUI
import RoadmapDomain

// A note's text in the dialect the web's page writes and reads (`renderMarkdown`, `formatNote`): a line that starts
// with a dash is a list item, and within a line stand **bold**, *italic* and [a link](its address). Nothing escapes a
// mark, a mark never spans lines, and bold or italic words hold no asterisk. A line is read a code point at a time, as
// the web's patterns read it.
enum NoteText {
  enum Emphasis {
    case bold, italic
  }

  // A stretch of one line: its words, how they are set, and the address they link to as it is written.
  struct Span: Equatable {
    var text: String
    var emphasis: Emphasis?
    var link: String?
  }

  // What the web's patterns take for a blank, and for the end of a line.
  static let blanks: Set<Unicode.Scalar> = {
    let named: [Unicode.Scalar] = ["\t", "\n", "\u{B}", "\u{C}", "\r", " ", "\u{A0}", "\u{1680}", "\u{2028}", "\u{2029}", "\u{202F}", "\u{205F}",
                                   "\u{3000}", "\u{FEFF}"]
    let spaces: [Unicode.Scalar] = (0x2000...0x200A).compactMap { (value: UInt32) -> Unicode.Scalar? in Unicode.Scalar(value) }
    return Set(named + spaces)
  }()
  static let lineEnds: Set<Unicode.Scalar> = ["\n", "\r", "\u{2028}", "\u{2029}"]

  // The words of a list item, where the line is one: blanks, a dash, at least one blank, then the item to the line's end.
  static func item(of line: String) -> String? {
    let scalars = Array(line.unicodeScalars)
    let dash = scalars.firstIndex { !blanks.contains($0) } ?? scalars.count
    guard dash < scalars.count, scalars[dash] == "-" else { return nil }
    let words = scalars[(dash + 1)...].firstIndex { !blanks.contains($0) } ?? scalars.count
    guard words > dash + 1, !scalars[words...].contains(where: { lineEnds.contains($0) }) else { return nil }
    return String(String.UnicodeScalarView(scalars[words...]))
  }

  // One line as its stretches (the web's `renderInline`): the first mark from the left is taken, a link before bold
  // before italic where two start together, and the words inside bold or italic are read again for links.
  static func spans(of line: String, emphasis: Emphasis? = nil) -> [Span] {
    let scalars = Array(line.unicodeScalars)
    let text = { (range: Range<Int>) -> String in String(String.UnicodeScalarView(scalars[range])) }
    var spans: [Span] = []
    var rest = 0
    var at = 0
    // No link closes past here, so no bracket before it opens one.
    var linksFrom = 0
    while at < scalars.count {
      var taken: (spans: [Span], end: Int)?
      if scalars[at] == "[", at >= linksFrom {
        let close = scalars[(at + 1)...].firstIndex(of: "]") ?? scalars.count
        let address = close + 2
        let end = address < scalars.count ? scalars[address...].firstIndex { $0 == ")" || blanks.contains($0) } ?? scalars.count : scalars.count
        if close > at + 1, close + 1 < scalars.count, scalars[close + 1] == "(", end > address, end < scalars.count, scalars[end] == ")" {
          taken = ([Span(text: text((at + 1)..<close), emphasis: emphasis, link: text(address..<end))], end + 1)
        } else {
          linksFrom = close == scalars.count ? scalars.count : close
        }
      } else if scalars[at] == "*" {
        let double = at + 1 < scalars.count && scalars[at + 1] == "*"
        let bold = double ? scalars[(at + 2)...].firstIndex(of: "*") ?? scalars.count : scalars.count
        let italic = scalars[(at + 1)...].firstIndex(of: "*") ?? scalars.count
        if double, bold > at + 2, bold + 1 < scalars.count, scalars[bold + 1] == "*" {
          taken = (Self.spans(of: text((at + 2)..<bold), emphasis: .bold), bold + 2)
        } else if italic > at + 1, italic < scalars.count {
          taken = (Self.spans(of: text((at + 1)..<italic), emphasis: .italic), italic + 1)
        }
      }
      guard let taken else {
        at += 1
        continue
      }
      if at > rest { spans.append(Span(text: text(rest..<at), emphasis: emphasis)) }
      spans += taken.spans
      rest = taken.end
      at = taken.end
    }
    if rest < scalars.count { spans.append(Span(text: text(rest..<scalars.count), emphasis: emphasis)) }
    return spans
  }

  // A link the dialect can write: words with no closing bracket, and an address with no blank and no closing parenthesis.
  static func writes(link address: String, on words: String) -> Bool {
    !words.isEmpty && !words.unicodeScalars.contains("]") && !address.isEmpty
      && !address.unicodeScalars.contains { $0 == ")" || blanks.contains($0) }
  }

  // A line's text from its stretches, the marks written back around each run of bold or of italic. Words the dialect
  // cannot mark are written plain: bold or italic words that hold an asterisk, and a link it cannot write.
  static func line(_ spans: [Span]) -> String {
    var line = ""
    var at = 0
    while at < spans.count {
      let emphasis = spans[at].emphasis
      let end = spans[at...].firstIndex { $0.emphasis != emphasis } ?? spans.count
      let words = spans[at..<end].map { (span: Span) -> String in
        guard let address = span.link, writes(link: address, on: span.text) else { return span.text }
        return "[\(span.text)](\(address))"
      }.joined()
      let mark = emphasis == .bold ? "**" : emphasis == .italic ? "*" : ""
      line += words.isEmpty || words.unicodeScalars.contains("*") ? words : mark + words + mark
      at = end
    }
    return line
  }
}

// The note's dialect as text the phone draws.
extension NoteText {
  // A note's lines, split where the web splits them.
  static func lines(of text: String) -> [String] {
    text.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false).map { String(String.UnicodeScalarView($0)) }
  }

  // The address a link's words open in the field: one a page opens, written as the phone writes it back. The words of
  // any other link stand in the field as they are written, marks and all, so the note keeps them.
  static func opens(_ address: String) -> URL? {
    guard let held = LinkAddress(address), held.url.absoluteString == address else { return nil }
    return held.url
  }

  // A line's stretches as words on a page, or in the field, where bold and italic are the fonts the system's Format
  // menu sets.
  static func words(_ spans: [Span], inField: Bool) -> AttributedString {
    var words = AttributedString()
    for span in spans {
      let address = span.link.flatMap { inField ? opens($0) : LinkAddress($0)?.url }
      var part = AttributedString(inField && span.link != nil && address == nil ? line([Span(text: span.text, link: span.link)]) : span.text)
      part.link = address
      switch (span.emphasis, inField) {
      case (.bold, true): part.font = .body.bold()
      case (.italic, true): part.font = .body.italic()
      case (.bold, false): part.inlinePresentationIntent = .stronglyEmphasized
      case (.italic, false): part.inlinePresentationIntent = .emphasized
      case (nil, _): break
      }
      words.append(part)
    }
    return words
  }

  // A note as its page reads it (the web's `renderMarkdown`): paragraphs a blank line apart, each list item on its own
  // line under a bullet, and a link the page does not open as its words alone.
  static func read(_ text: String) -> AttributedString {
    var blocks: [[AttributedString]] = []
    var listed = false
    var open = false
    for line in lines(of: text) {
      let item = item(of: line)
      let blank = line.unicodeScalars.allSatisfy { blanks.contains($0) }
      if blank && item == nil {
        open = false
        continue
      }
      if !open || listed != (item != nil) { blocks.append([]) }
      open = true
      listed = item != nil
      blocks[blocks.count - 1].append(item.map { AttributedString("•\u{A0}") + words(spans(of: $0), inField: false) } ?? words(spans(of: line), inField: false))
    }
    var read = AttributedString()
    for (place, block) in blocks.enumerated() {
      if place > 0 { read.append(AttributedString("\n\n")) }
      for (row, line) in block.enumerated() {
        if row > 0 { read.append(AttributedString("\n")) }
        read.append(line)
      }
    }
    return read
  }

  // A note as the field opens on it: every line as it is written, its marks become the fonts and links they stand for.
  static func edited(_ text: String) -> AttributedString {
    var edited = AttributedString()
    for (place, line) in lines(of: text).enumerated() {
      if place > 0 { edited.append(AttributedString("\n")) }
      edited.append(words(spans(of: line), inField: true))
    }
    return edited
  }

  // The note's text from what the field holds: each run of one font and one link a stretch of its line, bold where its
  // font is bold, else italic where it is italic.
  @available(iOS 26.0, *)
  static func text(of words: AttributedString, in fonts: Font.Context) -> String {
    var lines: [[Span]] = [[]]
    for run in words.runs {
      let font = run.font?.resolve(in: fonts)
      let emphasis: Emphasis? = font?.isBold == true ? .bold : font?.isItalic == true ? .italic : nil
      for (place, piece) in self.lines(of: String(words[run.range].characters)).enumerated() {
        if place > 0 { lines.append([]) }
        if !piece.isEmpty { lines[lines.count - 1].append(Span(text: piece, emphasis: emphasis, link: run.link?.absoluteString)) }
      }
    }
    return lines.map { line($0) }.joined(separator: "\n")
  }
}

// The note as the system's editor formats it: its words with their bold, italic and links, read from the note's text as
// the field opens and written back to it with every change. What the dialect cannot hold, the field does not keep:
// only a font and a link are taken, and words past the domain's limit are not.
@available(iOS 26.0, *)
struct FormattedNote: View {
  // What the field keeps of a format: bold and italic, which are fonts, and a link.
  nonisolated struct Marks: AttributeScope {
    let font: AttributeScopes.SwiftUIAttributes.FontAttribute
    let link: AttributeScopes.FoundationAttributes.LinkAttribute
  }

  @Binding var text: String
  @State private var words: AttributedString
  @Environment(\.fontResolutionContext) private var fonts

  init(text: Binding<String>) {
    _text = text
    _words = State(initialValue: NoteText.edited(text.wrappedValue))
  }

  var body: some View {
    TextEditor(text: Binding(get: { words }, set: { typed in
      words = typed
      let written = NoteText.text(of: typed, in: fonts)
      if typed != NoteText.edited(text), RoadmapSpecs.note.holding(written) == written { text = written }
    })).attributedTextFormattingDefinition(Marks.self)
      // A key that makes the note longer than the domain takes is taken back.
      .onChange(of: words) { before, typed in
        let written = NoteText.text(of: typed, in: fonts)
        if RoadmapSpecs.note.holding(written) != written { words = before }
      }
      // The note read anew, as another device wrote it, or put back by the cross.
      .onChange(of: text) { _, held in
        if NoteText.text(of: words, in: fonts) != held { words = NoteText.edited(held) }
      }
  }
}

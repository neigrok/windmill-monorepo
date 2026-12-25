// §6.11 the text merge: the base with both edits carried out, word by word. Words are the same only byte for byte.

public enum TextMerge {
  // Maximal runs of whitespace and of non-whitespace.
  public static func tokens(_ text: String) -> [String] {
    var tokens: [String] = []
    var run = String.UnicodeScalarView()
    var isBlankRun = false
    for scalar in text.unicodeScalars {
      let isBlank = TextWhitespace.contains(scalar)
      if !run.isEmpty && isBlank != isBlankRun {
        tokens.append(String(run))
        run = String.UnicodeScalarView()
      }
      isBlankRun = isBlank
      run.append(scalar)
    }

    return run.isEmpty ? tokens : tokens + [String(run)]
  }

  // `conflict`: both sides put words in at one place, and the text holds them apart.
  public static func diff3(base: String, head: String, mine: String) -> (text: String, conflict: Bool) {
    let base = TextWords(base)
    let headEdit = TextEdit(.head, of: base, to: TextWords(head))
    let mineEdit = TextEdit(.mine, of: base, to: TextWords(mine))

    let standing = base.words.enumerated().map { position, text in
      PlacedWord(text: text, base: position, head: headEdit.standing[position], mine: mineEdit.standing[position])
    }
    var words: [PlacedWord] = []
    var position = 0
    for place in TextPlace.places(of: headEdit.hunks + mineEdit.hunks) {
      words += standing[position..<place.start] + place.words
      position = place.end
    }
    words += standing[position...]

    let gaps = MergedGaps(base: base, head: headEdit.text, mine: mineEdit.text)
    var text = gaps.first
    for (index, word) in words.enumerated() {
      if word.isApart {
        text += "\n\n"
      } else if index > 0 {
        text += gaps.between(words[index - 1], word)
      }
      text += word.text
    }
    if !words.isEmpty { text += gaps.last }

    return (text, words.contains(where: \.isApart))
  }
}

// A text's words and the whitespace around them: `gaps[k]` stands before word `k`, the last one after the last word.
struct TextWords {
  private(set) var words: [String] = []
  private(set) var gaps = [""]

  init(_ text: String) {
    for token in TextMerge.tokens(text) {
      if TextWhitespace.isBlank(token) {
        gaps[gaps.count - 1] = token
        continue
      }
      words.append(token)
      gaps.append("")
    }
  }
}

// The common beginning is kept, then the common end. Between them runs the least shortest script under
// keep < delete < insert, or, past `mergeChanges` changes, every word gives way.
public struct EditScript {
  public enum Change: String, Sendable {
    case keep, delete, insert
  }

  public let steps: [(change: Change, word: String)]

  public init(from: [String], to: [String]) {
    var ids: [[UInt8]: Int] = [:]
    let identify = { (word: String) -> Int in
      let bytes = Array(word.utf8)
      let id = ids[bytes] ?? ids.count
      ids[bytes] = id
      return id
    }
    let old = from.map(identify)
    let new = to.map(identify)

    let start = zip(old, new).prefix { $0 == $1 }.count
    let end = zip(old.dropFirst(start).reversed(), new.dropFirst(start).reversed()).prefix { $0 == $1 }.count
    let taken = start..<(old.count - end)
    let put = start..<(new.count - end)

    let beginning = from[..<start].map { (change: Change.keep, word: $0) }
    let ending = from[taken.upperBound...].map { (change: Change.keep, word: $0) }
    guard let changes = Self.leastChanges(from: Array(old[taken]), to: Array(new[put])) else {
      let deletes = from[taken].map { (change: Change.delete, word: $0) }
      let inserts = to[put].map { (change: Change.insert, word: $0) }
      steps = beginning + deletes + inserts + ending
      return
    }

    var fromAt = taken.lowerBound
    var toAt = put.lowerBound
    let between = changes.map { change -> (change: Change, word: String) in
      let word = change == .insert ? to[toAt] : from[fromAt]
      if change != .insert { fromAt += 1 }
      if change != .delete { toAt += 1 }
      return (change, word)
    }
    steps = beginning + between + ending
  }

  // ends[changes][deletes]: the most words the ends of both texts keep by that many changes, that many of them deletes.
  static func leastChanges(from: [Int], to: [Int]) -> [Change]? {
    var ends: [[Int32]] = []
    var whole: Int?
    while whole == nil {
      let changes = ends.count
      guard changes <= Constants.mergeChanges else { return nil }

      var row = [Int32](repeating: 0, count: changes + 1)
      for deletes in 0...changes {
        let afterDelete = deletes > 0 ? ends[changes - 1][deletes - 1] : 0
        let afterInsert = deletes < changes ? ends[changes - 1][deletes] : 0
        var kept = Int(max(afterDelete, afterInsert))
        var fromAt = from.count - 1 - kept - deletes
        var toAt = to.count - 1 - kept - (changes - deletes)
        while fromAt >= 0, toAt >= 0, from[fromAt] == to[toAt] {
          kept += 1
          fromAt -= 1
          toAt -= 1
        }
        row[deletes] = Int32(kept)
      }
      ends.append(row)
      whole = row.indices.first { Int(row[$0]) + $0 >= from.count && Int(row[$0]) + changes - $0 >= to.count }
    }

    var changes = ends.count - 1
    var deletes = whole ?? 0
    var kept = ends[changes][deletes]
    var fromAt = 0
    var toAt = 0
    var script: [Change] = []
    while fromAt < from.count || toAt < to.count {
      if fromAt < from.count, toAt < to.count, from[fromAt] == to[toAt] {
        script.append(.keep)
        kept -= 1
        fromAt += 1
        toAt += 1
        continue
      }

      changes -= 1
      if deletes > 0, ends[changes][deletes - 1] >= kept {
        script.append(.delete)
        deletes -= 1
        fromAt += 1
      } else {
        script.append(.insert)
        toAt += 1
      }
    }
    return script
  }
}

// A word of the result, with its index in each text that holds it.
struct PlacedWord {
  let text: String
  var base: Int?
  var head: Int?
  var mine: Int?
  // The first of the words this side put in where the head put in others.
  var isApart = false
}

// One side's edit of the base.
struct TextEdit {
  enum Side {
    case head, mine
  }

  // The base words [start, end) gave way to `run`.
  struct Hunk {
    let side: Side
    let start: Int
    let end: Int
    let run: [PlacedWord]
  }

  let text: TextWords
  // Base word to this text's word, for each one the side kept.
  private(set) var standing: [Int: Int] = [:]
  private(set) var hunks: [Hunk] = []

  init(_ side: Side, of base: TextWords, to text: TextWords) {
    self.text = text

    var position = 0
    var index = 0
    var start = 0
    var first = 0
    let close = { (hunks: inout [Hunk]) in
      guard position > start || index > first else { return }
      let run = (first..<index).map { index in
        PlacedWord(text: text.words[index], head: side == .head ? index : nil, mine: side == .mine ? index : nil)
      }
      hunks.append(Hunk(side: side, start: start, end: position, run: run))
    }
    for (change, _) in EditScript(from: base.words, to: text.words).steps {
      switch change {
      case .keep:
        close(&hunks)
        standing[position] = index
        position += 1
        index += 1
        start = position
        first = index
      case .delete:
        position += 1
      case .insert:
        index += 1
      }
    }
    close(&hunks)
  }
}

// Hunks that share a base word, lie inside one another or put words in at one point contend for one place.
struct TextPlace {
  private(set) var start: Int
  private(set) var end: Int
  private(set) var hunks: [TextEdit.Hunk]

  // By their base range, the head's first.
  static func places(of hunks: [TextEdit.Hunk]) -> [TextPlace] {
    let ordered = hunks.sorted { ($0.start, $0.end, $0.side == .head ? 0 : 1) < ($1.start, $1.end, $1.side == .head ? 0 : 1) }
    var places: [TextPlace] = []
    for hunk in ordered {
      guard let last = places.last, hunk.start < last.end || hunk.end == last.start else {
        places.append(TextPlace(start: hunk.start, end: hunk.end, hunks: [hunk]))
        continue
      }
      places[places.count - 1].end = max(last.end, hunk.end)
      places[places.count - 1].hunks.append(hunk)
    }
    return places
  }

  // One run for both sides, or the head's words, then mine apart from them.
  var words: [PlacedWord] {
    let heads = hunks.filter { $0.side == .head }.flatMap(\.run)
    var mines = hunks.filter { $0.side == .mine }.flatMap(\.run)
    let isOneRange = hunks.allSatisfy { $0.start == start && $0.end == end }
    if isOneRange, let shared = Self.sharedRun(heads, mines) { return shared }

    if !heads.isEmpty && !mines.isEmpty { mines[0].isApart = true }
    return heads + mines
  }

  // The longer run where it begins with the shorter whole, or else ends with it; the shared words are in both texts.
  static func sharedRun(_ heads: [PlacedWord], _ mines: [PlacedWord]) -> [PlacedWord]? {
    let longer = heads.count < mines.count ? mines : heads
    let shorter = heads.count < mines.count ? heads : mines
    let starts = [0, longer.count - shorter.count]
    let shared = starts.first { start in
      zip(longer[start...], shorter).allSatisfy { $0.text.utf8.elementsEqual($1.text.utf8) }
    }
    guard let shared else { return nil }

    var run = longer
    for (offset, word) in shorter.enumerated() {
      run[shared + offset].head = word.head ?? run[shared + offset].head
      run[shared + offset].mine = word.mine ?? run[shared + offset].mine
    }
    return run
  }
}

// The whitespace of the result: a side's own where the other left the base's.
struct MergedGaps {
  let base: TextWords
  let head: TextWords
  let mine: TextWords

  var first: String { chosen(base: base.gaps.first, head: head.gaps.first, mine: mine.gaps.first) }

  var last: String { chosen(base: base.gaps.last, head: head.gaps.last, mine: mine.gaps.last) }

  func chosen(base: String?, head: String?, mine: String?) -> String {
    let isHeadUnmoved = (head ?? "").utf8.elementsEqual((base ?? "").utf8)
    return (isHeadUnmoved ? mine : head) ?? ""
  }

  func between(_ before: PlacedWord, _ after: PlacedWord) -> String {
    let gap = { (text: TextWords, before: Int?, after: Int?) -> String? in
      guard let before, let after, after == before + 1 else { return nil }
      return text.gaps[after]
    }
    let inHead = gap(head, before.head, after.head)
    let inMine = gap(mine, before.mine, after.mine)
    if let inHead, let inMine {
      let isHeadUnmoved = gap(base, before.base, after.base)?.utf8.elementsEqual(inHead.utf8) == true
      return isHeadUnmoved ? inMine : inHead
    }
    if let either = inHead ?? inMine { return either }

    if let index = after.head, index > 0 { return head.gaps[index] }
    if let index = after.mine, index > 0 { return mine.gaps[index] }
    if let index = before.head, index + 1 < head.words.count { return head.gaps[index + 1] }
    if let index = before.mine, index + 1 < mine.words.count { return mine.gaps[index + 1] }
    preconditionFailure("two words of a merge stand next to each other in neither text")
  }
}

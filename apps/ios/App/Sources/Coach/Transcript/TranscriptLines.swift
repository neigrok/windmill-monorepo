import Foundation

// What one cell draws: a row of the conversation, or one block of an answer.
nonisolated struct TranscriptLine<Piece: Equatable & Identifiable & Sendable>: Equatable, Identifiable where Piece.ID == String {
  enum Content: Equatable {
    case question(String)
    // `wasStreamed` where the answer came word by word.
    case block(AnswerBlock.Kind, arrivals: [TextArrival], wasStreamed: Bool)
    case footer(AnswerFooter.State)
    case piece(Piece)
  }

  let id: String
  let content: Content
  // The room it leaves above.
  let gap: CGFloat

  // Whether nothing but the fade of its last words is over since, which changes no height.
  func isFaded(from held: TranscriptLine) -> Bool {
    guard case .block(let block, _, let wasStreamed) = content, case .block(let heldBlock, _, let heldStreamed) = held.content else { return false }
    return block == heldBlock && wasStreamed == heldStreamed && gap == held.gap
  }
}

// A conversation as its cells draw it: a row that did not change keeps its lines, and new words change only the lines they reach.
nonisolated struct TranscriptLines<Piece: Equatable & Identifiable & Sendable> where Piece.ID == String {
  // What a change asks of the list: the lines to draw and measure, and those to draw at the height they have.
  struct Change: Equatable {
    var drawn: [String] = []
    var faded: [String] = []
  }

  private(set) var content = TranscriptContent<Piece>(conversation: "", asked: nil, rows: [], links: .none)
  // Every line, in order.
  private(set) var ids: [String] = []
  private var lines: [String: TranscriptLine<Piece>] = [:]
  private var idsByRow: [String: [String]] = [:]
  private var answers: [String: StreamedAnswer] = [:]

  func line(_ id: String) -> TranscriptLine<Piece>? { lines[id] }

  // Where the last row begins: a row's first line goes by the row's own id.
  var lastRow: String? { content.rows.last { !lineIds(of: $0).isEmpty }?.id }

  // Takes the conversation as it is now, and answers the lines that show something else than they did. One just opened has no `now`.
  mutating func show(_ content: TranscriptContent<Piece>, at now: TimeInterval?) -> Change {
    let held = Dictionary(uniqueKeysWithValues: self.content.rows.map { ($0.id, $0) })
    let isRelinked = content.links != self.content.links
    var change = Change()
    var above: TranscriptRow<Piece>?

    for row in content.rows {
      let gap = row.gap(below: above)
      let isSpaced = lines[row.id].map { $0.gap != gap } ?? false

      if held[row.id] != row || isSpaced || isRelinked && row.isAnswer {
        let read = readLines(row, gap: gap, links: content.links, at: now)
        for gone in lineIds(of: row).dropFirst(read.count) { lines[gone] = nil }

        for line in read where lines[line.id] != line {
          if let held = lines[line.id], line.isFaded(from: held) { change.faded.append(line.id) } else { change.drawn.append(line.id) }
          lines[line.id] = line
        }
        idsByRow[row.id] = read.map(\.id)
      }

      if !lineIds(of: row).isEmpty { above = row }
    }

    let kept = Set(content.rows.map(\.id))
    for gone in held.values where !kept.contains(gone.id) { forget(gone) }

    self.content = content
    ids = content.rows.flatMap(lineIds(of:))
    return change
  }

  private func lineIds(of row: TranscriptRow<Piece>) -> [String] { idsByRow[row.id] ?? [] }

  private mutating func forget(_ row: TranscriptRow<Piece>) {
    for id in lineIds(of: row) { lines[id] = nil }
    idsByRow[row.id] = nil
    answers[row.id] = nil
  }

  private mutating func readLines(_ row: TranscriptRow<Piece>, gap: CGFloat, links: AnswerLinks, at now: TimeInterval?) -> [TranscriptLine<Piece>] {
    switch row {
    case .question(let id, let text): return [TranscriptLine(id: id, content: .question(text), gap: gap)]
    case .footer(let id, let state): return [TranscriptLine(id: id, content: .footer(state), gap: gap)]
    case .lead(let piece), .piece(let piece): return [TranscriptLine(id: piece.id, content: .piece(piece), gap: gap)]

    case .answer(let id, let text, let growing):
      var answer = answers.removeValue(forKey: id) ?? StreamedAnswer()
      answer.update(text, growing: growing, links: links, at: now)
      answers[id] = answer

      return answer.blocks.map { block in
        TranscriptLine(id: block.id == 0 ? id : "\(id)/\(block.id)",
                       content: .block(block.kind, arrivals: answer.arrivals[block.id] ?? [], wasStreamed: answer.wasStreamed),
                       gap: block.id == 0 ? gap : block.kind.gap(below: answer.blocks[block.id - 1].kind))
      }
    }
  }
}

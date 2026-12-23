import Foundation

// A row of a conversation: its words are drawn here, one way in both rooms, and a piece, such as a card, by the room.
nonisolated enum TranscriptRow<Piece: Equatable & Identifiable & Sendable>: Equatable, Identifiable where Piece.ID == String {
  case question(id: String, text: String)
  case answer(id: String, text: String, growing: Bool)
  case footer(id: String, AnswerFooter.State)
  // What came with the question under it: its time, its photo.
  case lead(Piece)
  case piece(Piece)

  var id: String {
    switch self {
    case .question(let id, _), .answer(let id, _, _), .footer(let id, _): id
    case .lead(let piece), .piece(let piece): piece.id
    }
  }

  // The words of an answer still coming, whose next ones may wait for the batch.
  var isGrowingAnswer: Bool {
    switch self {
    case .answer(_, _, let growing): growing
    case .question, .footer, .lead, .piece: false
    }
  }

  // The row as drawn: a growing answer takes the words that came ahead of its record, and one with no words is no row.
  func drawn(_ live: LiveAnswer?) -> TranscriptRow? {
    guard case .answer(let id, let recorded, let growing) = self else { return self }
    let text = growing && live?.row == id ? live?.text ?? recorded : recorded
    return text.isEmpty ? nil : .answer(id: id, text: text, growing: growing)
  }

  func gap(below previous: TranscriptRow?) -> CGFloat {
    switch (previous, self) {
    case (nil, _), (.answer, .footer): 0
    case (.lead, .question), (.lead, .lead), (.question, .question): RoomSpace.small
    case (.question, _), (.lead, _), (_, .question), (_, .lead): TranscriptSpace.band
    case (.answer, _), (.footer, _), (.piece, _): TranscriptSpace.paragraph
    }
  }
}

// What a room has on screen. It says which conversation this is and which question just left, so the list guesses neither.
nonisolated struct TranscriptContent<Piece: Equatable & Identifiable & Sendable>: Equatable where Piece.ID == String {
  let conversation: String
  // The row of the question on its way or being answered: new, it flies from the composer to its place.
  let asked: String?
  let rows: [TranscriptRow<Piece>]
  // What the names its answers say open.
  let links: AnswerLinks

  func drawn(_ live: LiveAnswer?) -> TranscriptContent {
    TranscriptContent(conversation: conversation, asked: asked, rows: rows.compactMap { $0.drawn(live) }, links: links)
  }

  func gap(above index: Int) -> CGFloat { rows[index].gap(below: index == 0 ? nil : rows[index - 1]) }

  // Whether only the words of answers still coming differ.
  func differsInWords(from other: TranscriptContent) -> Bool {
    conversation == other.conversation && asked == other.asked && links == other.links && rows.map(\.id) == other.rows.map(\.id)
      && zip(rows, other.rows).allSatisfy { $0 == $1 || $0.isGrowingAnswer && $1.isGrowingAnswer }
  }
}

// The words of the running answer as they come, and the row they belong to.
nonisolated struct LiveAnswer: Equatable, Sendable {
  let row: String
  let text: String
}

// A conversation as its rows draw it: an answer is read again as its words or the links change, and no other is.
nonisolated struct TranscriptRows<Piece: Equatable & Identifiable & Sendable> where Piece.ID == String {
  private(set) var content = TranscriptContent<Piece>(conversation: "", asked: nil, rows: [], links: .none)
  private(set) var answers: [String: StreamedAnswer] = [:]

  // Takes the conversation as it is now, and answers the rows that show something else than they did.
  mutating func show(_ content: TranscriptContent<Piece>, at now: TimeInterval) -> [String] {
    let held = self.content
    let places = Dictionary(uniqueKeysWithValues: held.rows.indices.map { (held.rows[$0].id, $0) })
    let isRelinked = content.links != held.links
    var changed: [String] = []

    for (index, row) in content.rows.enumerated() {
      let place = places[row.id]
      let isSame = place.map { held.rows[$0] == row } ?? false
      let isSpaced = place.map { held.gap(above: $0) != content.gap(above: index) } ?? false
      var isReread = false

      if case .answer(let id, let text, let growing) = row, !isSame || isRelinked {
        let blocks = answers[id]?.blocks
        answers[id, default: StreamedAnswer()].update(text, growing: growing, links: content.links, at: now)
        isReread = answers[id]?.blocks != blocks
      }

      if !isSame || isSpaced || isReread { changed.append(row.id) }
    }

    let ids = Set(content.rows.map(\.id))
    for gone in places.keys where !ids.contains(gone) { answers[gone] = nil }

    self.content = content
    return changed
  }
}

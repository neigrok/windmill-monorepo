import Foundation
import Testing
@testable import Windmill

@Suite struct TranscriptRowsTests {
  nonisolated struct Piece: Equatable, Identifiable, Sendable { let id: String }

  static func content(_ rows: [TranscriptRow<Piece>], naming name: String) -> TranscriptContent<Piece> {
    TranscriptContent(conversation: "chat", asked: nil, rows: rows, links: AnswerLinks([.init(name: name, address: "windmill-step://a")]))
  }

  @Test func aRenamedStepRedrawsOnlyTheAnswersThatNameIt() {
    let rows: [TranscriptRow<Piece>] = [
      .question(id: "question", text: "Tie a bowline or read the wind?"), .answer(id: "both", text: "Tie a bowline.\n\nThen read the wind.", growing: false),
      .answer(id: "neither", text: "Rest first.", growing: false), .answer(id: "growing", text: "Read the wind, and ", growing: true),
    ]
    var transcript = TranscriptRows<Piece>()

    let opened = transcript.show(Self.content(rows, naming: "Tie a bowline"), at: 0)
    let read = transcript.show(Self.content(rows, naming: "Tie a bowline"), at: 1)
    let renamed = transcript.show(Self.content(rows, naming: "Read the wind"), at: 2)

    #expect(opened == ["question", "both", "neither", "growing"])
    #expect(read == [])
    #expect(renamed == ["both", "growing"])
    #expect(Self.content(rows, naming: "Read the wind").differsInWords(from: Self.content(rows, naming: "Tie a bowline")) == false)
  }

  @Test func newWordsRedrawTheirAnswerAloneAndAnAnswerGoneIsForgotten() {
    let answer = { (text: String) -> [TranscriptRow<Piece>] in
      [.question(id: "question", text: "What next?"), .answer(id: "earlier", text: "Rest.", growing: false), .answer(id: "answer", text: text, growing: true)]
    }
    var transcript = TranscriptRows<Piece>()
    _ = transcript.show(Self.content(answer("One "), naming: "Rest"), at: 0)

    let grown = transcript.show(Self.content(answer("One two "), naming: "Rest"), at: 1)
    let removed = transcript.show(Self.content(Array(answer("One two ").dropFirst(2)), naming: "Rest"), at: 2)

    #expect(grown == ["answer"])
    #expect(removed == ["answer"])
    #expect(Array(transcript.answers.keys) == ["answer"])
  }
}

import Foundation
import Testing
@testable import Windmill

@Suite struct TranscriptLinesTests {
  nonisolated struct Piece: Equatable, Identifiable, Sendable { let id: String }

  static func content(_ rows: [TranscriptRow<Piece>], naming name: String = "Rest") -> TranscriptContent<Piece> {
    TranscriptContent(conversation: "chat", asked: nil, rows: rows, links: AnswerLinks([.init(name: name, address: "windmill-step://a")]))
  }

  // Each line as the list would draw it: its id, the room above it, and its words.
  static func read(_ transcript: TranscriptLines<Piece>) -> [String] {
    transcript.ids.compactMap(transcript.line).map { line in
      let words = switch line.content {
      case .question(let text): "asked \(text)"
      case .footer: "footer"
      case .piece: "piece"
      case .block(let block, _, _): StreamedAnswerTests.lines([block]).joined()
      }
      return "\(line.id) +\(Int(line.gap)) \(words)"
    }
  }

  @Test func anAnswerIsALineABlockAndItsFirstGoesByItsOwnId() {
    var transcript = TranscriptLines<Piece>()

    _ = transcript.show(Self.content([
      .question(id: "q", text: "What next?"), .answer(id: "a", text: "# Plan\n\nRest first.\n\n- One\n- Two\n\n---", growing: false),
      .footer(id: "f", .done(copies: "", receipt: nil)), .piece(Piece(id: "card")),
    ]), at: 0)

    #expect(Self.read(transcript) == [
      "q +0 asked What next?", "a +20 h1 Plan", "a/1 +8 p Rest first.", "a/2 +16 0• One", "a/3 +8 0• Two", "a/4 +16 ---", "f +0 footer", "card +16 piece",
    ])
    #expect(transcript.lastRow == "card")
  }

  @Test func aRenamedStepRedrawsOnlyTheBlocksThatNameIt() {
    let rows: [TranscriptRow<Piece>] = [
      .question(id: "question", text: "Tie a bowline or read the wind?"), .answer(id: "both", text: "Tie a bowline.\n\nRest.\n\nThen Read the wind.", growing: false),
      .answer(id: "neither", text: "Rest first.", growing: false), .answer(id: "growing", text: "Read the wind, and ", growing: true),
    ]
    var transcript = TranscriptLines<Piece>()

    let opened = transcript.show(Self.content(rows, naming: "Tie a bowline"), at: 0)
    let read = transcript.show(Self.content(rows, naming: "Tie a bowline"), at: 1)
    let renamed = transcript.show(Self.content(rows, naming: "Read the wind"), at: 2)

    #expect(opened.drawn == ["question", "both", "both/1", "both/2", "neither", "growing"])
    #expect(read == .init())
    #expect(renamed.drawn == ["both", "both/2", "growing"])
    #expect(Self.content(rows, naming: "Read the wind").differsInWords(from: Self.content(rows, naming: "Tie a bowline")) == false)
  }

  // However long the answer above them is, new words change the block they reach, and one more as the last words of it have faded.
  @Test func aBatchChangesOnlyTheBlockItsWordsReach() {
    let settled = (0..<40).map { "Block number \($0).\n\n" }.joined()
    var transcript = TranscriptLines<Piece>()
    var text = settled + "Last "
    let show = { (transcript: inout TranscriptLines<Piece>, text: String, now: TimeInterval) in
      transcript.show(Self.content([.question(id: "q", text: "What next?"), .answer(id: "a", text: text, growing: true), .footer(id: "f", .working(nil))]), at: now)
    }
    _ = show(&transcript, text, 0)
    _ = show(&transcript, text + "words ", 1)

    let grown = (2..<100).map { batch in
      text += "words "
      return show(&transcript, text + "words ", TimeInterval(batch))
    }
    let begun = show(&transcript, text + "words last.\n\n- New ", 100)
    let over = show(&transcript, text + "words last.\n\n- New item ", 101)

    #expect(grown == Array(repeating: .init(drawn: ["a/40"]), count: 98))
    #expect(begun == .init(drawn: ["a/40", "a/41"]))
    #expect(over == .init(drawn: ["a/41"], faded: ["a/40"]))
  }

  // A paragraph becomes a table, a list, a heading or code as its marks close, and nothing above it changes or takes another id.
  @Test func markdownThatClosesChangesNothingAboveIt() {
    let text = "# Plan\n\nLift **heavy** and `rest`.\nThen:\n- One\n  - Deep\n1. First\n- [Two](https://example.com/two)\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```\nlet a\n\nlet b\n```\n> Said\n\n---\n***Done*** now."
    var transcript = TranscriptLines<Piece>()
    var ids: [String] = []
    var held: [String: String] = [:]
    var kept = true

    for end in text.indices {
      _ = transcript.show(Self.content([.answer(id: "a", text: String(text[...end]), growing: true)]), at: 0)
      let read = Dictionary(uniqueKeysWithValues: zip(transcript.ids, Self.read(transcript)))
      kept = kept && Array(transcript.ids.prefix(ids.count)) == ids && transcript.ids.count - ids.count <= 1 && ids.dropLast().allSatisfy { held[$0] == read[$0] }
      ids = transcript.ids
      held = read
    }

    #expect(kept)
    #expect(Self.read(transcript) == [
      "a +0 h1 Plan", "a/1 +8 p Lift heavy and rest.\nThen:", "a/2 +16 0• One", "a/3 +8 1• Deep", "a/4 +8 01. First", "a/5 +8 0• Two", "a/6 +20 table A,B;1,2",
      "a/7 +20 code let a\n\nlet b", "a/8 +20 > Said", "a/9 +16 ---", "a/10 +16 p Done now.",
    ])
  }

  @Test func wordsNotYetWholeMakeNoLineAndAnAnswerGoneIsForgotten() {
    let rows = { (text: String) -> [TranscriptRow<Piece>] in
      [.question(id: "q", text: "What next?"), .answer(id: "a", text: text, growing: true), .footer(id: "f", .working(nil))]
    }
    var transcript = TranscriptLines<Piece>()

    _ = transcript.show(Self.content(rows("Re")), at: 0)
    #expect(Self.read(transcript) == ["q +0 asked What next?", "f +20 footer"])

    let come = transcript.show(Self.content(rows("Rest well.\n\nThen go.")), at: 1)
    #expect(come == .init(drawn: ["a", "a/1", "f"]))
    #expect(Self.read(transcript) == ["q +0 asked What next?", "a +20 p Rest well.", "a/1 +16 p Then go.", "f +0 footer"])

    let removed = transcript.show(Self.content([.question(id: "q", text: "What next?")]), at: 2)
    #expect(removed == .init())
    #expect(transcript.ids == ["q"] && transcript.line("a") == nil && transcript.line("a/1") == nil)
  }
}

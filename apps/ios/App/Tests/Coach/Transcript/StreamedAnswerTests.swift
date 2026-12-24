import Foundation
import Testing
@testable import Windmill

@Suite struct StreamedAnswerTests {
  static func lines(_ blocks: [AnswerBlock.Kind]) -> [String] {
    blocks.map { block in
      switch block {
      case .paragraph(let text): "p \(String(text.characters))"
      case .heading(let level, let text): "h\(level) \(String(text.characters))"
      case .item(let marker, let level, let text): "\(level)\(marker) \(String(text.characters))"
      case .quote(let text): "> \(String(text.characters))"
      case .code(let text): "code \(text)"
      case .table(let header, let rows): "table " + ([header] + rows).map { $0.map { String($0.characters) }.joined(separator: ",") }.joined(separator: ";")
      case .divider: "---"
      }
    }
  }

  @Test func answerReadsIntoItsBlocks() {
    let text = """
    ## Big plan
    Start **light**.
    Then add.

    1. First step
       still the first
      - Small step
    2. Second step

    > A quiet word

    | Day | Load |
    | --- | ---: |
    | Mon | 60 \\| 70 |

    ```swift
    let a = 1

    let b = 2
    ```
    ---
    #114 stays prose
    """

    let blocks = AnswerMarkdown().blocks(in: text, growing: false)

    #expect(Self.lines(blocks) == [
      "h2 Big plan", "p Start light.\nThen add.", "01. First step\nstill the first", "1• Small step", "02. Second step", "> A quiet word",
      "table Day,Load;Mon,60 | 70", "code let a = 1\n\nlet b = 2", "---", "p #114 stays prose",
    ])
  }

  // Whatever the pieces it comes in, an answer ends as it reads whole.
  @Test func answerStreamedByCharacterEndsAsItReadsWhole() {
    let text = "# Plan\n\nLift **heavy** and `rest`.\n\n- One\n\n- Two\n  - Deep\n\n```\na\n\nb\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\nDone, [see](https://example.com)."
    var answer = StreamedAnswer()

    for end in text.indices { answer.update(String(text[..<end]), growing: true, at: 0) }
    answer.update(text, growing: false, at: 0)

    #expect(answer.blocks.map(\.kind) == AnswerMarkdown().blocks(in: text, growing: false))
  }

  @Test func halfWrittenMarksNeverShow() {
    let drawn = ["**bol", "a **", "a *it", "`co", "a [the plan](https://exa", "**bold *both", "~5 kg", "2 * 3", "snake_case", "**done** and", "**a** `b"].map {
      Self.lines(AnswerMarkdown().blocks(in: $0, growing: true)).joined()
    }

    #expect(drawn == ["p bol", "p a", "p a it", "p co", "p a the plan", "p bold both", "p ~5 kg", "p 2 * 3", "p snake_case", "p done and", "p a b"])
  }

  @Test func linesThatCannotBeToldYetWait() {
    let drawn = ["Hi\n-", "Hi\n##", "Hi\n1.", "Hi\n``", "Hi\n***", "Hi\n~~", "Hi\n\n| Day | Load |", "Hi\n\n| Day | Load |\n", "Hi\n\n| Day | Load |\n| --", "Hi\n\n- **"].map {
      Self.lines(AnswerMarkdown().blocks(in: $0, growing: true))
    }

    #expect(drawn == Array(repeating: ["p Hi"], count: 10))
  }

  @Test func whatWaitedComesOutOnceItIsToldOrTheAnswerEnds() {
    let read = { (text: String, growing: Bool) -> String in
      var answer = StreamedAnswer()
      answer.update(text, growing: growing, at: 0)
      return Self.lines(answer.blocks.map(\.kind)).joined(separator: " / ")
    }

    let told = ["Pick [ or ", "Pick [one or ", "Hi\n***\n", "Hi\n***now or ", "Hi\n~~ so ", "Hi\n| 1 |\nso ", "Hi\n| 1 |\n\n"].map { read($0, true) }
    let ended = ["Pick [", "Pick [one](https://exa", "Hi\n***", "Hi\n~~", "Hi\n| 1 |", "Hi\n| 1 |\n"].map { read($0, false) }

    #expect(told == ["p Pick [ or", "p Pick [one or", "p Hi / ---", "p Hi\nnow or", "p Hi\n~~ so", "p Hi / p | 1 |\nso", "p Hi / p | 1 |"])
    #expect(ended == ["p Pick [", "p Pick [one](https://exa", "p Hi / ---", "p Hi\n~~", "p Hi / p | 1 |", "p Hi / p | 1 |"])
  }

  @Test func onlyWhatJustArrivedFades() {
    var answer = StreamedAnswer()

    answer.update("One.", growing: true, at: 10)
    answer.update("One. Two.", growing: true, at: 10.1)
    #expect(answer.arrivals == [0: [TextArrival(offset: 0, time: 10), TextArrival(offset: 4, time: 10.1)]])

    answer.update("One. Two.\n\nThree.", growing: true, at: 10.25)
    #expect(answer.arrivals == [0: [TextArrival(offset: 0, time: 10), TextArrival(offset: 4, time: 10.1)], 1: [TextArrival(offset: 0, time: 10.25)]])

    answer.update("One. Two.\n\nThree. Four.", growing: true, at: 10.5)
    #expect(answer.arrivals == [1: [TextArrival(offset: 6, time: 10.5)]])

    answer.update("One. Two.\n\nThree.", growing: false, at: 11)
    #expect(answer.arrivals.isEmpty)
  }

  @Test func wordStillArrivingWaitsForItsEnd() {
    let shown = ["Lift hea", "Lift heavy ", "Lift heavy.", "Lift [", "Lift [one](ht", "https://example.com/a/long/address"].map(StreamedAnswer.wholeWords)

    #expect(shown == ["Lift ", "Lift heavy ", "Lift heavy.", "Lift ", "Lift [one](ht", "https://example.com/a/long/address"])
  }

  @Test func answerFirstSeenWholeNeverFades() {
    var answer = StreamedAnswer()
    var running = StreamedAnswer()

    answer.update("An old answer", growing: false, at: 10)
    running.update("Half an answer, ", growing: true, at: nil)
    let opened = running.arrivals
    running.update("Half an answer, and more ", growing: true, at: 10)

    #expect(answer.arrivals.isEmpty && opened.isEmpty)
    #expect(running.arrivals == [0: [TextArrival(offset: 15, time: 10)]])
  }

  // Names that hold marks, begin alike, stand inside one another or spell an accent the other way are links wherever an answer
  // says them, but for names of under three characters and those in a code block or in a link of Coach's own.
  @Test func theIndexFindsTheSameNames() {
    let names = ["CI/CD pipeline", "M1: first page", "M1: second page", "T-2 floor", "Don't break the build", "Caf\u{E9} visit", "Sail", "Sail at night", "night watch", "Go"]
    let links = AnswerLinks(names.enumerated().map { .init(name: $0.element, address: "windmill-step://\($0.offset)") })
    let text = """
    ## M1: second page
    Go with **CI/CD pipeline**, then M1: first page. Don't break the build!

    - A Cafe\u{301} visit, then Sail at night
    - [Sail at night watch](https://example.com), then Sail [at night](https://example.com)

    ```
    T-2 floor
    ```

    | Step | Next |
    | --- | --- |
    | `T-2 floor` | Sail, M1: third page |
    """

    let texts = AnswerMarkdown(links: links).blocks(in: text, growing: false).flatMap { block -> [AttributedString] in
      switch block {
      case .paragraph(let text), .heading(_, let text), .item(_, _, let text), .quote(let text): [text]
      case .table(let header, let rows): header + rows.flatMap(\.self)
      case .code, .divider: []
      }
    }
    let linked = texts.flatMap { text in text.runs.compactMap { run in run.link.map { "\(String(text[run.range].characters)) \($0.absoluteString)" } } }

    #expect(linked == [
      "M1: second page windmill-step://2", "CI/CD pipeline windmill-step://0", "M1: first page windmill-step://1", "Don't break the build windmill-step://4",
      "Cafe\u{301} visit windmill-step://5", "Sail at night windmill-step://7", "Sail at night watch https://example.com", "Sail windmill-step://6",
      "at night https://example.com", "T-2 floor windmill-step://3", "Sail windmill-step://6",
    ])
  }

  // An address is made for a name that was found, and for no other.
  @Test func anAnswerWithNoNameMakesNoAddress() {
    let links = AnswerLinks((0..<1_000).map { .init(name: "Step number \($0)", address: "windmill-step://\($0)") })

    let mentions = ["Rest well, step by step.", "Step number 40, then step number 41."].map { text in
      links.mentions(in: AttributedString(text)).map(\.address)
    }

    #expect(mentions == [[], ["windmill-step://40"]])
  }
}

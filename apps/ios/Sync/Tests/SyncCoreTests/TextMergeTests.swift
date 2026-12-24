import SyncCore
import SyncTesting
import Testing

// §6.11 over random texts: a script is shortest and rebuilds its target, and a merge keeps every word (INV-12).
struct TextMergeTests {
  static let vocabulary = ["a", "b", "c", "dd", " ", "  ", "\n", "\t "]

  func randomText(_ draws: inout SeededRandom) -> String {
    (0..<Int(draws.next() % 13)).map { _ in Self.vocabulary[Int(draws.next() % UInt64(Self.vocabulary.count))] }.joined()
  }

  func words(_ text: String) -> [String] {
    TextMerge.tokens(text).filter { !TextWhitespace.isBlank($0) }
  }

  func counts(_ words: [String]) -> [String: Int] {
    words.reduce(into: [:]) { $0[$1, default: 0] += 1 }
  }

  @Test func aScriptRebuildsItsTargetWithTheFewestChanges() {
    var draws = SeededRandom(seed: 11)
    for _ in 0..<400 {
      let from = words(randomText(&draws))
      let to = words(randomText(&draws))
      let steps = EditScript(from: from, to: to).steps

      #expect(steps.filter { $0.change != .delete }.map(\.word) == to)
      #expect(steps.filter { $0.change != .insert }.map(\.word) == from)
      #expect(steps.filter { $0.change != .keep }.count == from.count + to.count - 2 * longestCommonSubsequence(from, to))
    }
  }

  func longestCommonSubsequence(_ a: [String], _ b: [String]) -> Int {
    var lengths = [[Int]](repeating: [Int](repeating: 0, count: b.count + 1), count: a.count + 1)
    for i in a.indices.reversed() {
      for j in b.indices.reversed() {
        lengths[i][j] = a[i] == b[j] ? lengths[i + 1][j + 1] + 1 : max(lengths[i + 1][j], lengths[i][j + 1])
      }
    }
    return lengths[0][0]
  }

  // The word tables also reach the gap of two words that stand together in neither text, which the merge holds unreachable.
  @Test func aMergeKeepsEveryWordASidePutInAndEveryWordNeitherSideDeleted() {
    var draws = SeededRandom(seed: 12)
    for _ in 0..<20_000 {
      let base = randomText(&draws)
      let head = randomText(&draws)
      let mine = randomText(&draws)
      let merged = counts(words(TextMerge.diff3(base: base, head: head, mine: mine).text))

      let headSteps = EditScript(from: words(base), to: words(head)).steps
      let mineSteps = EditScript(from: words(base), to: words(mine)).steps
      let keptByHead = headSteps.filter { $0.change != .insert }.map { $0.change == .keep }
      let keptByMine = mineSteps.filter { $0.change != .insert }.map { $0.change == .keep }
      let keptByBoth = zip(words(base), zip(keptByHead, keptByMine)).filter { $0.1.0 && $0.1.1 }.map(\.0)
      for steps in [headSteps, mineSteps] {
        let expected = counts(steps.filter { $0.change == .insert }.map(\.word) + keptByBoth)
        let missing = expected.filter { merged[$0.key, default: 0] < $0.value }
        #expect(missing.isEmpty, "\(base.debugDescription) / \(head.debugDescription) / \(mine.debugDescription)")
      }
    }
  }

  @Test func aSideThatChangedNothingTakesTheOther() {
    var draws = SeededRandom(seed: 13)
    for _ in 0..<2_000 {
      let base = randomText(&draws)
      let edited = randomText(&draws)

      let answers = [
        TextMerge.diff3(base: base, head: edited, mine: base), TextMerge.diff3(base: base, head: base, mine: edited),
        TextMerge.diff3(base: base, head: edited, mine: edited),
      ]
      #expect(answers.map(\.text) == [edited, edited, edited], "\(base.debugDescription) / \(edited.debugDescription)")
      #expect(answers.map(\.conflict) == [false, false, false])
    }
  }
}

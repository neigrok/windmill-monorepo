import Foundation
import Testing
import GymDomain
@testable import Windmill

@Suite struct ChangeFieldTests {
  // Every kind of line, with each value that is a word, a number that takes one or a mark of its own.
  func fields() -> [ProposalDiff.Field] {
    let straight = Array(repeating: SetTarget(reps: 10, weightKg: 60), count: 3), open = Array(repeating: SetTarget(), count: 3)
    let varied = [SetTarget(reps: 5, weightKg: 82.5), SetTarget(reps: 1)]
    return [
      .name(.changed(from: "Push A", to: "Push Day")),
      .order(.changed(from: 3, to: 1)),
      .sets(.changed(from: 3, to: 4)),
      .reps(.changed(from: 8, to: nil)),
      .load(.changed(from: nil, to: 16), each: true),
      .load(.same(82.5), each: false),
      .target(.changed(from: [], to: straight), each: false),
      .target(.changed(from: open, to: varied), each: false),
      .set(4, .new(SetTarget(reps: 8)), each: false),
      .set(5, .gone(SetTarget()), each: false),
      .rest(.changed(from: nil, to: 90)),
      .rest(.changed(from: 90, to: 120)),
    ]
  }

  func words(_ fields: [ProposalDiff.Field], in language: String) -> [[String]] {
    let locale = Locale(app: language, preferred: [language], current: Locale(identifier: language))
    return fields.map { ChangeField($0, locale: locale) }.map { [$0.label, $0.sides.before, $0.sides.after].compactMap(\.self) }
  }

  @Test func everyLineOfAChangeReadsAsTheCardWritesItInEnglish() {
    #expect(words(fields(), in: "en") == [
      ["Name", "Push A", "Push Day"],
      ["Order", "3rd", "1st"],
      ["Sets", "3", "4"],
      ["Reps", "8", "Max"],
      ["Load", "Last time", "16 kg each"],
      ["Load", "82.5 kg", "82.5 kg"],
      ["Target", "None", "3 × 10 at 60 kg"],
      ["Target", "3 × Max", "5 × 82.5 kg, 1 rep"],
      ["Set 4", "8 reps"],
      ["Set 5", "Max reps"],
      ["Rest", "Default", "90 s"],
      ["Rest", "90 s", "2 min"],
    ])
  }

  // What a language writes as English does is listed whole, so a line left in English shows here.
  @Test func everyLineOfAChangeReadsInTheAppsLanguage() {
    let english = words(fields(), in: "en")
    let sameAsEnglish = ["de", "es", "fr", "pt-BR", "ru", "bn", "id"].map { language in
      let same = zip(words(fields(), in: language), english).flatMap { line, english in zip(line, english).filter { $0 == $1 }.map(\.0) }
      return ([language] + Set(same).subtracting(["Push A", "Push Day", "3", "4", "8"]).sorted()).joined(separator: " | ")
    }
    #expect(sameAsEnglish == ["de | Name", "es | 2 min | 8 reps | 90 s | Reps", "fr | 2 min | 3 × Max | 90 s | Max", "pt-BR | 2 min | 90 s | Reps", "ru", "bn | 82.5 kg",
                              "id | Set 4 | Set 5 | Target"])
    #expect(words(fields(), in: "de") == [
      ["Name", "Push A", "Push Day"],
      ["Reihenfolge", "3", "1"],
      ["Sätze", "3", "4"],
      ["Wdh.", "8", "Max."],
      ["Gewicht", "Letztes Mal", "16 kg je Hantel"],
      ["Gewicht", "82,5 kg", "82,5 kg"],
      ["Vorgabe", "Keine", "3 × 10 mit 60 kg"],
      ["Vorgabe", "3 × Max.", "5 × 82,5 kg, 1 Wdh."],
      ["Satz 4", "8 Wdh."],
      ["Satz 5", "Max. Wdh."],
      ["Pause", "Standard", "90 Sek."],
      ["Pause", "90 Sek.", "2 Min."],
    ])
    #expect(words(fields(), in: "bn") == [
      ["নাম", "Push A", "Push Day"],
      ["ক্রম", "3", "1"],
      ["সেট", "3", "4"],
      ["রেপ", "8", "সর্বোচ্চ"],
      ["ওজন", "গতবার", "16 kg (প্রতিটি)"],
      ["ওজন", "82.5 kg", "82.5 kg"],
      ["লক্ষ্য", "নেই", "3 × 10, ওজন 60 kg"],
      ["লক্ষ্য", "3 × সর্বোচ্চ", "5 × 82.5 kg, 1 রেপ"],
      ["সেট 4", "8 রেপ"],
      ["সেট 5", "সর্বোচ্চ রেপ"],
      ["বিশ্রাম", "ডিফল্ট", "90 সে."],
      ["বিশ্রাম", "90 সে.", "2 মি."],
    ])
  }

  // Loads are written to the hundredth, and a line is changed where its words are.
  @Test func aLoadThatReadsTheSameOnBothSidesDidNotChange() {
    #expect(ChangeField(.load(.changed(from: 82.5, to: 82.5004), each: false)).sides == .same("82.5 kg"))
    #expect(ChangeField(.load(.changed(from: 82.5, to: 82.51), each: false)).sides == .changed(from: "82.5 kg", to: "82.51 kg"))
  }

  @Test func aLineIsSpokenByWhatBecameOfIt() {
    #expect([ChangeField("Load", .changed(from: "82.5 kg", to: "90 kg")), ChangeField("Load", .same("90 kg")), ChangeField("Load", .new("90 kg")),
             ChangeField("Load", .gone("90 kg"))].map(\.spoken) == ["Load, 82.5 kg to 90 kg", "Load, 90 kg", "Load, 90 kg", "Load, 90 kg, removed"])
  }
}

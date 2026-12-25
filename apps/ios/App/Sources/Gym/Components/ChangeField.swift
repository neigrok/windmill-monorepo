import SwiftUI
import GymDomain

// One line of a change as a card draws it and VoiceOver says it: its label, and the words on its two sides. A proposal's line
// takes its words here, from the domain's values; a card with a line of its own, a movement's equipment, brings them.
nonisolated struct ChangeField: Equatable {
  let label: String
  let sides: ProposalDiff.Sides<String>

  init(_ label: String, _ sides: ProposalDiff.Sides<String>) { self.label = label; self.sides = sides }
}

extension ChangeField {
  // In a locale's language: *Load  Last time → 16 kg each*, *Target  None → 3 × 10 at 60 kg*, *Set 3  8 reps*, *Order  3rd → 1st*.
  nonisolated init(_ field: ProposalDiff.Field, locale: Locale = .app) {
    let load = { (kg: Double, each: Bool) in
      let weight = GymReadout.weight(kg, locale: locale)
      let words: LocalizedStringResource = each
        ? LocalizedStringResource("\(weight) kg each", comment: "A load read per dumbbell, two lifted: 16 kg each") : "\(weight) kg"
      return words.text(in: locale)
    }
    let reps = { (reps: Int?) in
      reps.map(String.init) ?? LocalizedStringResource("Max", comment: "A rep target with no fixed number: as many reps as the set allows").text(in: locale)
    }
    let set = { (set: SetTarget, each: Bool) in
      if let kg = set.weightKg { return reps(set.reps) + Readout.times + load(kg, each) }
      guard let count = set.reps else {
        return LocalizedStringResource("Max reps").text(in: locale)
      }
      return GymCount.of(count, .rep, locale: locale)
    }

    let label: LocalizedStringResource
    switch field {
    case .name(let names):
      label = "Name"
      sides = names
    case .order(let places):
      label = "Order"
      sides = places.map { GymReadout.place($0, locale: locale) }
    case .sets(let counts):
      label = "Sets"
      sides = counts.map(String.init)
    case .reps(let targets):
      label = "Reps"
      sides = targets.map(reps)
    case .load(let loads, let each):
      label = LocalizedStringResource("Load", comment: "The weight a set lifts")
      sides = loads.map { kg in
        kg.map { load($0, each) }
          ?? LocalizedStringResource("Last time", comment: "A set's load, where the plan leaves it to last time's: Load, Last time").text(in: locale)
      }
    case .target(let targets, let each):
      label = LocalizedStringResource("Target", comment: "What a routine asks of a movement: its sets, reps and load, 3 × 10 at 60 kg")
      sides = targets.map { sets in
        guard let first = sets.first else {
          return LocalizedStringResource("change-field.no-target", defaultValue: "None", comment: "Beside Target: the routine sets none for the movement").text(in: locale)
        }
        guard SetTarget.straight(sets) else { return sets.map { set($0, each) }.joined(separator: ", ") }
        guard let kg = first.weightKg else { return String(sets.count) + Readout.times + reps(first.reps) }
        return LocalizedStringResource("\(sets.count) × \(reps(first.reps)) at \(load(kg, each))",
                                       comment: "A movement's target: its sets, the reps of each, and the load with its unit, 3 × 10 at 60 kg").text(in: locale)
      }
    case .set(let number, let targets, let each):
      label = LocalizedStringResource("Set \(String(number))", comment: "A set by its place: Set 3")
      sides = targets.map { set($0, each) }
    case .rest(let rests):
      label = LocalizedStringResource("Rest", comment: "The rest between sets")
      sides = rests.map { seconds in
        guard let seconds else { return LocalizedStringResource("Default", comment: "A rest choice: the rest the app sets by default").text(in: locale) }
        let words: LocalizedStringResource = seconds >= 120 && seconds % 60 == 0
          ? LocalizedStringResource("\(seconds / 60) min", comment: "A rest in whole minutes: 2 min")
          : LocalizedStringResource("\(seconds) s", comment: "A rest in seconds: 90 s")
        return words.text(in: locale)
      }
    }
    self.label = label.text(in: locale)
  }

  // *~~82.5 kg~~ → 90 kg*: the old value struck in ink-dim, the new one semibold; a value that stays is plain ink-dim, a new
  // one semibold, a gone one struck.
  func value(dimmed: Bool) -> Text {
    let old = { (words: String) in Text(words).strikethrough().foregroundStyle(GymPalette.inkDim) }
    let new = { (words: String) in Text(words).fontWeight(.semibold).foregroundStyle(dimmed ? GymPalette.inkDim : GymPalette.ink) }
    switch sides {
    case .changed(let before, let after):
      return old(before) + Text("  ") + Text(Image(systemName: "arrow.right")).font(.footnote).foregroundStyle(GymPalette.inkFaint) + Text("  ") + new(after)
    case .same(let words): return Text(words).foregroundStyle(GymPalette.inkDim)
    case .new(let after): return new(after)
    case .gone(let before): return old(before)
    }
  }

  nonisolated var spoken: String {
    switch sides {
    case .changed(let before, let after): String(localized: "\(label), \(before) to \(after)", comment: "A field read aloud: Load, 82.5 kg to 90 kg")
    case .same(let words), .new(let words): "\(label), \(words)"
    case .gone(let before): String(localized: "\(label), \(before), removed", comment: "A field read aloud: Load, 82.5 kg, removed")
    }
  }
}

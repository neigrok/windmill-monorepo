import Foundation
import Testing
import DomainKit
import GymDomain
@testable import Windmill

@Suite struct GymFormatTests {
  func formatter(today: String = "2026-10-14", offsetSeconds: Int = 0, locale: String = "en_US") -> GymDate {
    let day = LocalDay(today)!
    let noon = Instant(ms: Int64(LocalDay("1970-01-01")!.days(until: day)) * 86_400_000 + 43_200_000 - Int64(offsetSeconds) * 1_000)
    return GymDate(Moment(now: noon, zone: FixedZone(offsetSeconds: offsetSeconds)), locale: Locale(identifier: locale))
  }

  @Test func theDayFormsNameTodayYesterdayAndTheYearOnlyWhenItIsAnotherOne() {
    let dates = formatter()
    #expect([dates.day(LocalDay("2026-10-14")!), dates.day(LocalDay("2026-10-13")!), dates.day(LocalDay("2026-09-23")!),
             dates.day(LocalDay("2025-09-23")!)] == ["Today", "Yesterday", "Sep 23", "Sep 23, 2025"])
    #expect([dates.day(LocalDay("2026-10-14")!, inSentence: true), dates.day(LocalDay("2026-10-13")!, inSentence: true),
             dates.day(LocalDay("2026-09-23")!, inSentence: true)] == ["today", "yesterday", "Sep 23"])
    #expect([dates.rowDay(LocalDay("2026-10-14")!), dates.rowDay(LocalDay("2026-09-23")!)] == ["Wed 14", "Wed 23"])
    #expect([dates.subtitle(LocalDay("2026-09-23")!), dates.subtitle(LocalDay("2025-09-23")!)] == ["Wed, Sep 23", "Tue, Sep 23, 2025"])
    #expect([dates.month(LocalDay("2026-09-23")!), dates.month(LocalDay("2025-09-23")!)] == ["September", "September 2025"])
    let newYear = formatter(today: "2026-01-01")
    #expect([newYear.day(LocalDay("2025-12-31")!), newYear.day(LocalDay("2025-12-30")!), newYear.subtitle(LocalDay("2025-12-30")!)]
            == ["Yesterday", "Dec 30, 2025", "Tue, Dec 30, 2025"])
  }

  @Test func aSpanKeepsItsFirstDayAndBothTimesAcrossMidnight() {
    let dates = formatter()
    #expect(dates.span(Instant(ms: 1_790_164_800_000), Instant(ms: 1_790_167_500_000)) == "Wed, Sep 23 · 12:00\u{2009}–\u{2009}12:45\u{202F}PM")
    #expect(dates.span(Instant(ms: 1_791_848_580_000), Instant(ms: 1_791_850_800_000)) == "Mon, Oct 12 · 11:43\u{202F}PM – 12:20\u{202F}AM")
    #expect(dates.span(Instant(ms: 1_790_164_800_000), nil) == "Wed, Sep 23 · 12:00\u{202F}PM")
    #expect(dates.time(Instant(ms: 1_791_848_580_000)) == "11:43\u{202F}PM")
  }

  @Test func aMomentJoinsItsDayAndItsTimeWithTheYearOnlyWhenItIsAnotherOne() {
    let dates = formatter()
    let today = Instant(ms: 1_792_003_320_000), yesterday = Instant(ms: 1_791_934_980_000)
    let september = Instant(ms: 1_790_448_120_000), lastYear = Instant(ms: 1_758_912_120_000)
    #expect([dates.dayAndTime(today), dates.dayAndTime(yesterday), dates.dayAndTime(september), dates.dayAndTime(lastYear)]
            == ["Today · 6:42\u{202F}PM", "Yesterday · 11:43\u{202F}PM", "Sep 26 · 6:42\u{202F}PM", "Sep 26, 2025 · 6:42\u{202F}PM"])
    #expect([dates.dayAndTime(today, inSentence: true), dates.dayAndTime(yesterday, inSentence: true),
             dates.dayAndTime(september, inSentence: true)]
            == ["today · 6:42\u{202F}PM", "yesterday · 11:43\u{202F}PM", "Sep 26 · 6:42\u{202F}PM"])
    #expect(formatter(offsetSeconds: 36_000).dayAndTime(yesterday) == "Today · 9:43\u{202F}AM")
    #expect(formatter(locale: "en_GB").dayAndTime(september) == "26 Sep · 18:42")
  }

  @Test func anInstantIsReadOnTheDayItsZonePutsItIn() {
    let east = formatter(offsetSeconds: 36_000), evening = Instant(ms: 1_790_193_600_000)
    #expect([east.rowDay(evening), east.day(evening), east.subtitle(evening), east.time(evening)]
            == ["Thu 24", "Sep 24", "Thu, Sep 24", "6:00\u{202F}AM"])
    #expect(east.span(Instant(ms: 1_791_848_580_000), Instant(ms: 1_791_850_800_000)) == "Tue, Oct 13 · 9:43\u{2009}–\u{2009}10:20\u{202F}AM")
  }

  @Test @MainActor func aCountTakesEnglishPluralsAndTheAppLocalesDigits() {
    let thousands = 1234.formatted(.number.locale(.app))
    #expect([0, 1, 2, 21, 1234].map { GymCount.of($0, .set) } == ["0 sets", "1 set", "2 sets", "21 sets", "\(thousands) sets"])
    #expect([1, 5].map { GymCount.of($0, .weighIn) } == ["1 weigh-in", "5 weigh-ins"])
    #expect([0, 1, 3].map { WorkoutClocks.spoken(Int64($0) * 3_661_000) } == ["0 seconds", "1 hour, 1 minute, 1 second", "3 hours, 3 minutes, 3 seconds"])
    #expect([1, 21].map { WorkoutRack.spokenLog(82.5, reps: $0) } == ["Log set, 82.5 kilograms, 1 rep", "Log set, 82.5 kilograms, 21 reps"])
    #expect([1, 1234].map { DestructiveQuestion.workoutMessage(sets: $0) }
            == ["This deletes the workout and its 1 set. You can’t undo this.", "This deletes the workout and its \(thousands) sets. You can’t undo this."])
  }

  // In English the room's readout reads exactly as GymDomain's; in another language its numbers and words are that
  // language's. The shared readout stays the vectors' English.
  @Test func theReadoutReadsAsTheSharedOneInEnglishAndInTheAppsLanguageElsewhere() {
    let english = Locale.app.language.languageCode == "en"
    let loads = [72.5, 100, 72.25, 102.256, -5, 0, -0.0, 1_000.5, 12_500, .nan, .infinity]
    let sets = [[], [SetTarget(reps: 5, weightKg: 100)], Array(repeating: SetTarget(reps: 5, weightKg: 100), count: 3),
                [SetTarget(reps: 5, weightKg: 60), SetTarget(reps: 8, weightKg: 72.5)], [SetTarget(reps: 5, weightKg: 72.5), SetTarget(reps: nil, weightKg: nil)],
                [SetTarget(reps: nil, weightKg: nil)], [SetTarget(reps: 3, weightKg: nil), SetTarget(reps: 3, weightKg: 40)]]
    if english {
      #expect(loads.map { GymReadout.weight($0) } == loads.map { Readout.weight($0) })
      #expect(loads.filter(\.isFinite).map { GymReadout.ladder($0) } == loads.filter(\.isFinite).map { WeightLadder.labels($0) })
      #expect(sets.map { GymReadout.target($0) } == sets.map { Readout.target($0) })
      #expect(sets.flatMap { $0 }.map(GymReadout.setTarget) == sets.flatMap { $0 }.map(Readout.setTarget))
      #expect(sets.flatMap { $0 }.map(GymReadout.shortSetTarget) == sets.flatMap { $0 }.map(Readout.shortSetTarget))
      #expect([1, 59_999, 2_700_000, 3_900_000, 36_000_000].map { GymReadout.duration($0) } == [1, 59_999, 2_700_000, 3_900_000, 36_000_000].map { Readout.duration($0) })
      #expect([0, 1, 3, 40].map { GymReadout.ago(Instant(ms: 1_790_424_000_000 - Int64($0) * 86_400_000), now: Instant(ms: 1_790_424_000_000), zone: FixedZone(offsetSeconds: 0)) }
              == [0, 1, 3, 40].map { Readout.ago(days: $0) })
      #expect([102.26, 82.4].map { GymReadout.estimate($0) } == [102.26, 82.4].map { Readout.estimate($0) })
      #expect(GymReadout.noRoutine == Readout.noRoutine && GymReadout.open == Readout.openTarget)
      for (equipment, count) in [("dumbbell", 2), ("dumbbell", 1), ("barbell", 1), ("bodyweight", 1), ("machine", 1), ("cable", 1), ("kettlebell", 1), ("other", 1), ("hammer", 1)] {
        #expect(GymReadout.loadUnit(equipment: equipment, loadCount: count) == Readout.loadUnit(equipment: equipment, loadCount: count))
      }
    }
    let german = Locale(identifier: "de_DE@numbers=latn")
    #expect([72.5, 100, -2.5, 12_500.25].map { GymReadout.weight($0, locale: german) } == ["72,5", "100", "−2,5", "12500,25"])
    let now = Instant(ms: 1_790_424_000_000)
    #expect([0, 1, 3].map { GymReadout.ago(Instant(ms: now.ms - Int64($0) * 86_400_000), now: now, zone: FixedZone(offsetSeconds: 0), locale: german) }
            == ["heute", "gestern", "vor 3 Tagen"])
  }

  @Test func theFormsFollowThePersonsLocale() {
    let british = formatter(locale: "en_GB"), german = formatter(locale: "de_DE")
    #expect([british.rowDay(LocalDay("2026-09-23")!), british.day(LocalDay("2026-09-23")!), british.subtitle(LocalDay("2025-09-23")!),
             british.span(Instant(ms: 1_791_848_580_000), Instant(ms: 1_791_850_800_000))]
            == ["Wed 23", "23 Sep", "Tue, 23 Sep 2025", "Mon 12 Oct · 23:43 – 00:20"])
    #expect([german.day(LocalDay("2026-09-23")!), german.subtitle(LocalDay("2026-09-23")!),
             german.span(Instant(ms: 1_790_164_800_000), Instant(ms: 1_790_167_500_000))]
            == ["23. Sept.", "Mi. 23. Sept.", "Mi. 23. Sept. · 12:00–12:45"])
    // A line that starts with a weekday or month starts with a capital, where the language's names are lowercase.
    let french = formatter(locale: "fr_FR"), russian = formatter(locale: "ru_RU")
    #expect([french.rowDay(LocalDay("2026-10-28")!), french.subtitle(LocalDay("2026-10-28")!), french.month(LocalDay("2026-10-28")!),
             french.monthTick(LocalDay("2026-08-28")!), french.day(LocalDay("2026-10-20")!)]
            == ["Mer. 28", "Mer. 28 oct.", "Octobre", "Août", "20 oct."])
    #expect([russian.subtitle(LocalDay("2026-10-28")!), russian.month(LocalDay("2026-10-28")!)] == ["Ср, 28 окт.", "Октябрь"])
  }
}

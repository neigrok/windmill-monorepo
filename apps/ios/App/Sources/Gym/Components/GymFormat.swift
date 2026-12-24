import SwiftUI
import DomainKit
import GymDomain

// The room's counted things, each a plural message in the String Catalog: *1 set*, *3 sets*.
nonisolated enum GymCount {
  enum Noun { case set, rep, movement, workout, week, routine, note, weighIn, customMovement, change, suggestedChange, moreChange }

  static func of(_ count: Int, _ noun: Noun, locale: Locale = .app) -> String {
    let words: LocalizedStringResource = switch noun {
    case .set: "\(count) sets"
    case .rep: "\(count) reps"
    case .movement: "\(count) movements"
    case .workout: "\(count) workouts"
    case .week: "\(count) weeks"
    case .routine: "\(count) routines"
    case .note: "\(count) notes"
    case .weighIn: "\(count) weigh-ins"
    case .customMovement: "\(count) custom movements"
    case .change: "\(count) changes"
    case .suggestedChange: "\(count) suggested changes"
    case .moreChange: "\(count) more changes"
    }
    return words.text(in: locale)
  }
}

// The log's numbers and words as the app's language writes them. GymDomain's `Readout` spells the same things in English for
// the shared vectors; the room draws these instead, the same text in English: *72.5 × 5*, *3 × 5–max · 60–last*, *kg each*.
nonisolated enum GymReadout {
  // A load on the ladder's grid, its zeros dropped and its minus U+2212, in the locale's digits and mark: *72,5*, *−5*. A
  // load that is not finite, or so large the shared readout writes it in exponent form, reads as the shared readout writes it.
  static func weight(_ kg: Double, locale: Locale = .app) -> String {
    let shared = Readout.weight(kg)
    guard kg.isFinite, !shared.contains("e") else { return shared }
    let value = WeightLadder.round(kg) + 0
    return value.formatted(.number.precision(.fractionLength(0...2)).grouping(.never).locale(locale)).replacingOccurrences(of: "-", with: "−")
  }

  // A set's numbers, the load then the reps, as every ledger and summary spells them.
  static func effort(load: String, reps: String) -> String { load + Readout.times + reps }
  static func effort(weightKg: Double, reps: Int) -> String { effort(load: weight(weightKg), reps: String(reps)) }

  static func estimatedWeight(_ e1rm: Double) -> String { weight(GymEstimate.stated(e1rm)) }
  static func estimate(_ e1rm: Double) -> String {
    String(localized: "e1RM \(estimatedWeight(e1rm))", comment: "An estimated one-rep max: e1RM 102.5")
  }

  static var noRoutine: String { String(localized: "Free workout", comment: "A workout's name when it began from no routine") }
  static var open: String {
    String(localized: "gym-readout.open", defaultValue: "open", comment: "A plan that sets no targets, as a line reads it: plan open")
  }
  static var max: String {
    String(localized: "gym-readout.max", defaultValue: "max", comment: "A rep target a plan leaves open, as many as the lifter can: 100 × max, 5–max")
  }
  static var last: String {
    String(localized: "gym-readout.last", defaultValue: "last", comment: "A load a plan leaves to last time's: last × 5, 60–last")
  }

  static func repTarget(_ reps: Int?) -> String { reps.map(String.init) ?? max }
  static func setTarget(_ set: SetTarget) -> String { effort(load: set.weightKg.map { weight($0) } ?? last, reps: repTarget(set.reps)) }
  // The same set tight, as a varied scheme's sequence reads it: *16×10*, *last×max*.
  static func shortSetTarget(_ set: SetTarget) -> String { "\(set.weightKg.map { weight($0) } ?? last)×\(repTarget(set.reps))" }

  // A scheme: its sets times their reps, then their load; a column whose sets disagree reads as a range, up to *max* or
  // *last* where any set leaves it open: *3 × 5*, *4 × 5–8 · 60–72.5*, *2 × 5–max · 72.5–last*.
  static func target(_ sets: [SetTarget]?) -> String {
    guard let sets, !sets.isEmpty else { return open }
    let reps = sets.compactMap(\.reps), loads = sets.compactMap(\.weightKg).map(WeightLadder.round)
    let repColumn = reps.min().map { low in
      reps.count < sets.count ? "\(low)–\(max)" : low == reps.max()! ? String(low) : "\(low)–\(reps.max()!)"
    } ?? max
    let loadColumn = loads.min().map { low in
      " · " + (loads.count < sets.count ? "\(weight(low))–\(last)" : low == loads.max()! ? weight(low) : "\(weight(low))–\(weight(loads.max()!))")
    } ?? ""
    return "\(sets.count) × \(repColumn)\(loadColumn)"
  }

  // The basis a movement's load is read in: *kg total* on a barbell, *kg each* on two dumbbells, *kg added* to the body.
  static func loadUnit(equipment: String?, loadCount: Int) -> String {
    switch Equipment(equipment) {
    case .dumbbell where loadCount == 2: String(localized: "kg each", comment: "A load read per dumbbell, two lifted: 16 kg each")
    case .barbell: String(localized: "kg total", comment: "A load read as the whole bar with its plates: 100 kg total")
    case .bodyweight: String(localized: "kg added", comment: "A load added to the body's own weight: 10 kg added")
    default: String(localized: "kg", comment: "The kilogram unit")
    }
  }

  // A movement's place in its routine: *3rd* in English, a bare *3* elsewhere, where an ordinal takes the gender of its noun.
  static func place(_ place: Int, locale: Locale = .app) -> String {
    guard locale.language.languageCode == .english else { return String(place) }
    let ordinal = NumberFormatter()
    ordinal.locale = locale; ordinal.numberStyle = .ordinal
    return ordinal.string(from: place as NSNumber) ?? String(place)
  }

  // The rack's four steps, down then up, on the ladder's grid: *−2.5 −1 +1 +2.5*.
  static func ladder(_ kg: Double) -> [String] {
    let down = WeightLadder.steps(magnitude: abs(kg), lightening: kg > 0), up = WeightLadder.steps(magnitude: abs(kg), lightening: kg < 0)
    return ["−" + weight(down.large), "−" + weight(down.small), "+" + weight(up.small), "+" + weight(up.large)]
  }

  // How long a workout lasted, to the minute and at least one: *45m*, *1h 05m*.
  static func duration(_ milliseconds: Int64) -> String {
    let minutes = Swift.max(1, milliseconds / 60_000)
    if minutes < 60 { return String(localized: "\(minutes)m", locale: .app, comment: "A workout's length under an hour, in minutes: 45m") }
    return String(localized: "\(minutes / 60)h \(String(format: "%02lld", minutes % 60))m", locale: .app,
                  comment: "A workout's length past an hour, in hours and two-digit minutes: 1h 05m")
  }

  // How much of the length a note may have its words take: *412 of 500*. It counts bytes, which are no word for a person.
  static func length(_ bytes: Int, of limit: Int) -> String {
    String(localized: "gym-readout.length", defaultValue: "\(bytes) of \(limit)", locale: .app,
           comment: "How much of the length a note may have is taken, under its field: 412 of 500")
  }

  // When something last happened, counted in the calendar's days: *today*, *yesterday*, *3 days ago*, inside a sentence.
  static func ago(_ instant: Instant, now: Instant, zone: any Zone, locale: Locale = .app) -> String {
    let days = Swift.max(0, LocalDay(instant, in: zone).days(until: LocalDay(now, in: zone)))
    let relative = RelativeDateTimeFormatter()
    relative.locale = locale; relative.calendar = locale.calendar
    relative.dateTimeStyle = .named; relative.unitsStyle = .full; relative.formattingContext = .middleOfSentence
    return relative.localizedString(from: DateComponents(day: -days))
  }
}

// The one date formatter: its forms in the person's locale and calendar,
// each day read in the zone the domain reads it in. No view orders a day and a month of its own.
nonisolated struct GymDate {
  let moment: Moment
  let locale: Locale
  let calendar: Calendar

  init(_ moment: Moment = Moment(now: Instant(Date()), zone: DeviceZone()), locale: Locale = .app) {
    var calendar = locale.calendar
    calendar.timeZone = .gmt
    self.moment = moment; self.locale = locale; self.calendar = calendar
  }

  // *Wed 23*, only inside a month-sectioned list.
  func rowDay(_ day: LocalDay) -> String {
    draw(day, heading(.dateTime.weekday(.abbreviated).day()))
  }

  // *Sep 23*, the year only when it is not this one; *Today* and *Yesterday* as a value, lowercase inside a sentence.
  func day(_ day: LocalDay, inSentence: Bool = false) -> String {
    if day == moment.today { return inSentence ? String(localized: "today", comment: "A day inside a sentence") : String(localized: "Today") }
    if day == moment.today.adding(days: -1) {
      return inSentence ? String(localized: "yesterday", comment: "A day inside a sentence") : String(localized: "Yesterday")
    }
    return draw(day, dated(day, .dateTime.day().month(.abbreviated)))
  }

  // *Wed, Sep 23*, the year only when it is not this one.
  func subtitle(_ day: LocalDay) -> String {
    draw(day, heading(dated(day, .dateTime.weekday(.abbreviated).day().month(.abbreviated))))
  }

  // *September*, the year only when it is not this one: a month section's header, and the month a month moment names.
  func month(_ day: LocalDay) -> String { draw(day, heading(dated(day, .dateTime.month(.wide)))) }

  // *Aug*, a chart's month tick, the year only when it is not this one.
  func monthTick(_ day: LocalDay) -> String { draw(day, heading(dated(day, .dateTime.month(.abbreviated)))) }

  // *Wed, Sep 23 · 12:00–12:45 PM*. A span that crosses midnight keeps its first day and both times,
  // *Mon, Oct 12 · 11:43 PM – 12:20 AM*; one with no end yet is its day and its start.
  func span(_ start: Instant, _ end: Instant?) -> String {
    let day = subtitle(start), zone = moment.zone
    guard let end, end > start else { return "\(day) · \(time(start))" }
    guard LocalDay(end, in: zone) == LocalDay(start, in: zone), zone.offsetSeconds(at: end) == zone.offsetSeconds(at: start) else {
      return "\(day) · \(time(start)) – \(time(end))"
    }
    let times = Date.IntervalFormatStyle(locale: locale, calendar: locale.calendar, timeZone: timeZone(at: start)).hour().minute()
    return "\(day) · \(times.format(start.date..<end.date))"
  }

  // *11:43 PM*, the time alone, as a span draws it.
  func time(_ instant: Instant) -> String {
    Date.FormatStyle.app(locale, in: timeZone(at: instant)).hour().minute().format(instant.date)
  }

  // *Sep 26 · 6:42 PM*, *Today · 6:42 PM*: a moment that needs its day and its time, joined here so no view joins them.
  func dayAndTime(_ instant: Instant, inSentence: Bool = false) -> String {
    "\(day(instant, inSentence: inSentence)) · \(time(instant))"
  }

  func rowDay(_ instant: Instant) -> String { rowDay(LocalDay(instant, in: moment.zone)) }
  func day(_ instant: Instant, inSentence: Bool = false) -> String { day(LocalDay(instant, in: moment.zone), inSentence: inSentence) }
  func subtitle(_ instant: Instant) -> String { subtitle(LocalDay(instant, in: moment.zone)) }

  // A form that starts its line: a weekday or month that leads it takes the capital its language gives a sentence's start,
  // *Mer. 23 sept.* in French, where the name alone is lowercase.
  func heading(_ form: Date.FormatStyle) -> Date.FormatStyle {
    var form = form
    form.capitalizationContext = .beginningOfSentence
    return form
  }

  // A form that names the year when the person's calendar puts the day in another year than today.
  func dated(_ day: LocalDay, _ form: Date.FormatStyle) -> Date.FormatStyle {
    calendar.isDate(noon(day), equalTo: noon(moment.today), toGranularity: .year) ? form : form.year()
  }

  // A day is drawn at its noon in UTC, so no offset can move it to its neighbour.
  func draw(_ day: LocalDay, _ form: Date.FormatStyle) -> String {
    var style = form
    style.locale = locale; style.calendar = calendar; style.timeZone = .gmt
    return style.format(noon(day))
  }

  func noon(_ day: LocalDay) -> Date {
    var gregorian = Calendar(identifier: .gregorian)
    gregorian.timeZone = .gmt
    return gregorian.date(from: DateComponents(year: day.year, month: day.month, day: day.day, hour: 12))!
  }

  func timeZone(at instant: Instant) -> TimeZone {
    TimeZone(secondsFromGMT: moment.zone.offsetSeconds(at: instant)) ?? .gmt
  }
}

// The log's instants meet Foundation's dates here, for formatting and for date pickers, to the millisecond.
extension Instant {
  nonisolated init(_ date: Date) { self.init(ms: Int64((date.timeIntervalSince1970 * 1_000).rounded())) }
  nonisolated var date: Date { Date(timeIntervalSince1970: Double(ms) / 1_000) }
}

extension Binding where Value == Instant {
  var date: Binding<Date> { Binding<Date>(get: { wrappedValue.date }, set: { wrappedValue = Instant($0) }) }
}

// What a line writes and what VoiceOver says for it, its glyphs in words: *60 × 8* and *60 kilograms, 8 reps*. A line of words
// is said as it is written.
nonisolated struct SpokenText: Equatable {
  let text: String
  let spoken: String

  init(_ text: String, spoken: String? = nil) { self.text = text; self.spoken = spoken ?? text }

  static func load(_ kg: Double?) -> SpokenText {
    guard let kg else { return SpokenText(GymReadout.last) }
    let weight = GymReadout.weight(kg)
    return SpokenText(weight, spoken: String(localized: "\(weight) kilograms"))
  }
  // A set's load, unsaid where the plan leaves it to last time, and its reps.
  static func set(_ target: SetTarget) -> SpokenText {
    let reps = target.reps.map { GymCount.of($0, .rep) } ?? String(localized: "max reps")
    let words = target.weightKg.map { "\(load($0).spoken), \(reps)" } ?? reps
    return SpokenText(GymReadout.setTarget(target), spoken: words)
  }
  // A scheme: *3 sets, 60 kilograms, 8 reps*, or set by set where its sets differ.
  static func scheme(_ sets: [SetTarget]) -> SpokenText {
    let words = if sets.isEmpty { String(localized: "Open plan") }
      else if SetTarget.straight(sets) { "\(GymCount.of(sets.count, .set)), \(set(sets[0]).spoken)" }
      else { sets.map { set($0).spoken }.joined(separator: then) }
    return SpokenText(GymReadout.target(sets), spoken: words)
  }
  static var then: String { String(localized: ", then ", comment: "Between two sets of a varied scheme read aloud") }

  // The same sentence around both readings.
  func within(_ sentence: (String) -> String) -> SpokenText { SpokenText(sentence(text), spoken: sentence(spoken)) }
}

import Foundation

// The locale every number, date, list and plural the app writes is formatted in. Its language is the one the bundle
// speaks: the first of the person's languages it ships, matched by language (de-AT reads de, pt-PT pt-BR), else English.
// When the person reads that language, the phone's region, clock, first weekday, units and calendar stay theirs; when the
// bundle fell back to English, the language's own conventions stand. Digits are Latin in every language. It is read anew each
// time, so a change of region or clock applies without a relaunch; a change of language relaunches the app.
extension Locale {
  nonisolated static var app: Locale {
    Locale(app: Bundle.main.preferredLocalizations.first ?? "en", preferred: Locale.preferredLanguages, current: .current)
  }

  nonisolated init(app language: String, preferred: [String], current: Locale) {
    let spoken = Locale.Language(identifier: language)
    let theirs = preferred.contains { Locale.Language(identifier: $0).languageCode == spoken.languageCode }
    var components = Locale.Components(languageCode: spoken.languageCode, languageRegion: theirs ? current.region : spoken.region)
    if theirs {
      components.hourCycle = current.hourCycle
      components.firstDayOfWeek = current.firstDayOfWeek
      components.measurementSystem = current.measurementSystem
      components.calendar = current.calendar.identifier
    }
    components.numberingSystem = "latn"
    self.init(components: components)
  }
}

// A date in a locale and that locale's own calendar. `Date.FormatStyle(locale:)` keeps the phone's calendar, so a phone on the
// Buddhist calendar the app speaks English to would count its years in one calendar and its other dates in another.
extension FormatStyle where Self == Date.FormatStyle {
  nonisolated static func app(_ locale: Locale = .app, in zone: TimeZone = .autoupdatingCurrent) -> Date.FormatStyle {
    Date.FormatStyle(locale: locale, calendar: locale.calendar, timeZone: zone)
  }
}

// A number as a person types it, read whatever their keyboard writes: the decimal digits of any script, the point, the
// comma, their full-width forms, the Arabic separator or the locale's as the decimal mark, the typographic minus as a sign, and direction marks
// dropped. Its plain spelling reads in Swift: *72,5*, *٧٢٫٥* and *72.5* are all *72.5*; anything else stays as typed.
nonisolated enum TypedNumber {
  static let separators: Set<Character> = [".", ",", "٫", "．", "，"]
  static let directionMarks: Set<Character> = ["\u{200E}", "\u{200F}", "\u{061C}"]

  static func plain(_ text: String, locale: Locale = .app) -> String {
    let separators = separators.union(locale.decimalSeparator.map { Set($0) } ?? [])
    return String(text.compactMap { (character: Character) -> Character? in
      if directionMarks.contains(character) { return nil }
      if character == "−" { return "-" }
      if separators.contains(character) { return "." }
      if character.unicodeScalars.first?.properties.numericType == .decimal, let digit = character.wholeNumberValue {
        return Character(String(digit))
      }
      return character
    })
  }

  // A plain number as its field shows it, in the locale's decimal separator: *72.5* is *72,5* in German.
  static func typed(_ plain: String, locale: Locale = .app) -> String {
    plain.replacingOccurrences(of: ".", with: locale.decimalSeparator ?? ".")
  }
}

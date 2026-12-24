import Foundation
import Synchronization
import Testing
import UIKit
import DomainKit
@testable import Windmill

// The app speaks the first of the person's languages it ships, matched by language, else English; it formats in that
// language with the phone's region and habits only when the person reads it, and writes every digit in Latin.
@Suite struct AppLocaleTests {
  static let shipped: Set = ["en", "de", "es", "fr", "pt-BR", "ru", "bn", "id"]

  @Test func theAppAndItsLiveActivityShipEnglishAndTheSevenLanguages() throws {
    let plugIns = try #require(Bundle.main.builtInPlugInsURL)
    let activity = try #require(Bundle(url: plugIns.appending(path: "WindmillWorkoutActivity.appex")))
    #expect(Set(Bundle.main.localizations).subtracting(["Base"]) == Self.shipped)
    #expect(Set(activity.localizations).subtracting(["Base"]) == Self.shipped)
  }

  @Test(arguments: [
    (["de-AT"], "de"), (["pt-PT"], "pt-BR"), (["pt"], "pt-BR"), (["id"], "id"), (["in"], "id"), (["ja"], "en"),
    (["en-GB"], "en"), (["ja-JP", "ru-RU"], "ru"), (["nl", "fr-CA", "de"], "fr"), (["bn-IN"], "bn"), (["es-419"], "es"),
  ])
  func theAppSpeaksTheFirstOfThePersonsLanguagesItShips(preferred: [String], language: String) {
    #expect(Bundle.preferredLocalizations(from: Bundle.main.localizations, forPreferences: preferred).first == language)
  }

  // Whatever the phone's languages, the running app speaks the one the rule picks from them.
  @Test func theRunningAppSpeaksTheLanguageTheRulePicksForThisPhone() {
    let picked = Bundle.preferredLocalizations(from: Bundle.main.localizations, forPreferences: Locale.preferredLanguages).first
    #expect(Bundle.main.preferredLocalizations.first == picked)
    #expect(Locale.app.language.languageCode == Locale.Language(identifier: picked ?? "en").languageCode)
    #expect(Locale.app.numberingSystem == "latn")
  }

  @Test func theLocaleIsReadOnceUntilItCanHaveChanged() {
    let center = NotificationCenter()
    let phone = Mutex((region: "en_US", reads: 0))
    let held = HeldLocale(read: {
      phone.withLock { phone in
        phone.reads += 1
        return Locale(identifier: phone.region)
      }
    }, center: center)

    let written = (0..<100).map { _ in held.locale.identifier }
    #expect(Set(written) == ["en_US"])
    #expect(phone.withLock { $0.reads } == 1)

    phone.withLock { $0.region = "en_GB" }
    center.post(name: NSLocale.currentLocaleDidChangeNotification, object: nil)
    #expect(held.locale.identifier == "en_GB")

    phone.withLock { $0.region = "en_AU" }
    center.post(name: UIApplication.willEnterForegroundNotification, object: nil)
    #expect(held.locale.identifier == "en_AU")
    #expect(phone.withLock { $0.reads } == 3)
  }

  @Test func aLanguageThePersonReadsKeepsTheirRegionAndHabits() {
    let austrian = Locale(app: "de", preferred: ["de-AT"], current: Locale(identifier: "de_AT"))
    #expect(austrian.language.languageCode == "de" && austrian.region == "AT")
    #expect([(72.5).formatted(.number.locale(austrian)), 12_345.formatted(.number.locale(austrian))] == ["72,5", "12\u{00A0}345"])
    let portuguese = Locale(app: "pt-BR", preferred: ["pt-PT"], current: Locale(identifier: "pt_PT"))
    #expect(portuguese.language.languageCode == "pt" && portuguese.region == "PT")
    let clock = Locale(app: "en", preferred: ["en-US"], current: Locale(identifier: "en_US@hours=h23;fw=mon"))
    #expect(clock.hourCycle == .zeroToTwentyThree && clock.firstDayOfWeek == .monday)
    let evening = Date(timeIntervalSince1970: 1_764_612_000)
    #expect(evening.formatted(Date.FormatStyle(locale: clock, timeZone: .gmt).hour().minute()) == "18:00")
  }

  @Test func englishByFallbackTakesEnglishConventionsNotThePhonesRegion() {
    let japanese = Locale(app: "en", preferred: ["ja-JP"], current: Locale(identifier: "en_JP"))
    #expect(japanese.region == nil && japanese.language.languageCode == "en")
    #expect(japanese.hourCycle == .oneToTwelve)
  }

  @Test(arguments: ["bn", "bn_BD@numbers=beng", "bn_IN"])
  func bengaliWritesLatinDigits(current: String) {
    let bengali = Locale(app: "bn", preferred: ["bn-BD"], current: Locale(identifier: current))
    let day = Date(timeIntervalSince1970: 1_764_612_000)
    #expect(bengali.numberingSystem == "latn")
    #expect(1_234.formatted(.number.locale(bengali)).allSatisfy { $0.isASCII })
    #expect(day.formatted(Date.FormatStyle(locale: bengali, timeZone: .gmt).day().year()).filter(\.isNumber).allSatisfy { $0.isASCII })
  }

  // A phone on the Buddhist calendar that the app speaks English to counts its years as English does, in every date the
  // app draws; one that reads the app's language keeps its own calendar, in every date alike.
  @Test func everyDateTakesTheAppLocalesCalendar() {
    let day = Date(timeIntervalSince1970: 1_764_612_000)
    let english = Locale(app: "en", preferred: ["th-TH"], current: Locale(identifier: "th_TH@calendar=buddhist"))
    #expect(english.calendar.identifier == .gregorian)
    #expect(day.formatted(.app(english, in: .gmt).year()) == "2025")
    #expect(GymDate(locale: english).draw(LocalDay("2025-12-01")!, .dateTime.year()) == "2025")
    let buddhist = Locale(app: "en", preferred: ["en-TH"], current: Locale(identifier: "en_TH@calendar=buddhist"))
    #expect(buddhist.calendar.identifier == .buddhist)
    #expect(day.formatted(.app(buddhist, in: .gmt).year()).hasPrefix("2568"))
    #expect(GymDate(locale: buddhist).draw(LocalDay("2025-12-01")!, .dateTime.year()).hasPrefix("2568"))
  }

  // A count picks its plural form by the locale it resolves in: a phone in a language the app does not ship reads English,
  // so its one form is English's, where the phone's own rules would pick the other.
  @Test func aCountTakesItsPluralFormFromTheAppsLanguage() {
    let japanesePhone = Locale(app: "en", preferred: ["ja-JP"], current: Locale(identifier: "en_JP"))
    #expect(String(localized: "\(1) sets", locale: japanesePhone) == "1 set")
    #expect(String(localized: "\(1) sets", locale: Locale(identifier: "ja_JP")) == "1 sets")
  }

  // A typed number reads in Swift's spelling whatever the keyboard wrote, and a field writes it back in the locale's mark.
  @Test func aTypedNumberReadsEveryScriptsDigitsAndDecimalMark() {
    let german = Locale(identifier: "de_DE")
    #expect(["72,5", "72.5", "٧٢٫٥", "۷۲٫۵", "७२.५", "৭২,৫", "７２，５", "７２．５", "\u{200E}−72,5", "৪৮২৯১৩", "72 kg"].map { TypedNumber.plain($0, locale: german) }
            == ["72.5", "72.5", "72.5", "72.5", "72.5", "72.5", "72.5", "72.5", "-72.5", "482913", "72 kg"])
    #expect([TypedNumber.typed("72.5", locale: german), TypedNumber.typed("72.5", locale: Locale(identifier: "en_US"))] == ["72,5", "72.5"])
  }
}

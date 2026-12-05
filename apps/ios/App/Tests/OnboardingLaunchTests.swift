import Foundation
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncCore
import SyncModelServer
import SyncSchema
import SyncAPI
@testable import Windmill

@Suite @MainActor struct OnboardingLaunchTests {
  func model(account: String? = nil) throws -> AppModel {
    let harness = Harness(holdRemovals: false, registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: account,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    return try AppModel(runner: harness.runner, preferences: UserDefaults(suiteName: UUID().uuidString)!)
  }

  @Test func firstColdLaunchIsConsumedBeforeExitOrProcessDeath() throws {
    let first = try model()
    #expect(try OnboardingLaunch.shouldPresent(model: first, deepLink: false))
    #expect(first.preferences.bool(forKey: OnboardingLaunch.shownKey))
    let relaunched = try AppModel(runner: first.runner, preferences: first.preferences)
    #expect(try !OnboardingLaunch.shouldPresent(model: relaunched, deepLink: false))
  }

  @Test func deepLinkConsumesFirstLaunchWithoutShowing() throws {
    let first = try model()
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: true))
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: false))
  }

  @Test func roomHistoryWithNoWritingNeverShows() throws {
    let first = try model()
    first.openJournal()
    first.preferences.removeObject(forKey: OnboardingLaunch.shownKey)
    #expect(first.journal.document.body.isEmpty)
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: false))
  }

  @Test func savedRoomNeverShowsEvenWithoutOldPreference() throws {
    let first = try model()
    first.journal.type("A line already here."); #expect(first.journal.save())
    first.preferences.removeObject(forKey: "journalOpened")
    first.welcome = true
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: false))
  }

  @Test func draftAndFailedReadNeverHideExistingWork() throws {
    let first = try model()
    first.journal.type("An unfinished line.")
    first.journal.saveTask?.cancel()
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: false))
    let unreadable = try model()
    unreadable.journal.readFailed = true
    #expect(try !OnboardingLaunch.shouldPresent(model: unreadable, deepLink: false))
  }

  @Test func signedInAndPostSignOutRetainDeviceFlag() throws {
    let first = try model(account: "account-a")
    first.account = "account-a"
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: false))
    first.account = nil; first.welcome = true
    #expect(try !OnboardingLaunch.shouldPresent(model: first, deepLink: false))
  }

  @Test func locationsAreTheCurrentIPhoneTruthTable() {
    #expect(OnboardingPage.allCases.map { $0.location.map { String(localized: $0) } } == [nil, "On the web", "In this app", "In this app"])
  }

  // Nothing cuts a sentence: the glimpse gives up height to the text down to its 220 pt floor, and only a page that still
  // overflows scrolls; at the accessibility sizes the glimpse stands at 260 pt after the text.
  @Test func theGlimpseShrinksToItsFloorBeforeAnyTextIsCutAndOnlyAPageThatStillOverflowsScrolls() {
    let pages: [(OnboardingPage, CGFloat, CGFloat, Bool)] = [
      (.gym, 546, 158, false), (.gym, 545.5, 158, false), (.gym, 426, 158, false), (.gym, 425, 158, false),
      (.windmill, 478, 100, false), (.windmill, 477, 100, false), (.windmill, .infinity, 0, false),
      (.gym, 508, 200, true), (.gym, 507, 200, true),
    ]
    #expect(pages.map { page, height, text, accessible in
      let layout = page.layout(height: height, textBlock: text, accessible: accessible)
      return "\(layout.glimpse) \(layout.scrolls ? "scrolls" : "holds")"
    } == ["340.0 holds", "339.5 holds", "220.0 holds", "220.0 scrolls", "320.0 holds", "319.0 holds", "320.0 holds", "260.0 holds", "260.0 scrolls"])
  }
}

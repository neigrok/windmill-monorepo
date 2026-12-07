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

  // A tag wears what it says, whichever page it stands on: In this app takes the brand, On the web the neutral capsule.
  @Test func locationsAreTheCurrentIPhoneTruthTable() {
    let locations = OnboardingPage.allCases.map(\.location)
    #expect(locations.map { $0.map { String(localized: $0.label) } } == [nil, "On the web", "In this app", "In this app"])
    #expect(locations.compactMap { $0.map { [$0.ink, $0.ground, $0.edge] } } == [
      [ShellPalette.inkDim, ShellPalette.raised, ShellPalette.lineStrong],
      [ShellPalette.brand, ShellPalette.brandWash, ShellPalette.brand],
      [ShellPalette.brand, ShellPalette.brandWash, ShellPalette.brand],
    ])
  }

  // Nothing cuts a sentence: the picture gives up height to the text down to its 220 pt floor, never outgrows the column, and
  // only a page that still overflows scrolls; at the accessibility sizes it stands at 260 pt after the text.
  @Test func thePictureShrinksToItsFloorBeforeAnyTextIsCutAndOnlyAPageThatStillOverflowsScrolls() {
    let pages: [(CGFloat, CGFloat, CGFloat, Bool)] = [
      (402, 618, 221, false), (402, 617.5, 221, false), (402, 492, 221, false), (402, 491, 221, false),
      (402, .infinity, 0, false), (375, .infinity, 0, false), (375, 560, 221, false),
      (402, 532, 221, true), (402, 531, 221, true), (320, .infinity, 0, true),
    ]
    #expect(pages.map { width, height, text, accessible in
      let layout = OnboardingPage.layout(width: width, height: height, textBlock: text, accessible: accessible)
      return "\(layout.picture) \(layout.scrolls ? "scrolls" : "holds")"
    } == ["346.0 holds", "345.5 holds", "220.0 holds", "220.0 scrolls", "346.0 holds", "327.0 holds", "288.0 holds",
          "260.0 holds", "260.0 scrolls", "260.0 holds"])
  }
}

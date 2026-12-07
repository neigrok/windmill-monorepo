import Foundation
import Testing
import UIKit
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

  // A name without an imageset draws an empty roundel and reports nothing, so each page's picture and the rim are asked of
  // the app's catalog.
  @Test func theAppCarriesEveryPagesPictureAndTheRim() {
    #expect(OnboardingPage.allCases.filter { UIImage(named: $0.picture) == nil }.map(\.picture) == [])
    #expect(UIColor(named: "onboarding/rim") != nil)
  }

  // Nothing cuts a sentence: one picture size on every page gives up height to the tallest text block down to its 150 pt
  // floor and never outgrows the column; a page scrolls only when its own words still overflow under it. A pager with no
  // size yet gives its picture none.
  @Test func thePictureShrinksToItsFloorBeforeAnyTextIsCutAndOnlyAPageThatStillOverflowsScrolls() {
    let screens: [(CGFloat, CGFloat, [CGFloat], Bool)] = [
      (402, 618, [117, 221, 150, 160], false), (402, 618, [117, 221.5, 150, 160], false), (402, 618, [117, 260, 150, 160], false),
      (402, 618, [117, 417, 150, 160], false), (402, 618, [117, 470, 150, 160], false), (402, 618, [117, 470, 420, 160], false),
      (375, .infinity, [117, 221, 150, 160], false), (375, 560, [117, 221, 150, 160], false),
      (402, 618, [300, 307, 400, 250], true), (320, .infinity, [117, 221, 150, 160], true),
      (0, 0, [], false), (0, 0, [], true),
    ]
    #expect(screens.map { width, height, blocks, accessible in
      let layout = OnboardingPage.layout(width: width, height: height, textBlocks: Dictionary(uniqueKeysWithValues: zip(OnboardingPage.allCases, blocks)),
                                         accessible: accessible)
      return "\(layout.picture) \(layout.scrolling.map(\.name).sorted())"
    } == ["346.0 []", "345.5 []", "307.0 []", "150.0 []", "150.0 [\"roadmap\"]", "150.0 [\"journal\", \"roadmap\"]",
          "327.0 []", "288.0 []", "260.0 [\"journal\"]", "260.0 []", "0.0 []", "0.0 []"])
  }

  // A centred paragraph takes the narrowest width that keeps its lines, so a stub joins them: in a 300 pt column ten 30 pt
  // words wrap 8 + 2 and come out 5 + 5 at 170 pt, seventeen wrap 8 + 8 + 1 and come out 6 + 6 + 5 at 205 pt, and three on
  // one line keep it down to half the column. A 240 pt word holds the ten at 240.5 pt, and one wider than the column
  // leaves the column as it is.
  @Test func balancedLinesTakeTheNarrowestWidthThatKeepsTheLineCountAndTheWidestWordWhole() {
    func height(_ words: Int) -> (CGFloat) -> CGFloat {
      { width in
        let perLine = max(1, Int((width + 5) / 35))
        return CGFloat((words + perLine - 1) / perLine) * 20
      }
    }
    let widths = [(10, 30), (17, 30), (3, 30), (10, 240), (10, 320)].map { words, widest in
      BalancedLines.narrowest(column: 300, widestWord: CGFloat(widest), height: height(words))
    }
    #expect(widths.map { ($0 * 2).rounded(.down) / 2 } == [170, 205, 150, 240, 300])
  }
}

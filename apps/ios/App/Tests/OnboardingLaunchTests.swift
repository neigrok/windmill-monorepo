import Foundation
import Testing
import UIKit
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncCore
import SyncEngine
import SyncIOS
import SyncModelServer
import SyncSchema
import SyncAPI
@testable import Windmill

@Suite @MainActor struct OnboardingLaunchTests {
  func model() throws -> AppModel {
    let harness = Harness(holdRemovals: false, registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    return try AppModel(runner: harness.runner, preferences: UserDefaults(suiteName: UUID().uuidString)!)
  }

  // Each `OnboardingLaunch` below is one process's launch over the phone's preferences.

  // The first plain launch presents and is marked as it does, so an exit or a crash halfway never replays it.
  @Test func theFirstPlainLaunchPresentsOnceAndIsMarkedAsItDoes() {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    let first = OnboardingLaunch(); first.decide(preferences: preferences)
    #expect(first.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
    let second = OnboardingLaunch(); second.decide(preferences: preferences)
    #expect(!second.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
  }

  // A door known before the launch decides presents nothing and leaves the mark unset, so the next plain launch presents.
  @Test func aDoorBeforeTheDecisionLeavesTheIntroductionToTheNextPlainLaunch() {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    let throughDoor = OnboardingLaunch(); throughDoor.doorOpened(); throughDoor.decide(preferences: preferences)
    #expect(!throughDoor.presenting && preferences.object(forKey: OnboardingLaunch.presentedKey) == nil)
    let plain = OnboardingLaunch(); plain.decide(preferences: preferences)
    #expect(plain.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
  }

  // A door that opens while the introduction is up closes it and clears the mark, so the next plain launch presents again.
  @Test func aDoorWhileTheIntroductionIsUpClosesItAndClearsTheMark() {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    let interrupted = OnboardingLaunch(); interrupted.decide(preferences: preferences); interrupted.doorOpened()
    #expect(!interrupted.presenting && preferences.object(forKey: OnboardingLaunch.presentedKey) == nil)
    let plain = OnboardingLaunch(); plain.decide(preferences: preferences)
    #expect(plain.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
  }

  // Once the person has left the introduction, or on a launch that presented none, a door clears nothing: the replay from
  // About Windmill stands over such a launch, and no door over it brings the introduction back.
  @Test func aDoorAfterTheIntroductionIsLeftKeepsTheMark() {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    let left = OnboardingLaunch(); left.decide(preferences: preferences); left.finish(); left.doorOpened()
    #expect(!left.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
    let marked = OnboardingLaunch(); marked.decide(preferences: preferences); marked.doorOpened()
    #expect(!marked.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
  }

  // The launch decides once for the process: asked again, as a scene phase that flips mid-launch asks, it neither takes the
  // introduction down nor presents the one a door deferred.
  @Test func theLaunchDecidesOnceForTheProcess() {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!, unmarked = UserDefaults(suiteName: UUID().uuidString)!
    let presenting = OnboardingLaunch(); presenting.decide(preferences: preferences); presenting.decide(preferences: preferences)
    #expect(presenting.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
    let deferred = OnboardingLaunch(); deferred.doorOpened(); deferred.decide(preferences: unmarked); deferred.decide(preferences: unmarked)
    #expect(!deferred.presenting && unmarked.object(forKey: OnboardingLaunch.presentedKey) == nil)
  }

  // A phone that updated can carry `windmillIntroductionShown`, which does not say the introduction was presented. It is not
  // read: that phone presents once and takes the mark of a presentation beside it.
  @Test func aPhoneThatUpdatedCarryingTheUnreadMarkStillPresents() {
    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    preferences.set(true, forKey: "windmillIntroductionShown")
    let updated = OnboardingLaunch(); updated.decide(preferences: preferences)
    #expect(updated.presenting)
    #expect(preferences.dictionaryRepresentation().filter { $0.key.hasPrefix("windmillIntroduction") } as? [String: Bool]
            == ["windmillIntroductionShown": true, "windmillIntroductionPresented": true])
    let next = OnboardingLaunch(); next.decide(preferences: preferences)
    #expect(!next.presenting)
  }

  // What an earlier install can leave for the next: Keychain keeps a session and a signed-out one past removing the app, and
  // storage can stand without preferences.
  enum Left: CaseIterable { case nothing, session, signedOutSession, storage }

  // The app's own runtime opens over what was left and deletes a session it finds, and the introduction presents over a phone
  // signed out on Where to start?.
  @Test(arguments: Left.allCases) func aFreshInstallPresentsWhateverAnEarlierInstallLeft(_ left: Left) throws {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let service = "works.windmill.install-tests.\(UUID())"
    let tokens = KeychainTokenStore(service: service)
    let revocations = KeychainTokenStore(service: service + ".signed-out-sessions")
    let preferences = UserDefaults(suiteName: service)!
    // Simulator disposal clears the temporary DBs after the engine hub releases SQLite asynchronously.
    defer {
      for account in tokens.accounts() { try? tokens.delete(for: account) }
      for account in revocations.accounts() { try? revocations.delete(for: account) }
      preferences.removePersistentDomain(forName: service)
    }
    switch left {
    case .nothing: break
    case .session: try tokens.save(SessionToken("retained-session"), for: "prior-account")
    case .signedOutSession: try revocations.save(SessionToken("queued-revocation"), for: "prior-session")
    case .storage: try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }
    #expect([tokens.accounts(), revocations.accounts()] == [left == .session ? ["prior-account"] : [], left == .signedOutSession ? ["prior-session"] : []])
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app", "-model-server"]), directory: directory, service: service)
    let model = try AppModel(runner: runtime.runner, preferences: preferences, runtime: runtime)
    let launch = OnboardingLaunch(); launch.decide(preferences: model.preferences)
    #expect(launch.presenting && preferences.bool(forKey: OnboardingLaunch.presentedKey))
    #expect(try runtime.account() == nil)
    #expect(runtime.tokens.accounts().isEmpty)
    #expect(model.account == nil && model.welcome)
  }

  // A phone that already holds a page and a last room presents too, over the room it would open without the introduction.
  @Test func aPhoneHoldingAPageStillPresentsOverItsRoom() throws {
    let first = try model()
    first.openJournal()
    first.journal.type("A line already here."); #expect(first.journal.save())
    let relaunched = try AppModel(runner: first.runner, preferences: first.preferences)
    let launch = OnboardingLaunch(); launch.decide(preferences: relaunched.preferences)
    #expect(launch.presenting)
    #expect(!relaunched.welcome && relaunched.selectedRoom == .journal && relaunched.journal.room?.stance == .holding)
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

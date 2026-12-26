import Foundation
import SwiftUI
import Observation
import DomainKit
import JournalDomain
import GymDomain
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncObservation
import SyncReplica
import SyncSchema
import SyncStore
import SyncIOS
import WindmillPlatform

@Observable @MainActor
final class AppModel {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  let telemetry: any Telemetry
  let preferences: UserDefaults
  let runtime: AppRuntime?
  let authRetryNow: () -> Date
  let journal: JournalModel
  let gym: GymModel
  // The Roadmap room's model, which reads the runtime's engine; none only for a model made with no runtime, as unit tests make it.
  let roadmap: RoadmapModel?
  let subscription: SubscriptionModel
  // Whether Coach, Talk and Echoes may use an AI service: the phone's answers, which outlive every account on it.
  let aiServices: AiServicesModel
  // The room in front is the room the next launch opens, whichever door brought it forward.
  var selectedRoom: Room { didSet { preferences.set(selectedRoom.rawValue, forKey: "lastRoom") } }
  var welcome: Bool
  var error: String?
  // A room's own sheet on screen; the account sheet waits until it has gone, since one presenter holds one sheet.
  var roomSheetUp = false
  var sheet: Sheet? {
    didSet { if sheet != nil, !welcome, selectedRoom == .journal { journal.liftInk() } }
  }
  var account: String? {
    didSet {
      if oldValue != account {
        windmillOneOpen = false
        subscription.accountChanged(to: account)
        aiServices.accountChanged(to: account)
      }
    }
  }
  // A replica a sign-out with Keep left still holds work, as the engine's status reads it off the main actor.
  var keptWork: Bool { runtime?.keptWork ?? false }
  var accountName = ""
  var keepDismissed: Bool
  var keepSheetPresented = false
  var keepRoutines = false
  // What a room opened the sign-in for, which the sheet says in place of keeping the phone's work; none for that.
  var signInFor: RoomSignIn?
  var email = ""
  var code = ""
  var codeSentAt: Date?
  var appleTicket: AppleTicket?
  var appleOrigin: Sheet = .keep
  var appleReceiptEmail = ""
  var appleLinkedReceipt = false
  @ObservationIgnored var appleAuthorization: ((SessionToken?) async throws -> AppleAuthResponse)?
  var pendingSignIn: PendingSignIn?
  var authRetryAt = Date.distantPast
  var signInMethods: [SignInMethod] = []
  var methodsGeneration = 0
  var accountEmail = ""
  var identityTaken = false
  var removingApple = false
  var authSuccess = 0
  var authSelection = 0
  var signInTry = SignInTry.none
  var working = false
  var accountTransition = false
  var signingOut = false { didSet { holdGym() } }
  var syncStarted = false
  // Routines at its root, asked for from outside the app; GymRoom answers it.
  var routinesRequested = false
  var restoringSignIn = false
  var signInDeferred = false
  // A try to finish the verified sign-in ended short of it, or was closed, or the app was closed over it.
  var signInHeldUp = false
  var resumingBackup = false
  var authGeneration = 0
  var signInSession: JoinedSignIn?
  // Returning on a new phone (02c): the account's rooms arriving after a sign-in from Where to start?.
  var restore: SignInRestore?
  // Delete account's page, from You (27a–27g).
  var deletion: AccountDeletion?
  // Windmill One opened over a room, from Coach's Get Windmill One or Talk's press.
  var windmillOneOpen = false
  // The sign-out under way, and what its question counts: each act the account has not confirmed once, however many scopes
  // it wrote (a roadmap made writes its entry and its steps apart), each piece of device work, each refused save and each
  // conversation holding a message typed to gym's Coach and not sent.
  var signOutSession: JoinedSignOut? {
    didSet {
      holdGym()
      guard let signOutSession else {
        signOutChanges = 0
        return
      }
      let acts = try? signOutSession.unsentActs()
      signOutChanges = (acts ?? signOutSession.ready + signOutSession.sent) + signOutSession.pending + signOutSession.refused
        + unsentToCoach(of: signOutSession.account)
    }
  }
  private(set) var signOutChanges = 0
  var discardOwed: OwedDiscard? {
    didSet {
      if let discardOwed, let data = try? JSONEncoder().encode(discardOwed) { preferences.set(data, forKey: OwedDiscard.key) }
      else { preferences.removeObject(forKey: OwedDiscard.key) }
      holdGym()
    }
  }
  // Why the last Sign out could not begin or be carried out; the next Sign out clears it.
  var signOutRefusal: String?
  var adoptionAnswers: [String: LineageAnswer] = [:]
  // What each room holds from before the sign-in, as its question names it.
  var signedOutWork: [Room: SignedOutWork] = [:]
  var appearance: Appearance
  var updateRequiredAtSignIn = false
  var updateAlert = false
  var updateOpenFailed = false
  @ObservationIgnored var updateAlertShown = false
  @ObservationIgnored var observationTask: Task<Void, Never>?
  @ObservationIgnored var timerTask: Task<Void, Never>?
  @ObservationIgnored var polledThrough: [UInt64]?
  @ObservationIgnored let switchTimer: RoomSwitchTimer
  @ObservationIgnored var backupTask: Task<Void, Never>?
  @ObservationIgnored var authTask: Task<Void, Never>?
  @ObservationIgnored var recoveryDue: ContinuousClock.Instant?
  @ObservationIgnored var recoveryDelayMs = Constants.backoffBaseMs
  // The door outside the app opened while the shell could not bring a room forward, opened as soon as it can (`open(_:)`),
  // and whether what keeps it waiting is watched.
  @ObservationIgnored var pendingDoor: Door?
  @ObservationIgnored var pendingDoorWatched = false
  // The form the pending door asked last, which it asks once, so Keep editing stands.
  @ObservationIgnored var pendingDoorAsked: AnyHashable?

  // A door outside the app onto the shell: the workout, from the Live Activity, a workout intent or Open workout; Routines,
  // from a workout intent; a Home Screen quick action; or a roadmap's address on the site the app claims (Roadmap on iOS §4).
  enum Door: Equatable {
    case workout
    case routines
    case quickAction(QuickAction)
    case roadmapLink(URL)
  }

  // Every room, in the order the room menu lists them.
  enum Room: String, CaseIterable {
    case journal, gym, roadmap
    var title: String {
      switch self {
      case .journal: String(localized: "Journal")
      case .gym: String(localized: "Gym")
      case .roadmap: String(localized: "Roadmap")
      }
    }
    var symbol: String {
      switch self {
      case .journal: "book.closed"
      case .gym: "dumbbell"
      case .roadmap: "map"
      }
    }
  }
  enum Appearance: String, CaseIterable {
    case light, dark, system
    var title: LocalizedStringResource {
      switch self {
      case .light: LocalizedStringResource("Light", comment: "An appearance the app can take: the light look")
      case .dark: LocalizedStringResource("Dark", comment: "An appearance the app can take: the dark look")
      case .system: "System"
      }
    }
    init(preferences: UserDefaults) { self = Appearance(rawValue: preferences.string(forKey: "appearance") ?? "") ?? .system }
  }
  // One try to sign in: begun, and slow once the person should see that it works.
  enum SignInTry { case none, begun, slow }
  enum Sheet: String, Identifiable {
    case keep, roomSignIn, address, code, link, you, adoption, discardAdoption
    case appleQuestion = "23a", appleAddress = "23b", appleAdded = "23c", appleNoAccount, appleExpired
    var id: String { rawValue }
    var telemetryName: String {
      switch self {
      case .discardAdoption: "discard_adoption"
      case .roomSignIn: "room_sign_in"
      case .appleNoAccount: "apple_no_account"
      case .appleExpired: "apple_expired"
      case .link: "address"
      default: rawValue
      }
    }
    // The sign-in question, which an alert asks over what stands: the phone's work added or discarded, then the discard once more.
    var asks: Bool { self == .adoption || self == .discardAdoption }
    // A step with a field, which takes the keyboard as its page stands.
    var takesKeyboard: Bool {
      switch self {
      case .address, .appleAddress, .code, .link: true
      case .keep, .roomSignIn, .you, .adoption, .discardAdoption, .appleQuestion, .appleAdded, .appleNoAccount, .appleExpired: false
      }
    }
  }

  struct PendingSignIn {
    let identity: AuthIdentity
    let method: String
    let linked: Bool
    var needsAppleAttachment: Bool
    var receiptPending: Bool
  }

  // The app over its runtime, each room on its own product's store.
  convenience init(runtime: AppRuntime, preferences: UserDefaults, telemetry: any Telemetry = NoopTelemetry(), authRetryNow: @escaping () -> Date = Date.init, subscriptionStore: (any SubscriptionStore)? = nil, subscriptionTransport: (any SubscriptionTransport)? = nil) throws {
    try self.init(journal: runtime.journalRunner, gym: runtime.gymRunner, preferences: preferences, runtime: runtime, telemetry: telemetry,
                  authRetryNow: authRetryNow, subscriptionStore: subscriptionStore, subscriptionTransport: subscriptionTransport)
  }

  // `runtime`: none for a model that reads its two rooms alone, as unit tests make it.
  init(journal journalRunner: ActionRunner, gym gymRunner: ActionRunner, preferences: UserDefaults, runtime: AppRuntime? = nil, telemetry: any Telemetry = NoopTelemetry(), authRetryNow: @escaping () -> Date = Date.init, subscriptionStore: (any SubscriptionStore)? = nil, subscriptionTransport: (any SubscriptionTransport)? = nil) throws {
    self.preferences = preferences; self.runtime = runtime; self.telemetry = telemetry; self.authRetryNow = authRetryNow
    switchTimer = RoomSwitchTimer(telemetry: telemetry)
    // The account's door where the build has a server to reach; a board's model server keeps the answers on the phone.
    let door: any AiServicesDoor = if let runtime, !runtime.settings.modelServer { AiServicesREST(runtime: runtime, telemetry: telemetry) }
      else { UnreachableAiServicesDoor() }
    aiServices = AiServicesModel(door: door, preferences: preferences, account: try? runtime?.account(), clock: runtime?.wall ?? SystemClock(),
                                 telemetry: telemetry)
    journal = try JournalModel(runner: journalRunner, preferences: preferences, aiServices: aiServices, runtime: runtime, telemetry: telemetry)
    let subscription = SubscriptionModel(
      store: subscriptionStore ?? runtime?.subscriptionStore ?? NoopSubscriptionStore(),
      transport: subscriptionTransport ?? runtime?.subscriptionTransport ?? UnconfiguredSubscriptionTransport(),
      allowanceReader: runtime?.allowanceReader,
      telemetry: telemetry
    )
    self.subscription = subscription
    gym = GymModel(runner: gymRunner, aiServices: aiServices, runtime: runtime, telemetry: telemetry, phone: preferences,
                   coach: { try GymCoach.make(gym: $0, runtime: $1, reach: { subscription.windmillOneReach }) })
    runtime?.gymBinding.adoption = CoachAdoption(phone: preferences, archives: gym.coachArchives)
    runtime?.gymBinding.settleConversations()
    roadmap = runtime.map { (runtime: AppRuntime) -> RoadmapModel in
      // The room holds roadmap's notices view and the engine's status, so both stay live and observed.
      let (engine, notices) = (runtime.roadmapEngine, runtime.roadmapEngine.notices("roadmap"))
      let sync = RoadmapModel.Sync(online: { engine.status.reachable }, notices: { notices.notices }, dismiss: { try engine.dismissNotice($0) },
                                   binding: { _ = engine.status.account; return engine.activeBinding() })
      return RoadmapModel(records: RoadmapFixture.records(runtime), runner: runtime.roadmapRunner, phone: preferences, telemetry: telemetry,
                          wait: RoadmapFixture.wait(), graph: RoadmapFixture.graph(reports: GraphReports(telemetry)), boardFrames: RoadmapFixture.boardFrames(),
                          role: .owner(RoadmapLinks(sources: RoadmapFixture.sources(runtime, telemetry: telemetry))), sync: sync,
                          clipboard: RoadmapFixture.clipboard(), handedFile: RoadmapFixture.chosenFile, exportFile: RoadmapFixture.exportFile)
    }
    // Roadmap Coach in the room, in every build, signed in and signed out (roadmap-ios.md §8).
    if let roadmap, let runtime {
      do {
        let coach = try RoadmapCoach.make(runtime: runtime, telemetry: telemetry, services: aiServices, reach: { subscription.windmillOneReach })
        coach.room = roadmap
        roadmap.coach = coach
        coach.start()
      } catch { telemetry.failure("roadmap-coach-turn", kind: "unexpected") }
    }
    selectedRoom = Room(rawValue: preferences.string(forKey: "lastRoom") ?? "") ?? .journal
    welcome = preferences.string(forKey: "lastRoom") == nil && (!preferences.bool(forKey: "journalOpened") || preferences.bool(forKey: "roomWelcomeRequired"))
    keepDismissed = preferences.bool(forKey: "keepDismissed")
    appearance = Appearance(preferences: preferences)
    discardOwed = OwedDiscard(preferences)
    holdGym()
    journal.app = self
    // Talk in the journal room, where the build has a server to talk to (journal-talk.md §5), the room handing it today's
    // page at a press.
    if let runtime, runtime.settings.baseURL != nil {
      do {
        journal.talk = try TalkDriver.make(runtime: runtime, telemetry: telemetry, standings: talkStandings, services: aiServices, room: journal)
      } catch { telemetry.failure("journal-talk-access", kind: "unexpected", properties: ["room": "journal"]) }
    }
    subscription.sessionProvider = { [weak self] in
      guard let self, let account = self.account else { return nil }
      let token = self.authPaused ? nil : self.runtime?.replicas.tokens.token(for: account)
      return SubscriptionSession(accountId: account, token: token)
    }
    refresh()
    if let account {
      accountEmail = preferences.string(forKey: "accountEmail:\(account)") ?? ""
      accountName = preferences.string(forKey: "accountName:\(account)") ?? ""
    }
    if account != nil || journal.room?.stance == .holding || gym.hasData { welcome = false }
    if let runtime, let pending = try runtime.replicas.primary.pendingSignIn(), let token = runtime.replicas.tokens.token(for: pending) {
      let identity = AuthIdentity(account: pending, token: token, name: preferences.string(forKey: "accountName:\(pending)") ?? "",
                                email: preferences.string(forKey: "accountEmail:\(pending)") ?? "")
      pendingSignIn = PendingSignIn(identity: identity, method: preferences.string(forKey: "pendingAuthMethod") ?? "email", linked: preferences.bool(forKey: "pendingAuthLinked"), needsAppleAttachment: false, receiptPending: false)
      restoringSignIn = true; signInHeldUp = true; sheet = .you; welcome = false
    }
  }

  var canSignIn: Bool { runtime?.settings.baseURL != nil || runtime?.settings.modelServer == true }
  var authPaused: Bool { runtime?.authPaused == true }
  // A sign-in the server has verified but the engine has not finished.
  var signInPending: Bool { pendingSignIn != nil || signInSession?.isComplete == false }
  // One held up, which You carries until it lands or is given up; of a first try still under way it says nothing.
  var signInWaits: Bool { signInPending && signInHeldUp }
  var offline: Bool { runtime?.online == false }
  // A step that asks for no typing stands at half height, over the room it was opened from or over You.
  var compactSignInStep: Bool { [.keep, .roomSignIn, .appleQuestion, .appleNoAccount, .appleExpired].contains(sheet) }
  var compactAccountSheet: Bool { compactSignInStep && !signingInAgain }
  var editorReadOnly: Bool { working || accountTransition || (!signInDeferred && signInPending) || signOutSession != nil || discardOwed != nil }
  // The gym takes no change while an account leaves this phone: a sign-out held or running, or a closed account's discard.
  func holdGym() { gym.accountChanging = signingOut || signOutSession != nil || discardOwed != nil }
  var appleSessionToken: SessionToken? {
    guard !authPaused, let account else { return nil }
    return runtime?.replicas.tokens.token(for: account)
  }

  func reportBoundary(_ operation: String, error: any Error) {
    guard Store.failureKind(error) == nil, !(error is KeychainError), !(error is CancellationError),
          (error as? EngineError) != .unreachable, (error as? EngineError) != .upgradeRequired else { return }
    // The engine filed these itself: a stopped store's hello the stop (`sync_registry`), and an account change the product
    // that held it up (`sync_seat_change`).
    if case .registryStopped? = error as? EngineError { return }
    if case .productNotReady? = error as? EngineError { return }
    telemetry.failure(operation, kind: "unexpected")
  }
  func screenViewed(_ screen: String) { telemetry.event("first_run_screen_viewed", properties: ["screen": screen]) }
  func choose(_ action: String, screen: String) { telemetry.event("first_run_choice", properties: ["screen": screen, "action": action]) }

  func chooseAppearance(_ next: Appearance) {
    guard next != appearance else { return }
    appearance = next; preferences.set(next.rawValue, forKey: "appearance")
    telemetry.event("appearance_chosen", properties: ["appearance": next.rawValue])
  }

  // The server needs a newer app: the engine's flag, or a 426 at sign-in.
  var updateRequired: Bool { runtime?.upgradeRequired == true || updateRequiredAtSignIn }
  var updateTrigger: String { updateRequiredAtSignIn ? "sign_in" : "sync" }
  // Signed out nothing syncs: the update unlocks the sign-in.
  var updateMessage: String {
    account == nil ? String(localized: "Update Windmill to sign in. Your work is saved on this phone.")
      : String(localized: "Update Windmill to keep syncing. Your work is saved on this phone.")
  }

  // Once per launch while the flag holds; a sign-in refused for it asks again, as that attempt's answer.
  func noticeUpdateRequired() {
    guard updateRequired, !updateAlertShown else { return }
    askForUpdate()
  }

  func requireUpdateAtSignIn() {
    updateRequiredAtSignIn = true; error = nil
    askForUpdate()
  }

  // The alert is asked for here and recorded by `updateAlertPresented` once it is on screen, which the introduction or
  // another alert may delay.
  func askForUpdate() {
    updateAlertShown = true; updateAlert = true
  }

  func updateAlertPresented() {
    telemetry.event("client_update_required", properties: ["state": "shown", "status": "426", "trigger": updateTrigger])
  }

  func keepWorkingWithoutUpdate() {
    updateAlert = false
    telemetry.event("client_update_required", properties: ["action": "keep", "trigger": updateTrigger])
  }

  // Get the update, from the alert or You; the caller opens the destination and reports whether it could.
  func getUpdate() {
    updateAlert = false
    telemetry.event("client_update_required", properties: ["action": "update", "trigger": updateTrigger])
  }

  func updateOpened(_ accepted: Bool) {
    updateOpenFailed = !accepted
    if !accepted { telemetry.event("client_update_required", properties: ["action": "update", "outcome": "failed", "trigger": updateTrigger]) }
  }

  func dismissUpdateFailure() { updateOpenFailed = false }

  func openJournal() { openRoom(.journal) }
  func openYou() { journal.done(); sheet = .you }
  func openWindmillOne() {
    guard account != nil, !authPaused, sheet == nil, !roomSheetUp, subscription.canBuyAppStore else { return }
    journal.done()
    windmillOneOpen = true
  }

  func refreshSubscriptionIfNeeded() {
    guard account != nil,
          !(subscription.transport is UnconfiguredSubscriptionTransport),
          !authPaused,
          subscription.readState == .idle || subscription.readState == .unavailable else { return }
    Task { await subscription.refresh() }
  }

  // Syncing waits on the person: the account to sign in again, or the app to be updated, for the account or for the
  // sign-in that is finishing.
  var syncingPaused: Bool {
    if updateRequired { return account != nil || signInPending }
    return account != nil && authPaused
  }

  // You's identity: the account's name, or its email when no name is set, over its one status; signed out, that the work is
  // only on this phone, over what the phone holds.
  var identityTitle: String {
    guard account == nil else { return accountName.nilIfEmpty ?? accountEmail }
    return phoneHoldings == nil ? String(localized: "Not signed in") : String(localized: "Only on this phone")
  }
  var identityStatus: String? {
    if syncingPaused { return String(localized: "Syncing paused") }
    guard account != nil else { return phoneHoldings }
    // Words of today's page that no save has kept are in no store to be counted.
    let everythingIsSent = runtime?.unsentChanges ?? 0 == 0 && !journal.dirty
    return everythingIsSent ? String(localized: "Backed up") : String(localized: "Not backed up yet")
  }

  // One count for each room that holds something: 3 pages, 1 workout, 1 roadmap.
  var phoneHoldings: String? {
    let pages = journal.room?.days.filter { $0.document.isWritten }.count ?? 0
    let roadmaps = roadmap?.rootCount ?? 0
    let counts = [
      pages == 0 ? nil : String(localized: "\(pages) pages", locale: .app, comment: "The written journal pages this phone holds, in You"),
      gym.phoneCount,
      roadmaps == 0 ? nil : String(localized: "\(roadmaps) roadmaps", locale: .app),
    ].compactMap { $0 }
    return counts.isEmpty ? nil : counts.formatted(.list(type: .and, width: .narrow).locale(.app))
  }

  // The roadmaps on this phone that stand on their own: a sign-in decides by them, which waits for no view.
  func standingRoadmaps() throws -> Int {
    try runtime?.roadmapRunner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).all(in: .drawn).count { $0.parent == nil } } ?? 0
  }

  func openRoom(_ room: Room) {
    guard !editorReadOnly else { return }
    if !welcome, selectedRoom == .journal { journal.liftInk() }
    journal.done()
    selectedRoom = room; welcome = false; preferences.set(false, forKey: "roomWelcomeRequired")
    choose("open_" + room.rawValue, screen: "welcome")
    if room == .journal { journal.openJournal() }
  }

  // Each room follows its own records, so the one that comes to the front stands as it was left, or as its news made it, and
  // reads nothing. What the gym says of days and of an open workout stands by its clock too, which turns as it comes.
  func switchRoom(_ room: Room) {
    guard !editorReadOnly else { return }
    if selectedRoom == .journal { journal.liftInk() }
    guard room != selectedRoom else { return }
    journal.done()
    selectedRoom = room
    switchTimer.began(room)

    switch room {
    case .journal:
      preferences.set(true, forKey: "journalOpened")
      journal.recordInvitations()
      journal.automaticallyShowInk()
    case .gym:
      gym.turnClock()
    case .roadmap:
      break
    }
  }

  // Both rooms and the account read anew: at launch, once the account or its replica changed, and for a write made with no
  // room in front.
  func refresh() {
    journal.refresh(); poll(); gym.refresh(); advanceRestore()
  }

  // 02c: SignInRestore's rule opens the room and ends the arrival; a phone out of reach opens it at once and stops.
  func advanceRestore() {
    guard var restore else { return }
    let now = Date(), reachable = runtime?.online != false && !authPaused && !updateRequired
    restore.land(Dictionary(uniqueKeysWithValues: restore.rooms.map { ($0, restoreLanded($0)) }),
                 arrived: Set(restore.rooms.filter(restoreArrived)), at: now)
    if case .open(let room) = restore.step(at: now, reachable: reachable) {
      restore.opened = true
      selectedRoom = room; preferences.set(false, forKey: "roomWelcomeRequired")
      telemetry.event("sign_in_restore", properties: ["stage": "room_opened"])
    }
    if !reachable { self.restore = nil; return }
    if restore.step(at: now, reachable: reachable) == .complete {
      self.restore = nil
      telemetry.event("sign_in_restore", properties: ["stage": "complete"])
      return
    }
    if self.restore != restore { self.restore = restore }
  }

  // A room's visible headline records in the account's replica, as the hello tallies them, read past the room's own view.
  func restoreLanded(_ room: Room) -> Int {
    let landed = try? room == .journal
      ? journal.runner.read(Journal.scope) { try $0.repository(Page.self).all(in: .drawn).count }
      : gym.runner.read(Gym.scope) { try $0.repository(Session.self).all(in: .drawn).count }
    return landed ?? 0
  }
  func restoreArrived(_ room: Room) -> Bool {
    let (runner, scope) = room == .journal ? (journal.runner, Journal.scope) : (gym.runner, Gym.scope)
    return (try? runner.read(scope) { read in try !read.isAnonymous && read.firstPullComplete() }) ?? false
  }

  // Once a store moved: the account and the connection, and Talk's word that the journal's scope may have been pulled. The
  // rooms observe their own records.
  func poll() {
    polledThrough = runtime?.lastChanges
    journal.recoverTalk()
    do {
      // Set only when it changed, so a poll that changes nothing redraws nothing (GymModel.publish).
      if let runtime {
        let polled = try runtime.account()
        if account != polled { account = polled }
      }
    } catch {
      polledThrough = nil
      reportBoundary("auth_restore", error: error); self.error = String(localized: "Couldn't read the account. Your work stays on this phone. Try again.")
    }
    if windmillOneOpen, account == nil || authPaused { windmillOneOpen = false }
  }

  // A store moved since the last poll.
  var pollDue: Bool { runtime?.lastChanges != polledThrough }

  // What the clock and a return to the app may owe a read, and nothing while neither does: the account once a store moved,
  // the journal once its day turned or its last read failed.
  func readWhatIsDue() {
    if pollDue { poll() }
    if journal.readDue {
      journal.refresh()
      journal.recoverTalk()
    }
  }

  // The scene's phase: the journal draws a take's settled words alone while it is not active (journal-talk.md §5.3), and a
  // return turns the gym's clock, which may have stood still while the app was away.
  func scenePhaseChanged(_ phase: ScenePhase) {
    journal.sceneActive = phase == .active
    gym.sceneActive = phase == .active
    switch phase {
    case .inactive: keepTyping()
    case .background: background()
    case .active:
      readWhatIsDue()
      gym.turnClock()
      journal.recoverTalk()
      Task { await aiServices.read() }
    @unknown default: keepTyping()
    }
  }

  // Leaving ends a Talk take with the words it has (journal-talk.md R-5), has the phone keep what is being written of a step
  // in the Roadmap room, and sends its band away.
  func background() { switchTimer.left(); journal.talk?.background(); keepTyping(); gym.background(); roadmap?.flush() }

  // What is typed and not yet kept is kept as the app leaves the front: nothing on the phone asks before it goes, and the
  // system may end the app there without a word to it.
  func keepTyping() {
    if journal.dirty { journal.save() }
    gym.workout.flushRack()
    roadmap?.keepWriting()
  }

  @discardableResult func flushRooms() -> Bool {
    if journal.dirty && !journal.save() { error = journal.error; return false }
    guard gym.flush() else { error = gym.error; return false }
    roadmap?.flush()
    return true
  }

  // Where Talk keeps what the last check found for the account (D-7), which goes with the account.
  var talkStandings: TalkStandingPreferences { TalkStandingPreferences(preferences) }

  // An account change no check of the app's can still refuse is under way: the phone keeps what is being written of a step in
  // the Roadmap room and its band leaves, and the room keeps nothing in memory of the account before: no line, no change set aside, no roadmap's
  // name, and Talk's standing goes.
  func beforeAccountChange() {
    journal.talkSeatWillChange()
    talkStandings.forget()
    roadmap?.flush()
    roadmap?.forgetAccount()
    windmillOneOpen = false
    subscription.resetForAccountChange()
  }

  func start() async {
    guard let runtime else { return }
    if let backupTask {
      await withTaskCancellationHandler { await backupTask.value } onCancel: { backupTask.cancel() }
      return
    }
    let restoring = restoringSignIn
    if observationTask == nil {
      let events = runtime.replicas.events()
      observationTask = Task { [weak self] in
        for await event in events {
          switch event {
          case .activeReplicaChanged:
            self?.refresh()
          case .registryCleared:
            // A store the stop kept from the account joins it now: the timer goes on with the backup.
            self?.refresh()
            self?.syncStarted = false
            self?.recoveryDue = nil
          case .ended, .digestMismatch, .pushMalformed, .orphanOriginGone, .inverseSettled, .adoptionGaveUp:
            break
          }
        }
      }
    }
    journal.start()
    gym.start()
    roadmap?.start()
    subscription.start()
    Task { await runtime.revokeSignedOutSessions(force: true) }
    if timerTask == nil {
      timerTask = Task { [weak self] in
        while !Task.isCancelled {
          try? await Task.sleep(for: .milliseconds(350))
          guard let self, !Task.isCancelled else { return }
          self.readWhatIsDue()
          self.advanceRestore()
          self.noticeUpdateRequired()
          self.expireAppleTicket()
          if !self.signInDeferred, !self.restoringSignIn, self.pendingSignIn != nil, !self.working, !self.accountTransition, self.authRetryAt <= self.authRetryNow() {
            self.performAuthentication { await self.retryAuthenticatedSignIn() }
          }
          if !self.signInDeferred, !self.syncStarted, self.backupTask == nil, !self.journal.dirty {
            _ = self.startBackup()
          }
          Task { await self.runtime?.revokeSignedOutSessions() }
        }
      }
    }
    let backup = startBackup()
    await withTaskCancellationHandler { await backup.value } onCancel: { backup.cancel() }
    guard !Task.isCancelled, !backup.isCancelled else { return }
    refresh()
    runtime.updateTelemetryIdentity()
    refreshSubscriptionIfNeeded()
    if !syncStarted {
      let outcome = journal.dirty ? (account == nil ? "anonymous" : authPaused ? "paused" : "signed_in") : "failed"
      telemetry.event("auth_restore", properties: ["outcome": outcome])
    }
    if !welcome, !restoring, selectedRoom == .journal { journal.automaticallyShowInk() }
  }

  func startBackup() -> Task<Void, Never> {
    if let backupTask { return backupTask }
    let task = Task { await self.resumeBackup(); self.backupTask = nil }
    backupTask = task
    return task
  }

  func resumeBackup() async {
    guard !Task.isCancelled, !syncStarted, !resumingBackup, !accountTransition, !working,
          signOutSession == nil, discardOwed == nil, signInSession?.isComplete != false || restoringSignIn,
          pendingSignIn == nil || restoringSignIn, let runtime else { return }
    if let recoveryDue, recoveryDue > ContinuousClock.now { return }
    let generation = authGeneration
    let restoring = restoringSignIn
    resumingBackup = true
    defer { resumingBackup = false }
    accountTransition = restoring
    if restoring { journal.editing = false }
    defer { if authGeneration == generation { accountTransition = false } }
    if !flushRooms() { return }
    await runtime.replicas.start()
    guard !Task.isCancelled, authGeneration == generation else { return }
    do {
      // A sign-in cut short, or a store that never joined the account: every store joins it, or the question for the work
      // made signed out opens. An account change the person began meanwhile goes first.
      let resumed = try await runtime.replicas.resumeSignIn()
      try Task.checkCancellation()
      guard restoring || (!accountTransition && !working && signOutSession == nil && discardOwed == nil) else { return }
      setSignInSession(resumed)
      if let resumed, !resumed.isComplete, pendingAdoptions.isEmpty { try await completeAdoption(resumed) }
      syncStarted = true
      recoveryDue = nil; recoveryDelayMs = Constants.backoffBaseMs
      refresh()
      runtime.updateTelemetryIdentity()
      subscription.sessionRefreshed()
      refreshSubscriptionIfNeeded()
      if restoringSignIn {
        if let pending = pendingSignIn, preferences.string(forKey: "pendingAuthMethod") != nil {
          telemetry.event("auth_signed_in", properties: ["method": pending.method, "outcome": pending.linked ? "linked" : "ok"])
        }
        pendingSignIn = nil; restoringSignIn = false
        preferences.removeObject(forKey: "pendingAuthMethod"); preferences.removeObject(forKey: "pendingAuthLinked")
        presentSignInResult()
      } else if signInSession?.isComplete == false { sheet = .adoption }
      telemetry.event("auth_restore", properties: ["outcome": account == nil ? "anonymous" : authPaused ? "paused" : "signed_in"])
    } catch {
      guard !Task.isCancelled, !(error is CancellationError) else { return }
      let delayMs = Int64.random(in: Constants.backoffBaseMs...recoveryDelayMs)
      recoveryDue = ContinuousClock.now.advanced(by: .milliseconds(delayMs))
      recoveryDelayMs = min(recoveryDelayMs * 2, Constants.backoffLiveCeilingMs)
      guard !(error is EngineError) else { return }
      reportBoundary("auth_restore", error: error)
    }
  }

  func keep(routines: Bool = false) { keepRoutines = routines; choose("keep", screen: selectedRoom.rawValue); journal.done(); keepSheetPresented = true; sheet = .keep }

  // What a room opens the sign-in for: Fork on a shared roadmap's cover or in the attach list (Roadmap · iOS 09.9a, 07.12b),
  // Sign In on a link the phone could not open, which may be the person's own (09.10b), Sign In on the Share sheet (09.2a),
  // or Talk pressed signed out (Journal · iOS 03T.02). You opens it for its own paused account, again (Shell · iOS S.5).
  enum RoomSignIn {
    case fork, link, share, talk, again
  }

  // The shell's sign-in, opened by a room for one of its own verbs, as a sheet of its own: closing it leaves the journal's
  // offer to keep its pages as it was.
  func signIn(for reason: RoomSignIn) {
    guard sheet == nil else { return }
    signInFor = reason; sheet = .roomSignIn
  }

  // You signs its paused account in again and stands under all of it until the sheet closes: under the step, which leaves
  // once the account is back or the step is closed, and under the question the sign-in may end in.
  var signsInOverYou: Bool { signInFor == .again && account != nil }
  var signingInAgain: Bool { signsInOverYou && sheet != .you && sheet?.asks == false }

  func signInAgain() {
    guard sheet == .you, account != nil, authPaused else { return }
    choose("sign_in", screen: "you")
    error = nil; signInFor = .again; sheet = .roomSignIn
  }

  // A verified sign-in still attaching Apple keeps what attaches it, for You's Try again.
  func closeSignInAgain() {
    guard signingInAgain else { return }
    choose("close", screen: sheet?.telemetryName ?? "room_sign_in")
    cancelAuthentication()
    if pendingSignIn == nil { appleAuthorization = nil }
    appleTicket = nil; error = nil; sheet = .you
  }

  // The shell's sheet closes as its Close or a swipe closes it: an authentication under way ends with it.
  func closeSheet() {
    cancelAuthentication()
    sheet = nil
  }

  // A URL the system handed the app: its own scheme's `windmill://workout`, the Live Activity's, or an address on the site
  // the app claims, which is a roadmap's (Roadmap on iOS §4). Its own scheme names no other door, which is told.
  func open(_ url: URL) {
    switch (url.scheme?.lowercased(), url.host()?.lowercased()) {
    case ("windmill"?, "workout"?): open(.workout)
    case ("windmill"?, _): telemetry.event("app_url_refused")
    default: open(.roadmapLink(url))
    }
  }

  // A door outside the app. It overtakes what an earlier link left waiting, here or in the Roadmap room, each told so, so
  // the latest door wins. The workout, Routines and a quick action open at once, their rooms showing what the phone holds
  // read-only while the account changes. A roadmap's link waits while the shell cannot follow it, an account changing or
  // a sign-in's arrival (02c) on screen, and is followed as soon as it can. Any of them waits on a changed form it would close.
  func open(_ door: Door) {
    if let roadmap, let links = roadmap.links {
      if case .roadmapLink(let waiting)? = pendingDoor { links.tellOvertaken(ClaimedLink(waiting, on: links.sources.site), in: roadmap) }
      links.overtake(in: roadmap)
    }

    pendingDoor = door
    pendingDoorAsked = nil
    openPendingDoor()
  }

  func opensNow(_ door: Door) -> Bool {
    switch door {
    case .workout, .routines, .quickAction: true
    case .roadmapLink: !editorReadOnly && (restore?.opened ?? true)
    }
  }

  // The form a door asks first, in the room the person is in, while words no one has saved stand there. The journal saves
  // its own.
  var formToAsk: OpenForm? {
    switch selectedRoom {
    case .gym: gym.forms.toAsk
    case .roadmap: roadmap?.formToAsk
    case .journal: nil
    }
  }

  // Whether a door leaves the forms in front of the person standing: it leads to the room they are in, and neither starts a
  // workout nor raises the hidden one over them.
  func leavesForms(_ door: Door) -> Bool {
    switch door {
    case .routines: selectedRoom == .gym
    case .workout, .quickAction(.openWorkout): selectedRoom == .gym && !gym.workoutHidden
    case .quickAction(.start): selectedRoom == .gym && !gym.workoutHidden && gym.openSession != nil
    case .quickAction(.write): selectedRoom == .journal
    case .roadmapLink: false
    }
  }

  // The pending door opens if it can; otherwise what keeps it waiting is watched, once however many doors wait on it, and
  // it is asked again when that changes. A changed form it would close is asked, once for each door, to let its words go;
  // the form under it is asked next, and the door opens once every form's words are saved or discarded. A roadmap's link:
  // what stands in front gives way, Where to start?, Windmill One and the shell's sheet as their Close closes them, and the
  // room the person was in; the Roadmap room comes to the front and follows it.
  func openPendingDoor() {
    guard let door = pendingDoor else { return }
    let opens = opensNow(door), form = leavesForms(door) ? nil : formToAsk
    if opens, let form, form.id != pendingDoorAsked {
      pendingDoorAsked = form.id
      form.ask()
    }
    guard opens, form == nil else {
      guard !pendingDoorWatched else { return }
      pendingDoorWatched = true
      withObservationTracking {
        _ = (editorReadOnly, restore?.opened, formToAsk?.id)
      } onChange: { [weak self] in
        Task { @MainActor [weak self] in
          self?.pendingDoorWatched = false
          self?.openPendingDoor()
        }
      }
      return
    }

    pendingDoor = nil
    switch door {
    case .workout: openActivityWorkout()
    case .routines: openRoutines()
    case .quickAction(let action): perform(action)
    case .roadmapLink(let url):
      guard let roadmap, let links = roadmap.links else { return }
      welcome = false
      windmillOneOpen = false
      if sheet != nil { closeSheet() }
      switchRoom(.roadmap)
      links.follow(ClaimedLink(url, on: links.sources.site), in: roadmap)
    }
  }

  func closeKeep() { choose("close", screen: "keep"); sheet = nil; dismissKeep() }

  func dismissKeep() {
    guard journal.room?.keepDue == true else { return }
    keepDismissed = true; preferences.set(true, forKey: "keepDismissed")
  }

  func dismissSheet() {
    cancelAuthentication()
    signInFor = nil
    if keepSheetPresented { dismissKeep() }
    keepSheetPresented = false
    appleTicket = nil; appleLinkedReceipt = false; error = nil
    if pendingSignIn == nil { appleAuthorization = nil }
  }

  // A try to sign in begins, by Apple, a code or a link. One that takes its time shows that it works: under Apple's door, in
  // *Create account* or in the code's field.
  func beginSignInTry() {
    let generation = authGeneration
    signInTry = .begun
    Task {
      try? await Task.sleep(for: .milliseconds(800))
      if authGeneration == generation, signInTry == .begun { signInTry = .slow }
    }
  }

  func cancelAuthentication() {
    authGeneration += 1
    authTask?.cancel(); authTask = nil
    if pendingSignIn != nil || signInSession?.isComplete == false { signInDeferred = true; signInHeldUp = true; backupTask?.cancel() }
    working = false; accountTransition = false; signingOut = false; signInTry = .none
  }

  func performAuthentication(_ operation: @escaping @MainActor () async -> Void) {
    guard authTask == nil, !working, !accountTransition else { return }
    if !restoringSignIn { backupTask?.cancel() }
    authGeneration += 1
    let generation = authGeneration
    authTask = Task {
      guard !Task.isCancelled, self.authGeneration == generation else { return }
      await operation()
      if self.authGeneration == generation { self.authTask = nil }
    }
  }

  func useEmail() {
    guard !signInPending else { return }
    cancelAuthentication()
    choose("email", screen: sheet?.telemetryName ?? "keep")
    appleTicket = nil; appleAuthorization = nil; error = nil; sheet = .address
  }

  func useAppleAccount() {
    cancelAuthentication()
    guard !expireAppleTicket() else { return }
    choose("use_account", screen: "23a"); authSelection += 1
    code = ""; error = nil; sheet = .appleAddress
  }

  func closeAppleStep() {
    choose("close", screen: sheet?.telemetryName ?? "23a")
    appleTicket = nil; appleAuthorization = nil; error = nil; sheet = appleOrigin
  }

  @discardableResult func expireAppleTicket() -> Bool {
    guard !working, pendingSignIn == nil, let ticket = appleTicket, ticket.expiresAt <= Date() else { return false }
    appleTicket = nil; appleAuthorization = nil; error = nil; sheet = .appleExpired
    return true
  }

  func showAuthError(_ failure: any Error) {
    if (failure as? EngineError) == .upgradeRequired || (failure as? AuthRefusal)?.code == AuthRefusal.updateRequired.code {
      requireUpdateAtSignIn(); return
    }
    if let refusal = failure as? AuthRefusal {
      if refusal.code == "apple-ticket-expired" { appleTicket = nil; appleAuthorization = nil; error = nil; sheet = .appleExpired; return }
      if refusal.code == "no-account" { error = nil; sheet = .appleNoAccount; return }
      if refusal.code == "identity-taken" { identityTaken = true; screenViewed("24d"); error = nil; return }
    }
    let offline = (failure as? AuthRefusal)?.code == "offline" || (failure as? URLError).map {
      [.notConnectedToInternet, .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed, .networkConnectionLost, .timedOut].contains($0.code)
    } == true
    if failure is CancellationError || (failure as? URLError)?.code == .cancelled { return }
    error = offline ? AuthRefusal.offline.message : failure.localizedDescription
  }

  func createAppleAccount() async {
    guard !working, pendingSignIn == nil, !expireAppleTicket(), let ticket = appleTicket, let auth = runtime?.auth else { return }
    guard account == nil else { error = Self.sameAccountRequired; return }
    choose("create_account", screen: sheet == .appleNoAccount ? "apple_no_account" : "23a"); authSelection += 1
    let generation = authGeneration
    beginSignInTry(); working = true; accountTransition = true; error = nil
    defer { if authGeneration == generation { signInTry = .none; working = false; accountTransition = false } }
    do {
      let identity = try await auth.createApple(ticket: ticket)
      appleLinkedReceipt = false
      try await acceptAuthenticatedSignIn(identity, method: "apple")
    } catch { telemetry.event("auth_signed_in", properties: ["method": "apple", "outcome": "failed"]); showAuthError(error) }
  }

  func loadSignInMethods() async {
    guard let token = appleSessionToken, let auth = runtime?.auth else { return }
    let current = account
    methodsGeneration += 1
    let generation = methodsGeneration
    do {
      let methods = try await auth.signInMethods(token: token)
      guard account == current, methodsGeneration == generation else { return }
      signInMethods = methods
      accountEmail = methods.first(where: { $0.kind == "email" })?.email ?? accountEmail
      if let account { preferences.set(accountEmail, forKey: "accountEmail:\(account)") }
    } catch { if account == current, methodsGeneration == generation { showAuthError(error) } }
  }

  func askToRemoveApple() { removingApple = true; screenViewed("24c") }
  func confirmAppleRemoval() { removingApple = false; performAuthentication { await self.removeApple() } }
  // Leaving the question any way but Remove Apple counts as Cancel, as the iOS 26 dialog has no Cancel button.
  func cancelAppleRemoval() {
    guard removingApple else { return }
    removingApple = false; choose("cancel", screen: "24c")
  }
  func removeApple() async {
    guard !working, let token = appleSessionToken, let auth = runtime?.auth else { return }
    choose("remove_apple", screen: "24c")
    methodsGeneration += 1
    let generation = authGeneration
    working = true; error = nil
    defer { if authGeneration == generation { working = false } }
    do { try await auth.removeApple(token: token); signInMethods.removeAll { $0.kind == "apple" } }
    catch { showAuthError(error) }
  }

  func sendCode() async {
    guard !working, pendingSignIn == nil, let auth = runtime?.auth else { return }
    if expireAppleTicket() { return }
    if appleTicket != nil, account != nil, !accountEmail.isEmpty, email.lowercased() != accountEmail.lowercased() {
      error = Self.sameAccountRequired; return
    }
    if sheet == .code, let sent = codeSentAt, Date().timeIntervalSince(sent) < 30 { return }
    if sheet == .code { choose("resend", screen: "code") }
    telemetry.event("auth_code_requested", properties: ["method": "email"])
    let generation = authGeneration
    working = true; error = nil
    defer { if authGeneration == generation { working = false } }
    do {
      try await auth.requestCode(email: email)
      try Task.checkCancellation()
      telemetry.event("auth_code_sent", properties: ["method": "email", "outcome": "ok"])
      codeSentAt = Date(); code = ""; sheet = .code
    } catch { telemetry.event("auth_code_sent", properties: ["method": "email", "outcome": "failed"]); showAuthError(error) }
  }

  func verifyCode() async {
    guard !working, pendingSignIn == nil, code.count == 6, let auth = runtime?.auth else { return }
    if expireAppleTicket() { return }
    if appleTicket != nil, account != nil, !accountEmail.isEmpty, email.lowercased() != accountEmail.lowercased() {
      error = Self.sameAccountRequired; return
    }
    let generation = authGeneration
    beginSignInTry(); working = true; error = nil
    defer { if authGeneration == generation { signInTry = .none; working = false } }
    accountTransition = true; journal.editing = false
    defer { if authGeneration == generation { accountTransition = false } }
    let method = appleTicket == nil ? "email" : "apple"
    telemetry.event("auth_sign_in_started", properties: ["method": method])
    do {
      let reauthenticatingApple = appleTicket != nil && account != nil
      let identity = try await auth.verifyCode(email: email, code: code, appleTicket: reauthenticatingApple ? nil : appleTicket)
      try Task.checkCancellation()
      try await acceptAuthenticatedSignIn(identity, method: method, attachApple: reauthenticatingApple)
    }
    catch { telemetry.event("auth_signed_in", properties: ["method": method, "outcome": "failed"]); showAuthError(error) }
  }

  func acceptAuthenticatedSignIn(_ identity: AuthIdentity, method: String, attachApple: Bool = false) async throws {
    try Task.checkCancellation()
    if let current = account, !current.utf8.elementsEqual(identity.account.utf8) {
      try? await runtime?.auth.logout(token: identity.token)
      throw AppFailure(message: Self.sameAccountRequired)
    }
    signInHeldUp = false
    pendingSignIn = PendingSignIn(identity: identity, method: method, linked: identity.appleAttached || attachApple, needsAppleAttachment: attachApple, receiptPending: identity.appleAttached || attachApple)
    preferences.set(method, forKey: "pendingAuthMethod")
    preferences.set(identity.appleAttached || attachApple, forKey: "pendingAuthLinked")
    appleTicket = nil
    await continueAuthenticatedSignIn()
  }

  func verifyLink(_ link: String) async {
    guard !working, pendingSignIn == nil, appleTicket == nil, let auth = runtime?.auth else { return }
    let generation = authGeneration
    beginSignInTry(); working = true; accountTransition = true; error = nil; journal.done()
    defer { if authGeneration == generation { signInTry = .none; working = false; accountTransition = false } }
    telemetry.event("auth_sign_in_started", properties: ["method": "email"])
    do { try await acceptAuthenticatedSignIn(auth.verifyLink(link), method: "email") }
    catch { telemetry.event("auth_signed_in", properties: ["method": "email", "outcome": "failed"]); showAuthError(error) }
  }

  func retryAuthenticatedSignIn() async {
    guard !working, !accountTransition else { return }
    signInDeferred = false
    if pendingSignIn == nil, signInSession?.isComplete == false { sheet = .adoption; return }
    guard pendingSignIn != nil else { return }
    if restoringSignIn { recoveryDue = nil; await resumeBackup(); return }
    let generation = authGeneration
    working = true; accountTransition = true; error = nil
    defer { if authGeneration == generation { working = false; accountTransition = false } }
    await continueAuthenticatedSignIn()
  }

  func continueAuthenticatedSignIn() async {
    guard var pending = pendingSignIn else { return }
    let reauthenticating = pending.needsAppleAttachment
    do {
      if pending.needsAppleAttachment {
        try await signIn(pending.identity, presentResult: false)
        guard let authorize = appleAuthorization, case .attached = try await authorize(pending.identity.token) else { throw URLError(.cannotParseResponse) }
        pending.needsAppleAttachment = false; pendingSignIn = pending; appleAuthorization = nil
      }
      if pending.receiptPending {
        pending.receiptPending = false; pendingSignIn = pending
        appleReceiptEmail = pending.identity.email.nilIfEmpty ?? email
        appleLinkedReceipt = true; sheet = .appleAdded; authSuccess += 1
        try await Task.sleep(for: .milliseconds(1200))
      }
      if reauthenticating { presentSignInResult() }
      else { try await signIn(pending.identity) }
      pendingSignIn = nil; appleAuthorization = nil; error = nil
      if !signInPending { signInDeferred = false }
      preferences.removeObject(forKey: "pendingAuthMethod"); preferences.removeObject(forKey: "pendingAuthLinked")
      telemetry.event("auth_signed_in", properties: ["method": pending.method, "outcome": pending.linked ? "linked" : "ok"])
    } catch {
      guard !Task.isCancelled else { return }
      signInHeldUp = true
      telemetry.event("auth_signed_in", properties: ["method": pending.method, "outcome": "failed"])
      if (error as? EngineError) == .upgradeRequired {
        // The sign-in waits for the update; the rooms stay open meanwhile.
        signInDeferred = true; sheet = .you; requireUpdateAtSignIn(); return
      }
      if let refusal = error as? AuthRefusal, pending.needsAppleAttachment, refusal.code != "offline" {
        pendingSignIn = nil; appleAuthorization = nil; sheet = .you; showAuthError(error)
        preferences.removeObject(forKey: "pendingAuthMethod"); preferences.removeObject(forKey: "pendingAuthLinked")
        return
      }
      // You's Finish signing in section says a connection is needed; only another refusal has words of its own.
      authRetryAt = authRetryNow().addingTimeInterval(5); sheet = .you
      let offline = (error as? EngineError) == .unreachable || (error as? AuthRefusal)?.code == "offline" || error is URLError
      self.error = offline ? nil : error.localizedDescription
    }
  }

  // The pending sign-in given up: the phone is left as it was before it, signed out with its work, every store the sign-in
  // bound signed out again, the verified session is revoked, and nothing resumes at the next launch. Where the sign-in is
  // pending no longer, it completed or was given up first: the question closes, and its session stays.
  func cancelSignIn() async {
    guard signInPending, !working, !accountTransition, let runtime,
          let account = pendingSignIn?.identity.account ?? signInSession?.account else { return }
    let method = pendingSignIn?.method ?? preferences.string(forKey: "pendingAuthMethod") ?? "email"
    cancelAuthentication()
    choose("cancel", screen: "auth_pending")

    let generation = authGeneration
    accountTransition = true
    defer { if authGeneration == generation { accountTransition = false } }
    let cancelled: Bool
    do {
      let revocation = try runtime.prepareRevocation(account: account)
      cancelled = try await runtime.replicas.cancelSignIn(account: account)
      if !cancelled, let revocation { try? runtime.revocations.delete(for: revocation) }
    } catch { reportBoundary("auth_sign_in", error: error); self.error = String(localized: "Couldn't cancel the sign-in. Try again."); return }

    pendingSignIn = nil; signInSession = nil; appleAuthorization = nil
    runtime.gymBinding.adoption?.forget()
    restoringSignIn = false; signInDeferred = false; updateRequiredAtSignIn = false; error = nil
    preferences.removeObject(forKey: "pendingAuthMethod"); preferences.removeObject(forKey: "pendingAuthLinked")
    clearAdoptionAnswers()
    guard cancelled else {
      refresh()
      return
    }

    telemetry.event("auth_signed_in", properties: ["method": method, "outcome": "cancelled"])
    Task { await runtime.revokeSignedOutSessions(force: true) }
    refresh()
  }

  func signIn(_ identity: AuthIdentity, presentResult: Bool = true) async throws {
    guard let runtime else { return }
    let generation = authGeneration
    accountTransition = true; journal.editing = false
    defer { if authGeneration == generation { accountTransition = false } }
    if !flushRooms() { throw AppFailure(message: String(localized: "Save your work before signing in. Try again.")) }
    if let current = account, !current.utf8.elementsEqual(identity.account.utf8) {
      try? await runtime.auth.logout(token: identity.token)
      throw AppFailure(message: Self.sameAccountRequired)
    }
    // Signing in again to the account the phone holds changes no store and releases nothing. A sign-in that changes the
    // seat settles it however it ends.
    let changing = account == nil
    if changing { beforeAccountChange() }
    defer { if changing { journal.talkSeatSettled() } }
    if let source = try? gym.runner.read(Gym.scope, { GymSeat(replica: $0.replica, isAnonymous: $0.isAnonymous).owner }) {
      runtime.gymBinding.adoption?.owe(from: source, to: identity.account)
    }
    accountName = identity.name
    accountEmail = identity.email.nilIfEmpty ?? email
    preferences.set(accountEmail, forKey: "accountEmail:\(identity.account)")
    preferences.set(accountName, forKey: "accountName:\(identity.account)")
    signInMethods = []
    methodsGeneration += 1
    do {
      try? await runtime.installation.bind(account: identity.account, token: identity.token)
      setSignInSession(try await runtime.replicas.signIn(account: identity.account, token: identity.token))
      if !changing { await pauseCleared() }
      if let session = signInSession, !session.isComplete, pendingAdoptions.isEmpty { try await completeAdoption(session) }
    }
    catch { reportBoundary("auth_sign_in", error: error); throw error }
    runtime.updateTelemetryIdentity()
    subscription.sessionRefreshed()
    refreshSubscriptionIfNeeded()
    // Closed while it finished, a sign-in presents nothing: what the person opened since stands.
    if presentResult, authGeneration == generation { presentSignInResult() }
  }

  // A store says its pause is over a moment after it takes the sign-in again, and until then the account has no token to
  // read with. What follows that sign-in waits for it, 3 s at most, so a store that never says so holds no step up.
  func pauseCleared() async {
    let deadline = ContinuousClock.now.advanced(by: .seconds(3))
    while authPaused, ContinuousClock.now < deadline {
      guard (try? await Task.sleep(for: .milliseconds(20))) != nil else { return }
    }
  }

  // A sign-in from Where to start? on a phone holding nothing brings the account's rooms back (02c); one that brings a paused
  // account back leaves You standing, its status turned.
  func presentSignInResult() {
    if signInSession?.isComplete == false { sheet = .adoption; return }
    if signsInOverYou { sheet = .you; authSuccess += 1; refresh(); return }
    let returning = welcome
    sheet = nil; welcome = false; refresh()
    guard returning, let account, let restore = SignInRestore(method: pendingSignIn?.method ?? "email",
                                                               holdings: runtime?.replicas.holdings(of: account) ?? [:], at: Date()) else { return }
    self.restore = restore
    telemetry.event("sign_in_restore", properties: ["stage": "started"])
    advanceRestore()
  }

  func beginSignOut() async {
    guard !accountTransition, let runtime else { return }
    let generation = authGeneration
    journal.liftInk()
    signOutRefusal = nil
    journal.editing = false
    choose("sign_out", screen: "you")
    guard flushRooms() else { await refuseSignOut(error ?? Self.signOutFailed); return }
    beforeAccountChange()
    // The seat settles here unless the sign-out is held for the person's answer, whose every end settles it.
    defer { if signOutSession == nil { journal.talkSeatSettled() } }
    accountTransition = true; signingOut = true
    defer { if authGeneration == generation { accountTransition = false; signingOut = false } }
    do {
      let session = try await runtime.replicas.signOut()
      guard !Task.isCancelled else { await session.cancel(); return }
      signOutSession = session
    } catch {
      guard !Task.isCancelled else { return }
      reportBoundary("auth_sign_out", error: error)
      await refuseSignOut(Self.signOutFailed)
    }
  }

  func finishSignOut(_ choice: SignOutChoice) async {
    guard !accountTransition, var session = signOutSession, let runtime else { return }
    accountTransition = true; signingOut = true; journal.editing = false
    defer { accountTransition = false; signingOut = false }
    let changed = String(localized: "Something changed while you chose. Sign out again.")
    var revocation: String?
    do {
      if journal.dirty {
        guard flushRooms() else { await refuseSignOut(error ?? Self.signOutFailed); return }
        await session.cancel()
        guard choice == .keep else { await refuseSignOut(changed); return }
        session = try await runtime.replicas.signOut(); signOutSession = session
      }
      revocation = try runtime.prepareRevocation(account: session.account)
      choose(choice == .keep ? "keep" : "discard", screen: "you")
      _ = try await session.finish(choice)
      if choice == .discard { discardUnsentToCoach(of: session.account) }
      runtime.updateTelemetryIdentity()
      telemetry.event("auth_signed_out", properties: ["outcome": "ok"])
      sheet = nil; forgetAccount(session.account)
      journal.talkSeatSettled()
      Task { await runtime.revokeSignedOutSessions(force: true) }
    } catch EngineError.signOutChanged, EngineError.signOutMissed {
      if let revocation { try? runtime.revocations.delete(for: revocation) }
      await refuseSignOut(changed)
    } catch {
      reportBoundary("auth_sign_out", error: error); if let revocation { try? runtime.revocations.delete(for: revocation) }
      await refuseSignOut(Self.signOutFailed)
    }
  }

  // The conversations holding a message typed to gym's Coach and not sent, which this phone alone keeps for the account. A
  // file that cannot be read may hold one, so it counts as one.
  func unsentToCoach(of account: String) -> Int {
    do { return try gym.coachArchives.archive(account).unsent } catch {
      reportBoundary("auth_sign_out", error: error)
      return 1
    }
  }

  // The seat has left, so a file that cannot be deleted holds up nothing: only its own account can open it.
  func discardUnsentToCoach(of account: String) {
    do { try gym.coachArchives.delete(account) } catch { reportBoundary("auth_sign_out", error: error) }
  }

  // The account has left this phone: none of it stays in the model or preferences, and Where to start? opens again.
  func forgetAccount(_ account: String) {
    signOutSession = nil; signInSession = nil; restore = nil; windmillOneOpen = false
    signInFor = nil; pendingSignIn = nil; signInDeferred = false; appleAuthorization = nil
    preferences.removeObject(forKey: "pendingAuthMethod"); preferences.removeObject(forKey: "pendingAuthLinked")
    preferences.removeObject(forKey: "accountName:\(account)"); preferences.removeObject(forKey: "accountEmail:\(account)")
    talkStandings.forget()
    journal.liftInk()
    self.account = nil; journal.forgetPage(); error = nil
    appleTicket = nil; signInMethods = []; accountEmail = ""; accountName = ""; appleLinkedReceipt = false
    email = ""; code = ""; codeSentAt = nil; appleReceiptEmail = ""
    keepDismissed = false; welcome = true; preferences.set(true, forKey: "roomWelcomeRequired"); preferences.removeObject(forKey: "lastRoom"); clearAdoptionAnswers(); refresh()
    preferences.removeObject(forKey: RoadmapModel.lastOpen); preferences.removeObject(forKey: RoadmapModel.lastLens)
    preferences.removeObject(forKey: RoadmapModel.toldNotices); roadmap?.landed.forget()
    preferences.set(false, forKey: "keepDismissed")
  }

  // A sign-out that could not begin, or an answer it could not carry out, ends the held sign-out and leaves the account
  // signed in; its reason waits under Sign out, never in the sign-in steps' error.
  func refuseSignOut(_ reason: String) async {
    await signOutSession?.cancel(); signOutSession = nil; signOutRefusal = reason; error = nil
    journal.talkSeatSettled()
    telemetry.event("auth_signed_out", properties: ["outcome": "refused"])
  }

  func authenticateApple(_ authorize: @escaping (SessionToken?) async throws -> AppleAuthResponse) async {
    guard !working, pendingSignIn == nil else { return }
    let attaching = appleSessionToken != nil
    appleTicket = nil; appleAuthorization = nil; appleLinkedReceipt = false
    if sheet == .keep || sheet == .roomSignIn || sheet == .you { appleOrigin = sheet ?? .keep }
    let generation = authGeneration
    beginSignInTry(); working = true; accountTransition = true; journal.editing = false; error = nil
    defer { if authGeneration == generation { signInTry = .none; working = false; accountTransition = false } }
    telemetry.event("auth_sign_in_started", properties: ["method": "apple"])
    do {
      let response = try await authorize(appleSessionToken)
      try Task.checkCancellation()
      switch response {
      case .ticket(let ticket):
        guard !attaching else { throw URLError(.cannotParseResponse) }
        appleTicket = ticket; error = nil
        if account != nil { appleAuthorization = authorize; email = accountEmail; sheet = .appleAddress }
        else { sheet = .appleQuestion }
      case .signedIn(let identity):
        guard !attaching else { throw URLError(.cannotParseResponse) }
        try await acceptAuthenticatedSignIn(identity, method: "apple")
      case .attached:
        guard attaching else { throw URLError(.cannotParseResponse) }
        await loadSignInMethods()
        try Task.checkCancellation()
        guard authGeneration == generation else { return }
        authSuccess += 1; sheet = .you
        telemetry.event("auth_signed_in", properties: ["method": "apple", "outcome": "linked"])
      }
    }
    catch { telemetry.event("auth_signed_in", properties: ["method": "apple", "outcome": "failed"]); showAuthError(error) }
  }

  func cancelSignOut() async {
    guard !accountTransition else { return }
    choose("cancel", screen: "you"); await signOutSession?.cancel(); signOutSession = nil; sheet = .you
    journal.talkSeatSettled()
  }

  // Why Sign out did nothing when the phone itself failed it; a room that cannot save says so in its own words instead.
  static let signOutFailed = String(localized: "Couldn't sign out. Try again.")
  // Why a sign-in another account answered does not go on; the phone's work waits for its own account.
  static let sameAccountRequired = String(localized: "Sign in to the same account to resume backup. Your pages stay with this account.")
  // Why the sign-in question asks again: what the phone holds moved while it was open.
  static let workChanged = String(localized: "The work changed. Choose again for the current counts.")

  // Sign out asks one question, and when the account has not confirmed some changes it says how many (16c, 16e).
  static func signOutMessage(unsent count: Int) -> String {
    if count == 0 { return String(localized: "Your pages and log stay in your account and leave this phone.") }
    return String(localized: "\(count) changes haven’t been confirmed by your account yet. Keep them on this phone until you sign in again, or discard them from this phone.",
                  locale: .app, comment: "Sign out's question when the account has not confirmed some changes")
  }

  struct SavedAdoption: Codable {
    let account: String
    let counted: [String: [String]]
    let counts: [String: [String: Int]]
    let answers: [String: String]
  }

  // Every room's decision still unanswered; one answer settles them all.
  var pendingAdoptions: [SignedOutDecision] {
    let decisions = signInSession?.decisions ?? []
    return Room.allCases.compactMap { room in decisions.first { $0.product == room.rawValue && adoptionAnswers[$0.product] == nil } }
  }

  // The question of the rooms still unanswered, and what the other rooms hold, which joins the account whatever is answered,
  // but for a room already answered Discard.
  var adoptionQuestion: AdoptionQuestion {
    let asked = Set(pendingAdoptions.compactMap { Room(rawValue: $0.product) })
    let joining = signedOutWork.filter { !asked.contains($0.key) && adoptionAnswers[$0.key.rawValue] != .discard }
    return AdoptionQuestion(asked: signedOutWork.filter { asked.contains($0.key) }, joining: joining)
  }

  var adoptionAlertTitle: String {
    if identityTaken { return String(localized: "Apple ID already in use") }
    return sheet == .discardAdoption ? adoptionQuestion.discardTitle : adoptionQuestion.title
  }
  var adoptionAlertMessage: String {
    if identityTaken { return AuthRefusal.identityTaken.message }
    if pendingAdoptions.isEmpty { return String(localized: "Your choices are kept. Try Add again to finish signing in.") }
    return sheet == .discardAdoption ? adoptionQuestion.discardMessage : adoptionQuestion.message
  }

  // The sign-in question's buttons in the alert's order. Its Discard only asks again; the second question's Cancel returns
  // to the first, and only its Discard deletes the phone's work.
  enum AdoptionButton: Equatable {
    case ok, add, discard, cancelSignIn, cancelDiscard, confirmDiscard
    var title: String {
      switch self {
      case .ok: String(localized: "OK")
      case .add: String(localized: "Add")
      case .discard, .confirmDiscard: String(localized: "Discard")
      case .cancelSignIn: String(localized: "Cancel sign-in")
      case .cancelDiscard: String(localized: "Cancel")
      }
    }
    var destructive: Bool { self == .discard || self == .confirmDiscard }
    var cancels: Bool { self == .cancelSignIn || self == .cancelDiscard }
  }

  var adoptionButtons: [AdoptionButton] {
    if identityTaken { return [.ok] }
    return sheet == .discardAdoption ? [.cancelDiscard, .confirmDiscard] : [.add, .discard, .cancelSignIn]
  }

  // `asked` is the work the question counted when it rose, so an answer never covers work it did not name.
  func press(_ button: AdoptionButton, asked: [SignedOutDecision]) async {
    switch button {
    case .ok: identityTaken = false
    case .add: await adopt(.add, asked: asked)
    case .discard: choose("discard", screen: "adoption"); sheet = .discardAdoption
    case .cancelSignIn: cancelAuthentication(); choose("cancel", screen: "adoption"); sheet = signsInOverYou ? .you : nil
    case .cancelDiscard: choose("cancel", screen: "discard_adoption"); sheet = .adoption
    case .confirmDiscard: await adopt(.discard, asked: asked)
    }
  }

  func setSignInSession(_ session: JoinedSignIn?) {
    signInSession = session
    adoptionAnswers = [:]; signedOutWork = [:]
    guard let session, !session.isComplete else { clearAdoptionAnswers(); return }
    if let data = preferences.data(forKey: "roomAdoption"),
      let saved = try? JSONDecoder().decode(SavedAdoption.self, from: data), saved.account == session.account {
      for decision in session.decisions {
        if saved.counted[decision.product] == decision.counted && saved.counts[decision.product] == decision.counts,
          let value = saved.answers[decision.product], let answer = LineageAnswer(rawValue: value) {
          adoptionAnswers[decision.product] = answer
        }
      }
    }
    for work in session.decisions + session.joins {
      guard let room = Room(rawValue: work.product) else { continue }
      do { signedOutWork[room] = try signedOutWork(work, in: room) } catch { reportBoundary("auth_adopt", error: error) }
    }
    if signedOutWork[.gym] == nil, let drafts = try? saidToCoachSignedOut(), drafts > 0 { signedOutWork[.gym] = SignedOutWork(unsaved: drafts) }
    // Added or discarded, a page left blank and a roadmap made and deleted signed out change nothing the person sees, so
    // with no written page, or no roadmap standing, the work joins the account unasked, as the web's rooms answer it.
    for (room, type) in [(Room.journal, Page.type), (.roadmap, RoadmapEntry.type)] where adoptionAnswers[room.rawValue] == nil {
      guard session.decisions.contains(where: { $0.product == room.rawValue }), signedOutWork[room]?.counts[type] == 0 else { continue }
      adoptionAnswers[room.rawValue] = .add
    }
  }

  // A room's work made signed out, as the phone shows it: a page once it is written, gym's records, a roadmap and a
  // conversation while they stand, and what was typed and not saved, gym Coach's conversations kept on the phone alone among
  // it. Gym's own device work is the copies of workouts the question counts already.
  func signedOutWork(_ work: SignedOutDecision, in room: Room) throws -> SignedOutWork {
    var held = SignedOutWork(counts: work.counts, unsaved: work.pending)
    switch room {
    case .journal:
      held.counts[Page.type] = try journal.readRoom().days.count
    case .roadmap:
      held.counts[RoadmapEntry.type] = try standingRoadmaps()
      held.counts[RoadmapDomain.CoachThread.type] = try runtime?.roadmapRunner.read(RoadmapDomain.CoachThread.scope) {
        try $0.repository(RoadmapDomain.CoachThread.self).all(in: .drawn).count
      }
    case .gym:
      held.unsaved = try saidToCoachSignedOut()
      let standing = try gym.runner.read(Gym.scope) { read in
        try [Session.type: read.repository(Session.self).all(in: .drawn).count, Routine.type: read.repository(Routine.self).all(in: .drawn).count,
             WeighIn.type: read.repository(WeighIn.self).all(in: .drawn).count, Exercise.type: read.repository(Exercise.self).all(in: .drawn).count,
             Note.type: read.repository(Note.self).all(in: .drawn).count]
      }
      for (type, count) in standing {
        guard let counted = held.counts[type], count < counted else { continue }
        held.counts[type] = count
        held.deleted += counted - count
      }
    }
    return held
  }

  // The conversations with gym's Coach this phone alone keeps for the signed-out seat, which a Discard of gym deletes.
  func saidToCoachSignedOut() throws -> Int {
    try runtime?.gymBinding.adoption?.owed() ?? 0
  }

  func clearAdoptionAnswers() {
    adoptionAnswers = [:]; signedOutWork = [:]
    preferences.removeObject(forKey: "roomAdoption")
  }

  func saveAdoptionAnswers(_ answers: [String: LineageAnswer], session: JoinedSignIn) throws {
    let saved = SavedAdoption(account: session.account,
      counted: Dictionary(uniqueKeysWithValues: session.decisions.map { ($0.product, $0.counted) }),
      counts: Dictionary(uniqueKeysWithValues: session.decisions.map { ($0.product, $0.counts) }),
      answers: answers.mapValues(\.rawValue))
    preferences.set(try JSONEncoder().encode(saved), forKey: "roomAdoption")
    adoptionAnswers = answers
  }

  func completeAdoption(_ session: JoinedSignIn) async throws {
    // No answer for gym: it joined by the one given before, which stands, or has nothing to ask about.
    if let answer = adoptionAnswers["gym"] { runtime?.gymBinding.adoption?.answer(discard: answer == .discard) }
    try await session.complete(adoptionAnswers)
    runtime?.updateTelemetryIdentity()
    journal.forgetPage()
    signInSession = nil; clearAdoptionAnswers(); sheet = signsInOverYou ? .you : nil; welcome = false; refresh()
  }

  // `asked` is what the question named when it was shown: the answer applies to those decisions only.
  func adopt(_ answer: LineageAnswer, asked: [SignedOutDecision]) async {
    guard !accountTransition, var session = signInSession else { return }
    let generation = authGeneration
    if pendingAdoptions.isEmpty {
      accountTransition = true
      defer { if authGeneration == generation { accountTransition = false } }
      guard flushRooms() else { return }
      do { try await completeAdoption(session) }
      catch EngineError.signInChanged { await recountAdoption() }
      catch { if !Task.isCancelled { reportBoundary("auth_adopt", error: error); self.error = String(localized: "Couldn't finish adding your work. Try again.") } }
      return
    }
    let pending = asked
    accountTransition = true; journal.editing = false
    defer { if authGeneration == generation { accountTransition = false } }
    do {
      if journal.dirty {
        guard flushRooms() else { return }
        if let recounted = try await runtime?.replicas.resumeSignIn() {
          try Task.checkCancellation()
          session = recounted; setSignInSession(recounted)
        }
        if !session.isComplete, pendingAdoptions.isEmpty { try await completeAdoption(session); return }
        if answer == .discard { sheet = .adoption; error = Self.workChanged; return }
      }
      guard pendingAdoptions == pending else { sheet = .adoption; error = Self.workChanged; return }
      var answers = adoptionAnswers
      for decision in pending { answers[decision.product] = answer }
      try saveAdoptionAnswers(answers, session: session)
      for decision in pending { telemetry.event("room_adoption_answered", properties: ["room": decision.product, "action": answer.rawValue]) }
      choose(answer == .add ? "add" : "discard", screen: "adoption")
      error = nil
      try await completeAdoption(session)
    } catch EngineError.signInChanged {
      await recountAdoption()
    } catch { if !Task.isCancelled { reportBoundary("auth_adopt", error: error); self.error = String(localized: "Couldn't finish adding your work. Your choices are kept; try again.") } }
  }

  func recountAdoption() async {
    do {
      let resumed = try await runtime?.replicas.resumeSignIn()
      try Task.checkCancellation()
      if let resumed { setSignInSession(resumed) }
      if let resumed, !resumed.isComplete, pendingAdoptions.isEmpty { try await completeAdoption(resumed); return }
      sheet = .adoption; error = Self.workChanged
    } catch {
      guard !Task.isCancelled else { return }
      reportBoundary("auth_adopt", error: error)
      signInHeldUp = true; sheet = .you
      self.error = (error as? EngineError) == .unreachable ? nil : String(localized: "Couldn't refresh your choices. Your work stays on this phone.")
    }
  }
}

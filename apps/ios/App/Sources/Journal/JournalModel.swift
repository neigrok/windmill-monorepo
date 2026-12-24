import Foundation
import Observation
import DomainKit
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncReplica
import SyncSchema
import SyncStore
import SyncIOS
import WindmillPlatform

@Observable @MainActor
final class JournalModel {
  let runner: ActionRunner
  let telemetry: any Telemetry
  let preferences: UserDefaults
  let runtime: AppRuntime?
  // Whether Talk and Echoes may use an AI service: Talk asks at a press while it is not on, the journal asks about Echoes.
  let aiServices: AiServicesModel
  var echoes: JournalEchoes
  @ObservationIgnored weak var app: AppModel? {
    didSet {
      followScreen()
      followEchoesAsk()
      raiseEchoesAsk()
    }
  }
  var keepInvitationShown = false
  var room: JournalRoom?
  var document = PageDocument()
  var editing = false {
    didSet {
      guard editing else { return }
      answerLeft = true
      deleteFailed = false
    }
  }
  var dirty = false
  // An input method still holds the editor's last words marked. Once they are finished as a save took them, the editor takes
  // the page it was kept from meanwhile.
  var composing = false {
    didSet { if oldValue && !composing && !dirty { refresh(throughEditing: true) } }
  }
  // Typing no save has taken for good: words waiting for one, or still being composed, which a save takes only as they stand.
  var typingUnsaved: Bool { dirty || editing && composing }
  // The page what is typed stands over, where it is not the account's own: a claim's, or one the account has yet to join, as on
  // a day the first pull has not brought. A save hands it on, so its words join the account's page where that has come since.
  @ObservationIgnored private var typedOver: PageDocument?
  // What the last read of the store found beside the room: that page for the editor's day, whether the account has yet to
  // answer or cover a claim of this phone's, and whether a take's mark stands for Talk to recover.
  @ObservationIgnored private var claimed: PageDocument?
  @ObservationIgnored private var awaitsClaim = false
  @ObservationIgnored private var markStands = false
  // The store's last change that read saw, none once a read failed.
  @ObservationIgnored private var readThrough: UInt64?
  // The journal's records and notices, which the room follows once the app has started.
  @ObservationIgnored private var recordViews: [RecordsView] = []
  @ObservationIgnored private var noticesView: NoticesView?
  var readFailed = false
  var error: String?
  var inkVisible = false
  private var firstOpenEligible: Bool
  var firstKept = false
  @ObservationIgnored var saveTask: Task<Void, Never>?
  var editorDay: LocalDay
  // Talk in this room (journal-talk.md): the driver of its takes, none where the build has no server.
  var talk: TalkDriver? { didSet { followTalk() } }
  // Whether the app's scene is active. One that is not, under the App Switcher, Control Centre or an alert, or on its way
  // out of the foreground, draws a take's page as saved, so the snapshot the system takes of it holds no word the store
  // does not (journal-talk.md §5.3).
  var sceneActive = true
  // Who keeps today's page from the editor (§5.3), none while it is the editor's.
  private(set) var pageHold: PageHold?
  // Talk's answer was sent away: the light on the words a take added by a tap on the page, the band and its light by its
  // control or a swipe, and either by writing, leaving the room or a new day, which keeps only the band of the take the
  // day's end itself ended; a press brings its own answer.
  private(set) var answerLeft = false
  // The last page a person asked to delete is still on this phone. The band that says so stands in the place of Talk's, so
  // it leaves by its control, by writing, at a press of Talk and with the room.
  private(set) var deleteFailed = false
  // A press opened the sign-in door; a sign-in from it presses again (R-4).
  @ObservationIgnored var signingInForTalk = false
  // How many of the room's presses of Talk have had their answer.
  private(set) var talkAnswers = 0
  // The finger on Talk, from its touch until it lifts or the system takes it (D-6); none while no finger holds Talk.
  private(set) var finger: TalkFinger?
  @ObservationIgnored private var holding: Task<Void, Never>?
  // What a press answered while its finger was down, opened at the lift: the sign-in door, the ask to turn Talk on, or the
  // store door.
  @ObservationIgnored private var onLift: TalkLift?
  // Talk's ask, raised by a press while Talk is not on and opened once the finger has lifted.
  private(set) var talkAsk: AiAsk?
  // The journal's own ask about Echoes, blocking: once raised it stands until answered, or until the journal leaves the front.
  private(set) var echoesAsk: AiAsk?

  init(runner: ActionRunner, preferences: UserDefaults, aiServices: AiServicesModel, runtime: AppRuntime? = nil, telemetry: any Telemetry = NoopTelemetry(),
       echoService: (any JournalEchoServing)? = nil) throws {
    self.runner = runner
    self.preferences = preferences
    self.aiServices = aiServices
    self.runtime = runtime
    self.telemetry = telemetry
    echoes = JournalEchoes(service: echoService ?? JournalEchoREST(runtime: runtime, telemetry: telemetry), preferences: preferences, telemetry: telemetry)
    firstOpenEligible = !preferences.bool(forKey: "journalOpened")
    editorDay = try runner.moment().today

    if let draft = try runner.read(Journal.scope, { try $0.device(EditorDraft.key).map(EditorDraft.init(json:)) }) {
      editorDay = draft.day
      document = draft.document
      dirty = true
      typedOver = draft.typedOver
    }
    refresh()
  }

  // The room follows its own records, whatever else the store takes: the pages and the journal's state, as drawn and as
  // stored, and its notices. A claim may be covered with no record touched, so while one waits, each entry that ends is read.
  func start() {
    guard recordViews.isEmpty, let engine = runtime?.journalEngine else { return }
    do {
      recordViews = try [Page.type, JournalState.type].flatMap { type in
        [try engine.records(Journal.scope, type, .drawn), try engine.records(Journal.scope, type, .stored)]
      }
    } catch {
      reportBoundary("journal_read", error: error)
      return
    }
    noticesView = engine.notices("journal")
    followRecords()
    let events = engine.events()
    Task { [weak self] in
      for await event in events {
        guard let self else { return }
        switch event {
        case .ended: if awaitsClaim { readChange() }
        case .digestMismatch, .pushMalformed, .orphanOriginGone, .activeReplicaChanged, .inverseSettled, .adoptionGaveUp, .compositionCleared: break
        }
      }
    }
    readChange()
  }

  // The views land a change one by one, after the store holds it: the first to land reads it all.
  private func followRecords() {
    withObservationTracking {
      for view in recordViews { _ = view.state }
      _ = noticesView?.notices
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self else { return }
        followRecords()
        readChange()
      }
    }
  }

  private func readChange() {
    if runtime?.journalEngine.lastChange != readThrough { refresh() }
  }

  // The day the editor writes has ended, or the last read failed: the room is owed a read that no change of the store brings.
  var readDue: Bool { readFailed || editorDay != today }

  var account: String? { app?.account ?? (try? runtime?.account()) }
  var sheet: AppModel.Sheet? { app?.sheet }
  var authPaused: Bool { runtime?.journalEngine.status.authPaused == true }
  var compactAccountSheet: Bool { app?.compactAccountSheet == true }
  var editorReadOnly: Bool { app?.editorReadOnly == true }
  // Write stands only over a page the person can write now: no account step, account sheet, Talk or ask about Echoes to
  // come in front, and a page the room has read.
  var writable: Bool { !editorReadOnly && sheet == nil && !talkHolds && !echoesAskPending && !pageNeverRead }
  // The editor takes typing on today's page: no account step, Talk not holding it, no ask about Echoes to come, and a page
  // the room has read.
  var editorEditable: Bool { !editorReadOnly && !talkHolds && !echoesAskPending && !pageNeverRead }
  // The room opened over a store it could not read and has read nothing since: the editor shows no page it read, so typing
  // there would save over words it never showed, as a take's after a relaunch the room's line asked for (R-23).
  var pageNeverRead: Bool { readFailed && room == nil }
  var keepDismissed: Bool { app?.keepDismissed ?? preferences.bool(forKey: "keepDismissed") }
  var welcome: Bool { app?.welcome ?? !preferences.bool(forKey: "journalOpened") }
  var today: LocalDay { (try? runner.moment().today) ?? editorDay }
  var showPlaceholder: Bool { room?.firstRunKnown == true && room?.state.placeholder == "pending" && document.body.isEmpty }
  var keepDue: Bool { !editing && account == nil && room?.keepDue == true && !keepDismissed }

  func openJournal() {
    if app == nil { choose("open_journal", screen: "welcome") }
    preferences.set(true, forKey: "journalOpened")
    refresh()
    raiseEchoesAsk()
    automaticallyShowInk()
    recoverTalk()
  }

  func automaticallyShowInk() {
    guard app == nil || app?.selectedRoom == .journal, aiAsk == nil, !echoesAskOwed,
          firstOpenEligible, room?.stance == .empty, room?.firstRunKnown == true, room?.days.isEmpty == true,
          !document.isWritten, !readFailed, !editing, !editorReadOnly, sheet == nil,
          !preferences.bool(forKey: "inkShown") else { return }
    firstOpenEligible = false
    preferences.set(true, forKey: "inkShown"); inkVisible = true; screenViewed("ink_notes")
  }

  // The ask over the journal (ai-consent.md): Talk's once a press has lifted, else the journal's own about Echoes.
  var aiAsk: AiAsk? { talkAsk ?? echoesAsk }

  // The journal stands in front, nothing over it, while Echoes is unasked: its ask is owed, and first open's ink note waits for it.
  var echoesAskOwed: Bool { app != nil && inRoom && sheet == nil && aiServices.ask(at: .openJournal) != nil }

  // The ask about Echoes owed and held back by a read of the account's answers in flight: the page takes no input meanwhile.
  var echoesAskPending: Bool { echoesAsk == nil && echoesAskOwed && aiServices.readInFlight }

  // The ask about Echoes raised where it is owed and no read may still answer it, since the account may have answered on another device.
  func raiseEchoesAsk() {
    guard echoesAsk == nil, echoesAskOwed, !aiServices.readInFlight else { return }

    echoesAsk = aiServices.ask(at: .openJournal)
  }

  // The ask over the journal answered: Talk's goes, and the next press takes; the ink note of a first open draws in after Echoes'.
  func aiAskAnswered(_ ask: AiAsk) {
    switch ask.feature {
    case .talk:
      talkAsk = nil
    case .echoes:
      echoesAsk = nil
      automaticallyShowInk()
    case .coach:
      return
    }
  }

  // A board drawn past the first run: the ink note counts as shown, so it opens over nothing.
  func markInkShown() { preferences.set(true, forKey: "inkShown") }

  func liftInk() {
    firstOpenEligible = false
    if inkVisible { choose("dismiss_ink", screen: "ink_notes") }
    inkVisible = false
  }

  // The room's read of the store. An editor with typing unsaved keeps its page, and the claims stay. Otherwise it takes
  // today's page: where Talk holds the page or the editor is not editing; while editing, where it holds no writing or its
  // day's claim has just left, its words in the page that stands; and `throughEditing`, the caret keeping its place in the
  // text, as after a recovery's write (R-16) or a save that joined the account's page.
  func refresh(throughEditing: Bool = false) {
    do {
      if try transitionDay() { _ = save(); return }
      var claimLeft = false
      let claims = try runner.read(Journal.scope) { try $0.devices(prefix: "pendingClaim:").members.filter { $0.key != EditorDraft.key }.map { try PendingClaim(json: $0.value) } }
      for claim in claims {
        let outcome = try runner.run(ReconcileClaim(day: claim.day, claimId: claim.claimId, unsaved: typingUnsaved))
        if case .committed(true, _) = outcome, claim.day == editorDay { claimLeft = true }
      }

      let day = editorDay, change = runtime?.journalEngine.lastChange
      let (value, held, mark) = try runner.read(Journal.scope) {
        (try JournalRoom($0), try JournalWriteState($0, day: day).claimed, try $0.device(TalkMark.key))
      }
      if room != value { room = value }
      readThrough = change
      claimed = held
      awaitsClaim = !value.isAnonymous && claims.contains { $0.refusal == nil }
      markStands = mark.map { !$0.isNull } ?? false
      if !typingUnsaved { typedOver = claimed }
      let hasHistory = value.stance == .holding || !value.days.isEmpty || value.state.firstPage == "retired" || document.isWritten
      if hasHistory, firstOpenEligible { firstOpenEligible = false }
      let journalIsOpen = !welcome && (app == nil || app?.selectedRoom == .journal)
      if hasHistory || journalIsOpen, !preferences.bool(forKey: "journalOpened") { preferences.set(true, forKey: "journalOpened") }
      if readFailed { error = nil; readFailed = false }
      let takesPage = JournalWriting.editorTakesPage(document, unsaved: typingUnsaved) || !typingUnsaved && (talkHolds || !editing || claimLeft || throughEditing)
      if takesPage { takePage() }
      if talkHolds && !talkRuns { pageHold = nil }
      if value.days.contains(where: { $0.backup == .refused }) {
        say(String(localized: "Your writing is still on this phone. This page hasn't been backed up."))
      }
    } catch {
      readThrough = nil
      switch pageHold {
      case .talk? where !talkRuns:
        pageHold = .unread(failures: 1)
        telemetry.failure("journal-talk-hand-back", kind: Store.failureKind(error) ?? "unexpected", properties: ["room": "journal"])
      case .unread(let failures)?:
        pageHold = .unread(failures: failures + 1)
      case .talk?, nil:
        if !readFailed { reportBoundary("journal_read", error: error) }
      }

      if !readFailed { readFailed = true }
      say(storeUnreadable
        ? String(localized: "Your words are saved. To write, close Windmill and open it again.")
        : String(localized: "Couldn't read the journal. Your current writing is kept here; try again."))
    }
    recordInvitations()
  }

  // The room's line, which a read that finds the same again leaves as it stands.
  private func say(_ line: String) { if error != line { error = line } }

  // The editor takes today's page as the room holds it.
  private func takePage() {
    let page = room?.days.first(where: { $0.day == editorDay })?.document ?? PageDocument()
    if document != page { document = page }
  }

  // The editor's text after a change to it. `shown` is the text the change was made over, where an editor tells: one that is not
  // the page's, as before the editor has drawn a page that came, is what these words are an edit of, and they join the page.
  func type(_ text: String, over shown: String? = nil) {
    guard editorEditable else { return }
    if let shown, shown != document.body { typedOver = PageDocument(body: shown) }
    if PageDocument(body: text).hasText { liftFirstRunNotes() } else { liftInk() }
    document.body = text; dirty = true; error = nil
    preserveDraft()
    if editorDay != today { _ = save(); return }
    saveTask?.cancel()
    saveTask = Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(600))
      guard !Task.isCancelled else { return }
      self?.save()
    }
  }

  // The first keystroke, and the first press of Talk that begins a take, lift what the first run shows: the ink note goes for
  // this install and the placeholder retires in the journal's state, which syncs; each later one moves neither again. A
  // retirement that fails is reported and shows no line, as nothing the person wrote failed; the next one tries again.
  func liftFirstRunNotes() {
    liftInk()
    guard room?.state.placeholder == "pending" else { return }
    do { _ = try runner.run(RetireJournalInvitation("placeholder")); room = try runner.read(Journal.scope, JournalRoom.init) }
    catch { reportBoundary("journal_choice", error: error) }
  }

  // The editor's page saved; `reporting` false tells nothing of a save that did not commit, on any path, which the caller
  // reports.
  @discardableResult func save(retiring: [String] = [], reporting: Bool = true) -> Bool {
    saveTask?.cancel()
    do {
      _ = try transitionDay()
      if document.hasText && document.body.utf8.count > 131_072 {
        if reporting { telemetry.event("journal_save_refused", properties: ["reason": "too_large"]) }
        error = String(localized: "Your draft is kept on this phone. Shorten this page before it can be backed up."); dirty = true; return false
      }
      let previousBody = room?.days.first(where: { $0.day == editorDay })?.document.body ?? ""
      let wasFirst = room?.state.firstPage == "pending"
      // The phone types words alone; the domain keeps the page's ratings, and its source when Talk has written into it.
      switch try runner.run(SaveWords(day: editorDay, body: document.body, retiring: retiring, typedOver: typedOver)) {
      case .committed(let saved, _), .unchanged(let saved):
        if document.isWritten && editorDay == today && document.body != previousBody { telemetry.event("journal_line_saved", properties: ["day_kind": "today"]) }
        dirty = false; error = nil
        if wasFirst && document.isWritten { firstKept = true }
        typedOver = saved.typedOver
        // The page may hold more than these words where they joined it.
        refresh(throughEditing: typedOver != nil); return true
      case .refused(let refusal):
        if reporting { telemetry.event("journal_save_refused", properties: ["reason": Self.reason(refusal)]) }
        error = String(localized: "This page couldn't be saved. Your writing stays in the editor."); dirty = true; return false
      }
    } catch {
      if reporting { reportBoundary("journal_save", error: error) }
      self.error = String(localized: "Couldn't save on this phone. Your writing stays in the editor. Try again."); dirty = true; return false
    }
  }

  // An earlier page removed whole, with no way back (J.9): it leaves the canvas with its echoes. One the store did not
  // remove stands as it was, and the room says so.
  func deletePage(_ day: LocalDay) {
    guard !editorReadOnly else { return }
    let outcome: String
    do {
      switch try runner.run(DeletePage(day: day)) {
      case .committed, .unchanged: outcome = "ok"
      case .refused: outcome = "refused"
      }
    } catch {
      reportBoundary("journal_delete", error: error)
      outcome = "failed"
    }

    telemetry.event("journal_page_menu", properties: ["step": "confirm", "outcome": outcome])
    deleteFailed = outcome != "ok"
    // The room's line may speak of the page that has gone; the read that follows says it again for any other it is true of.
    if !deleteFailed && !dirty { error = nil }
    refresh()
  }

  func dismissDeleteFailure() { deleteFailed = false }

  // A step of an earlier page's menu that changes nothing on the page: its words copied, its delete asked for or called off.
  func pageMenuStep(_ step: String) { telemetry.event("journal_page_menu", properties: ["step": step]) }

  @discardableResult func preserveDraft() -> Bool {
    do {
      switch try runner.run(PreserveEditorDraft(day: editorDay, document: document, typedOver: typedOver)) {
      case .committed, .unchanged: return true
      case .refused: break
      }
    } catch { reportBoundary("journal_draft", error: error) }
    error = String(localized: "Couldn't keep the draft on this phone. Your writing stays in the editor. Try saving again.")
    return false
  }

  func transitionDay() throws -> Bool {
    let current = try runner.moment().today
    guard editorDay != current else { return false }
    if !talkEndedByTheDay { answerLeft = true }
    let (room, held) = try runner.read(Journal.scope) { (try JournalRoom($0), try JournalWriteState($0, day: current).claimed) }
    claimed = held
    let destination = room.days.first(where: { $0.day == current })?.document ?? PageDocument()
    typedOver = held
    if dirty || (editing && document.isWritten) {
      if composing {
        // The input method still holds these words, so they stay as they are, typed over none of today's page, and their save
        // joins them to it.
        typedOver = PageDocument()
      } else {
        document = PageDocument(body: JournalWriting.claimBody(destination.body, document.body), mood: document.mood ?? destination.mood,
          energy: document.energy ?? destination.energy, source: document.source)
      }
      editorDay = current; dirty = true; preserveDraft()
      return true
    }
    editorDay = current; document = destination
    return false
  }

  // Leaving the foreground saves typing that waits, or the page of a day that has ended. Nothing typed waits under Talk's
  // hold, and the room takes the new day once the hold lifts, from a page it has read.
  func background() { if !talkHolds && (dirty || editorDay != today) { _ = save() } }

  // Writing is done: typing that waits is saved, and the editor takes today's page as the room holds it, one that came while
  // it was open included. Only that save reads the store. A room whose last read failed holds no page to take.
  func done() {
    if dirty { _ = save() }
    if editing { editing = false }
    if !dirty, !readFailed, room != nil {
      typedOver = claimed
      takePage()
    }
    recordInvitations()
  }

  func reportBoundary(_ operation: String, error: any Error) {
    guard !SyncEngine.reported(error), !(error is KeychainError) else { return }
    telemetry.failure(operation, kind: "unexpected")
  }

  func screenViewed(_ screen: String) { telemetry.event("first_run_screen_viewed", properties: ["screen": screen]) }

  func choose(_ action: String, screen: String) { telemetry.event("first_run_choice", properties: ["screen": screen, "action": action]) }

  static func reason(_ refusal: JournalRefusal) -> String {
    switch refusal {
    case .invalid: "invalid"
    case .tooLarge: "too_large"
    case .claimConflict: "claim_conflict"
    case .other: "other"
    }
  }

  // Keep's offer is told once for each time it falls due, where the journal stands to show it: never as the app is made.
  func recordInvitations() {
    if keepInvitationShown, room?.keepDue != true { keepInvitationShown = false }
    guard let app, !app.welcome, app.selectedRoom == .journal, !editing else { return }
    if keepDue && !keepInvitationShown { keepInvitationShown = true; screenViewed("keep") }
  }

  func keep() { app?.keep() }

  // A press of Talk, by its finger, its activation or Magic Tap, where Talk takes one; one while a press is being checked
  // joins nothing. An answer that opens a door in the band's place opens it once the finger has lifted.
  func pressTalk() {
    guard let talk, talkPressable, !talk.checking, let press = talk.press() else { return }
    Task { [weak self] in
      await press.value
      guard let self else { return }
      talkAnswers += 1
      guard let lift = talk.lift else { return }
      if finger != nil {
        onLift = lift
        return
      }

      open(lift)
    }
  }

  // What a press answered in the band's place: signed out, the Shell's sign-in door with Talk's reason; while Talk is not
  // on, the ask to turn it on; without Windmill One where the account may buy it here, the store door, the screen
  // Coach's Get Windmill One opens (03.26P row 4). A store door the app keeps shut by the lift, its subscription read
  // changed since the answer, leaves the band to say why (R-13).
  func open(_ lift: TalkLift) {
    switch lift {
    case .signIn:
      signInForTalk()
    case .ask:
      talkAsk = aiServices.ask(at: .pressTalk)
    case .windmillOne:
      app?.openWindmillOne()
      if app?.windmillOneOpen != true { talk?.doorStayedShut() }
    }
  }

  // Whether the store door opens for the account signed in: the app's one gate on a buy control (INV-12), Coach's too.
  var canBuyWindmillOne: Bool { app?.subscription.canBuyAppStore == true }

  func signInForTalk() {
    guard app?.sheet == nil else { return }
    signingInForTalk = true
    app?.signIn(for: .talk)
  }

  // The finger touched Talk (D-6): the press begins at once, and a finger still down at HOLD_MIN makes it a hold.
  func touchTalk() {
    guard finger == nil else { return }
    finger = TalkFinger()
    pressTalk()
    holding = Task { [weak self] in
      do { try await Task.sleep(for: TalkFinger.holdMin) } catch { return }
      guard let self, finger?.held() == true else { return }
      talk?.pressed(as: .hold)
    }
  }

  // The finger at `rise` points above its touch: a hold that rises LOCK_TRAVEL locks, and its take runs hands-free.
  func moveTalkFinger(rising rise: CGFloat) {
    guard finger?.moved(rising: rise) == true else { return }
    talk?.pressed(as: .lock)
  }

  // The finger lifted: a hold that has not locked ends its take as Stop does, and a press answered with a door opens it.
  func liftTalkFinger() {
    guard let lifted = letFingerGo() else { return }
    if let onLift {
      self.onLift = nil
      open(onLift)
    }
    if lifted.liftEnds { stopTalk() }
  }

  // The system took the touch: it ends the take as a lift would, but for the system's question on the microphone, after
  // which a hold goes on as a tapped take, hands-free until Stop.
  func talkFingerTaken() {
    guard talk?.access.asksForMicrophone == true else { return liftTalkFinger() }
    guard letFingerGo()?.press == .hold else { return }
    talk?.pressed(as: .tap)
  }

  private func letFingerGo() -> TalkFinger? {
    holding?.cancel()
    holding = nil
    defer { finger = nil }
    return finger
  }

  // The sign-in door Talk opened has closed: signed in now with a session the server takes, Talk goes on to the checks.
  func talkSignInEnded() {
    guard signingInForTalk else { return }
    signingInForTalk = false
    if account != nil && !authPaused { pressTalk() }
  }

  // Stop, or the lift of a hold: a press let go before its take opened says nothing, so the band of an earlier take stays
  // away too.
  func stopTalk() {
    guard let talk else { return }
    if talk.checking && !talk.running { answerLeft = true }
    talk.end()
  }

  // The room opened, came back to the foreground or found its scope pulled: a take's mark standing on today's page is
  // recovered (§5.6), never while a press is being checked or a take runs or still ends, nor while the room is held
  // (`editorReadOnly`), as for an account change or a discard owed, the hold a press answers to as well. The driver
  // begins it only once the scope is whole and a mark stands; a recovery takes no hold of the page and puts nothing in
  // the band, and before it steps each answer the room saves its typing (R-16). With no mark at the room's last read, the
  // word asks nothing of the store.
  func recoverTalk() {
    guard let talk, markStands, !talkRuns, !editorReadOnly else { return }
    talk.recover()
  }

  func dismissTalkBand() { answerLeft = true }

  // A tap on the canvas lifts the first run's note and puts out the light on the words a take added, which a scroll leaves;
  // a band that speaks keeps its own ways of leaving, and its light with it.
  func canvasTapped() {
    liftInk()
    if talkAnswer == .added { answerLeft = true }
  }

  // The band's Update or Open Settings, which leads out of Windmill to the App Store's page or to Windmill's in Settings:
  // the step is told and the band sent away. A band dismissed changes nothing and is no step of a flow, so it tells nothing.
  func followTalkBand(_ step: String) {
    answerLeft = true
    telemetry.event("journal_talk_band", properties: ["step": step, "door": "band"])
  }

  // The room hands today's page to Talk at a press, before its check: the editor lets go of the keyboard, typing that waits
  // unsaved is saved, the page is Talk's, and the band leaves for what the press answers. A save that fails keeps the page
  // the room's, and the press opens nothing; so does a page the room has yet to read since the last take (R-23). This is
  // the driver's hand-over.
  func handOverToTalk() -> Bool {
    guard !pageUnread else { return false }

    editing = false
    guard !dirty || save() else { return false }
    (pageHold, answerLeft, deleteFailed) = (.talk, false, false)
    return true
  }

  // A press began a take that goes on to connect: it lifts the first run's notes as the first keystroke does. A press
  // refused, or one the take ends at once, begins no take and retires no placeholder.
  func takeBegan() { liftFirstRunNotes() }

  // The account changes or signs out: the take's end is saved and Talk forgets it, and the room reads the page at once,
  // before the account changes, which gives the editor the page back holding the take's words. Talk begins nothing again
  // until the app says the seat is settled: the change finished, failed or was called off. A door a press answered while
  // the finger is still down was the old account's, and does not open at the lift.
  func talkSeatWillChange() {
    onLift = nil
    talk?.seatWillChange()
    refresh()
  }

  func talkSeatSettled() { talk?.seatSettled() }

  // Before a recovery's answer is stepped (R-16): typing that waits unsaved is saved as at a press, with no hold taken, the
  // keyboard left alone and the band untouched, so saved typing wins over the answer; false where that save did not commit,
  // which Talk reports once a recovery, so the room tells nothing of it at each retry.
  func saveTypingBeforeTalk() -> Bool { !dirty || save(reporting: false) }

  // A recovery's write of the page committed: the room reads it into the editor in the same turn, whatever its focus.
  func readPageTalkWrote() { refresh(throughEditing: true) }

  // Today's page is kept from the editor by Talk, from a press until its take has ended, and then by the room's read of
  // the page Talk left, which gives it back only once it succeeded: nothing can be typed or said meanwhile, so the read
  // takes the page whatever the editor was doing. A read that failed there is told once, and the room reads again as it
  // does after any failed read, at the poll's pace, counting the reads that failed in a row.
  enum PageHold: Equatable {
    case talk
    case unread(failures: Int)

    // How many reads of the page Talk left must fail in a row for the store to stay unreadable: the read as Talk let go
    // and the two the poll makes after it, within a second. A failure that passes is gone by then; one that stays, as a
    // record that will not decode, stays until a read succeeds or the app starts again (journal-talk.md §5.4, R-23).
    static let unreadableAfter = 3
  }

  var talkHolds: Bool { pageHold != nil }

  // The room's read of the page Talk left has failed, and none has succeeded since: nothing may write the page, typing or
  // Talk.
  var pageUnread: Bool {
    switch pageHold {
    case .unread?: true
    case .talk?, nil: false
    }
  }

  // The store stays unreadable after a take (R-23): the room says the take's words are saved and how to write again, since
  // its usual line for a failed read says to try again where nothing can be tried.
  var storeUnreadable: Bool {
    guard case .unread(let failures)? = pageHold else { return false }
    return failures >= PageHold.unreadableAfter
  }

  // The phase of the take Stop stands for in the bar: connecting, listening or bridging.
  var takeUnderStop: TakePhase? {
    guard let phase = talk?.phase, [.connecting, .listening, .bridging].contains(phase) else { return nil }
    return phase
  }

  // Whether a press is being checked, or a take runs under Stop or still ends, as the driver publishes it.
  var talkRuns: Bool { talk?.checking == true || takeUnderStop != nil || talk?.phase == .ending }

  // Talk's button takes a press over a page the person may write, in the room on screen with nothing over it, not while a
  // take still ends (03T.16), and not while the room has yet to read the page the last take left: a take whose words could
  // reach no page a person can then write on does not start (R-23). Magic Tap asks the same.
  var talkPressable: Bool { talk != nil && !editorReadOnly && uncovered && talk?.phase != .ending && !pageUnread }

  // The take the Talk line in the bar's row stands for, by its phase, from the press until the last words have settled
  // (03T.11–03T.17): a slow press being checked is connecting.
  var talkLine: TakePhase? {
    guard talkHolds else { return nil }
    if let phase = takeUnderStop ?? (talk?.phase == .ending ? .ending : nil) { return phase }
    return talk?.checking == true ? .connecting : nil
  }

  // Stop stands in the bar's trailing end for a take that goes on once no finger holds Talk, or once its hold locked.
  var stopShown: Bool {
    guard let line = talkLine, line != .ending else { return false }
    return finger.map { $0.press == .lock } ?? true
  }

  // Today's page as the room draws it: while Talk holds it, what Talk shows with its words not yet settled (03T.12, 03T.13),
  // and the page as saved while the scene is not active (§5.3); otherwise the room's document, with the passage the take
  // added lit while its answer stands over the page the take left (J.4).
  var drawnToday: DrawnPage {
    if talkHolds, let shown = talk?.page {
      return sceneActive ? DrawnPage(shown) : DrawnPage(text: shown.saved)
    }
    let left = talkAnswer?.lightsWords == true ? talk?.page : nil
    return DrawnPage(text: document.body, lit: left?.text == document.body ? left?.passage.map(NSRange.init) : nil)
  }

  var talkAnswer: TalkAnswer? {
    guard let talk, !answerLeft, !talkHolds else { return nil }
    return TalkAnswer(refusal: talk.refusal, lift: talk.lift, ending: talk.ended.map(TalkAnswer.Ending.init), endedWhy: talk.endedWhy,
                      stop: talk.stop, addedWords: talk.addedWords)
  }

  var talkBand: TalkBand? {
    switch talkAnswer {
    case .says(let band, _)?: band
    case .added?, nil: nil
    }
  }

  // Whether the band tells of the take the day's end itself ended: its sentence stays true on the new day's page.
  var talkEndedByTheDay: Bool {
    guard let talk, talk.refusal == nil, let ended = talk.ended else { return false }
    return ended.end.cause == .dayEnd && ended.started
  }

  // The journal room on screen: no arrival, welcome or other room in its place.
  var inRoom: Bool {
    guard let app else { return true }
    return app.selectedRoom == .journal && !app.welcome && app.restore?.opened != false
  }

  // The journal room on screen with nothing over it: neither the account sheet, the Windmill One sheet Talk can open, nor one of the
  // room's own.
  var uncovered: Bool { inRoom && sheet == nil && app?.windmillOneOpen != true && app?.roomSheetUp != true }

  // Talk listens only while its Stop is on screen (R-15): a take whose room is left or covered ends as Stop ends it, its
  // words kept.
  func keepTakeOnScreen() { if !uncovered && takeUnderStop != nil { stopTalk() } }

  // Each press and each change of whether Talk runs, followed: a take that runs out of sight ends, and once Talk has let go
  // of the page, a quick press's take ended at the press included, the room reads it, which gives the editor the page back
  // where the read succeeded. A word arriving reads nothing.
  func followTalk() {
    guard let talk else { return }
    withObservationTracking {
      _ = (talkRuns, talk.presses)
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.talk === talk else { return }
        followTalk()
        keepTakeOnScreen()
        if talkHolds && !talkRuns { refresh() }
      }
    }
  }

  // Each change of what stands in the room's place or over it, followed (R-15): leaving the room takes Talk's answer and its
  // light with it, while a sheet that closes finds them standing; and a take out of sight ends.
  func followScreen() {
    guard app != nil else { return }
    withObservationTracking {
      _ = uncovered
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self else { return }
        followScreen()
        if !inRoom {
          answerLeft = true
          deleteFailed = false
          talkAsk = nil
          echoesAsk = nil
        }
        keepTakeOnScreen()
      }
    }
  }

  // Each change of whether the ask about Echoes is owed or a read may still answer it, followed: it rises once neither holds it back.
  func followEchoesAsk() {
    guard app != nil else { return }
    withObservationTracking {
      _ = echoesAskOwed
      _ = aiServices.readInFlight
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self else { return }

        followEchoesAsk()
        raiseEchoesAsk()
      }
    }
  }
}

extension JournalModel: TalkRoom {}

// Talk's standing (D-7) in the app's preferences: an account and whether its next press opens quick, nothing else. The
// app forgets it with the account, at a change of seat and when the account leaves the phone.
struct TalkStandingPreferences: TalkStandings {
  static let key = "journalTalkStanding"

  private let preferences: UserDefaults

  init(_ preferences: UserDefaults) { self.preferences = preferences }

  func load() -> TalkAccess.Standing? {
    guard let kept = preferences.dictionary(forKey: Self.key), let account = kept["account"] as? String,
          let opensQuick = kept["quick"] as? Bool else { return nil }
    return TalkAccess.Standing(account: account, opensQuick: opensQuick)
  }

  func keep(_ standing: TalkAccess.Standing) { preferences.set(["account": standing.account, "quick": standing.opensQuick], forKey: Self.key) }

  func forget() { preferences.removeObject(forKey: Self.key) }
}

// Today's page as a part draws it: its text, each run of words not yet settled, and the passage lit, as ranges of the
// text's UTF-16, with the page as saved, which VoiceOver reads while words arrive. Printed, it shows its lengths alone.
nonisolated struct DrawnPage: Equatable, Sendable, LengthsOnly {
  let text: String
  let unsettled: [NSRange]
  let lit: NSRange?
  let saved: String

  var description: String { "DrawnPage(bytes:\(text.utf8.count),unsettled:\(unsettled.count),lit:\(lit != nil),saved:\(saved.utf8.count))" }
}

extension DrawnPage {
  // A page whose every word is saved.
  init(text: String, lit: NSRange? = nil) {
    self.init(text: text, unsettled: [], lit: lit, saved: text)
  }

  // What a take shows, its words still arriving drawn apart.
  init(_ shown: ShownPage) {
    self.init(text: shown.text, unsettled: shown.unsettled.map(NSRange.init), lit: nil, saved: shown.saved)
  }
}

// The room holds the journal's pages: printed, dumped or named in a failed test, it shows its counts alone (INV-4).
extension JournalModel: @MainActor CustomStringConvertible, @MainActor CustomDebugStringConvertible, @MainActor CustomReflectable {
  var description: String { "JournalModel(days:\(room?.days.count ?? 0),today:\(document.body.utf8.count),talkHolds:\(talkHolds))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }
}

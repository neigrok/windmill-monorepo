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

@Observable @MainActor
final class JournalModel {
  let runner: ActionRunner
  let telemetry: any Telemetry
  let preferences: UserDefaults
  let runtime: AppRuntime?
  var echoes: JournalEchoes
  @ObservationIgnored weak var app: AppModel? { didSet { followScreen() } }
  var keepInvitationShown = false
  var room: JournalRoom?
  var document = PageDocument()
  var editing = false { didSet { if editing { bandLeft = true } } }
  var dirty = false
  var readFailed = false
  var error: String?
  var inkVisible = false
  private var firstOpenEligible: Bool
  var firstKept = false
  @ObservationIgnored var saveTask: Task<Void, Never>?
  var editorDay: LocalDay
  // Talk in this room (journal-talk.md): the driver of its takes, none where the build has no server.
  var talk: TalkDriver? { didSet { followTalk() } }
  // Who keeps today's page from the editor (§5.3), none while it is the editor's.
  private(set) var pageHold: PageHold?
  // The band was sent away, by its control, a swipe, Write, leaving the room or a new day, which keeps only the band of the
  // take the day's end itself ended; a press brings its own answer.
  private(set) var bandLeft = false
  // A press opened the sign-in door; a sign-in from it presses again (R-4).
  @ObservationIgnored var signingInForTalk = false
  // How many of the room's presses of Talk have had their answer, so the same refusal twice is felt twice.
  private(set) var talkAnswers = 0

  init(runner: ActionRunner, preferences: UserDefaults, runtime: AppRuntime? = nil, telemetry: any Telemetry = NoopTelemetry(), echoService: (any JournalEchoServing)? = nil) throws {
    self.telemetry = telemetry
    self.runner = runner; self.preferences = preferences; self.runtime = runtime
    echoes = JournalEchoes(service: echoService ?? JournalEchoREST(runtime: runtime, telemetry: telemetry), preferences: preferences, telemetry: telemetry)
    firstOpenEligible = !preferences.bool(forKey: "journalOpened")
    editorDay = try runner.moment().today
    if let draft = try runner.read(Journal.scope, { try $0.device(EditorDraft.key).map(EditorDraft.init(json:)) }) {
      editorDay = draft.day; document = draft.document; dirty = true
    }
    refresh()
  }

  var account: String? { app?.account ?? (try? runtime?.account()) }
  var sheet: AppModel.Sheet? { app?.sheet }
  var authPaused: Bool { runtime?.engine.status.authPaused == true }
  var compactAccountSheet: Bool { app?.compactAccountSheet == true }
  var editorReadOnly: Bool { app?.editorReadOnly == true }
  // Write stands only over a page the person can write now: no account step, account sheet or Talk in front.
  var writable: Bool { !editorReadOnly && sheet == nil && !talkHolds }
  // The editor takes typing on today's page: no account step, and Talk not holding it.
  var editorEditable: Bool { !editorReadOnly && !talkHolds }
  var keepDismissed: Bool { app?.keepDismissed ?? preferences.bool(forKey: "keepDismissed") }
  var welcome: Bool { app?.welcome ?? !preferences.bool(forKey: "journalOpened") }
  var today: LocalDay { (try? runner.moment().today) ?? editorDay }
  var showPrivacy: Bool { room?.firstRunKnown == true && room?.state.privacyLine == "pending" }
  var showPlaceholder: Bool { room?.firstRunKnown == true && room?.state.placeholder == "pending" && document.body.isEmpty }
  var keepDue: Bool { !editing && account == nil && room?.keepDue == true && !keepDismissed }

  func openJournal() {
    if app == nil { choose("open_journal", screen: "welcome") }
    preferences.set(true, forKey: "journalOpened")
    refresh(); automaticallyShowInk()
    recoverTalk()
  }

  func automaticallyShowInk() {
    guard app == nil || app?.selectedRoom == .journal,
          firstOpenEligible, room?.stance == .empty, room?.firstRunKnown == true, room?.days.isEmpty == true,
          !document.isWritten, !readFailed, !editing, !editorReadOnly, sheet == nil,
          !preferences.bool(forKey: "inkShown") else { return }
    firstOpenEligible = false
    preferences.set(true, forKey: "inkShown"); inkVisible = true; screenViewed("ink_notes")
  }

  func liftInk() {
    firstOpenEligible = false
    if inkVisible { choose("dismiss_ink", screen: "ink_notes") }
    inkVisible = false
  }

  // The room's read of the store. Where the editor holds no typing unsaved and Talk holds the page or the editor is not
  // editing, it takes today's page; `throughEditing` takes it while the editor is editing too, the caret keeping its place
  // in the text, as after a recovery's write (R-16).
  func refresh(throughEditing: Bool = false) {
    do {
      if try transitionDay() { _ = save(); return }
      if !dirty {
        let pending = try runner.read(Journal.scope) { try $0.devices(prefix: "pendingClaim:").members.filter { $0.key != EditorDraft.key }.map { try PendingClaim(json: $0.value) } }
        for item in pending { _ = try runner.run(ReconcileClaim(day: item.day, claimId: item.claimId)) }
      }
      let value = try runner.read(Journal.scope, JournalRoom.init)
      room = value
      let hasHistory = value.stance == .holding || !value.days.isEmpty || value.state.firstPage == "retired" || document.isWritten
      if hasHistory { firstOpenEligible = false }
      let journalIsOpen = !welcome && (app == nil || app?.selectedRoom == .journal)
      if hasHistory || journalIsOpen, !preferences.bool(forKey: "journalOpened") { preferences.set(true, forKey: "journalOpened") }
      if readFailed { error = nil; readFailed = false }
      if !dirty && (talkHolds || !editing || throughEditing) { document = value.days.first(where: { $0.day == editorDay })?.document ?? PageDocument() }
      if talkHolds && !talkRuns { pageHold = nil }
      if value.days.contains(where: { if case .refused = $0.backup { return true }; return false }) {
        error = String(localized: "Your writing is still on this phone. This page hasn't been backed up.")
      }
    } catch {
      if pageHold == .talk && !talkRuns {
        pageHold = .unread
        telemetry.failure("journal-talk-hand-back", kind: Store.failureKind(error) ?? "unexpected", properties: ["room": "journal"])
      } else if !readFailed { reportBoundary("journal_read", error: error) }
      readFailed = true
      self.error = String(localized: "Couldn't read the journal. Your current writing is kept here; try again.")
    }
    recordInvitations()
  }

  func type(_ text: String) {
    guard editorEditable else { return }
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

  // The first keystroke, and the first press of Talk that begins a take, lift the first run's notes: the ink notes go for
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
      switch try runner.run(SaveWords(day: editorDay, body: document.body, retiring: retiring)) {
      case .committed, .unchanged:
        if document.isWritten && editorDay == today && document.body != previousBody { telemetry.event("journal_line_saved", properties: ["day_kind": "today"]) }
        dirty = false; error = nil
        if wasFirst && document.isWritten { firstKept = true }
        refresh(); return true
      case .refused(let refusal):
        if reporting { telemetry.event("journal_save_refused", properties: ["reason": Self.reason(refusal)]) }
        error = String(localized: "This page couldn't be saved. Your writing stays in the editor."); dirty = true; return false
      }
    } catch {
      if reporting { reportBoundary("journal_save", error: error) }
      self.error = String(localized: "Couldn't save on this phone. Your writing stays in the editor. Try again."); dirty = true; return false
    }
  }

  @discardableResult func preserveDraft() -> Bool {
    do {
      switch try runner.run(PreserveEditorDraft(day: editorDay, document: document)) {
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
    if !talkEndedByTheDay { bandLeft = true }
    let destination = try runner.read(Journal.scope, JournalRoom.init).days.first(where: { $0.day == current })?.document ?? PageDocument()
    if dirty || (editing && document.isWritten) {
      document.body = JournalWriting.claimBody(destination.body, document.body)
      document.mood = document.mood ?? destination.mood; document.energy = document.energy ?? destination.energy
      editorDay = current; dirty = true; preserveDraft()
      return true
    }
    editorDay = current; document = destination
    return false
  }

  func background() { if dirty || editorDay != today { _ = save() } }

  func done() { if dirty { _ = save() }; editing = false; refresh() }

  func reportBoundary(_ operation: String, error: any Error) {
    guard Store.failureKind(error) == nil, !(error is KeychainError) else { return }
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

  func recordInvitations() {
    if room?.keepDue != true { keepInvitationShown = false }
    guard !welcome, !editing, app == nil || app?.selectedRoom == .journal else { return }
    if keepDue && !keepInvitationShown { keepInvitationShown = true; screenViewed("keep") }
  }

  func keep() { app?.keep() }

  // A press of Talk, by its button or Magic Tap, where Talk takes one; one while a press is being checked joins nothing.
  // Signed out, its answer opens the Shell's sign-in door with Talk's reason.
  func pressTalk() {
    guard let talk, talkPressable, !talk.checking, let press = talk.press() else { return }
    Task { [weak self] in
      await press.value
      guard let self else { return }
      talkAnswers += 1
      guard talk.refusal == .signedOut, app?.sheet == nil else { return }
      signingInForTalk = true
      app?.signIn(for: .talk)
    }
  }

  // The sign-in door Talk opened has closed: signed in now with a session the server takes, Talk goes on to the checks.
  func talkSignInEnded() {
    guard signingInForTalk else { return }
    signingInForTalk = false
    if account != nil && !authPaused { pressTalk() }
  }

  func stopTalk() { talk?.end() }

  // The room opened, came back to the foreground or found its scope pulled: a take's mark standing on today's page is
  // recovered (§5.6), never while a press is being checked or a take runs or still ends, nor while the room is held
  // (`editorReadOnly`), as for an account change or a discard owed, the hold a press answers to as well. The driver
  // begins it only once the scope is whole and a mark stands; a recovery takes no hold of the page and puts nothing in
  // the band, and before it steps each answer the room saves its typing (R-16).
  func recoverTalk() {
    guard let talk, !talkRuns, !editorReadOnly else { return }
    talk.recover()
  }

  // Undo of the take the band offers it for, and the page read again. One that wrote takes its band with it; one a change
  // made elsewhere refused leaves the band saying so (03.34P), and one the store did not take leaves Undo offered.
  func undoTalk() {
    talk?.undo()
    refresh()
  }

  func dismissTalkBand() { bandLeft = true }

  // The band's Update or Open Settings, which leads out of Windmill to the App Store's page or to Windmill's in Settings:
  // the step is told and the band sent away. A band dismissed changes nothing and is no step of a flow, so it tells nothing.
  func followTalkBand(_ step: String) {
    bandLeft = true
    telemetry.event("journal_talk_band", properties: ["step": step, "door": "band"])
  }

  // The room hands today's page to Talk at a press, before its check: the editor lets go of the keyboard, typing that waits
  // unsaved is saved, the page is Talk's, and the band leaves for what the press answers. A save that fails keeps the page
  // the room's, and the press opens nothing. This is the driver's hand-over.
  func handOverToTalk() -> Bool {
    editing = false
    guard !dirty || save() else { return false }
    (pageHold, bandLeft) = (.talk, false)
    return true
  }

  // A press began a take that goes on to connect: it lifts the first run's notes as the first keystroke does. A press
  // refused, or one the take ends at once, begins no take and retires no placeholder.
  func takeBegan() { liftFirstRunNotes() }

  // The account changes or signs out: the take's end is saved and Talk forgets it, and the room reads the page at once,
  // before the account changes, which gives the editor the page back holding the take's words. Talk begins nothing again
  // until the app says the seat is settled: the change finished, failed or was called off.
  func talkSeatWillChange() {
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
  // the page Talk left, which gives it back only once it succeeded: nothing can be typed meanwhile, so the read takes the
  // page whatever the editor was doing. A read that failed there is told once, and the room reads again as it does after
  // any failed read.
  enum PageHold { case talk, unread }

  var talkHolds: Bool { pageHold != nil }

  // The phase of the take Stop stands for in the bar: connecting, listening or bridging.
  var takeUnderStop: TakePhase? {
    guard let phase = talk?.phase, [.connecting, .listening, .bridging].contains(phase) else { return nil }
    return phase
  }

  // Whether a press is being checked, or a take runs under Stop or still ends, as the driver publishes it.
  var talkRuns: Bool { talk?.checking == true || takeUnderStop != nil || talk?.phase == .ending }

  // Talk's button takes a press over a page the person may write, in the room on screen with nothing over it, and not
  // while a take still ends (03.17P). Magic Tap asks the same.
  var talkPressable: Bool { talk != nil && !editorReadOnly && uncovered && talk?.phase != .ending }

  // The take the Talk line under today's words stands for, by its phase: while Talk holds the page and the take has not
  // ended (03.13P–03.17P).
  var talkLine: TakePhase? {
    guard talkHolds, let phase = talk?.phase, phase != .ended else { return nil }
    return phase
  }

  // Today's page as the room draws it: while Talk holds it, what Talk shows with its words not yet settled (03.13P–03.17P);
  // otherwise the room's document, with the take's passage lit while the band offers Undo over the page the take left
  // (03.18P).
  var drawnToday: DrawnPage {
    if talkHolds, let shown = talk?.page { return DrawnPage(text: shown.text, unsettled: shown.unsettled.map(NSRange.init), lit: nil) }
    let left = talkBand?.control == .undo ? talk?.page : nil
    return DrawnPage(text: document.body, unsettled: [], lit: left?.text == document.body ? left?.passage.map(NSRange.init) : nil)
  }

  var talkBand: TalkBand? {
    guard let talk, !bandLeft, !talkHolds else { return nil }
    return TalkBand(refusal: talk.refusal, ending: talk.ended.map(TalkBand.Ending.init), endedWhy: talk.endedWhy, stop: talk.stop,
                    offersUndo: talk.offersUndo, undone: talk.undone)
  }

  // Whether the band tells of the take the day's end itself ended: its sentence stays true on the new day's page.
  var talkEndedByTheDay: Bool {
    guard let talk, talk.refusal == nil, let ended = talk.ended else { return false }
    return ended.end.cause == .dayEnd && ended.opened
  }

  // The journal room on screen: no arrival, welcome or other room in its place.
  var inRoom: Bool {
    guard let app else { return true }
    return app.selectedRoom == .journal && !app.welcome && app.restore?.opened != false
  }

  // The journal room on screen with nothing over it: neither the account sheet nor one of the room's own.
  var uncovered: Bool { inRoom && sheet == nil && app?.roomSheetUp != true }

  // Talk listens only while its Stop is on screen (R-15): a take whose room is left or covered ends as Stop ends it, its
  // words kept.
  func keepTakeOnScreen() { if !uncovered && takeUnderStop != nil { stopTalk() } }

  // Each change of whether Talk runs, followed: a take that runs out of sight ends, and once Talk has let go of the page
  // the room reads it, which gives the editor the page back where the read succeeded. A word arriving reads nothing.
  func followTalk() {
    guard let talk else { return }
    withObservationTracking {
      _ = talkRuns
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.talk === talk else { return }
        followTalk()
        keepTakeOnScreen()
        if talkHolds && !talkRuns { refresh() }
      }
    }
  }

  // Each change of what stands in the room's place or over it, followed (R-15): leaving the room takes the band and its
  // Undo with it, while a sheet that closes finds them standing; and a take out of sight ends.
  func followScreen() {
    guard app != nil else { return }
    withObservationTracking {
      _ = uncovered
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self else { return }
        followScreen()
        if !inRoom { bandLeft = true }
        keepTakeOnScreen()
      }
    }
  }
}

extension JournalModel: TalkRoom {}

// Today's page as a part draws it: its text, each run of words not yet settled, and the passage lit, as ranges of the
// text's UTF-16. Printed, it shows its lengths alone.
nonisolated struct DrawnPage: Equatable, Sendable, LengthsOnly {
  let text: String
  let unsettled: [NSRange]
  let lit: NSRange?

  var description: String { "DrawnPage(bytes:\(text.utf8.count),unsettled:\(unsettled.count),lit:\(lit != nil))" }
}

// The room holds the journal's pages: printed, dumped or named in a failed test, it shows its counts alone (INV-4).
extension JournalModel: @MainActor CustomStringConvertible, @MainActor CustomDebugStringConvertible, @MainActor CustomReflectable {
  var description: String { "JournalModel(days:\(room?.days.count ?? 0),today:\(document.body.utf8.count),talkHolds:\(talkHolds))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }
}

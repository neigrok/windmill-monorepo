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
  @ObservationIgnored weak var app: AppModel?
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
  // Today's page is Talk's from a press until its take has ended and the room has read the page again (§5.3): the editor
  // takes no typing and is not focused, and today is drawn from what Talk shows.
  private(set) var talkHolds = false
  // Today's page as Talk last showed it, kept only when it changed.
  private(set) var talkPage: TalkPage?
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

  func refresh() {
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
      if !dirty && !editing { document = value.days.first(where: { $0.day == editorDay })?.document ?? PageDocument() }
      if value.days.contains(where: { if case .refused = $0.backup { return true }; return false }) {
        error = String(localized: "Your writing is still on this phone. This page hasn't been backed up.")
      }
    } catch {
      if !readFailed { reportBoundary("journal_read", error: error) }
      readFailed = true
      self.error = String(localized: "Couldn't read the journal. Your current writing is kept here; try again.")
    }
    recordInvitations()
  }

  func type(_ text: String) {
    guard !editorReadOnly, !talkHolds else { return }
    liftInk()
    if PageDocument(body: text).hasText && room?.state.placeholder == "pending" {
      do { _ = try runner.run(RetireJournalInvitation("placeholder")); room = try runner.read(Journal.scope, JournalRoom.init) }
      catch { reportBoundary("journal_choice", error: error); self.error = String(localized: "Couldn't save on this phone. Your writing stays in the editor.") }
    }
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

  @discardableResult func save(retiring: [String] = []) -> Bool {
    saveTask?.cancel()
    do {
      _ = try transitionDay()
      if document.hasText && document.body.utf8.count > 131_072 {
        telemetry.event("journal_save_refused", properties: ["reason": "too_large"])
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
        telemetry.event("journal_save_refused", properties: ["reason": Self.reason(refusal)])
        error = String(localized: "This page couldn't be saved. Your writing stays in the editor."); dirty = true; return false
      }
    } catch {
      reportBoundary("journal_save", error: error)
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

  // A press of Talk, by its button or Magic Tap; one while a press is being checked joins nothing. Signed out, its answer
  // opens the Shell's sign-in door with Talk's reason.
  func pressTalk() {
    guard let talk, !talk.checking, let press = talk.press() else { return }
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

  // Undo of the take the band offers it for, and the page read again. One that wrote goes with its band; one a change made
  // elsewhere refused leaves the band saying so (03.34P), and one the store did not take leaves Undo offered.
  func undoTalk() {
    guard let talk else { return }
    talk.undo()
    bandLeft = talk.undone == true
    refresh()
  }

  func dismissTalkBand() { bandLeft = true }

  // The room hands today's page to Talk at a press, before its check: the editor lets go of the keyboard, typing that waits
  // unsaved is saved, and the band leaves for what the press answers. A save that fails keeps the page the room's, and the
  // press opens nothing. This is the driver's typing save.
  func handOverToTalk() -> Bool {
    editing = false
    guard !dirty || save() else { return false }
    (talkHolds, bandLeft) = (true, false)
    return true
  }

  // The account changes or signs out: the take's end is saved and Talk forgets it, and the page is the room's again.
  func talkSeatWillChange() {
    talk?.seatWillChange()
    (talkHolds, talkPage) = (false, nil)
    refresh()
  }

  // The phase of the take Stop stands for in the bar: connecting, listening or bridging.
  var takeUnderStop: TakePhase? {
    guard let phase = talk?.phase, [.connecting, .listening, .bridging].contains(phase) else { return nil }
    return phase
  }

  // Whether a press is being checked or a take runs or still ends, as the driver publishes it.
  var talkRuns: Bool {
    guard let talk else { return false }
    if talk.checking { return true }
    switch talk.phase {
    case .connecting?, .listening?, .bridging?, .ending?: return true
    case .ended?, .recovering?, .recovered?, nil: return false
    }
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

  // Each step Talk publishes, followed. Where the page it shows moved, or no press or take holds the page any longer, the
  // room reads the page again where nothing of its own waits unsaved, so the document holds every save a take made; then,
  // and only then, the editor is given the page back.
  func followTalk() {
    guard let talk else { return }
    withObservationTracking {
      _ = talk.phase; _ = talk.page; _ = talk.checking
    } onChange: { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, self.talk === talk else { return }
        followTalk()
        let page = talk.page.map(TalkPage.init)
        let released = talkHolds && !talkRuns
        guard page != talkPage || released else { return }
        talkPage = page
        refresh()
        if released { talkHolds = false }
      }
    }
  }
}

// Today's page as Talk shows it (§5.3): its text, each run of words not yet settled, and the passage of the take, as
// ranges of the text's UTF-16.
struct TalkPage: Equatable {
  let text: String
  let unsettled: [NSRange]
  let passage: NSRange?

  init(_ page: ShownPage) {
    text = page.text
    unsettled = page.unsettled.map { NSRange(location: $0.lowerBound, length: $0.count) }
    passage = page.passage.map { NSRange(location: $0.lowerBound, length: $0.count) }
  }
}

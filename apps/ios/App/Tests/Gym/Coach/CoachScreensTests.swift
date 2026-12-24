import Testing
import DomainKit
import DomainKitTesting
import GymDomain
import SyncCore
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

@MainActor struct CoachScreensTests {
  // Connected tools read the account: signed out, or while an account changes, the page's one primary is Sign in first.
  @Test func connectingAToolNeedsTheAccount() {
    let harness = Harness(holdRemovals: false, registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let gym = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    let primary = { ConnectedLogScreen(gym: gym).connectTitle }
    #expect(primary() == "Sign in first")
    gym.seat.account = "account"
    #expect(primary() == "Sign in first")
    gym.seat.isAnonymous = false
    #expect(primary() == "Connect a tool")
    gym.accountChanging = true
    #expect(primary() == "Sign in first")
  }

  // Notes is everyone's, signed out too; while an account changes, an open note saves nothing and no note moves.
  @Test func notesStandStillWhileTheAccountChanges() throws {
    let harness = Harness(holdRemovals: false, registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let gym = GymModel(runner: harness.runner, aiServices: .answered(on: []))
    for title in ["First note", "Second note"] {
      var draft = Draft(new: Note(id: gym.runner.mint(Note.self), title: title), placed: .bottom)
      guard case .saved = gym.save(&draft) else { Issue.record("\(title) was not saved"); return }
    }
    let third = NoteEditor(gym: gym, identity: NoteEditorIdentity(note: Note(id: gym.runner.mint(Note.self), title: "Third note"), isNew: true))
    #expect(gym.isAnonymous && third.savable)
    #expect(gym.coachMoveNote(gym.notes[1], to: 0) && gym.notes.map(\.title) == ["Second note", "First note"])

    gym.accountChanging = true
    #expect(!third.savable)
    #expect(!gym.coachMoveNote(gym.notes[1], to: 0) && gym.notes.map(\.title) == ["Second note", "First note"])
  }

  // Each typed text, the title and body it stores, and the text it reads back as: what was typed, composed and trimmed.
  @Test func aNotesOneTextStoresATitleTheDomainTakesAndReadsBackAsTyped() throws {
    let cases: [(typed: String, title: String, body: String, reads: String)] = [
    ("Prefer dumbbells at home on weekends.",
     "Prefer dumbbells at home on weekends.", "", "Prefer dumbbells at home on weekends."),
    ("Training focus\nA stronger squat.\nNo running.",
     "Training focus", "A stronger squat.\nNo running.", "Training focus\nA stronger squat.\nNo running."),
    ("My left shoulder hurts on overhead pressing, so avoid it for now",
     "My left shoulder hurts on overhead pressing, so avoid it…", "My left shoulder hurts on overhead pressing, so avoid it for now",
     "My left shoulder hurts on overhead pressing, so avoid it for now"),
    ("My left shoulder hurts on overhead pressing, so avoid it for now\nRows are fine.",
     "My left shoulder hurts on overhead pressing, so avoid it…", "My left shoulder hurts on overhead pressing, so avoid it for now\nRows are fine.",
     "My left shoulder hurts on overhead pressing, so avoid it for now\nRows are fine."),
    ("Squat twice a week, bench twice, deadlift once, rest Sunday!",
     "Squat twice a week, bench twice, deadlift once, rest Sunday!", "", "Squat twice a week, bench twice, deadlift once, rest Sunday!"),
    (String(repeating: "a", count: 70),
     String(repeating: "a", count: 59) + "…", String(repeating: "a", count: 70), String(repeating: "a", count: 70)),
    (String(repeating: "Cafe\u{301} ", count: 10) + "ok\nSecond line",
     String(repeating: "Café ", count: 10) + "ok", "Second line", String(repeating: "Café ", count: 10) + "ok\nSecond line"),
    ("\n  \nRows are fine.\n",
     "Rows are fine.", "", "Rows are fine."),
    ]
    for (typed, title, body, reads) in cases {
      var note = Note(id: ID("note"))
      note.text = typed
      #expect([note.title, note.body, note.text] == [title, body, reads])
      var stored = note
      stored.title = try NoteRules.title.apply(note.title, at: "title")
      stored.body = try NoteRules.body.apply(note.body, at: "body")
      #expect([stored.title, stored.body, stored.text] == [title, body, reads])
    }
  }
}

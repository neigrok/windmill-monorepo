import Foundation
import DomainKit
import JournalDomain
import SyncSchema

enum JournalEchoFixture {
  static func prepare(_ board: String, model: AppModel) async -> Bool {
    #if DEBUG && targetEnvironment(simulator)
    guard board.hasPrefix("journal-echoes") else { return false }
    guard let runtime = model.runtime, let server = runtime.auth.fake else { return true }
    do {
      try await model.signIn(server.identity(email: "echo-fixture@example.com"))
      guard model.account != nil, !model.editorReadOnly else { throw JournalEchoFailure.unavailable }
      model.journal.markInkShown()
      model.openJournal()
      model.keepDismissed = true
      let today = model.journal.today
      let first = today.adding(days: -120), second = today.adding(days: -240), third = today.adding(days: -400)
      let spoken = "The long walk home helped me notice the evening."
      let copied = "Pay attention to the walk, not the destination."
      let longSource = (1...14).map { step in
        "I took a different street on the way home, passing the small gardens and the corner shop. I remembered one ordinary detail from the day: the quiet pause at stop \(step)."
      }.joined(separator: "\n\n") + "\n\n\(spoken)\n\nI made tea when I got back. The kitchen window was still open, and the room had cooled down.\n\nI put my shoes by the door and left the rest of the evening unplanned."
      for offset in Array(1...18) + [120, 240, 400] {
        let body = offset == 120 ? longSource
          : offset == 240 ? "I copied this into today's page:\n\(copied)"
          : "A quiet evening, a short walk, and a page before bed."
        let document = PageDocument(body: body, source: offset == 120 ? "spoken" : "typed")
        let result = try runtime.journalRunner(daysAgo: offset).run(SavePage(day: today.adding(days: -offset), document: document, typedOver: PageDocument()))
        guard result.refusal == nil else { throw JournalEchoFailure.unavailable }
      }
      model.refresh()
      model.journal.type("The rain cleared before my walk. I took the long way home and left my phone in my pocket.")
      guard model.journal.save() else { throw JournalEchoFailure.unavailable }
      model.journal.done()
      // `near` echoes a page a few days up, to which the canvas glides.
      let matches = board.contains("near") ? [
        JournalEchoMatch(day: today.adding(days: -5).text, text: "a short walk", isSelf: true, source: "typed", useful: false, occurrenceHint: 0),
      ] : [
        JournalEchoMatch(day: first.text, text: spoken, isSelf: true, source: "spoken", useful: false, occurrenceHint: 0),
        JournalEchoMatch(day: second.text, text: copied, isSelf: false, source: "typed", useful: false, occurrenceHint: 0),
        JournalEchoMatch(day: third.text, text: "a short walk", isSelf: true, source: "typed", useful: false, occurrenceHint: 0),
      ]
      let response = JournalEchoResponse(pages: [JournalEchoPage(day: today.text, matches: matches)], pagesWritten: 22, floorWaived: false, firstEchoEver: board.contains("first"))
      model.journal.echoes = JournalEchoes(service: JournalEchoFixtureService(response: response),
        preferences: model.preferences, telemetry: model.telemetry)
      model.refresh()
    } catch {
      model.journal.error = "Couldn't prepare the echo fixture."
    }
    return true
    #else
    return false
    #endif
  }
}

#if DEBUG && targetEnvironment(simulator)
@MainActor final class JournalEchoFixtureService: JournalEchoServing {
  var response: JournalEchoResponse

  init(response: JournalEchoResponse) { self.response = response }

  func list(through day: String) async throws -> JournalEchoResponse { response }

  func signal(_ signal: JournalEchoSignal, triggerDay: String, matchDay: String?) async throws {
    guard signal != .opened else { return }
    response.pages = response.pages.compactMap { page in
      guard page.day == triggerDay else { return page }
      if signal == .dismiss && matchDay == nil { return nil }
      var updated = page
      updated.matches = page.matches.compactMap { match in
        guard match.day == matchDay else { return match }
        if signal == .dismiss { return nil }
        var useful = match; useful.useful = true; return useful
      }
      return updated.matches.isEmpty ? nil : updated
    }
  }
}
#endif

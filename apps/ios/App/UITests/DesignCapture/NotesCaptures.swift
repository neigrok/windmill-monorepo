import XCTest

final class NotesCaptures: DesignCapture {
  func openNotes(_ look: Look) -> XCUIApplication {
    let app = launchSignedInCoach(look)
    app.buttons["coach-notes"].tap()
    XCTAssertTrue(app.buttons["coach-add-note"].waitForExistence(timeout: 5))
    return app
  }
  func testNotes() {
    captureBoard("09.1-notes") { look in openNotes(look) }
  }
  // A saved note opens on its text with the keyboard up, Delete note under it.
  func testNoteEditor() {
    captureBoard("09.2-note-editor") { look in
      let app = openNotes(look)
      let note = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "How I want to be talked to")).firstMatch
      XCTAssertTrue(note.waitForExistence(timeout: 5)); note.tap()
      XCTAssertTrue(app.descendants(matching: .any)["coach-note-text"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
      return app
    }
  }

  // Shell · iOS S.10: Notes opens signed out too, its two starters waiting in an empty list.
  func testSignedOut() {
    captureBoard("gym-coach-notes-signed-out") { look in
      let app = launch("shell-last-room", look)
      openGymFromJournal(app, opensOn: .coach)
      app.buttons["coach-notes"].tap()
      XCTAssertTrue(app.buttons["coach-add-note"].waitForExistence(timeout: 5))
      return app
    }
  }
}

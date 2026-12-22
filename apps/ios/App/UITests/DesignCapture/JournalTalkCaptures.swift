import XCTest

// Journal · iOS 03T · Talk you can see (03T.01–03T.53), and the bands 03 · Talk is live draws (03.20P–03.34P, 03.2Pb,
// 03.7Pb): each board's state through the played service a `journal-talk-<script>` board gives the room's driver, and
// each band its tables say.
final class JournalTalkCaptures: DesignCapture {
  static let settled = "Short walk, then an early night. The rain had stopped by six and I finally finished the book.\n\n"
    + "Walked the long way round the park. The light was low and gold,"

  func board(_ script: String, _ look: Look, arguments: [String] = []) -> XCUIApplication {
    let app = launch("journal-talk-" + script, look, arguments: arguments)
    XCTAssertTrue(app.buttons["talk"].waitForExistence(timeout: 30))
    return app
  }

  func band(_ app: XCUIApplication) -> XCUIElement { app.descendants(matching: .any)["talk-band"] }

  // The bar's Undo, after a take the person ended.
  func undo(_ app: XCUIApplication) -> XCUIElement { app.buttons["talk-undo"] }

  // 03T.01 at rest, 03T.12 listening after a tap, J.3 the words catching up with the top bar away, 03T.16 ending and J.4
  // ended with Undo in the bar.
  func testATake() {
    for look in Look.both {
      let app = board("listening", look)
      capture("journal-03T.01-talk-at-rest", look, app, settle: 1.5)
      app.buttons["talk"].tap()
      let listening = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label BEGINSWITH %@", "Listening"),
                                                object: app.descendants(matching: .any)["talk-line"])
      XCTAssertEqual(XCTWaiter.wait(for: [listening], timeout: 15), .completed)
      capture("journal-03T.12-talk-listening", look, app, settle: 1.2)
      app.terminate()
      let words = board("words", look)
      words.buttons["talk"].tap()
      XCTAssertTrue(words.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
      capture("journal-J.3-talk-words-arriving", look, words, settle: 1.6)
      words.buttons["talk-stop"].tap()
      XCTAssertTrue(words.buttons["write-today"].waitForExistence(timeout: 5))
      capture("journal-03T.16-talk-ending", look, words, settle: 0.3)
      XCTAssertTrue(undo(words).waitForExistence(timeout: 20))
      capture("journal-J.4-talk-ended", look, words, settle: 1.0)
      words.terminate()
    }
  }

  // 03T.53 a slow open connecting, the microphone still closed.
  func testConnecting() {
    captureBoard("journal-03T.53-talk-connecting") { look in
      let app = board("connecting", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.descendants(matching: .any)["talk-line"].waitForExistence(timeout: 10))
      return app
    }
  }

  // 03T.41 with Differentiate Without Colour and Reduce Motion.
  func testWithoutColourOrMotion() {
    captureBoard("journal-03T.41-talk-without-colour", settle: 1.6) { look in
      let app = board("words-DWC-RM", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
      return app
    }
  }

  // 03T.15 the last minute, read as the time left.
  func testTheLastMinute() {
    captureBoard("journal-03T.15-talk-last-minute", settle: 1.4) { look in
      let app = board("last-minute", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled + " and for once I didn't reach for my phone. Then soup, and the radio on low.",
                                                                 timeout: 20))
      return app
    }
  }

  // 03T.14 a bridge, quiet.
  func testABridge() {
    captureBoard("journal-03T.14-talk-bridge", settle: 1.6) { look in
      let app = board("bridge", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
      return app
    }
  }

  // A take that ended, each with its band: 03.20P ten minutes, 03.21P each cause on the phone, 03.22P each the service
  // gives, 03.24P the page full.
  func testEndedBands() {
    let ends = [("limit", "03.20P-ten-minutes"), ("midnight", "03.21P-midnight"), ("microphone-taken", "03.21P-microphone-taken"),
                ("microphone-gone", "03.21P-microphone-gone"), ("capture-failed", "03.21P-capture-failed"), ("idle", "03.22P-idle"),
                ("allowance-cut", "03.22P-allowance"), ("funding-cut", "03.22P-funding"), ("paused-cut", "03.22P-not-available"),
                ("busy-failed", "03.22P-busy"), ("bridge-failed", "03.22P-connection-lost"), ("unnamed-cut", "03.22P-unnamed"),
                ("page-full", "03.24P-page-full")]
    for (script, screen) in ends {
      captureBoard("journal-\(screen)", settle: 1.0) { look in
        let app = board(script, look)
        app.buttons["talk"].tap()
        XCTAssertTrue(band(app).waitForExistence(timeout: 60))
        return app
      }
    }
  }

  // 03.34P an Undo a change made elsewhere refused: the words unlit, and the band says the page changed.
  func testAnUndoThatChangedNothing() {
    captureBoard("journal-03.34P-undo-changed-nothing", settle: 1.0) { look in
      let app = board("undo-page-changed", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled + " and for once I didn't reach for my phone.", timeout: 20))
      app.buttons["talk-stop"].tap()
      XCTAssertTrue(undo(app).waitForExistence(timeout: 20))
      let changed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS %@", "Rang home after."),
                                              object: app.textViews["journal-editor"])
      XCTAssertEqual(XCTWaiter.wait(for: [changed], timeout: 20), .completed)
      undo(app).tap()
      XCTAssertTrue(band(app).staticTexts["Couldn’t undo. The page changed."].waitForExistence(timeout: 5))
      return app
    }
  }

  // 03.21P the app left during a take, said on return.
  func testLeftDuringATake() {
    captureBoard("journal-03.21P-left-windmill", settle: 1.0) { look in
      let app = board("words", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
      XCUIDevice.shared.press(.home)
      XCTAssertTrue(app.wait(for: .runningBackgroundSuspended, timeout: 15) || app.wait(for: .runningBackground, timeout: 5))
      app.activate()
      XCTAssertTrue(band(app).waitForExistence(timeout: 20))
      return app
    }
  }

  // Why Talk cannot start: 03.25P the allowance used, 03.26P and 03.27P each check and each answer of the door, 03.2Pb the
  // microphone refused, 03.7Pb offline, 03.32P the page already full and 03.33P the day's last seconds.
  func testRefusalBands() {
    let refusals = [("allowance-used", "03.25P-allowance-used"), ("offline", "03.7Pb-offline"), ("update", "03.26P-update"),
                    ("no-windmill-one", "03.26P-no-windmill-one"), ("unfunded", "03.26P-unfunded"), ("microphone-off", "03.2Pb-microphone-off"),
                    ("another-request", "03.27P-another-request"), ("busy", "03.27P-busy"), ("off", "03.27P-off"), ("defect", "03.27P-defect"),
                    ("page-full-press", "03.32P-page-full-at-the-press"), ("day-end-press", "03.33P-day-end-at-the-press")]
    for (script, screen) in refusals {
      captureBoard("journal-\(screen)", settle: 1.0) { look in
        let app = board(script, look)
        app.buttons["talk"].tap()
        XCTAssertTrue(band(app).waitForExistence(timeout: 20))
        return app
      }
    }
  }

  // 03T.02 signed out: the Shell's sign-in door with Talk's reason.
  func testSignedOut() {
    captureBoard("journal-03T.02-talk-signed-out", settle: 1.2) { look in
      let app = board("signed-out", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.staticTexts["Talk is part of Windmill One."].waitForExistence(timeout: 10))
      return app
    }
  }

  // 03T.52 the system asking for the microphone the first time, with Talk's purpose. The system's question outlives the
  // app, so each look answers it before the next launch.
  func testTheMicrophoneAsked() {
    let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    for look in Look.both {
      let app = board("microphone-ask", look)
      app.resetAuthorizationStatus(for: .microphone)
      app.launch()
      XCTAssertTrue(app.buttons["talk"].waitForExistence(timeout: 30))
      app.buttons["talk"].tap()
      let question = springboard.alerts.firstMatch
      XCTAssertTrue(question.waitForExistence(timeout: 20))
      capture("journal-03T.52-microphone-asked", look, app, settle: 1.0)
      question.buttons.element(boundBy: 0).tap()
      XCTAssertTrue(question.waitForNonExistence(timeout: 10))
      app.terminate()
    }
  }

  // J.13 a take ended with Undo in the bar, at the largest text.
  func testATakeEndedAtTheLargestText() {
    captureBoard("journal-J.13-talk-ended", in: Look.bothAtAX5) { look in
      let app = board("words", look)
      app.buttons["talk"].tap()
      XCTAssertTrue(app.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
      app.buttons["talk-stop"].tap()
      XCTAssertTrue(undo(app).waitForExistence(timeout: 20))
      return app
    }
  }

  // At AX3: 03T.42 connecting, 03T.43 listening, 03T.44 a take that ended by itself, and 03.31P a refusal with its way out.
  func testAtAX3() {
    for look in Look.bothAtAX3 {
      let connecting = board("connecting", look)
      connecting.buttons["talk"].tap()
      XCTAssertTrue(connecting.descendants(matching: .any)["talk-line"].waitForExistence(timeout: 10))
      capture("journal-03T.42-talk-connecting", look, connecting, settle: 1.0)
      connecting.terminate()
      let words = board("words", look)
      words.buttons["talk"].tap()
      XCTAssertTrue(words.textViews["journal-editor"].waitForValue(Self.settled, timeout: 15))
      capture("journal-03T.43-talk-listening", look, words, settle: 1.6)
      words.terminate()
      let ended = board("idle", look)
      ended.buttons["talk"].tap()
      XCTAssertTrue(band(ended).waitForExistence(timeout: 20))
      capture("journal-03T.44-talk-ended", look, ended, settle: 1.0)
      ended.terminate()
      let refused = board("microphone-off", look)
      refused.buttons["talk"].tap()
      XCTAssertTrue(band(refused).waitForExistence(timeout: 20))
      capture("journal-03.31P-talk-refused", look, refused, settle: 1.0)
      refused.terminate()
    }
  }
}

import SwiftUI
import UIKit
import Testing
import CoreText
import Synchronization
import DomainKit
import JournalDomain
import SyncAPI
import SyncCore
import SyncModelServer
import SyncSchema
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The engine as the journal reads it, counting each read of the clock.
nonisolated final class ClockCountingReplica: Replica {
  let base: any Replica
  let clockReads = Mutex(0)
  init(_ base: any Replica) { self.base = base }
  func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (SyncAPI.Gesture?, T)) throws -> (outcome: CommitOutcome?, value: T) {
    try base.commit(scope, planned: planned, body)
  }
  func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T), segment: (T, Int, any CommitContext) throws -> SyncAPI.Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
    try base.commitAct(planned: planned, prepare, segment: segment)
  }
  func cancelHeld(_ gestureId: String) throws -> Bool { try base.cancelHeld(gestureId) }
  func requestInverse(_ actId: String, slots: [ActUndo.Segment]?) throws -> InverseResult { try base.requestInverse(actId, slots: slots) }
  func readInverseResult(_ requestId: String) throws -> InverseResult { try base.readInverseResult(requestId) }
  func releaseReversibleAct(_ actId: String) throws -> Bool { try base.releaseReversibleAct(actId) }
  func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T { try base.read(scope, body) }
  func mintID(_ type: String) throws -> RecordID { try base.mintID(type) }
  func physNow() throws -> Int64 { clockReads.withLock { $0 += 1 }; return try base.physNow() }
  func dismissNotice(_ id: String) throws -> Bool { try base.dismissNotice(id) }
}

@Suite @MainActor struct JournalScreenTests {
  func editor(_ text: String) -> JournalEditorView {
    let view = JournalTextView()
    view.isScrollEnabled = false
    view.textContainerInset = .zero
    view.textContainer.lineFragmentPadding = 0
    view.attributedText = NSAttributedString(string: text, attributes: JournalBodyText.attributes(fontSize: 17))
    let editor = JournalEditorView(textView: view)
    editor.frame = CGRect(x: 0, y: 0, width: 320, height: 1000)
    editor.layoutIfNeeded()
    return editor
  }

  @Test func theCanvasReadsTheClockOncePerRenderNotOncePerPage() async throws {
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    func clockReadsOfOneRender(pastPages count: Int) async throws -> Int {
      let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: nil,
                                 rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                 deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
      let replica = ClockCountingReplica(engine.replica)
      let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
      for _ in 0..<count {
        let page = SavePage(day: try runner.moment().today, document: PageDocument(body: "An earlier walk."), retiring: ["placeholder", "scales"])
        #expect(try runner.run(page).refusal == nil)
        engine.advance(ms: 86_400_000)
      }
      let app = try AppModel(runner: runner, preferences: UserDefaults(suiteName: UUID().uuidString)!)
      app.openJournal()
      let window = UIWindow(windowScene: scene)
      window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
      let host = UIHostingController(rootView: JournalScreen(model: app.journal, app: app))
      window.rootViewController = host; window.makeKeyAndVisible()
      defer { app.journal.saveTask?.cancel(); window.isHidden = true; window.rootViewController = nil }
      host.view.layoutIfNeeded()
      try await Task.sleep(for: .milliseconds(200))
      replica.clockReads.withLock { $0 = 0 }
      app.journal.error = "A change the canvas draws."
      host.view.setNeedsLayout(); host.view.layoutIfNeeded()
      try await Task.sleep(for: .milliseconds(200))
      return replica.clockReads.withLock { $0 }
    }
    let few = try await clockReadsOfOneRender(pastPages: 2), many = try await clockReadsOfOneRender(pastPages: 12)
    #expect(few > 0 && many == few, "A render reads the clock \(few) times with 2 earlier pages and \(many) with 12")
  }

  @Test func journalEditorInkAnswersEachAppearanceWithItsColumn() throws {
    let light = UITraitCollection(userInterfaceStyle: .light)
    let dark = UITraitCollection(userInterfaceStyle: .dark)
    let ink = try #require(JournalBodyText.attributes(fontSize: JournalType.bodySize)[.foregroundColor] as? UIColor)
    // Independent §2 values: Day ink in light, Night ink in dark, and the window tints the rooms lend UIKit.
    let colors: [(UIColor, [CGFloat])] = [
      (ink.resolvedColor(with: light), [22, 30, 40]),
      (ink.resolvedColor(with: dark), [241, 240, 236]),
      (JournalPalette.uiLamp.resolvedColor(with: light), [144, 101, 28]),
      (JournalPalette.uiLamp.resolvedColor(with: dark), [224, 185, 114]),
      (GymPalette.uiAccent.resolvedColor(with: dark), [95, 205, 180]),
      (ShellPalette.uiBrand.resolvedColor(with: dark), [208, 138, 94]),
      (UIColor(ShellPalette.canvas).resolvedColor(with: light), [249, 245, 235]),
      (UIColor(ShellPalette.canvas).resolvedColor(with: dark), [11, 11, 12]),
    ]
    for (color, expected) in colors {
      var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
      try #require(color.getRed(&red, green: &green, blue: &blue, alpha: &alpha))
      for (component, value) in zip([red, green, blue], expected) {
        #expect(abs(component * 255 - value) < 0.01)
      }
      #expect(alpha == 1)
    }
  }

  // The date line keeps the design's order in English, the weekday, the day and the month, its names from the formatter.
  @Test func theDateLineReadsWeekdayDayMonthInCapitals() throws {
    try #require(Locale.app.language.languageCode == "en")
    #expect(["2026-09-23", "2026-12-01"].map { JournalDateStamp.text(LocalDay($0)!) } == ["WED 23 SEP", "TUE 1 DEC"])
  }

  // The question before a delete names the page's day, with its year once that is not this year (J.9).
  @Test func theDeleteQuestionNamesTheDay() throws {
    let thisYear = try #require(LocalDay("2026-09-24")), lastYear = try #require(LocalDay("2025-09-24"))
    let style = Date.FormatStyle.app(in: .gmt).day().month(.wide)
    #expect([thisYear, lastYear].map { JournalPageMenu.question($0, today: thisYear) } == [
      "Delete \(JournalDateStamp.noon(thisYear).formatted(style))?", "Delete \(JournalDateStamp.noon(lastYear).formatted(style.year()))?"
    ])
  }

  // A tap on the canvas lets go of words selected on a page that is only read, but one on that page leaves them to UIKit.
  @Test func selectedWordsAreLetGoOnceAndNotByTheirOwnPage() {
    let selection = PageSelection()
    let (first, second) = (UITextView(), UITextView())
    (first.text, second.text) = ("Monday words", "Tuesday words")
    first.selectedRange = NSRange(location: 0, length: 6)
    selection.hold(first, day: "2026-09-21")

    #expect(!selection.clear(besides: "2026-09-21") && first.selectedRange.length == 6)
    second.selectedRange = NSRange(location: 0, length: 7)
    selection.hold(second, day: "2026-09-22")
    #expect(first.selectedRange.length == 0 && second.selectedRange.length == 7)
    #expect(selection.clear() && second.selectedRange.length == 0)
    #expect(!selection.clear())
  }

  @Test func inkFontIsRegisteredFromTheAppBundle() throws {
    let font = try #require(UIFont(name: "Caveat-Regular", size: 26))
    #expect(font.familyName == "Caveat")
    #expect((Bundle.main.object(forInfoDictionaryKey: "UIAppFonts") as? [String])?.contains("Caveat-Regular.ttf") == true)
  }

  @Test(arguments: [140.0, 160, 180, 200, 220, 240, 320], [24.0, 32, 40])
  func inkLetteringPreservesCompleteGlyphOutlines(width: Double, size: Double) throws {
    let font = CTFontCreateWithName("Caveat-Regular" as CFString, size, nil)
    for text in ["Just start typing", "Just start\ntyping"] {
      let words = text.split(whereSeparator: \.isWhitespace).map(String.init)
      var renderedTexts: Set<String> = [text]
      for start in words.indices {
        for end in (start + 1)...words.count {
          renderedTexts.insert(words[start..<end].joined(separator: " "))
        }
      }
      for renderedText in renderedTexts.sorted() {
        let lines = renderedText.split(separator: "\n").map { line in
          CTLineCreateWithAttributedString(NSAttributedString(string: String(line), attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font]))
        }
        let fits = lines.allSatisfy { CTLineGetTypographicBounds($0, nil, nil, nil) <= width - size / 2 }
        if width == 320 { #expect(fits, "Full label must fit the widest snapshot: \(renderedText)") }
        guard fits else { continue }
        let outlines = lines.map { CTLineGetBoundsWithOptions($0, .useGlyphPathBounds) }
        let expected = outlines.reduce(CGRect.null) { $0.union($1) }
        let actual = try renderedInkBounds(renderedText, size: size, width: width)
        #expect(actual.width + 2.0 / 3 >= expected.width,
                "Clipped Caveat outline: \(renderedText), size \(size), width \(width); rendered \(actual.width), glyph paths \(expected.width)")
        if !renderedText.contains("\n") {
          #expect(actual.height + 2.0 / 3 >= expected.height,
                  "Clipped Caveat height: \(renderedText), size \(size), width \(width); rendered \(actual.height), glyph paths \(expected.height)")
        }
      }
    }
  }

  func renderedInkBounds(_ text: String, size: Double, width: Double) throws -> CGRect {
    let renderer = ImageRenderer(content: InkLabel(text: text, size: size, width: width, visible: true).lettering)
    renderer.proposedSize = ProposedViewSize(width: width, height: nil)
    renderer.scale = 3
    let image = try #require(renderer.cgImage)
    return try paintedInkBounds(image, scale: renderer.scale)
  }

  // The note as the page draws it: one line, and broken over two at the largest text.
  @Test(arguments: [("Just start typing", 24.0), ("Just start\ntyping", 40.0)])
  func nativeInkLetteringPreservesCompleteGlyphOutlines(text: String, size: Double) async throws {
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let font = CTFontCreateWithName("Caveat-Regular" as CFString, size, nil)
    let window = UIWindow(windowScene: scene)
    window.frame = CGRect(x: 0, y: 0, width: 300, height: 180)
    window.backgroundColor = .clear
    let host = UIHostingController(rootView: InkLabel(text: text, size: size, width: 240, visible: true).lettering
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).ignoresSafeArea())
    host.view.backgroundColor = .clear
    host.view.isOpaque = false
    window.rootViewController = host
    defer { window.isHidden = true; window.rootViewController = nil }
    window.isHidden = false
    host.view.layoutIfNeeded()
    try await Task.sleep(for: .milliseconds(100))
    host.view.layoutIfNeeded()
    let format = UIGraphicsImageRendererFormat()
    format.scale = 3; format.opaque = false
    let snapshot = UIGraphicsImageRenderer(size: host.view.bounds.size, format: format).image { _ in
      #expect(host.view.drawHierarchy(in: host.view.bounds, afterScreenUpdates: true))
    }
    let actual = try paintedInkBounds(#require(snapshot.cgImage), scale: snapshot.scale)
    let outlines = text.split(separator: "\n").map { line in
      CTLineGetBoundsWithOptions(CTLineCreateWithAttributedString(NSAttributedString(string: String(line),
        attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font])), .useGlyphPathBounds)
    }
    let expected = outlines.reduce(CGRect.null) { $0.union($1) }
    #expect(actual.width + 2.0 / 3 >= expected.width,
            "Native Caveat clipping: \(text), size \(size); painted \(actual.width), glyph paths \(expected.width)")
    #expect(actual.width <= expected.width + 2,
            "Native ink snapshot contains unexpected paint: \(text), size \(size); painted \(actual.width), glyph paths \(expected.width)")
    if !text.contains("\n") { #expect(actual.height + 2.0 / 3 >= expected.height) }
  }

  func paintedInkBounds(_ image: CGImage, scale: CGFloat) throws -> CGRect {
    var pixels = [UInt8](repeating: 0, count: image.width * image.height * 4)
    try pixels.withUnsafeMutableBytes { buffer in
      let context = try #require(CGContext(data: buffer.baseAddress, width: image.width, height: image.height,
                                          bitsPerComponent: 8, bytesPerRow: image.width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue))
      context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    }
    var bounds = CGRect.null
    for y in 0..<image.height {
      for x in 0..<image.width where pixels[(y * image.width + x) * 4 + 3] > 4 {
        bounds = bounds.union(CGRect(x: x, y: y, width: 1, height: 1))
      }
    }
    #expect(!bounds.isNull, "Ink label rendered no pixels")
    return bounds.applying(CGAffineTransform(scaleX: 1 / scale, y: 1 / scale))
  }

  @Test(arguments: ["", "Short walk, then an early night.", "A walk 🌙 e\u{301}.",
                    "First line.\nLast line.", "A trailing empty line.\n",
                    String(repeating: "A longer wrapped page. ", count: 12)])
  func blankTapsBypassNativeSelectionAndAppend(text: String) {
    let editor = editor(text), view = editor.textView
    for x in [CGFloat(0), editor.bounds.midX, editor.bounds.maxX - 1] {
      for y in [view.lastLineRect.maxY + 1, editor.bounds.maxY - 1] {
        #expect(editor.hitTest(CGPoint(x: x, y: y), with: nil) === editor.appendArea)
      }
    }
    view.selectedRange = NSRange(location: 0, length: text.utf16.count)
    editor.appendAtEnd()
    #expect(view.selectedRange == NSRange(location: text.utf16.count, length: 0))
    view.insertText(" More.")
    #expect(view.text == text + " More.")
  }

  @Test func onTextTapsRetainNativeSelection() {
    let editor = editor("A page."), view = editor.textView
    let start = view.caretRect(for: view.beginningOfDocument)
    let hit = editor.hitTest(CGPoint(x: start.midX, y: start.midY), with: nil)
    #expect(hit === view || hit?.isDescendant(of: view) == true)
  }

  @Test(arguments: [true, false]) func lockedOrDismissedPageRetainsSelection(readOnly: Bool) {
    let editor = editor("An earlier page."), view = editor.textView
    view.isEditable = !readOnly
    editor.isUserInteractionEnabled = readOnly
    let selection = NSRange(location: 3, length: 4)
    view.selectedRange = selection
    editor.appendAtEnd()
    #expect(view.selectedRange == selection)
    #expect(view.text == "An earlier page.")
    let point = CGPoint(x: 1, y: view.lastLineRect.maxY + 1)
    #expect(editor.hitTest(point, with: nil) !== editor.appendArea)
  }

  @Test func blankTapPrecedesPageTapsWithoutDelayingScrolling() {
    let editor = editor("A page.")
    #expect(editor.gestureRecognizer(editor.appendTap, shouldBeRequiredToFailBy: UITapGestureRecognizer()))
    #expect(!editor.gestureRecognizer(editor.appendTap, shouldBeRequiredToFailBy: UIPanGestureRecognizer()))
  }

  @Test func nativeEndEditsReportTheirBodyAndKeepMiddleSelections() throws {
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let previousKeyWindow = scene.windows.first(where: \.isKeyWindow)
    let window = UIWindow(windowScene: scene)
    let controller = UIViewController()
    window.rootViewController = controller
    window.makeKeyAndVisible()
    defer {
      window.isHidden = true
      window.rootViewController = nil
      previousKeyWindow?.makeKeyAndVisible()
    }
    let edits: [(selection: NSRange, focused: Bool, body: String, report: String?)] = [
      (NSRange(location: 4, length: 0), true, "aaaaa", "aaaaa"),
      (NSRange(location: 2, length: 0), true, "aaaaa", nil),
      (NSRange(location: 4, length: 0), false, "aaaaa", nil),
      (NSRange(location: 3, length: 1), true, "aaaa", "aaaa"),
    ]
    for edit in edits {
      let editor = editor(""), view = editor.textView
      editor.frame = CGRect(x: 0, y: 0, width: 320, height: 300)
      controller.view.addSubview(editor)
      editor.layoutIfNeeded()
      defer { view.resignFirstResponder(); editor.removeFromSuperview() }
      var published = "aaaa", reports = [String?]()
      var reportedBeforePublication = false
      let coordinator = JournalBodyText(text: published, focused: .constant(edit.focused), fontSize: 17, didType: { text, _ in
        reportedBeforePublication = !reports.isEmpty
        published = text
      }, didEditAtEnd: { reports.append($0) }).makeCoordinator()
      coordinator.updateText(view, text: published, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
      view.delegate = coordinator
      if edit.focused { #expect(view.becomeFirstResponder()) }
      #expect(view.isFirstResponder == edit.focused)
      view.selectedRange = edit.selection
      withExtendedLifetime(coordinator) {
        view.insertText("a")
        #expect(published == edit.body)
        #expect(reports == [edit.report])
        #expect(reportedBeforePublication)
        #expect(view.selectedRange == NSRange(location: edit.selection.location + 1, length: 0))
        if edit.selection.length == 1 {
          published = "An unrelated update."
          coordinator.updateText(view, text: published, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
          #expect(view.text == published)
          #expect(reports == ["aaaa"])
        }
      }
    }
  }

  @Test func nativeEndInsertionScrollsAfterThePageGrows() throws {
    let (_, app) = try JournalModelTests().fixture()
    app.openJournal()
    let original = "First filled line.\nSecond filled line.\nThird filled line."
    app.journal.type(original); app.journal.editing = true
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let previousKeyWindow = scene.windows.first(where: \.isKeyWindow)
    let window = UIWindow(windowScene: scene)
    window.frame = CGRect(x: 0, y: 0, width: 390, height: 400)
    let host = UIHostingController(rootView: JournalScreen(model: app.journal, app: app).ignoresSafeArea(.keyboard))
    window.rootViewController = host
    window.makeKeyAndVisible()
    defer {
      app.journal.saveTask?.cancel()
      window.isHidden = true
      window.rootViewController = nil
      previousKeyWindow?.makeKeyAndVisible()
    }
    host.view.layoutIfNeeded()
    func descendants(_ view: UIView) -> [UIView] {
      view.subviews.flatMap { [$0] + descendants($0) }
    }
    let text = try #require(descendants(host.view).compactMap { $0 as? JournalTextView }.first)
    #expect(text.becomeFirstResponder())
    #expect(text.isFirstResponder)
    text.selectedRange = NSRange(location: original.utf16.count, length: 0)
    var ancestor = text.superview
    while ancestor != nil && !(ancestor is UIScrollView) { ancestor = ancestor?.superview }
    let scroll = try #require(ancestor as? UIScrollView)
    var expected = original
    for insertion in [String(repeating: "\nA longer page keeps the caret clear of the Done seat.", count: 12), "\n"] {
      text.insertText(insertion)
      expected += insertion
      host.view.setNeedsLayout(); host.view.layoutIfNeeded()
      #expect(app.journal.document.body == expected)
      #expect(text.selectedRange == NSRange(location: expected.utf16.count, length: 0))
      #expect(scroll.contentSize.height > scroll.bounds.height)
      for rect in [text.caretRect(for: text.endOfDocument), text.lastLineRect] {
        let visible = text.convert(rect, to: scroll)
        #expect(visible.minY >= scroll.bounds.minY)
        #expect(visible.maxY < scroll.bounds.maxY)
      }
    }
  }

  // A pause in the middle of a composition saves the words as they stand and the account takes their claim: the page waits for
  // the input method, then the finished words, or the marked ones accepted as they stand, are in the page they joined.
  @Test(arguments: [nil, "\u{65E5}\u{672C}"]) func aPageJoinedWhileWordsAreComposedWaitsForThem(_ committed: String?) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let writer = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    let today = try writer.moment().today
    _ = try writer.run(SavePage(day: today, document: PageDocument(body: "Account words.")))

    let here = elsewhere.device()
    let written = PendingClaim(day: today, claimId: "early-words", document: PageDocument(body: "Early words. "), retirements: [:])
    let claim = try ClaimPageCommand(day: today, document: written.latest, claimId: written.claimId)
    _ = try here.replica.commit(Journal.scope, Gesture(changes: [], command: Command(name: ClaimPageCommand.name,
      args: .object(JSON.Object(uniqueKeysWithValues: claim.args.map { ($0.key, $0.value) }))), local: [DeviceWrite(key: written.key, value: written.json)]))

    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
    let app = try AppModel(runner: ActionRunner(replica: here.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0)),
                           preferences: preferences)
    app.openJournal(); app.journal.editing = true
    #expect(app.journal.document.body == "Early words. ")

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let previousKeyWindow = scene.windows.first(where: \.isKeyWindow)
    let window = UIWindow(windowScene: scene)
    let host = UIHostingController(rootView: JournalScreen(model: app.journal, app: app))
    window.rootViewController = host
    window.makeKeyAndVisible()
    defer {
      app.journal.saveTask?.cancel()
      window.isHidden = true
      window.rootViewController = nil
      previousKeyWindow?.makeKeyAndVisible()
    }
    host.view.layoutIfNeeded()
    func descendants(_ view: UIView) -> [UIView] {
      view.subviews.flatMap { [$0] + descendants($0) }
    }
    let text = try #require(descendants(host.view).compactMap { $0 as? JournalTextView }.first)
    #expect(text.becomeFirstResponder())
    text.selectedRange = NSRange(location: text.textStorage.length, length: 0)

    text.setMarkedText("\u{306B}", selectedRange: NSRange(location: 1, length: 0))
    #expect(app.journal.save())
    elsewhere.sync(); app.journal.refresh()
    host.view.layoutIfNeeded()
    #expect(text.text == "Early words. \u{306B}" && app.journal.document.body == "Early words. \u{306B}")

    if let committed { text.insertText(committed) } else { text.unmarkText() }
    #expect(app.journal.save())
    host.view.layoutIfNeeded()
    let joined = "Account words.\n\nEarly words. " + (committed ?? "\u{306B}")
    #expect(text.text == joined && app.journal.document.body == joined)
    elsewhere.sync(); app.journal.refresh()
    #expect(app.journal.room?.days.map(\.document.body) == [joined] && app.journal.room?.days.first?.backup == .backedUp)
  }

  // The page takes other words in and the next keys come before the text view has drawn it: two changes in one turn, as an
  // autocorrected word and its space are, or a composition, which keeps the view from drawing until it ends. What the keys
  // leave joins the page and never replaces it, whether the first key of the new day brought its page, the room's own read
  // did, over yesterday's page left blank, or the day's page was only now read.
  @Test(arguments: ["the day turns", "the day turns on a composition", "the day turns on a blank page", "the page is read"])
  func keysBeforeAJoinedPageIsDrawnJoinItToo(_ order: String) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: "account-a",
                                  rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                                  deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let account = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    let phone = elsewhere.device()
    let turns = order != "the page is read", blank = order == "the day turns on a blank page"
    if turns { elsewhere.sync() }

    let preferences = UserDefaults(suiteName: UUID().uuidString)!
    AiServicesModel.keep(answeredOn: AiFeature.allCases, in: preferences)
    let app = try AppModel(runner: ActionRunner(replica: phone.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0)),
                           preferences: preferences)
    app.openJournal(); app.journal.editing = true
    if !blank { app.journal.type("Early words"); #expect(app.journal.save()) }

    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let previousKeyWindow = scene.windows.first(where: \.isKeyWindow)
    let window = UIWindow(windowScene: scene)
    let host = UIHostingController(rootView: JournalScreen(model: app.journal, app: app))
    window.rootViewController = host
    window.makeKeyAndVisible()
    defer {
      app.journal.saveTask?.cancel()
      window.isHidden = true
      window.rootViewController = nil
      previousKeyWindow?.makeKeyAndVisible()
    }
    host.view.layoutIfNeeded()
    func descendants(_ view: UIView) -> [UIView] {
      view.subviews.flatMap { [$0] + descendants($0) }
    }
    let text = try #require(descendants(host.view).compactMap { $0 as? JournalTextView }.first)
    #expect(text.becomeFirstResponder())
    text.selectedRange = NSRange(location: text.textStorage.length, length: 0)

    if turns { elsewhere.advance(ms: 43_260_000) }
    _ = try account.run(SavePage(day: try account.moment().today, document: PageDocument(body: "Account words.")))
    elsewhere.sync()
    if blank || !turns { app.journal.refresh() }

    let typed: String
    switch order {
    case "the day turns on a composition":
      text.setMarkedText("\u{306B}", selectedRange: NSRange(location: 1, length: 0)); host.view.layoutIfNeeded()
      text.setMarkedText("\u{306B}\u{307B}", selectedRange: NSRange(location: 2, length: 0)); host.view.layoutIfNeeded()
      text.insertText("\u{65E5}\u{672C}")
      typed = "Early words\u{65E5}\u{672C}"
    case "the day turns on a blank page":
      text.insertText("Late"); text.insertText(" words")
      typed = "Late words"
    default:
      text.insertText(" and"); text.insertText(" more")
      typed = "Early words and more"
    }
    #expect(app.journal.save())
    host.view.layoutIfNeeded()

    let joined = "Account words.\n\n" + typed
    #expect(text.text == joined && app.journal.document.body == joined)
    elsewhere.sync(); app.journal.refresh(); elsewhere.sync()
    #expect(try account.read(Journal.scope) { try JournalRoom($0).days.map(\.document.body) } == (turns && !blank ? ["Early words", joined] : [joined]))
  }

  // A text view that leaves in the middle of a composition tells no end of it; the next one's session begins without it.
  @Test func anEditingSessionBeginsWithNothingComposed() throws {
    let (_, app) = try JournalModelTests().fixture()
    app.openJournal(); app.journal.editing = true
    func shown() -> (view: JournalTextView, coordinator: JournalBodyText.Coordinator) {
      let view = editor(app.journal.document.body).textView
      let coordinator = JournalBodyText(text: app.journal.document.body, focused: .constant(true), fontSize: 17,
                                        didType: { app.journal.type($0, over: $1) }, didCompose: { app.journal.composing = $0 }).makeCoordinator()
      view.delegate = coordinator
      return (view, coordinator)
    }

    let left = shown()
    left.view.setMarkedText("\u{306B}", selectedRange: NSRange(location: 1, length: 0))
    #expect(app.journal.save() && app.journal.typingUnsaved)
    left.view.delegate = nil

    let next = shown()
    next.coordinator.textViewDidBeginEditing(next.view)
    #expect(!app.journal.typingUnsaved && app.journal.document.body == "\u{306B}")
  }

  @Test func anUpdateReenteredByAChangeCannotRewindTyping() {
    let view = editor("A page.").textView
    var published = view.text ?? ""
    let coordinator = JournalBodyText(text: published, focused: .constant(true), fontSize: 17).makeCoordinator()
    coordinator.parent = JournalBodyText(text: published, focused: .constant(true), fontSize: 17, didType: { text, shown in
      #expect(shown == published)
      coordinator.updateText(view, text: published, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
      published = text
    })
    coordinator.updateText(view, text: published, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
    view.selectedRange = NSRange(location: published.utf16.count, length: 0)
    view.delegate = coordinator
    for character in " At the end." {
      view.insertText(String(character))
      coordinator.updateText(view, text: published, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
      #expect(view.text == published)
      #expect(view.selectedRange == NSRange(location: published.utf16.count, length: 0))
    }
    #expect(published == "A page. At the end.")
    coordinator.updateText(view, text: "External page.", styling: .init(fontSize: 19, unsettled: [], underlined: false), fades: false)
    #expect(view.text == "External page.")
    #expect(view.font?.pointSize == 19)
  }

  // §5.3: a fade under way when fades turn off, as when the scene goes inactive just after a turn settled, ends at once,
  // whether the page then changes or not, for the image it fades from holds words no longer on the page.
  @Test func aFadeUnderWayEndsOnceFadesAreOff() throws {
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let previousKeyWindow = scene.windows.first(where: \.isKeyWindow)
    let window = UIWindow(windowScene: scene)
    let controller = UIViewController()
    window.rootViewController = controller
    window.makeKeyAndVisible()
    defer {
      window.isHidden = true
      window.rootViewController = nil
      previousKeyWindow?.makeKeyAndVisible()
    }
    let view = JournalTextView()
    view.frame = CGRect(x: 0, y: 0, width: 320, height: 300)
    controller.view.addSubview(view)
    let coordinator = JournalBodyText(text: "", focused: .constant(false), fontSize: 17).makeCoordinator()

    let arriving = JournalBodyText.Coordinator.Styling(fontSize: 17, unsettled: [NSRange(location: 11, length: 9), NSRange(location: 21, length: 4)], underlined: false)
    coordinator.updateText(view, text: "Up early.\n\nWalked to Then", styling: arriving, fades: true)
    let settledFirst = JournalBodyText.Coordinator.Styling(fontSize: 17, unsettled: [NSRange(location: 32, length: 4)], underlined: false)
    coordinator.updateText(view, text: "Up early.\n\nWalked to the river. Then", styling: settledFirst, fades: true)
    CATransaction.flush()
    let fading = view.layer.animationKeys() ?? []

    coordinator.updateText(view, text: "Up early.\n\nWalked to the river. Then", styling: settledFirst, fades: false)
    CATransaction.flush()
    let offOverTheSamePage = view.layer.animationKeys() ?? []

    let settledNext = JournalBodyText.Coordinator.Styling(fontSize: 17, unsettled: [NSRange(location: 50, length: 4)], underlined: false)
    coordinator.updateText(view, text: "Up early.\n\nWalked to the river. Then tea at home. Rain", styling: settledNext, fades: true)
    CATransaction.flush()
    let fadingAgain = view.layer.animationKeys() ?? []

    let saved = JournalBodyText.Coordinator.Styling(fontSize: 17, unsettled: [], underlined: false)
    coordinator.updateText(view, text: "Up early.\n\nWalked to the river. Then tea at home.", styling: saved, fades: false)
    CATransaction.flush()
    let offOverTheSavedPage = view.layer.animationKeys() ?? []

    #expect([fading, offOverTheSamePage, fadingAgain, offOverTheSavedPage] == [[kCATransition], [], [kCATransition], []])
    #expect(view.text == "Up early.\n\nWalked to the river. Then tea at home.")
  }

  // A page read into a focused editor whose caret stood at the end of a recovery's arrived words: the caret goes to the end
  // of the words the recovery put in place, and the next keystroke lands after them (R-16).
  @Test func aPageReadIntoTheEditorKeepsTheCaretAtItsOffset() {
    let view = editor("").textView
    let coordinator = JournalBodyText(text: "", focused: .constant(true), fontSize: 17).makeCoordinator()
    let styling = JournalBodyText.Coordinator.Styling(fontSize: 17, unsettled: [], underlined: false)
    coordinator.updateText(view, text: "Up early.\n\nWalked to", styling: styling, fades: false)
    view.selectedRange = NSRange(location: 20, length: 0)
    coordinator.updateText(view, text: "Up early.\n\nWalked to the river.", styling: styling, fades: false)
    view.insertText("X")
    #expect(view.text == "Up early.\n\nWalked to the river.X")
  }

  // R-16: each end of a selection through a text replaced under it, the change being "shop" made "river" at offset 25:
  // before the change it stays, from the change's first character to its last it goes to the change's end, and from the
  // change's old end on it moves by the change's length.
  @Test(arguments: [(NSRange(location: 4, length: 0), NSRange(location: 4, length: 0)),
                    (NSRange(location: 36, length: 0), NSRange(location: 37, length: 0)),
                    (NSRange(location: 26, length: 0), NSRange(location: 30, length: 0)),
                    (NSRange(location: 25, length: 0), NSRange(location: 30, length: 0)),
                    (NSRange(location: 29, length: 0), NSRange(location: 30, length: 0)),
                    (NSRange(location: 4, length: 10), NSRange(location: 4, length: 10)),
                    (NSRange(location: 26, length: 10), NSRange(location: 30, length: 7)),
                    (NSRange(location: 0, length: 43), NSRange(location: 0, length: 44))])
  func aTextReplacedUnderASelectionKeepsItsPlaceInTheText(_ selection: NSRange, _ kept: NSRange) {
    let view = editor("").textView
    let coordinator = JournalBodyText(text: "", focused: .constant(true), fontSize: 17).makeCoordinator()
    let styling = JournalBodyText.Coordinator.Styling(fontSize: 17, unsettled: [], underlined: false)
    coordinator.updateText(view, text: "Up early.\n\nWalked to the shop. Home by six.", styling: styling, fades: false)
    view.selectedRange = selection
    coordinator.updateText(view, text: "Up early.\n\nWalked to the river. Home by six.", styling: styling, fades: false)
    #expect(view.selectedRange == kept)
  }

  // N5: texts that differ inside a surrogate pair or a composed character, where the code units shared at the end begin
  // between its halves: the kept caret stands on a character's edge of the new text.
  @Test(arguments: [("\u{1F600}", "\u{1F200}", 0), ("ve\u{301}", "va\u{301}", 1)])
  func aCaretKeptThroughAChangeInsideACharacterStandsOnItsEdge(_ old: String, _ new: String, _ caret: Int) {
    let kept = JournalBodyText.Coordinator.keptSelection(NSRange(location: caret, length: 0), from: old, to: new)
    let edges = Set(new.indices.map { $0.utf16Offset(in: new) } + [new.utf16.count])
    #expect(edges.contains(kept.location) && kept.length == 0)
  }

  struct Kept: Sendable, CustomTestStringConvertible {
    let old: String, new: String, before: NSRange, after: NSRange, label: String
    var testDescription: String { label }
  }

  // R-16, as a reviewer found it: each edge of a change, a selection across it, an insertion at the caret and a deletion.
  @Test(arguments: [
    Kept(old: "abcXdef", new: "abcYYdef", before: NSRange(location: 1, length: 0), after: NSRange(location: 1, length: 0), label: "before"),
    Kept(old: "abcXdef", new: "abcYYdef", before: NSRange(location: 3, length: 0), after: NSRange(location: 5, length: 0), label: "start edge"),
    Kept(old: "abcXdef", new: "abcYYdef", before: NSRange(location: 4, length: 0), after: NSRange(location: 5, length: 0), label: "old end edge"),
    Kept(old: "abcXdef", new: "abcYYdef", before: NSRange(location: 6, length: 0), after: NSRange(location: 7, length: 0), label: "after"),
    Kept(old: "abcXdef", new: "abcYYdef", before: NSRange(location: 2, length: 3), after: NSRange(location: 2, length: 4), label: "spans"),
    Kept(old: "abcXdef", new: "abcYYdef", before: NSRange(location: 3, length: 1), after: NSRange(location: 5, length: 0), label: "inside"),
    Kept(old: "Walked to", new: "Walked to the river.", before: NSRange(location: 9, length: 0), after: NSRange(location: 20, length: 0), label: "insertion at the caret"),
    Kept(old: "abcdef", new: "abef", before: NSRange(location: 3, length: 0), after: NSRange(location: 2, length: 0), label: "deletion, inside"),
    Kept(old: "abcdef", new: "abef", before: NSRange(location: 5, length: 0), after: NSRange(location: 3, length: 0), label: "deletion, after"),
  ])
  func aSelectionKeepsItsPlace(_ kept: Kept) {
    #expect(JournalBodyText.Coordinator.keptSelection(kept.before, from: kept.old, to: kept.new) == kept.after)
  }

  @Test func equivalentSourceEditsRefreshNativeBytesAndHighlightTheCurrentRange() throws {
    let initial = "An e\u{301} before. I remembered the cafe\u{301} by the river."
    let revised = initial.precomposedStringWithCanonicalMapping
    let view = editor(initial).textView
    let coordinator = JournalBodyText(text: initial, focused: .constant(false), fontSize: 17).makeCoordinator()
    coordinator.updateText(view, text: initial, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
    coordinator.updateText(view, text: revised, styling: .init(fontSize: 17, unsettled: [], underlined: false), fades: false)
    #expect((view.text ?? "").utf8.elementsEqual(revised.utf8))
    let quote = "I remembered the café by the river."
    let range = try #require(JournalEchoMatch(day: "2026-05-29", text: quote).range(in: revised))
    coordinator.updateHighlight(view, range: range)
    #expect((view.text as NSString).substring(with: range) == quote)
    #expect(view.textStorage.attribute(.backgroundColor, at: range.location, effectiveRange: nil) != nil)
    #expect(!view.isFirstResponder)
  }
}

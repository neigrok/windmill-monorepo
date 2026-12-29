import SwiftUI
import UIKit
import DomainKit

// Words selected on a page the person only reads, which the canvas's next tap lets go of before it writes (J.11).
@MainActor final class PageSelection {
  private weak var page: UITextView?
  private var day: String?
  // The day of the page with words selected, which keeps its text view wherever it stands.
  var heldDay: LocalDay? { !YearProbe.wrong.contains("wrong=unheld") && (page?.selectedRange.length ?? 0) > 0 ? day.flatMap(LocalDay.init) : nil }

  func hold(_ page: UITextView, day: String?) {
    if page !== self.page { clear() }
    (self.page, self.day) = (page, day)
  }

  // Lets go of the words selected, unless they stand on the page of `day`; whether there were any to let go of.
  @discardableResult func clear(besides day: String? = nil) -> Bool {
    guard let page, page.selectedRange.length > 0, day == nil || day != self.day else { return false }
    page.selectedRange = NSRange(location: page.selectedRange.location, length: 0)
    page.resignFirstResponder()
    return true
  }
}

struct JournalBodyText: UIViewRepresentable {
  let text: String
  @Binding var focused: Bool
  let font: UIFont
  var editable = true
  var appendRequest = 0
  var inkVisible = false
  // A change the person made: the text it left, and the text it was made over, which is not `text` where the view has yet to draw that.
  var didType: (_ text: String, _ shown: String) -> Void = { _, _ in }
  var didEditAtEnd: (String?) -> Void = { _ in }
  var didCompose: (Bool) -> Void = { _ in }
  // A tap on the words of a page that is only read, where the journal's own taps do not take it (`JournalEditorView.wordsTap`).
  var didTapWords: () -> Void = {}
  var highlightedRange: NSRange? = nil
  var day: String? = nil
  // Today's page keeps room for this many lines, measured as if a next line had begun; an earlier page keeps none.
  var minimumLines = 0
  // Today's page rides the keyboard with its own bar, Done alone at its trailing end.
  var writingBar = false
  // Talk's words on today's page (journal-talk.md §5.3): each run not yet settled in ink-dim, dotted underneath where colour
  // alone must not tell them, settling to ink in a 200 ms fade unless motion is reduced; and the passage a take added, lit
  // until it is let go. While Talk holds the page it is still today's page, read-only, and VoiceOver reads the page as saved.
  var unsettled: [NSRange] = []
  var savedText: String? = nil
  var underlinesUnsettled = false
  var settlesWithFade = true
  var litPassage: NSRange? = nil
  var talkHolds = false
  var selection: PageSelection? = nil
  static let placeholder = String(localized: "Start anywhere.")

  nonisolated static func attributes(font: UIFont) -> [NSAttributedString.Key: Any] {
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineSpacing = JournalType.lineSpacing
    paragraph.paragraphSpacing = 10
    return [.font: font, .paragraphStyle: paragraph, .foregroundColor: JournalPalette.uiInk]
  }

  nonisolated static func height(for text: String, width: CGFloat, font: UIFont) -> CGFloat {
    (text as NSString).boundingRect(with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: attributes(font: font), context: nil).height + 8
  }

  nonisolated static func passageOffset(in text: String, range: NSRange, width: CGFloat, font: UIFont) -> CGFloat {
    let storage = NSTextStorage(string: text, attributes: attributes(font: font))
    let layout = NSLayoutManager(), container = NSTextContainer(size: CGSize(width: width, height: .greatestFiniteMagnitude))
    container.lineFragmentPadding = 0
    layout.addTextContainer(container); storage.addLayoutManager(layout)
    let glyph = layout.glyphRange(forCharacterRange: NSRange(location: range.location, length: 1), actualCharacterRange: nil)
    return layout.boundingRect(forGlyphRange: glyph, in: container).minY
  }

  static func spokenName(day: String) -> String {
    String(localized: "\(JournalEchoStamp.long(day)), read only", comment: "An earlier journal page, spoken: August 4, 2026, read only")
  }

  // The page sizes itself to its words at the width it is offered.
  func sizeThatFits(_ proposal: ProposedViewSize, uiView: JournalEditorView, context: Context) -> CGSize? {
    YearProbe.time("sized") {
    guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
    let text = minimumLines > 0 ? (self.text.isEmpty ? Self.placeholder : self.text + " ") : self.text
    if let last = context.coordinator.measured, last.width == width, last.font == font, last.text.utf8.elementsEqual(text.utf8) {
      return CGSize(width: width, height: last.height)
    }
    let floor = (font.lineHeight + JournalType.lineSpacing) * CGFloat(minimumLines)
    let height = max(floor, Self.height(for: text, width: width, font: font))
    context.coordinator.measured = (text, width, font, height)
    return CGSize(width: width, height: height)
    }
  }

  func makeUIView(context: Context) -> JournalEditorView {
    YearProbe.time("made") {
    #if DEBUG && targetEnvironment(simulator)
    let view = ProcessInfo.processInfo.arguments.contains("-journal-layout-test") ? JournalLayoutTextView() : JournalTextView()
    #else
    let view = JournalTextView()
    #endif
    view.delegate = context.coordinator
    view.backgroundColor = .clear
    view.tintColor = JournalPalette.uiLamp
    view.isScrollEnabled = false
    view.textContainerInset = .zero
    view.textContainer.lineFragmentPadding = 0
    view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    // While writing, the keyboard's UIKit bar holds Done alone (05.3P): SwiftUI's keyboard toolbar never reaches a UIKit text view.
    if writingBar {
      let done = UIBarButtonItem(title: String(localized: "Done"), primaryAction: UIAction { [weak view] _ in view?.resignFirstResponder() })
      done.tintColor = JournalPalette.uiInk
      done.setTitleTextAttributes([.font: UIFontMetrics(forTextStyle: .body).scaledFont(for: .systemFont(ofSize: 17, weight: .semibold), maximumPointSize: 28)], for: .normal)
      done.accessibilityLabel = String(localized: "Done writing")
      done.accessibilityIdentifier = "done-writing"
      let bar = UIToolbar(frame: CGRect(x: 0, y: 0, width: 320, height: RoomSpace.minimumTarget))
      bar.items = [.flexibleSpace(), done]
      bar.sizeToFit()
      view.inputAccessoryView = bar
    }
    YearProbe.step("made")
    let editor = JournalEditorView(textView: view)
    editor.wordsTap.addTarget(context.coordinator, action: #selector(Coordinator.tappedWords))
    return editor
    }
  }

  func updateUIView(_ editor: JournalEditorView, context: Context) {
    YearProbe.time("updated") {
    let view = editor.textView, writing = editable && focused
    context.coordinator.parent = self
    // A text view closed to typing or to touches resigns first responder at once, and inside this update its keyboard's leaving
    // loops SwiftUI's graph, at times for good. So a page that is no longer written on closes after the deferred resign.
    if writing || !view.isFirstResponder { setInput(of: editor) }
    view.inkVisible = inkVisible
    view.accessibilityLabel = day.map(Self.spokenName)
      ?? (editable || talkHolds ? String(localized: "Today's page") : nil)
    view.accessibilityIdentifier = day.map { "journal-body-\($0)" } ?? (editable || talkHolds ? "journal-editor" : nil)
    view.savedText = unsettled.isEmpty ? nil : savedText
    context.coordinator.updateText(view, text: text, styling: styling, fades: settlesWithFade)
    context.coordinator.updateHighlight(view, range: highlightedRange)
    editor.litPassage = litPassage
    let appending = context.coordinator.appendRequest != appendRequest
    context.coordinator.appendRequest = appendRequest
    guard writing ? (!view.isFirstResponder || appending) : view.isFirstResponder else { return }
    // UIKit's responder change calls back into SwiftUI's focus graph, so it waits until this update has finished.
    let coordinator = context.coordinator
    DispatchQueue.main.async {
      if coordinator.parent.editable && coordinator.parent.focused {
        let took = view.becomeFirstResponder()
        YearProbe.write("responds", took, view.window != nil, view.window?.isKeyWindow == true, view.convert(view.bounds, to: nil).minY)
        view.selectedRange = NSRange(location: view.textStorage.length, length: 0)
      } else if view.isFirstResponder { view.resignFirstResponder() }
      let page = coordinator.parent
      page.setInput(of: editor)
      guard !page.editable else { return }
      // A page that takes no typing shows the room's words, not those an input method still holds marked, which kept the update's
      // away, nor a key that came after the update.
      view.unmarkText()
      coordinator.updateText(view, text: page.text, styling: page.styling, fades: page.settlesWithFade)
    }
    }
  }

  // The page takes typing while it may be written, and touches while it is written or only read. Any other touch on it is the
  // canvas's, before the keyboard's layout moves the text view.
  func setInput(of editor: JournalEditorView) {
    editor.textView.isEditable = editable
    editor.isUserInteractionEnabled = focused || !editable
  }

  var styling: Coordinator.Styling { Coordinator.Styling(font: font, unsettled: unsettled, underlined: underlinesUnsettled) }

  func makeCoordinator() -> Coordinator { Coordinator(self) }

  final class Coordinator: NSObject, UITextViewDelegate {
    // How the words are set: their font, and Talk's runs not yet settled with whether they are underlined.
    struct Styling: Equatable {
      let font: UIFont
      let unsettled: [NSRange]
      let underlined: Bool
    }

    var parent: JournalBodyText
    var styling: Styling?
    // The last measure, so a layout pass that changes neither the words, the width nor the font measures nothing.
    var measured: (text: String, width: CGFloat, font: UIFont, height: CGFloat)?
    var initialized = false
    // The text the view holds, as it was last set here or left by the change last told.
    var shown = ""
    var publishingText = false
    // Whether an input method still holds words marked, which the next key may change. Only a text change ends it, once the
    // text is published, so the page the room takes in then holds these words: UIKit tells a selection change first.
    var composing = false { didSet { if composing != oldValue { parent.didCompose(composing) } } }
    var appendRequest = 0
    var highlightedRange: NSRange?
    init(_ parent: JournalBodyText) { self.parent = parent }

    // A run that was unsettled and no longer is has settled: the change fades in unless motion is reduced. Once fades are
    // off, as while the scene is not active, a fade still under way ends at once, for the image it fades from may hold
    // words that are no longer on the page.
    func updateText(_ view: UITextView, text: String, styling: Styling, fades: Bool) {
      if !fades { view.layer.removeAnimation(forKey: kCATransition) }
      // Telling of a change can reenter with the snapshot from before this keystroke.
      guard !publishingText, view.markedTextRange == nil else { return }
      let textChanged = !(view.text ?? "").utf8.elementsEqual(text.utf8)
      guard textChanged || styling != self.styling else { return }
      let settling = fades && (self.styling?.unsettled ?? []).contains { run in !styling.unsettled.contains { $0.location == run.location } }
      self.styling = styling
      shown = text
      let selection = !initialized ? NSRange(location: text.utf16.count, length: 0)
        : textChanged ? Self.keptSelection(view.selectedRange, from: view.text ?? "", to: text) : view.selectedRange
      let set = {
        if textChanged { view.text = text }
        let attributes = JournalBodyText.attributes(font: styling.font)
        view.font = styling.font
        view.textStorage.setAttributes(attributes, range: NSRange(location: 0, length: view.textStorage.length))
        for run in styling.unsettled where NSMaxRange(run) <= view.textStorage.length {
          view.textStorage.addAttribute(.foregroundColor, value: JournalPalette.uiInkDim, range: run)
          guard styling.underlined else { continue }
          view.textStorage.addAttributes([.underlineStyle: NSUnderlineStyle.single.union(.patternDot).rawValue,
                                          .underlineColor: JournalPalette.uiInkDim], range: run)
        }
        view.typingAttributes = attributes
      }
      if settling {
        UIView.transition(with: view, duration: 0.2, options: [.transitionCrossDissolve, .allowUserInteraction], animations: set)
      } else {
        set()
      }
      highlightedRange = nil
      let selectionStart = min(selection.location, view.textStorage.length)
      view.selectedRange = NSRange(location: selectionStart, length: min(selection.length, view.textStorage.length - selectionStart))
      initialized = true
    }

    // A selection kept in its place through a text replaced under it (R-16): the change is what the two texts do not
    // share at their start and their end, counted in whole characters of the same code points, so both its edges stand on
    // character edges of both texts; each end of the selection before the change stays, from the change's first
    // character to its last goes to the change's end, and from the change's old end on moves by the change's length.
    static func keptSelection(_ selection: NSRange, from old: String, to new: String) -> NSRange {
      let before = Array(old), after = Array(new)
      let same = { (one: Character, other: Character) in one.unicodeScalars.elementsEqual(other.unicodeScalars) }
      var start = 0
      while start < before.count, start < after.count, same(before[start], after[start]) { start += 1 }
      var shared = 0
      while shared < before.count - start, shared < after.count - start,
            same(before[before.count - 1 - shared], after[after.count - 1 - shared]) { shared += 1 }
      let units = { (characters: ArraySlice<Character>) in characters.reduce(0) { $0 + $1.utf16.count } }
      let changeStart = units(before[..<start])
      let (oldEnd, newEnd) = (old.utf16.count - units(before[(before.count - shared)...]), new.utf16.count - units(after[(after.count - shared)...]))
      let kept = { (offset: Int) -> Int in offset < changeStart ? offset : offset > oldEnd ? offset + newEnd - oldEnd : newEnd }
      let location = kept(selection.location), end = kept(NSMaxRange(selection))
      return NSRange(location: location, length: max(0, end - location))
    }

    func updateHighlight(_ view: UITextView, range: NSRange?) {
      guard range != highlightedRange else { return }
      view.textStorage.removeAttribute(.backgroundColor, range: NSRange(location: 0, length: view.textStorage.length))
      if let range, range.location >= 0, NSMaxRange(range) <= view.textStorage.length {
        view.textStorage.addAttribute(.backgroundColor, value: JournalPalette.uiHighlight, range: range)
        YearProbe.lit(view, range)
        highlightedRange = range
        #if DEBUG && targetEnvironment(simulator)
        (view as? JournalLayoutTextView)?.echoTarget = range
        #endif
      } else { highlightedRange = nil }
    }

    func textViewDidChange(_ textView: UITextView) {
      publishingText = true
      defer { publishingText = false }
      // Native selection distinguishes end edits from insertions into repeated text.
      let selection = textView.selectedRange
      let text = textView.text ?? "", before = shown
      shown = text
      parent.didEditAtEnd(textView.isFirstResponder && selection.length == 0 && selection.location == textView.textStorage.length ? text : nil)
      parent.didType(text, before)
      composing = textView.markedTextRange != nil
    }
    func textViewDidChangeSelection(_ textView: UITextView) {
      if !parent.editable && textView.selectedRange.length > 0 { parent.selection?.hold(textView, day: parent.day) }
    }
    // A session begins with nothing marked, whatever a text view that left in the middle of a composition last told.
    func textViewDidBeginEditing(_ textView: UITextView) {
      parent.didCompose(false)
      if !parent.focused { textView.resignFirstResponder() }
    }
    func textViewDidEndEditing(_ textView: UITextView) {
      YearProbe.write("ended", parent.focused)
      composing = false
      if parent.focused { parent.focused = false }
    }
    @objc func tappedWords() { parent.didTapWords() }
  }
}

final class JournalEditorView: UIView, UIGestureRecognizerDelegate {
  let textView: JournalTextView
  let appendArea = UIView()
  let appendTap = UITapGestureRecognizer()
  // A tap on an earlier page's words. Before iOS 26 their double tap selects a word only while the journal's taps around the
  // page stay out of it, so there this tap goes before the journal's and tells the page in their place, and the words' own
  // gestures go on beside it.
  let wordsTap = UITapGestureRecognizer()
  // The passage a take added, lit once it has ended (J.4): one block of journal/lamp-soft behind its lines, the page's width
  // and a little more, which fades in and out.
  let passageBlock = UIView()
  var litPassage: NSRange? { didSet { setNeedsLayout() } }

  init(textView: JournalTextView) {
    self.textView = textView
    super.init(frame: .zero)
    passageBlock.backgroundColor = JournalPalette.uiLampSoft
    passageBlock.layer.cornerRadius = 8
    passageBlock.isUserInteractionEnabled = false
    passageBlock.alpha = 0
    addSubview(passageBlock)
    addSubview(textView)
    addSubview(appendArea)
    appendArea.accessibilityElementsHidden = true
    appendTap.addTarget(self, action: #selector(appendAtEnd))
    appendTap.delegate = self
    appendArea.addGestureRecognizer(appendTap)

    guard #unavailable(iOS 26.0) else { return }
    wordsTap.cancelsTouchesInView = false
    wordsTap.delaysTouchesEnded = false
    wordsTap.delegate = self
    textView.addGestureRecognizer(wordsTap)
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  override func layoutSubviews() {
    super.layoutSubviews()
    textView.frame = bounds
    appendArea.frame = bounds
    guard let lines = litLines else {
      if passageBlock.alpha > 0 { UIView.animate(withDuration: 0.2) { self.passageBlock.alpha = 0 } }
      return
    }
    passageBlock.layer.removeAllAnimations()
    passageBlock.alpha = 1
    passageBlock.frame = CGRect(x: -6, y: lines.minY - 2, width: bounds.width + 12, height: lines.height + 4)
  }

  var litLines: CGRect? {
    guard let passage = litPassage, passage.length > 0, NSMaxRange(passage) <= textView.textStorage.length,
          let start = textView.position(from: textView.beginningOfDocument, offset: passage.location),
          let end = textView.position(from: start, offset: passage.length), let range = textView.textRange(from: start, to: end) else { return nil }
    let lines = textView.selectionRects(for: range).map(\.rect).filter { !$0.isEmpty }.reduce(CGRect.null) { $0.union($1) }
    return lines.isNull ? nil : lines
  }

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    guard isUserInteractionEnabled, !isHidden, alpha > 0.01, self.point(inside: point, with: event) else { return nil }
    let textPoint = convert(point, to: textView)
    if textView.isEditable && textPoint.y >= textView.lastLineRect.maxY {
      return appendArea.hitTest(convert(point, to: appendArea), with: event)
    }
    return textView.hitTest(textPoint, with: event)
  }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                         shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer) -> Bool {
    gestureRecognizer === wordsTap ? isJournals(otherGestureRecognizer)
      : gestureRecognizer === appendTap && otherGestureRecognizer is UITapGestureRecognizer
  }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                         shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool {
    gestureRecognizer === wordsTap && otherGestureRecognizer.view?.isDescendant(of: textView) == true
  }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    gestureRecognizer !== wordsTap || !textView.isEditable
  }

  // Whether a recognizer is the journal's, on a view around the page: not the words' own, the scroll's or the window's.
  func isJournals(_ recognizer: UIGestureRecognizer) -> Bool {
    guard let place = recognizer.view, isDescendant(of: place) else { return false }
    return !(place is UIScrollView || place is UIWindow)
  }

  @objc func appendAtEnd() {
    guard isUserInteractionEnabled, textView.isEditable else { return }
    textView.becomeFirstResponder()
    textView.selectedTextRange = textView.textRange(from: textView.endOfDocument, to: textView.endOfDocument)
  }
}

class JournalTextView: UITextView {
  var inkVisible = false
  // The page as saved, while Talk shows words not yet settled: what VoiceOver reads of the page then.
  var savedText: String?

  override var accessibilityValue: String? {
    get { savedText ?? super.accessibilityValue }
    set { super.accessibilityValue = newValue }
  }
  var lastLineRect: CGRect {
    let lastCharacter = position(from: endOfDocument, offset: -1) ?? endOfDocument
    guard let lastLine = tokenizer.rangeEnclosingPosition(lastCharacter, with: .line,
      inDirection: UITextDirection(rawValue: UITextStorageDirection.backward.rawValue)) else { return caretRect(for: endOfDocument) }
    return firstRect(for: lastLine)
  }
}

#if DEBUG && targetEnvironment(simulator)
final class JournalLayoutTextView: JournalTextView {
  var echoTarget: NSRange?
  override var accessibilityValue: String? {
    get {
      guard let window, let selection = selectedTextRange else { return nil }
      var metrics: [String: Any] = [
        "text": text ?? "",
        "selection": [selectedRange.location, selectedRange.length],
        "textLength": textStorage.length,
        "focused": isFirstResponder,
        "inkVisible": inkVisible,
        "editable": isEditable,
      ]
      metrics["canvasFoot"] = canvas?.adjustedContentInset.bottom
      metrics["caret"] = measured(caretRect(for: selection.end), in: window)
      metrics["lastLine"] = measured(lastLineRect, in: window)
      if let target = echoTarget, NSMaxRange(target) <= textStorage.length,
         let start = position(from: beginningOfDocument, offset: target.location),
         let end = position(from: start, offset: target.length), let range = textRange(from: start, to: end) {
        metrics["echoRange"] = [target.location, target.length]
        metrics["echoRect"] = measured(firstRect(for: range), in: window)
        metrics["echoHighlighted"] = textStorage.attribute(.backgroundColor, at: target.location, effectiveRange: nil) != nil
      }
      guard let data = try? JSONSerialization.data(withJSONObject: metrics) else { return nil }
      return String(data: data, encoding: .utf8)
    }
    set { super.accessibilityValue = newValue }
  }

  var canvas: UIScrollView? { sequence(first: superview) { $0?.superview }.compactMap { $0 as? UIScrollView }.first }

  // Off the screen a page's line may have no place, only an infinite rectangle, which JSON cannot hold.
  func measured(_ rect: CGRect, in window: UIWindow) -> [CGFloat]? {
    let placed = convert(rect, to: window)
    let measures = [placed.minX, placed.minY, placed.width, placed.height]
    return measures.allSatisfy(\.isFinite) ? measures : nil
  }
}
#endif

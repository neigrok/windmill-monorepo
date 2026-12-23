import SwiftUI
import RoadmapDomain

// Editing a step's words where they stand (S.9, S.10, S.12, S.13): the fields, the bar over the keyboard that confirms or
// drops what is typed, and the question before words go. Every one of them writes into the step's one draft (`StepEditor`).

// The fields of a step's words, one of which has the keyboard.
enum StepField: Hashable {
  case name, description, note, line

  // The keyboard goes at once, before an act reads the words: it may correct the last one as it goes, which the draft must
  // hold by then, or the correction would come back over what the act saved or let go.
  @MainActor static func resign() {
    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
  }
}

// A field over a text that its owner holds to a limit. The owner has each key as it is typed, but for the Return and the
// pasted lines of a text of one line, which `takeLines` reads; the field then shows what the owner holds. The words the
// system hands back unchanged, as it does when the field takes the keyboard, are no news to the owner. Given `returned`, the
// text is one line however it wraps, and Return goes on. The caret is the system's: a field told its selection opens with
// the caret before the words.
struct HeldField: View {
  let prompt: LocalizedStringResource
  @Binding var text: String
  var returned: (() -> Void)?
  @State private var typed: String

  init(prompt: LocalizedStringResource, text: Binding<String>, returned: (() -> Void)? = nil) {
    self.prompt = prompt
    _text = text
    self.returned = returned
    _typed = State(initialValue: text.wrappedValue)
  }

  var body: some View {
    TextField(text: Binding(get: { typed }, set: { now in
      typed = now
      if now != text, returned == nil || !now.contains(where: \.isNewline) { text = now }
    }), prompt: Text(prompt).foregroundStyle(RoadmapPalette.inkDim), axis: .vertical) { Text(prompt) }
      .submitLabel(returned == nil ? .return : .next).tint(RoadmapPalette.accent)
      // An empty field that wraps gives its top edge for its first line, which would drop its prompt a line under the symbol
      // or the label beside it. Those stand beside body text alone.
      .alignmentGuide(.firstTextBaseline) { [isEmpty = typed.isEmpty] in isEmpty ? UIFont.preferredFont(forTextStyle: .body).ascender : $0[.firstTextBaseline] }
      // A key and the Return after it may come in one frame, so what the field takes back is read as the owner holds it now:
      // the text either change was told of may be the one before the Return.
      .onChange(of: typed) { _, now in
        if let returned, now.contains(where: \.isNewline) { Self.takeLines(now, in: $text, returned: returned) }
        if typed != text { typed = text }
      }
      .onChange(of: text) { if typed != text { typed = text } }
  }

  // On one line a new line is Return, which leaves the words as they stand, though the keyboard may have corrected the last
  // one in the same stroke, and two that come in one frame go on twice; any other text with new lines in it was pasted, and
  // its lines are joined.
  static func takeLines(_ typed: String, in text: Binding<String>, returned: () -> Void) {
    let lines = typed.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
    let isReturned = lines.dropFirst().allSatisfy(\.isEmpty) || lines.joined() == text.wrappedValue
    guard isReturned else {
      text.wrappedValue = lines.filter { !$0.isEmpty }.joined(separator: " ")
      return
    }
    text.wrappedValue = lines.joined()
    for _ in lines.dropFirst() { returned() }
  }
}

// The line at a list's end, or a standing one while it is renamed (S.9): at rest a dashed square and the words that say
// what a tap starts, and under the keyboard the line's own symbol before what is typed. Return adds the line and starts the
// next; on a line with nothing on it, it lowers the keyboard.
struct LineField: View {
  let editor: StepEditor
  let kind: StepDraft.Line.Kind
  let focused: FocusState<StepField?>.Binding
  @Binding var starts: StepField?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let isWriting = focused.wrappedValue == .line || editor.writesLine
    let prompt: LocalizedStringResource = kind == .shared ? "New Link" : "New Subtask"
    HStack(alignment: .firstTextBaseline, spacing: 12) {
      Image(systemName: Self.symbol(editor.draft.line?.kind ?? kind, isWriting: isWriting)).imageScale(.large).foregroundStyle(RoadmapPalette.inkDim)
        .contentTransition(RoomMotion.symbol(reduceMotion: reduceMotion)).modifier(SymbolColumn()).accessibilityHidden(true)
      HeldField(prompt: prompt, text: words, returned: add)
        .foregroundStyle(RoadmapPalette.ink).focused(focused, equals: .line)
        .keyboardType(kind == .shared ? .URL : .default).textInputAutocapitalization(kind == .shared ? .never : .sentences)
        .autocorrectionDisabled(kind == .shared)
        .accessibilityLabel(Text(prompt)).accessibilityIdentifier(kind == .shared ? "roadmap-new-link" : "roadmap-new-subtask")
    }.frame(minHeight: RoomSpace.minimumTarget)
      .task { if starts == .line { focused.wrappedValue = .line } }
      .onChange(of: focused.wrappedValue) { _, now in if now == .line { editor.startLine(kind) } }
  }

  // The first key may come before the field's focus is told, so the words begin a line of this list's kind too.
  var words: Binding<String> {
    Binding(get: { editor.line }, set: { now in
      editor.startLine(kind)
      editor.line = now
    })
  }

  func add() {
    guard editor.writesLine else {
      focused.wrappedValue = nil
      return
    }
    editor.take(.line)
    focused.wrappedValue = editor.draft.line == nil ? nil : .line
  }

  static func symbol(_ kind: StepDraft.Line.Kind, isWriting: Bool) -> String {
    switch kind {
    case .subtask: isWriting ? "square" : "square.dashed"
    case .link, .shared: isWriting ? "link" : "square.dashed"
    }
  }
}

// The note's field. On iOS 26 a selection's Format menu sets words bold or italic, which the field shows and the note keeps
// as the web writes them; before it the field edits the note's text as it is written.
struct NoteField: View {
  @Binding var text: String

  var body: some View {
    if #available(iOS 26.0, *) {
      FormattedNote(text: $text).scrollDisabled(true).fixedSize(horizontal: false, vertical: true).scrollContentBackground(.hidden)
        // The system's editor sets its words in from its own edges; the note reads on the card's.
        .padding(EdgeInsets(top: -8, leading: -5, bottom: -8, trailing: -5))
    } else {
      HeldField(prompt: "Note", text: $text)
    }
  }
}

// The bar over the keyboard while words are typed, and until they are confirmed or let go: the cross, what the words may be
// instead, and the check, all in the thumb's reach. Words that could not be saved say so over it. The text fades out over
// the bar's top edge, so nothing of it stands under a button.
struct EditBar<Between: View>: View {
  let editor: StepEditor
  let saves: Bool
  let cancel: () -> Void
  let save: () -> Void
  @ViewBuilder let between: Between

  var body: some View {
    VStack(spacing: RoomSpace.related) {
      UnsavedLine(editor: editor)
      HStack {
        Button("Cancel", systemImage: "xmark", action: cancel).foregroundStyle(RoadmapPalette.ink).buttonStyle(RoomSeatStyle())
          .accessibilityIdentifier("roadmap-edit-cancel")
        Spacer()
        between
        Spacer()
        Button("Save", systemImage: "checkmark", action: save).foregroundStyle(RoadmapPalette.onAccent)
          .buttonStyle(RoomSeatStyle(fill: RoadmapPalette.accent)).disabled(!saves).accessibilityIdentifier("roadmap-edit-save")
      }.labelStyle(.iconOnly).fontWeight(.semibold).heldAtBarSize().padding(.horizontal, RoomSpace.inset)
    }.padding(.top, RoomSpace.inset).padding(.bottom, 6).contentShape(Rectangle()).background {
      RoadmapPalette.canvas.mask {
        VStack(spacing: 0) {
          LinearGradient(colors: [.clear, RoadmapPalette.canvas], startPoint: .top, endPoint: .bottom).frame(height: RoomSpace.inset)
          Rectangle()
        }
      }.ignoresSafeArea(edges: .bottom)
    }
  }
}

extension EditBar where Between == EmptyView {
  init(editor: StepEditor, saves: Bool, cancel: @escaping () -> Void, save: @escaping () -> Void) {
    self.init(editor: editor, saves: saves, cancel: cancel, save: save) {}
  }
}

// Why the last act wrote nothing, at the foot of the screen it was made on, until one does.
struct UnsavedLine: View {
  let editor: StepEditor

  var body: some View {
    if let unsaved = editor.unsaved { RoomTransient(message: unsaved.words, room: .roadmap, type: .subheadline).accessibilityIdentifier("roadmap-edit-unsaved") }
  }
}

extension StepEditor.Unsaved {
  var words: String {
    switch self {
    case .full: RoadmapModel.Limit.full.words
    case .words: String(localized: "Couldn’t save. Your words are still here.", comment: "Over the keyboard, where a step's words could not be saved")
    case .choice: String(localized: "Your choice couldn’t be saved. Try again.")
    }
  }
}

// The two symbols that make a new line a note, where the step has none, or a link (S.9).
struct LineKinds: View {
  let editor: StepEditor
  let writesNote: () -> Void

  var body: some View {
    HStack(spacing: 0) {
      if editor.takesNote {
        Button("Make This a Note", systemImage: "note.text") {
          editor.makeNote()
          writesNote()
        }.frame(width: RoomSpace.minimumTarget + RoomSpace.small, height: RoomSpace.minimumTarget).accessibilityIdentifier("roadmap-line-note")
      }
      let isLink = editor.draft.line?.kind == .link
      Button("Make This a Link", systemImage: "link") { editor.turnLine() }
        .foregroundStyle(isLink ? RoadmapPalette.accent : RoadmapPalette.ink)
        .frame(width: RoomSpace.minimumTarget + RoomSpace.small, height: RoomSpace.minimumTarget)
        .accessibilityAddTraits(isLink ? .isSelected : []).accessibilityIdentifier("roadmap-line-link")
    }.foregroundStyle(RoadmapPalette.ink).buttonStyle(.plain).padding(.horizontal, RoomSpace.small).roomGlass(in: Capsule(), interactive: true)
  }
}

// The question before words go that stand nowhere else, over the control that asked: the cross, New Step's close, or Back,
// which goes on once they are let go.
struct DiscardQuestion: ViewModifier {
  let editor: StepEditor
  var goesBack = false
  var isShown = true
  var left: () -> Void = {}

  func body(content: Content) -> some View {
    let asks = isShown && editor.question == .discard(goesBack: goesBack)
    content.confirmationDialog(editor.isNew ? Text("Discard Step?") : Text("Discard Changes?"),
                               isPresented: Binding(get: { asks }, set: { if !$0, asks { editor.question = nil } }), titleVisibility: .visible) {
      Button(role: .destructive) {
        editor.discard()
        left()
      } label: {
        editor.isNew ? Text("Discard Step") : Text("Discard Changes")
      }.accessibilityIdentifier("roadmap-discard")
    }
  }
}

// How a long text stands on the page: whether it takes more lines than it is held to, and whether the person opened it.
struct TextFold: Equatable {
  var isLong = false
  var isOpen = false

  var isFolded: Bool { isLong && !isOpen }

  // Measures the text at the width its place has, in the font it is drawn in.
  struct Measure: ViewModifier {
    let text: AttributedString
    let lines: Int
    @Binding var fold: TextFold
    @State private var held = 0.0
    @State private var whole = 0.0

    func body(content: Content) -> some View {
      content.background {
        ZStack {
          Text(text).lineLimit(lines).fixedSize(horizontal: false, vertical: true).onGeometryChange(for: Double.self) { $0.size.height } action: { held = $0 }
          Text(text).fixedSize(horizontal: false, vertical: true).onGeometryChange(for: Double.self) { $0.size.height } action: { whole = $0 }
        }.hidden().accessibilityHidden(true)
      }.onChange(of: whole > held + 1) { _, isLong in fold.isLong = isLong }
    }
  }
}

// A text as it reads, held to its first lines with *More* under them where it has others. A tap edits it, where it may be.
struct FoldedText: View {
  let text: AttributedString
  let lines: Int
  @Binding var fold: TextFold
  let edit: (() -> Void)?

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text(text).lineLimit(fold.isFolded ? lines : nil).frame(maxWidth: .infinity, alignment: .leading)
        .modifier(TextFold.Measure(text: text, lines: lines, fold: $fold))
        .contentShape(Rectangle()).onTapGesture { edit?() }
        .accessibilityAddTraits(edit == nil ? [] : .isButton)
      if fold.isFolded {
        Button("More") { withAnimation { fold.isOpen = true } }.buttonStyle(.plain).foregroundStyle(RoadmapPalette.accent)
          .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier("roadmap-step-whole")
      }
    }
  }
}

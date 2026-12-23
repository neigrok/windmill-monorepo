import SwiftUI
import DomainKit
import RoadmapDomain

// The person's own card on a step's page (S.1, S.2, S.8 to S.10, S.16): the note, their links, their subtasks, and New
// Subtask last, where a tap starts one. A row's swipe deletes it, and a long press renames it where it stands or deletes it;
// a line goes at once, and the note, which holds words that stand nowhere else, asks first. While other people can see the
// roadmap the card says it is the person's alone.
struct StepCard: View {
  static let noteLines = 4

  let roadmap: RoadmapModel
  let editor: StepEditor
  let workspace: StepWorkspace
  let isShown: Bool
  let focused: FocusState<StepField?>.Binding
  @Binding var starts: StepField?
  @State private var fold = TextFold()

  var body: some View {
    Section {
      note
      ForEach(workspace.links) { link in
        if editor.renames(link.id.description) {
          LineField(editor: editor, kind: .link, focused: focused, starts: $starts)
        } else {
          StepLinkRow(title: link.title, opens: link.address.url)
            .modifier(LineActs(rename: { rename(link.id.description, .link, called: link.link.title) }) { roadmap.remove(link) })
            .accessibilityIdentifier("roadmap-step-link")
        }
      }
      ForEach(workspace.subtasks, id: \.id) { subtask in
        if editor.renames(subtask.id.description) {
          LineField(editor: editor, kind: .subtask, focused: focused, starts: $starts)
        } else {
          Toggle(isOn: Binding(get: { subtask.done }, set: { _ in roadmap.toggle(subtask) })) {
            Text(subtask.label).foregroundStyle(subtask.done ? RoadmapPalette.inkDim : RoadmapPalette.ink)
          }.toggleStyle(SubtaskCheck())
            .modifier(LineActs(rename: { rename(subtask.id.description, .subtask, called: subtask.label) }) { roadmap.remove(subtask) })
            .accessibilityIdentifier("roadmap-subtask")
        }
      }
      // A step deleted elsewhere shows none of its lines, so one being renamed stands where a new one does.
      if editor.draft.line?.kind != .shared, editor.draft.line?.renames == nil || editor.isGone {
        LineField(editor: editor, kind: .subtask, focused: focused, starts: $starts)
      }
    } footer: {
      if roadmap.isPublic {
        Label("Only you", systemImage: "lock.fill").font(.footnote).foregroundStyle(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-step-private")
      }
    }.listRowBackground(RoadmapPalette.card).listRowSeparator(.hidden)
      .listRowInsets(EdgeInsets(top: 0, leading: RoomSpace.inset, bottom: 0, trailing: RoomSpace.inset))
      .roomMotion(workspace.subtasks.map(\.id)).roomMotion(workspace.links.map(\.id))
  }

  // A line is renamed only while no other is being written, whose words the page would have no row for.
  func rename(_ item: String, _ kind: StepDraft.Line.Kind, called name: String) {
    guard !editor.writesLine else { return }
    starts = .line
    editor.rename(item, kind, called: name)
  }

  // The note as it reads, which a tap opens in place as the text it is written as.
  @ViewBuilder var note: some View {
    let isEdited = focused.wrappedValue == .note || starts == .note
    if isEdited || !editor.takesNote {
      Group {
        if isEdited {
          NoteField(text: Bindable(editor).note).focused(focused, equals: .note)
            .task { if starts == .note { focused.wrappedValue = .note } }
            .accessibilityLabel("Note").accessibilityIdentifier("roadmap-note-field")
        } else {
          FoldedText(text: NoteText.read(editor.note), lines: Self.noteLines, fold: $fold) { starts = .note }
            .modifier(LineActs { editor.question = .deleteNote(saves: false) })
            .modifier(DeleteNoteQuestion(editor: editor, saves: false, isShown: isShown)).accessibilityIdentifier("roadmap-note")
        }
      }.foregroundStyle(RoadmapPalette.ink).padding(.top, RoomSpace.inset).padding(.bottom, RoomSpace.related)
    }
  }
}

// What a card's row does beside its own tap: a swipe's Delete, and a long press's Rename and Delete.
struct LineActs: ViewModifier {
  var rename: (() -> Void)?
  let delete: () -> Void

  func body(content: Content) -> some View {
    content
      .swipeActions(edge: .trailing, allowsFullSwipe: false) {
        Button("Delete", systemImage: "trash", role: .destructive, action: delete).tint(nil)
      }
      .contextMenu {
        if let rename { Button("Rename", systemImage: "pencil", action: rename).tint(RoadmapPalette.ink) }
        DestructiveItem(word: "Delete", action: delete)
      }
  }
}

// S.16: the note's delete, asked over what asked it: the note, whose own Delete it is, or the check, which saves the rest with
// it and stands on screen wherever the note has scrolled. Sent away, the note stays as it was.
struct DeleteNoteQuestion: ViewModifier {
  let editor: StepEditor
  let saves: Bool
  let isShown: Bool

  func body(content: Content) -> some View {
    let asks = isShown && editor.question == .deleteNote(saves: saves)
    content.confirmationDialog("Delete this note?", isPresented: Binding(get: { asks }, set: { if !$0, asks { editor.keepNote() } }), titleVisibility: .visible) {
      Button("Delete Note", role: .destructive) { editor.deleteNote() }
    }
  }
}

// A subtask's check: a rounded square a tap fills, in the room's accent. VoiceOver hears the switch it is.
struct SubtaskCheck: ToggleStyle {
  func makeBody(configuration: Configuration) -> some View {
    Button { configuration.isOn.toggle() } label: {
      HStack(alignment: .firstTextBaseline, spacing: 12) {
        Image(systemName: configuration.isOn ? "checkmark.square.fill" : "square").imageScale(.large)
          .foregroundStyle(configuration.isOn ? RoadmapPalette.accent : RoadmapPalette.inkDim).modifier(SymbolColumn())
        configuration.label.frame(maxWidth: .infinity, alignment: .leading)
      }.frame(minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())
    }.buttonStyle(.plain)
      .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
  }
}

// A link's row, the person's own or one the step shares: its title, which opens its address.
struct StepLinkRow: View {
  let title: String
  let opens: URL

  var body: some View {
    Link(destination: opens) {
      HStack(alignment: .firstTextBaseline, spacing: 12) {
        Image(systemName: "link").modifier(SymbolColumn()).accessibilityHidden(true)
        Text(title).frame(maxWidth: .infinity, alignment: .leading)
      }.frame(minHeight: RoomSpace.minimumTarget).contentShape(Rectangle())
    }.foregroundStyle(RoadmapPalette.accent)
  }
}

// The name of what stands under it: a step page's Requires and Opens, and the attach list's sections.
struct StepSectionHeader: View {
  let title: LocalizedStringResource

  var body: some View {
    Text(title).font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim).textCase(nil).accessibilityAddTraits(.isHeader)
  }
}

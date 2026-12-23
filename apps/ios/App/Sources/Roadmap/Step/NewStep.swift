import SwiftUI
import RoadmapDomain

// New Step (Roadmap · iOS S.13, S.14): a name, a description and one line that says where the step will land. The line
// unfolds the rows that place it (`StepPlaces`) and answers each choice at once. Create waits for a name. The close button
// lets a name go without a word, and asks once a description is typed, which a pull down then does not send away. What is
// typed stays on this device until one of them is tapped, so a sheet a call or a closed app took away comes back with it.
struct NewStep: View {
  let roadmap: RoadmapModel
  let editor: StepEditor
  @State private var height = StepSheetHeight(rows: 132, foot: 68)
  @State private var unfolded = false
  @FocusState private var focused: StepField?

  var body: some View {
    NavigationStack {
      List {
        Group {
          HeldField(prompt: "Name this step", text: Bindable(editor).name) { focused = .description }
            .font(.title.bold()).focused($focused, equals: .name).accessibilityIdentifier("roadmap-new-step-name")
          HeldField(prompt: "Description", text: Bindable(editor).description)
            .focused($focused, equals: .description).accessibilityIdentifier("roadmap-new-step-description")
          DisclosureGroup(isExpanded: $unfolded.animation(.spring)) {} label: {
            StepLine(column: editor.lands?.column ?? .upNext, color: editor.fields.color, words: Self.landing(editor))
          }.tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-new-step-line")
          if unfolded { StepPlaces(roadmap: roadmap, editor: editor) }
        }.foregroundStyle(RoadmapPalette.ink).modifier(PlainRow())
      }.modifier(StepSheetList(height: $height))
        .roomMotion(editor.lands?.column)
        .navigationTitle("New Step").navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            SheetClose(word: "Cancel") {
              focused = nil
              editor.cancel()
            }.modifier(DiscardQuestion(editor: editor)).accessibilityIdentifier("roadmap-new-step-close")
          }
        }.roomBar(.roadmap)
        .reachBand {
          VStack(spacing: RoomSpace.related) {
            if let unsaved = editor.unsaved {
              RoomTransient(message: unsaved.words, room: .roadmap, type: .subheadline).accessibilityIdentifier("roadmap-edit-unsaved")
            }
            Button("Create") { editor.confirm() }.buttonStyle(FootCapsule(fill: RoadmapPalette.accent)).foregroundStyle(RoadmapPalette.onAccent)
              .fontWeight(.semibold).disabled(!editor.draft.isReady).padding(.horizontal, RoomSpace.panel).accessibilityIdentifier("roadmap-new-step-create")
          }.padding(.vertical, 6).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height.foot = $0 }
        }
        .navigationDestination(for: StepPlace.self) { place in StepPlaceList(roadmap: roadmap, editor: editor, place: place) }
        .onChange(of: unfolded) { _, unfolded in if unfolded { focused = nil } }
        .onAppear { if editor.name.isEmpty { focused = .name } }
    }.modifier(StepSheet(roadmap: roadmap, height: height, isTyping: focused != nil))
      .interactiveDismissDisabled(editor.draft.asksBeforeGoing)
  }

  // Where the step will land: Up next with nothing it requires left to do, else Locked, and what it waits for.
  static func landing(_ editor: StepEditor) -> String {
    let waits = (editor.lands?.unmet ?? []).compactMap { editor.open.step($0)?.name }
    switch waits.count {
    case 0: return String(localized: "Lands in Up next")
    case 1: return String(localized: "Lands in Locked · Needs \(waits[0])", comment: "New Step's line: the one step the new step waits for")
    default: return String(localized: "Lands in Locked · Needs \(waits.count) steps", locale: .app, comment: "New Step's line: how many steps the new step waits for")
    }
  }
}

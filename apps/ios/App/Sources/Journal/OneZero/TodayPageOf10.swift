import SwiftUI
import DomainKit
import JournalDomain
import WindmillPlatform

// Today's page as the room draws it (`JournalModel.drawnToday`), its unsettled words dim while a take runs (03T.12, 03T.13).
// While the scene is not active nothing fades and a fade under way ends, so the words it hides are gone before the system's
// snapshot. It alone reads what is written on it, so a letter draws this page and nothing else of the room, and it stands beside
// the earlier pages' stack, never in it, so its keyboard, caret and take stay with it wherever the canvas is scrolled.
struct TodayPageOf10: View {
  // The page as laid out with these words.
  nonisolated struct WrittenPage: Equatable { let body: String; let height: CGFloat }

  let model: JournalModel
  let echoesVisible: Bool
  // Whether the first run's note stands, which points at the page's caret.
  let noteStands: Bool
  let still: Bool
  let selection: PageSelectionOf10
  let appendRequest: Int
  let scroll: ScrollViewProxy
  @Binding var focused: Bool
  @Binding var inkCaret: CGRect?
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding
  // The page's words after a change made at its end, until the canvas has followed them.
  @State private var writtenAtEnd: String?
  @Environment(\.accessibilityDifferentiateWithoutColor) private var systemDifferentiates
  @ScaledMetric(relativeTo: .body) private var bodySize = JournalType.bodySize
  private var differentiatesWithoutColor: Bool { systemDifferentiates || model.runtime?.settings.board?.contains("-DWC") == true }

  var body: some View {
    let page = model.drawnToday
    VStack(alignment: .leading, spacing: 0) {
      JournalDateRowOf10(model: model, day: model.editorDay, echoesVisible: echoesVisible, echoDetent: $echoDetent) {
        JournalDateStampOf10(day: model.editorDay).accessibilityIdentifier("journal-date").frame(maxWidth: .infinity, alignment: .leading)
      }.padding(.bottom, 12)
      ZStack(alignment: .topLeading) {
        JournalBodyTextOf10(text: page.text, focused: $focused, fontSize: bodySize,
                        editable: model.editorEditable, appendRequest: appendRequest,
                        inkVisible: noteStands,
                        didType: { model.type($0, over: $1) }, didEditAtEnd: { writtenAtEnd = $0 }, didCompose: { model.composing = $0 },
                        minimumLines: model.talkHolds ? 0 : 3, writingBar: true, unsettled: page.unsettled, savedText: page.saved,
                        underlinesUnsettled: differentiatesWithoutColor, settlesWithFade: !still && model.sceneActive, litPassage: page.lit,
                        talkHolds: model.talkHolds, selection: selection)
          .accessibilityFocused(echoFocus, equals: model.editorDay.text)
          .allowsHitTesting(focused || model.editorReadOnly || model.talkHolds)
        if page.text.isEmpty && !focused && !model.talkHolds {
          HStack(alignment: .top, spacing: 3) {
            Rectangle().fill(JournalPalette.lamp).frame(width: 1.5, height: bodySize * 1.4)
            if model.showPlaceholder {
              Text(JournalBodyTextOf10.placeholder).font(JournalType.body).lineSpacing(JournalType.lineSpacing).foregroundStyle(JournalPalette.inkFaint)
            }
          }.accessibilityHidden(true).allowsHitTesting(false)
        }
      }.onGeometryChange(for: CGRect?.self) { [noteStands] in noteStands ? $0.frame(in: .global) : nil } action: { inkCaret = $0 }
      if !focused && model.keepDue {
        HStack {
          Image(systemName: "iphone").font(.system(size: 14)); Text("Only on this phone").font(ShellType.meta); Spacer()
          Button("Keep it") { model.keep() }.font(ShellType.secondaryAction).buttonStyle(RoomSecondaryStyle()).tint(JournalPalette.lamp)
        }.foregroundStyle(JournalPalette.inkDim).padding(.top, 18)
      }
      // A refusal speaks under the words it concerns, in ink; a failed save offers Try again (Journal · iOS 01.5P).
      if let error = model.error {
        VStack(alignment: .leading, spacing: 0) {
          Label { Text(error).fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "exclamationmark.icloud") }
            .font(.footnote).foregroundStyle(JournalPalette.ink)
          if model.dirty {
            Button("Try again") { model.choose("retry", screen: "journal"); model.save() }.buttonStyle(.borderless).foregroundStyle(JournalPalette.lamp).font(ShellType.secondaryAction)
              .frame(minHeight: RoomSpace.minimumTarget).accessibilityIdentifier("journal-try-again")
          }
        }.padding(.top, 12)
      }
    }.frame(maxWidth: .infinity, alignment: .leading).foregroundStyle(JournalPalette.ink)
      // Words written at the page's end stay in sight: once the page is laid out with them, the canvas stands at its foot.
      .onGeometryChange(for: WrittenPage.self) { [body = page.text] in WrittenPage(body: body, height: $0.size.height) } action: { written in
        guard focused, writtenAtEnd == written.body else { return }
        scroll.scrollTo(JournalScreenOf10.today, anchor: .bottom)
        writtenAtEnd = nil
      }
  }
}

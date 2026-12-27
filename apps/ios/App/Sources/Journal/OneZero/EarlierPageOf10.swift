import SwiftUI
import DomainKit
import JournalDomain
import WindmillPlatform

// The pages above today's, oldest first. A lazy stack mounts only those near the screen, so a journal of years opens as fast as a
// new one: the stack belongs to this view, for one around it would take the whole view for a single page.
struct EarlierPagesOf10: View {
  // On iOS 18.6 and 26.5 a lazy stack throws the reader off the page as an older one comes in, and an echo's way through it misses
  // its passage. On 27.0 and 27.3 it holds, so below 27 every page is mounted.
  static var mountsOnlyNearby: Bool {
    if #available(iOS 27, *) { return true }
    return false
  }

  let model: JournalModel
  let echoesVisible: Bool
  // Where an echo led, while its light stands.
  let destination: JournalEchoDestination?
  let still: Bool
  let selection: PageSelectionOf10
  @Binding var laidOut: JournalEchoDestination?
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding

  var body: some View {
    if !model.earlierPages.isEmpty {
      if Self.mountsOnlyNearby {
        LazyVStack(alignment: .leading, spacing: JournalScreenOf10.pageSpacing) { pages }.scrollTargetLayout()
      } else {
        VStack(alignment: .leading, spacing: JournalScreenOf10.pageSpacing) { pages }
      }
    }
  }

  var pages: some View {
    ForEach(model.earlierPages, id: \.day) { page in
      EarlierPageOf10(model: model, page: page, today: model.editorDay, echoesVisible: echoesVisible,
                  destination: destination?.day == page.day.text ? destination : nil, still: still, selection: selection,
                  laidOut: $laidOut, echoDetent: $echoDetent, echoFocus: echoFocus)
        .id(JournalScreenOf10.place(of: page.day.text))
    }
  }
}

// An earlier page as the canvas draws it, read-only: its date, which holds the page's menu, its echo count, and its words.
// It holds values and takes no closure, so a word typed on today's page draws no earlier page again. A tap on it writes
// nothing and lets go of words selected on another page.
struct EarlierPageOf10: View {
  let model: JournalModel
  let page: JournalRoom.Day
  let today: LocalDay
  let echoesVisible: Bool
  // Where an echo led, while it led to this page.
  let destination: JournalEchoDestination?
  let still: Bool
  let selection: PageSelectionOf10
  // The destination the page has laid out, its passage where the echo leads to one, so the canvas can go there.
  @Binding var laidOut: JournalEchoDestination?
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding
  @ScaledMetric(relativeTo: .body) private var bodySize = JournalType.bodySize
  static let passagePlace = "journal-echo-passage"

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      JournalDateRowOf10(model: model, day: page.day, echoesVisible: echoesVisible, echoDetent: $echoDetent) {
        JournalDateStampOf10(day: page.day).frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading)
          .contentShape(Rectangle())
          .modifier(JournalPageMenuOf10(model: model, page: page, today: today, still: still))
          .accessibilityIdentifier("journal-date-\(page.day.text)")
          .padding(.vertical, -11)
      }
      words
    }.padding(.horizontal, 24)
      .contentShape(Rectangle())
      .onTapGesture(perform: letGoOfOtherWords)
      .accessibilityElement(children: .contain).accessibilityIdentifier("journal-day-\(page.day.text)")
  }

  func letGoOfOtherWords() { selection.clear(besides: page.day.text) }

  var words: some View {
    let text = page.document.body
    let passage = destination.flatMap { destination in
      destination.text.flatMap { JournalEchoMatch(day: destination.day, text: $0, occurrenceHint: destination.occurrenceHint).range(in: text) }
    }
    return JournalBodyTextOf10(text: text, focused: .constant(false), fontSize: bodySize, editable: false,
                           didTapWords: {
                             withAnimation(.easeOut(duration: 0.2)) { model.canvasTapped() }
                             letGoOfOtherWords()
                           },
                           highlightedRange: passage.flatMap { echoesVisible && !model.echoes.hops.isEmpty ? $0 : nil },
                           day: page.day.text, selection: selection)
      .accessibilityFocused(echoFocus, equals: page.day.text)
      .overlay(alignment: .topLeading) {
        if destination != nil {
          GeometryReader { geo in
            VStack(spacing: 0) {
              Color.clear.frame(height: passage.map { JournalBodyTextOf10.passageOffset(in: text, range: $0, width: geo.size.width, fontSize: bodySize) } ?? 0)
              Color.clear.frame(height: 1).id(Self.passagePlace)
                .onGeometryChange(for: Bool.self) { $0.size.height > 0 } action: { ready in if ready { laidOut = destination } }
              Spacer(minLength: 0)
            }
          }.id(destination?.id).allowsHitTesting(false).accessibilityHidden(true)
        }
      }
  }
}

// A day's date with its echo count trailing, while echoes stand and the day is not being written. The count opens the day's
// sheet at its passages, straight at every one of them at accessibility sizes, and ends the writing.
struct JournalDateRowOf10<Stamp: View>: View {
  let model: JournalModel
  let day: LocalDay
  let echoesVisible: Bool
  @Binding var echoDetent: PresentationDetent
  @ViewBuilder let stamp: Stamp
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    HStack(spacing: 6) {
      stamp
      if echoesVisible && !(model.editing && day == model.editorDay) {
        JournalEchoTabOf10(echoes: model.echoes, day: day.text, writing: model.editing || model.sheet != nil) {
          model.editing = false; model.liftInk()
          if model.echoes.sheetDay != day.text { echoDetent = typeSize.isAccessibilitySize ? .large : .medium }
          model.echoes.toggle(day.text, expanded: typeSize.isAccessibilitySize)
        }.padding(.vertical, -11)
      }
    }.frame(minHeight: 22)
  }
}

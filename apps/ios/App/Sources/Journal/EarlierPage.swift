import SwiftUI
import DomainKit
import JournalDomain
import WindmillPlatform

// The pages above today's, oldest first. Every page stands in its place at its whole height, so nothing on the canvas is guessed and
// put right later, and only the pages near the screen are mounted: a journal of years costs what its nearest pages cost.
struct EarlierPages: View {
  let model: JournalModel
  let canvas: CanvasStand
  let echoesVisible: Bool
  // Where an echo led, while its light stands.
  let destination: JournalEchoDestination?
  let still: Bool
  let selection: PageSelection
  @Binding var laidOut: JournalEchoDestination?
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding

  var body: some View {
    if !model.earlierPages.isEmpty {
      if YearProbe.value("before") == nil {
        PageStack(days: model.earlierPages.map(\.day), spacing: JournalScreen.pageSpacing, places: canvas.places) { pages }
      } else if #available(iOS 27, *) {
        LazyVStack(alignment: .leading, spacing: JournalScreen.pageSpacing) { pages }.scrollTargetLayout()
      } else {
        VStack(alignment: .leading, spacing: JournalScreen.pageSpacing) { pages }
      }
    }
  }
  var pages: some View {
        ForEach(model.earlierPages, id: \.day) { page in
          EarlierPage(model: model, page: page, nearness: canvas.nearness(of: page.day), today: model.editorDay, echoesVisible: echoesVisible,
                      destination: destination?.day == page.day.text ? destination : nil, still: still, selection: selection,
                      laidOut: $laidOut, echoDetent: $echoDetent, echoFocus: echoFocus)
            .id(JournalScreen.place(of: page.day.text))
        }
  }
}

// An earlier page as the canvas draws it, read-only: its date, which holds the page's menu, its echo count, and its words.
// It holds values and takes no closure, so a word typed on today's page draws no earlier page again. A tap on it writes
// nothing and lets go of words selected on another page. Away from the screen only its place is left, empty and as tall as the
// page, which VoiceOver reads all the same. The page with words selected and the one an echo leads to stay mounted wherever they are.
struct EarlierPage: View {
  let model: JournalModel
  let page: JournalRoom.Day
  let nearness: PageNearness
  let today: LocalDay
  let echoesVisible: Bool
  // Where an echo led, while it led to this page.
  let destination: JournalEchoDestination?
  let still: Bool
  let selection: PageSelection
  // The destination the page has laid out, its passage where the echo leads to one, so the canvas can go there.
  @Binding var laidOut: JournalEchoDestination?
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding
  @ScaledMetric(relativeTo: .body) private var bodySize = JournalType.bodySize
  static let passagePlace = "journal-echo-passage"

  var body: some View {
    if YearProbe.value("bare") != nil { rowAlone } else if YearProbe.value("before") != nil || nearness.isNear || destination != nil || selection.heldDay == page.day.text { mounted } else { place }
  }

  var place: some View {
    VStack(alignment: .leading, spacing: 10) {
      JournalDateRow(model: model, day: page.day, echoesVisible: false, echoDetent: $echoDetent) {
        Text(verbatim: " ").font(JournalType.date).frame(minHeight: RoomSpace.minimumTarget).padding(.vertical, -11)
      }
      WordsPlace(text: page.document.body, fontSize: bodySize) {}
    }.padding(.horizontal, 24)
      .accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityIdentifier("journal-body-\(page.day.text)")
      .accessibilityLabel(JournalBodyText.spokenName(day: page.day.text)).accessibilityValue(page.document.body)
  }

  // The date's row with all it holds, and no words: what the rows cost by themselves.
  var rowAlone: some View {
    VStack(alignment: .leading, spacing: 10) {
      JournalDateRow(model: model, day: page.day, echoesVisible: echoesVisible, echoDetent: $echoDetent) {
        JournalDateStamp(day: page.day).frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading)
          .contentShape(Rectangle())
          .modifier(JournalPageMenu(model: model, page: page, today: today, still: still))
          .accessibilityIdentifier("journal-date-\(page.day.text)")
          .padding(.vertical, -11)
      }
      WordsPlace(text: page.document.body, fontSize: bodySize) {}
    }.padding(.horizontal, 24)
  }

  var mounted: some View {
    VStack(alignment: .leading, spacing: 10) {
      JournalDateRow(model: model, day: page.day, echoesVisible: echoesVisible, echoDetent: $echoDetent) {
        JournalDateStamp(day: page.day).frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading)
          .contentShape(Rectangle())
          .modifier(JournalPageMenu(model: model, page: page, today: today, still: still))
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
    return JournalBodyText(text: text, focused: .constant(false), fontSize: bodySize, editable: false,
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
              Color.clear.frame(height: passage.map { JournalBodyText.passageOffset(in: text, range: $0, width: geo.size.width, fontSize: bodySize) } ?? 0)
              Color.clear.frame(height: 1).id(Self.passagePlace)
                .onGeometryChange(for: Bool.self) { $0.size.height > 0 } action: { ready in if ready { laidOut = destination } }
              Spacer(minLength: 0)
            }
          }.id(destination?.id).allowsHitTesting(false).accessibilityHidden(true)
        }
      }
  }
}

// The room a page's words take at this width, without the words.
nonisolated struct WordsPlace: Layout {
  let text: String
  let fontSize: CGFloat

  func makeCache(subviews: Subviews) -> WordsMeasure { WordsMeasure() }
  func updateCache(_ cache: inout WordsMeasure, subviews: Subviews) {}

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout WordsMeasure) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    return CGSize(width: width, height: cache.height(of: text, width: width, fontSize: fontSize))
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout WordsMeasure) {}
}

// A day's date with its echo count trailing, while echoes stand and the day is not being written. The count opens the day's
// sheet at its passages, straight at every one of them at accessibility sizes, and ends the writing.
struct JournalDateRow<Stamp: View>: View {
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
        JournalEchoTab(echoes: model.echoes, day: day.text, writing: model.editing || model.sheet != nil) {
          model.editing = false; model.liftInk()
          if model.echoes.sheetDay != day.text { echoDetent = typeSize.isAccessibilitySize ? .large : .medium }
          model.echoes.toggle(day.text, expanded: typeSize.isAccessibilitySize)
        }.padding(.vertical, -11)
      }
    }.frame(minHeight: 22)
  }
}

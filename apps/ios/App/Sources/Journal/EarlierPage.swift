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
  @Environment(\.dynamicTypeSize) private var typeSize
  @ScaledMetric(relativeTo: .body) private var bodySize = JournalType.bodySize
  @ScaledMetric(relativeTo: .caption) private var echoCapsule = PageRoom.echoCapsule

  var body: some View {
    if !model.earlierPages.isEmpty {
      if YearProbe.value("before") == nil {
        PageStack(rooms: model.earlierPages.map(room), heights: model.pageHeights, places: canvas.places) { pages }.onDisappear { canvas.places.tell([]) }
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

  func room(of page: JournalRoom.Day) -> PageRoom {
    PageRoom(row: PageRoom.DateRow(day: page.day, echoes: echoesVisible ? model.echoes.pages[page.day.text]?.matches.count : nil,
                                   echoCapsule: echoCapsule, typeSize: typeSize),
             words: PageRoom.Words(text: page.document.body, size: bodySize))
  }
}

// An earlier page as the canvas draws it, read-only: its date, which holds the page's menu, its echo count, and its words.
// It holds values and takes no closure, so a word typed on today's page draws no earlier page again. A tap on it writes
// nothing and lets go of words selected on another page. Away from the screen only its place is left, empty, which VoiceOver reads
// all the same. The page with words selected and the one an echo leads to stay mounted wherever they are.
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
    if YearProbe.value("before") != nil || nearness.isNear || destination != nil || selection.heldDay == page.day.text { mounted } else { place }
  }

  var place: some View {
    Color.clear.accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityIdentifier("journal-body-\(page.day.text)")
      .accessibilityLabel(JournalBodyText.spokenName(day: page.day.text)).accessibilityValue(page.document.body)
  }

  var mounted: some View {
    VStack(alignment: .leading, spacing: PageRoom.rowSpacing) {
      JournalDateRow(model: model, day: page.day, echoesVisible: echoesVisible, echoDetent: $echoDetent) {
        JournalDateStamp(day: page.day).frame(maxWidth: .infinity, minHeight: RoomSpace.minimumTarget, alignment: .leading)
          .contentShape(Rectangle())
          .modifier(JournalPageMenu(model: model, page: page, today: today, still: still))
          .accessibilityIdentifier("journal-date-\(page.day.text)")
          .padding(.vertical, -PageRoom.overlap)
      }
      words
    }.padding(.horizontal, PageRoom.margin).fixedSize(horizontal: false, vertical: true)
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

// What an earlier page takes of the canvas, from its content alone, so it is as tall away from the screen as on it: the row with its
// date and echo count, and its words.
nonisolated struct PageRoom: Equatable, Sendable {
  static let margin: CGFloat = 24
  static let rowSpacing: CGFloat = 10
  static let echoSpacing: CGFloat = 6
  static let echoSide: CGFloat = 7
  static let echoCapsule: CGFloat = 22
  // How much of a finger's touch area lies outside the row, above it and as much under it.
  static let overlap: CGFloat = 11

  let row: DateRow
  let words: Words
  var day: LocalDay { row.day }

  // `JournalDateRow` as it lays itself out: the count takes what its figures need, the date wraps in what is left, and each is as tall
  // as a finger needs, of which the row gives a part away to the space around it.
  struct DateRow: Equatable, Sendable {
    let day: LocalDay
    let echoes: Int?
    let echoCapsule: CGFloat
    let typeSize: DynamicTypeSize

    func height(in width: CGFloat) -> CGFloat {
      let count = echoes.map { drawn(JournalEchoTab.text($0), in: .greatestFiniteMagnitude) }
      // The height test's red: one figure of the count's wrong, its width or its height.
      let wrong = (ProcessInfo.processInfo.environment["WM_PROBE"] ?? "")
      let countWidth = count.map { max(RoomSpace.minimumTarget, echoCapsule, $0.width + 2 * PageRoom.echoSide) + PageRoom.echoSpacing - (wrong.contains("wrong=width") ? 40 : 0) } ?? 0
      let date = drawn(JournalDateStamp.text(day), in: width - countWidth, tracking: JournalType.dateTracking)
      return max(RoomSpace.minimumTarget, date.height, count.map { max(echoCapsule, $0.height) + (wrong.contains("wrong=height") ? 20 : 0) } ?? 0) - 2 * PageRoom.overlap
    }

    private func drawn(_ line: String, in width: CGFloat, tracking: CGFloat = 0) -> CGSize {
      let size = (line as NSString).boundingRect(with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading],
                                                 attributes: [.font: JournalType.dateFont(at: typeSize), .tracking: tracking], context: nil).size
      return CGSize(width: size.width.rounded(.up), height: size.height.rounded(.up))
    }
  }

  struct Words: Equatable, Sendable {
    let text: String
    let size: CGFloat

    func height(in width: CGFloat) -> CGFloat { JournalBodyText.height(for: text, width: width, fontSize: size) }
  }
}

// A day's date with its echo count trailing, while echoes stand and the day is not being written. The count opens the day's
// sheet at its passages, straight at every one of them at accessibility sizes, and ends the writing. `PageRoom.DateRow` reckons its
// height for the canvas, so whoever changes one changes the other.
struct JournalDateRow<Stamp: View>: View {
  let model: JournalModel
  let day: LocalDay
  let echoesVisible: Bool
  @Binding var echoDetent: PresentationDetent
  @ViewBuilder let stamp: Stamp
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    HStack(spacing: PageRoom.echoSpacing) {
      stamp
      if echoesVisible && !(model.editing && day == model.editorDay) {
        JournalEchoTab(echoes: model.echoes, day: day.text, writing: model.editing || model.sheet != nil) {
          model.editing = false; model.liftInk()
          if model.echoes.sheetDay != day.text { echoDetent = typeSize.isAccessibilitySize ? .large : .medium }
          model.echoes.toggle(day.text, expanded: typeSize.isAccessibilitySize)
        }.padding(.vertical, -PageRoom.overlap)
      }
    }.frame(minHeight: RoomSpace.minimumTarget - 2 * PageRoom.overlap)
  }
}

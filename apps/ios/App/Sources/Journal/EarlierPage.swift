import SwiftUI
import DomainKit
import JournalDomain
import WindmillPlatform

// The pages above today's, oldest first. Every page has its place at its whole height, so nothing on the canvas jumps as others come
// near, and only the pages near the screen are views: a journal of years costs what its nearest pages cost.
struct EarlierPages: View {
  let model: JournalModel
  let canvas: CanvasStand
  let echoesVisible: Bool
  // The earlier place the last way led to, which the mark stands at.
  let led: CanvasPlace?
  // Where an echo led, while its light stands.
  let destination: JournalEchoDestination?
  let still: Bool
  // Whether VoiceOver reads the room. It finds a page by its view alone, so every page is one.
  let readAloud: Bool
  let selection: PageSelection
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding
  @Environment(\.dynamicTypeSize) private var typeSize
  @JournalBodyFont private var bodyFont
  @ScaledMetric(relativeTo: .caption) private var echoCapsule = PageRoom.echoCapsule

  var body: some View {
    if !model.earlierPages.isEmpty {
      PageStack(rooms: rooms, heights: model.pageHeights, landed: model.pageHeights.landed.count, canvas: canvas) {
        // The stack needs a view that is always there: SwiftUI asks one without any for no places, and no page is near before its place is
        // known.
        if YearProbe.draft {
          Color.clear.allowsHitTesting(false).accessibilityHidden(true).id("journal-led").layoutValue(key: PageStack.Led.self, value: led)
        } else {
          Color.clear.allowsHitTesting(false).accessibilityHidden(true)
          if let led { Color.clear.allowsHitTesting(false).accessibilityHidden(true).id(led).layoutValue(key: PageStack.Led.self, value: led) }
        }
        pages
      }.onDisappear { canvas.places.tell([]) }
    }
  }

  var pages: some View {
    PageViews(model: model, near: canvas.near, echoesVisible: echoesVisible, destination: destination, still: still, readAloud: readAloud,
              selection: selection, echoDetent: $echoDetent, echoFocus: echoFocus)
  }

  // Every page is set in the same two fonts, each made once.
  var rooms: [PageRoom] {
    let costs = YearProbe.begins(); defer { YearProbe.ends("rooms", costs) }
    let dateFont = JournalType.dateFont(at: typeSize), bodyFont = bodyFont
    return model.earlierPages.map { page in
      PageRoom(row: PageRoom.DateRow(day: page.day, echoes: echoesVisible ? model.echoes.pages[page.day.text]?.matches.count : nil,
                                     echoCapsule: echoCapsule, font: dateFont),
               words: PageRoom.Words(text: page.document.body, font: bodyFont))
    }
  }
}

// The earlier pages that are views: those near the screen, the one with words selected and the one an echo leads to, wherever they are.
// A page that comes near asks nothing of the stack around them. For VoiceOver the others stand in their places too, empty and spoken.
struct PageViews: View {
  let model: JournalModel
  let near: NearPages
  let echoesVisible: Bool
  let destination: JournalEchoDestination?
  let still: Bool
  let readAloud: Bool
  let selection: PageSelection
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding

  var body: some View {
    let drawn = near.days.union([YearProbe.wrong.contains("wrong=undrawn") ? nil : destination.flatMap { LocalDay($0.day) }, selection.heldDay].compactMap { $0 })
    let views = YearProbe.begins(), pages = model.earlierPages.map { (page: $0, isDrawn: drawn.contains($0.day)) }, _: Void = YearProbe.ends("views", views)
    ForEach(readAloud && !YearProbe.wrong.contains("wrong=aloud") ? pages : pages.filter(\.isDrawn), id: \.page.day) { page, isDrawn in
      Group {
        if isDrawn {
          EarlierPage(model: model, page: page, today: model.editorDay, echoesVisible: echoesVisible,
                      destination: destination?.day == page.day.text ? destination : nil, still: still, selection: selection,
                      echoDetent: $echoDetent, echoFocus: echoFocus)
        } else {
          Color.clear.accessibilityElement().accessibilityAddTraits(.isStaticText).accessibilityIdentifier("journal-body-\(page.day.text)")
            .accessibilityLabel(JournalBodyText.spokenName(day: page.day.text)).accessibilityValue(page.document.body)
        }
      }.layoutValue(key: PageStack.Viewed.self, value: PageStack.ViewedPage(day: page.day, isDrawn: isDrawn))
    }.id(YearProbe.wrong.contains("wrong=remount") && readAloud)
  }
}

// An earlier page as the canvas draws it, read-only: its date, which holds the page's menu, its echo count, and its words.
// It holds values and takes no closure, so a word typed on today's page draws no earlier page again. A tap on it writes
// nothing and lets go of words selected on another page.
struct EarlierPage: View {
  let model: JournalModel
  let page: JournalRoom.Day
  let today: LocalDay
  let echoesVisible: Bool
  // Where an echo led, while it led to this page.
  let destination: JournalEchoDestination?
  let still: Bool
  let selection: PageSelection
  @Binding var echoDetent: PresentationDetent
  let echoFocus: AccessibilityFocusState<String?>.Binding
  @JournalBodyFont private var bodyFont

  var body: some View {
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
    let text = page.document.body, lights = echoesVisible && !model.echoes.hops.isEmpty && !YearProbe.wrong.contains("wrong=dark")
    return JournalBodyText(text: text, focused: .constant(false), font: bodyFont, editable: false,
                           didTapWords: {
                             withAnimation(.easeOut(duration: 0.2)) { model.canvasTapped() }
                             letGoOfOtherWords()
                           },
                           highlightedRange: lights ? destination?.passage(in: text) : nil,
                           day: page.day.text, selection: selection)
      .accessibilityFocused(echoFocus, equals: page.day.text)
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

  // How far down the page the line stands that a passage of its words begins on.
  func offset(of passage: NSRange, in width: CGFloat) -> CGFloat {
    row.height(in: width) + Self.rowSpacing + JournalBodyText.passageOffset(in: words.text, range: passage, width: width, font: words.font)
  }

  // `JournalDateRow` as it lays itself out: the count takes what its figures need, the date wraps in what is left, and each is as tall
  // as a finger needs, of which the row gives a part away to the space around it.
  struct DateRow: Equatable, Sendable {
    let day: LocalDay
    let echoes: Int?
    let echoCapsule: CGFloat
    let font: UIFont

    func height(in width: CGFloat) -> CGFloat {
      let count = echoes.map { drawn(JournalEchoTab.text($0), in: .greatestFiniteMagnitude) }
      // The height test's red: the count takes no width, or is taller than it is.
      let wrong = YearProbe.wrong
      let countWidth = count.map { max(RoomSpace.minimumTarget, echoCapsule, $0.width + 2 * PageRoom.echoSide) + PageRoom.echoSpacing } .map { wrong.contains("wrong=width") ? 0 : $0 } ?? 0
      let date = drawn(JournalDateStamp.text(day), in: width - countWidth, tracking: JournalType.dateTracking)
      return max(RoomSpace.minimumTarget, date.height, count.map { max(echoCapsule, $0.height) + (wrong.contains("wrong=height") ? 20 : 0) } ?? 0) - 2 * PageRoom.overlap
    }

    // About how tall the row is until it is measured: as tall as one with a single line.
    var reckoned: CGFloat { max(RoomSpace.minimumTarget, font.lineHeight) - 2 * PageRoom.overlap }

    private func drawn(_ line: String, in width: CGFloat, tracking: CGFloat = 0) -> CGSize {
      let size = (line as NSString).boundingRect(with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading],
                                                 attributes: [.font: font, .tracking: tracking], context: nil).size
      return CGSize(width: size.width.rounded(.up), height: size.height)
    }
  }

  struct Words: Equatable, Sendable {
    let text: String
    let font: UIFont

    func height(in width: CGFloat) -> CGFloat { JournalBodyText.height(for: text, width: width, font: font) }

    // About how tall the words are until they are measured, from how long they are: a line holds some two letters for each point of
    // their font's size.
    func reckoned(in width: CGFloat) -> CGFloat {
      let lines = max(1, (CGFloat(text.utf16.count) * font.pointSize * 0.48 / width).rounded(.up))
      return lines * (font.lineHeight + JournalType.lineSpacing) + 8
    }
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

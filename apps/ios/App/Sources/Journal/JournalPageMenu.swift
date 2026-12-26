import SwiftUI
import UIKit
import DomainKit
import JournalDomain
import WindmillPlatform

// An earlier page's menu, held open from its date (J.8): Copy takes its words, and Delete Page asks once above the date,
// naming the day, and is final (J.9). VoiceOver has both as the date's actions.
struct JournalPageMenu: ViewModifier {
  let model: JournalModel
  let page: JournalRoom.Day
  let today: LocalDay
  let still: Bool
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var asks = false
  @State private var confirmed = false

  func body(content: Content) -> some View {
    content
      .contextMenu {
        copy
        Section { delete }
      } preview: {
        card
      }
      .accessibilityActions {
        copy
        delete
      }
      .confirmationDialog(Self.question(page.day, today: today), isPresented: $asks, titleVisibility: .visible) {
        Button("Delete Page", role: .destructive) {
          confirmed = true
          withAnimation(still ? nil : .default) { model.deletePage(page.day) }
        }
      } message: {
        Text("You can’t undo this.")
      }
      .onChange(of: asks) { _, asks in
        if asks {
          confirmed = false
          model.pageMenuStep("ask")
        } else if !confirmed {
          model.pageMenuStep("cancel")
        }
      }
  }

  var copy: some View {
    Button("Copy", systemImage: "doc.on.doc") {
      UIPasteboard.general.string = page.document.body
      model.pageMenuStep("copy")
    }
  }

  var delete: some View {
    Button("Delete Page", systemImage: "trash", role: .destructive) { asks = true }.disabled(model.editorReadOnly)
  }

  // The page as the menu lifts it: its date and its first lines, narrow enough for a 320 pt screen. UIKit lifts it a few
  // points short, which the padding gives up rather than the last line; at accessibility sizes it shows fewer lines, so both
  // of the menu's items stand on the screen under it.
  var card: some View {
    VStack(alignment: .leading, spacing: 10) {
      JournalDateStamp(day: page.day)
      Text(page.document.body).font(JournalType.body).lineSpacing(JournalType.lineSpacing).foregroundStyle(JournalPalette.ink)
        .lineLimit(typeSize.isAccessibilitySize ? 3 : 8).fixedSize(horizontal: false, vertical: !typeSize.isAccessibilitySize)
    }.padding(20).frame(idealWidth: 300, maxWidth: 300, alignment: .leading).background(JournalPalette.card)
  }

  // The question names the day as a person says it, with its year once the year is not this one.
  static func question(_ day: LocalDay, today: LocalDay) -> String {
    let style = Date.FormatStyle.app(in: .gmt).day().month(.wide)
    let named = JournalDateStamp.noon(day).formatted(day.year == today.year ? style : style.year())
    return String(localized: "journal.delete-page.question", defaultValue: "Delete \(named)?",
                  comment: "The question before an earlier journal page is deleted. It names the page's day, already in your language: 24 September, or 24 September 2025.")
  }
}

// A page's day in capitals, in the order its language writes the date and with the formatter's names: *WED 23 SEP*.
struct JournalDateStamp: View {
  let day: LocalDay

  var body: some View {
    Text(Self.text(day)).font(JournalType.date).tracking(JournalType.dateTracking).foregroundStyle(JournalPalette.inkDim)
  }

  nonisolated static func text(_ day: LocalDay) -> String {
    let noon = noon(day)
    let style = Date.FormatStyle.app(in: .gmt)
    let weekday = noon.formatted(style.weekday(.abbreviated)), number = noon.formatted(style.day()), month = noon.formatted(style.month(.abbreviated))
    return String(localized: "journal.date-line", defaultValue: "\(weekday) \(number) \(month)",
                  comment: "A journal page's date line, set in capitals: the weekday, the day of the month and the month, each already in your language (Wed, 23, Sep). Order them and add the marks your language writes a date with.")
      .uppercased(with: .app)
  }

  nonisolated static func noon(_ day: LocalDay) -> Date {
    Calendar(identifier: .gregorian).date(from: DateComponents(timeZone: .gmt, year: day.year, month: day.month, day: day.day, hour: 12))!
  }
}

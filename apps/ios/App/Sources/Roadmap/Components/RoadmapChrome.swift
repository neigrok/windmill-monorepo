import SwiftUI
import UIKit
import RoadmapDomain

// The foot of the screens over the room, a step's page, All Roadmaps and the sheets that stand on it (Roadmap · iOS 03.4,
// 03.9, 05.7, 09.4, 10.2, 10.4): the one band over the control the screen keeps there. The Board and the Graph stand on a
// foot of their own (`RoomFoot`), whose row the band takes. The band is drawn only where the person can see it
// (`RoadmapModel.drawsBand`), and a landing line is told as its band is drawn. A reader's screens stand on Fork.
struct RoadmapFoot<Control: View>: ViewModifier {
  let roadmap: RoadmapModel
  let away: Bool
  // The foot stands in a sheet the room raised, in front of the room's own screens.
  let inSheet: Bool
  // The foot holds Coach's composer, a field whose focus opens Coach.
  let holdsComposer: Bool
  let control: Control
  @Environment(\.openURL) private var openURL
  // The cover the screen stands on, for a reader; none in the person's own room.
  @Environment(RoadmapCover.self) private var cover: RoadmapCover?

  func body(content: Content) -> some View {
    content.reachBand(fades: true, holdsField: holdsComposer) {
      VStack(spacing: 0) {
        if roadmap.drawsBand(away: away, inSheet: inSheet), let band = roadmap.band {
          RoomTransient(message: band.words, room: .roadmap, actionTitle: band.action, actionIdentifier: "roadmap-band-action",
                        action: band.action == nil ? nil : { roadmap.follow(band, opening: openURL) }, dismiss: { roadmap.endBand() },
                        type: .subheadline, actionWeight: .semibold)
            .accessibilityIdentifier("roadmap-band")
            .onAppear { roadmap.drew(band) }
        }
        if !away { control }
        if !away, let cover { ForkFoot(cover: cover) }
      }.roomMotion(roadmap.band)
    }
  }
}

extension RoadmapModel.Band {
  var words: String {
    switch self {
    case .landed(let line): line.band
    case .refused(let limit): limit.words
    case .noText: String(localized: "No text to paste", comment: "The band when Paste Steps finds no text on the clipboard")
    case .pasteRefused: String(localized: "Paste not allowed", comment: "The band when the system was not allowed to hand Paste Steps the copied text")
    }
  }

  // Where the band leads: a line to its step's page, and a paste not allowed to Windmill's page in Settings, where that
  // choice lives (02.16c).
  var action: String? {
    switch self {
    case .landed: String(localized: "Show")
    case .pasteRefused: String(localized: "Settings")
    case .refused, .noText: nil
    }
  }
}

extension RoadmapModel.Limit {
  var words: String {
    switch self {
    case .keepsStartingStep: String(localized: "A roadmap keeps one starting step")
    case .full: String(localized: "This roadmap is at its limit.")
    }
  }
}

extension RoadmapModel {
  // The band tapped: its line's step, or Settings.
  func follow(_ band: Band, opening open: OpenURLAction) {
    switch band {
    case .landed(let line): showLanded(line)
    case .pasteRefused:
      openedSettings()
      if let settings = URL(string: UIApplication.openSettingsURLString) { open(settings) }
    case .refused, .noText: endBand()
    }
  }

  // A foot drew the band: a line is told now, and announced the first time (10.2). What the band says otherwise is announced
  // as it is shown (`RoomSheets`).
  func drew(_ band: Band) {
    guard case .landed(let line) = band, seen(line) else { return }
    UIAccessibility.post(notification: .announcement, argument: band.words)
  }
}

// A menu's item that takes something away (Roadmap · iOS F.8): the room's tint, which reaches a menu's symbols, leaves this
// one the red of its words.
struct DestructiveItem: View {
  let word: LocalizedStringResource
  let action: () -> Void

  var body: some View {
    Button(role: .destructive, action: action) { Label { Text(word) } icon: { Image(systemName: "trash") } }.tint(RoomColors.destructive)
  }
}

// The words of a control that refused a gesture at a limit, over that control, which stays in sight (Roadmap · iOS F.28,
// F.29), felt as the system's error.
struct RefusedHere: ViewModifier {
  let roadmap: RoadmapModel
  let control: RoadmapModel.Refusing

  func body(content: Content) -> some View {
    let refused = roadmap.refusing == control
    content.popover(isPresented: Binding(get: { refused }, set: { if !$0, roadmap.refusing == control { roadmap.refusing = nil } }), arrowEdge: .bottom) {
      Text(control.limit.words).font(.subheadline).foregroundStyle(RoadmapPalette.ink)
        .fixedSize(horizontal: false, vertical: true).padding(RoomSpace.inset)
        .presentationCompactAdaptation(.popover).accessibilityIdentifier("roadmap-refused")
    }.sensoryFeedback(trigger: refused) { _, refused in refused ? .error : nil }
  }
}

// A sheet's close (Roadmap · iOS 12.10): the system's close button on iOS 26, and before it the sheet's word, Done, or
// Close on Coach's sheets.
struct SheetClose: View {
  let word: LocalizedStringResource
  let action: () -> Void

  var body: some View {
    if #available(iOS 26.0, *) { Button(role: .close, action: action) }
    else { Button(action: action) { Text(word) } }
  }
}

extension View {
  func roadmapFoot(_ roadmap: RoadmapModel, away: Bool = false, inSheet: Bool = false, holdsComposer: Bool = false,
                   @ViewBuilder _ control: () -> some View) -> some View {
    modifier(RoadmapFoot(roadmap: roadmap, away: away, inSheet: inSheet, holdsComposer: holdsComposer, control: control()))
  }
}

// One symbol in a circle of the system's glass, bordered before iOS 26, in the room's ink: the step page's Ask Coach. It
// keeps the bar's size at every text size.
struct GlassCircle: ViewModifier {
  // What the Large Content Viewer shows of the circle: its title and symbol.
  let largeContent: Label<Text, Image>

  func body(content: Content) -> some View {
    shaped(content.labelStyle(.iconOnly)).buttonBorderShape(.circle).controlSize(.large).tint(RoadmapPalette.ink).heldAtBarSize(largeContent)
  }

  @ViewBuilder func shaped(_ control: some View) -> some View {
    if #available(iOS 26.0, *) { control.buttonStyle(.glass) }
    else { control.buttonStyle(.bordered) }
  }
}

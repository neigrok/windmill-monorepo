import SwiftUI
import UIKit

// Asset names and values follow docs/design/ios/ios-redesign.md §2; `ui` roles resolve in the UIKit view that draws them.

nonisolated enum GymPalette {
  static let control = Color(uiColor: .tertiarySystemFill)
  static let uiInkFaint = UIColor(named: "gym/ink-faint")!
  // System red drawn by hand: a removal's badge on Coach's card, a failed Apply's line, Edit sets' Remove from workout,
  // and the icon of the title menu's Discard Workout, which the bar's tint would draw in ink.
  static let destructive = Color(uiColor: .systemRed)
  static let canvas = Color("gym/canvas")
  static let card = Color("gym/card")
  static let line = Color("gym/line")
  static let ink = Color("gym/ink")
  static let inkDim = Color("gym/ink-dim")
  static let inkFaint = Color("gym/ink-faint")
  static let accent = Color("gym/accent")
  static let accentSoft = Color("gym/accent-soft")
  static let onAccent = Color("gym/on-accent")
  static let done = Color("gym/done")
  static let record = Color("gym/record")
  static let alarm = Color("gym/alarm")
  // The black a full-screen photo sits on in both appearances (§7.3).
  static let photoGround = Color.black
  // A faded role: Coach's prose, a step under the ink its emphasised words keep.
  static let prose = ink.opacity(0.92)
  static let uiAccent = UIColor(named: "gym/accent")!
}

nonisolated enum JournalPalette {
  static let canvas = Color("journal/canvas")
  static let card = Color("journal/card")
  static let ink = Color("journal/ink")
  static let inkDim = Color("journal/ink-dim")
  static let inkFaint = Color("journal/ink-faint")
  static let lamp = Color("journal/lamp")
  static let lampSoft = Color("journal/lamp-soft")
  static let uiInk = UIColor(named: "journal/ink")!
  static let uiInkDim = UIColor(named: "journal/ink-dim")!
  static let uiLamp = UIColor(named: "journal/lamp")!
  static let uiLampSoft = UIColor(named: "journal/lamp-soft")!
  // Faded roles: a kindled echo count, and an opened passage's highlight on its page.
  static let kindled = lamp.opacity(0.4)
  static var uiHighlight: UIColor { uiLamp.withAlphaComponent(0.24) }
}

nonisolated enum ShellPalette {
  static let canvas = Color("shell/canvas")
  static let card = Color("shell/card")
  static let raised = Color("shell/raised")
  static let line = Color("shell/line")
  static let lineStrong = Color("shell/line-strong")
  static let ink = Color("shell/ink")
  static let inkDim = Color("shell/ink-dim")
  static let inkFaint = Color("shell/ink-faint")
  static let brand = Color("shell/brand")
  static let onBrand = Color("shell/on-brand")
  static let danger = Color("shell/danger")
  static let uiBrand = UIColor(named: "shell/brand")!
  // A faded role: a page control's resting dots.
  static let inkResting = ink.opacity(0.28)
}

// Asset names and values follow docs/design/ios/roadmap.md, Colour roles.
nonisolated enum RoadmapPalette {
  static let canvas = Color("roadmap/canvas")
  static let card = Color("roadmap/card")
  static let raised = Color("roadmap/raised")
  static let sunken = Color("roadmap/sunken")
  static let line = Color("roadmap/line")
  static let lineStrong = Color("roadmap/line-strong")
  static let overlay = Color("roadmap/overlay")
  static let overlaySoft = Color("roadmap/overlay-soft")
  static let ink = Color("roadmap/ink")
  static let inkDim = Color("roadmap/ink-dim")
  static let inkFaint = Color("roadmap/ink-faint")
  static let accent = Color("roadmap/accent")
  static let accentSoft = Color("roadmap/accent-soft")
  static let onAccent = Color("roadmap/on-accent")
  static let act = Color("roadmap/act")
  static let onAct = Color("roadmap/on-act")
  static let connector = Color("roadmap/connector")
  static let connectorLit = Color("roadmap/connector-lit")
  // A step a proposal's review removes, veiled by the canvas over its disc (11.10).
  static let removedVeil = canvas.opacity(0.6)
  // Coach's prose, a step under the ink its emphasised words keep.
  static let prose = ink.opacity(0.92)
  static let uiAccent = UIColor(named: "roadmap/accent")!
  // A kind's colour by the hue it wears, as a step's `color` names it.
  static let kinds = [
    "terracotta": Color("roadmap/kind-build"), "olive": Color("roadmap/kind-learn"), "gold": Color("roadmap/kind-milestone"),
    "brick": Color("roadmap/kind-brick"), "sky": Color("roadmap/kind-sky"), "plum": Color("roadmap/kind-plum"),
  ]
  // A hue this build does not know is drawn in the dim ink.
  static func kind(_ hue: String) -> Color { kinds[hue] ?? inkDim }
  // A Locked step's disc on the Graph, by the hue it wears: its kind's locked fill, ring and dot.
  static let lockedKinds: [String: (fill: Color, ring: Color, glyph: Color)] = [
    "terracotta": (Color("roadmap/locked-build-fill"), Color("roadmap/locked-build-ring"), Color("roadmap/locked-build-glyph")),
    "olive": (Color("roadmap/locked-learn-fill"), Color("roadmap/locked-learn-ring"), Color("roadmap/locked-learn-glyph")),
    "gold": (Color("roadmap/locked-milestone-fill"), Color("roadmap/locked-milestone-ring"), Color("roadmap/locked-milestone-glyph")),
    "brick": (Color("roadmap/locked-brick-fill"), Color("roadmap/locked-brick-ring"), Color("roadmap/locked-brick-glyph")),
    "sky": (Color("roadmap/locked-sky-fill"), Color("roadmap/locked-sky-ring"), Color("roadmap/locked-sky-glyph")),
    "plum": (Color("roadmap/locked-plum-fill"), Color("roadmap/locked-plum-ring"), Color("roadmap/locked-plum-glyph")),
  ]
  // A hue this build does not know is locked in the room's own grounds and lines.
  static func locked(_ hue: String) -> (fill: Color, ring: Color, glyph: Color) { lockedKinds[hue] ?? (raised, lineStrong, inkFaint) }
}

// A mask draws by opacity alone: whole down to where its edge softens, then to nothing.
nonisolated enum MaskPalette {
  static let softEdge = [UIColor.black.cgColor, UIColor.black.cgColor, UIColor.clear.cgColor]
}

// What a shared control takes from the room that hosts it; the shell lends its brand as the accent, the journal its lamp.
struct RoomColors {
  let ink: Color
  let inkDim: Color
  let accent: Color
  let onAccent: Color

  static let gym = RoomColors(ink: GymPalette.ink, inkDim: GymPalette.inkDim, accent: GymPalette.accent,
                              onAccent: GymPalette.onAccent)
  static let shell = RoomColors(ink: ShellPalette.ink, inkDim: ShellPalette.inkDim, accent: ShellPalette.brand,
                                onAccent: ShellPalette.onBrand)
  static let journal = RoomColors(ink: JournalPalette.ink, inkDim: JournalPalette.inkDim, accent: JournalPalette.lamp,
                                  onAccent: JournalPalette.canvas)
  static let roadmap = RoomColors(ink: RoadmapPalette.ink, inkDim: RoadmapPalette.inkDim, accent: RoadmapPalette.accent,
                                  onAccent: RoadmapPalette.onAccent)

  // What takes something away for good, in every room: the system's red, as its destructive role draws words.
  static let destructive = Color.red
  // How much of a filled control shows while it cannot be tapped.
  static let disabled = 0.4
  // A key that a room draws itself in a bar: the bar dims only its own keys while they cannot be tapped, and the system's
  // tertiary label stands nearest to them.
  static func barKey(enabled: Bool) -> HierarchicalShapeStyle { enabled ? .primary : .tertiary }
  // What the system must find drawn and no eye should see: the source of a zoom laid under the button it starts from.
  static let unseen = Color.primary.opacity(0.01)
}

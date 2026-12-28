import SwiftUI

// Every role a room's button takes: the screen's primary, a secondary and a glass seat. A card's decisions take the
// first two, full width.

// The one primary of a screen, or a card's prominent decision.
struct RoomPrimaryStyle: PrimitiveButtonStyle {
  let room: RoomColors
  @Environment(\.isEnabled) private var enabled

  func makeBody(configuration: Configuration) -> some View {
    prominent(Button(configuration)).controlSize(.large).buttonBorderShape(.capsule).tint(room.accent)
      .foregroundStyle(enabled ? AnyShapeStyle(room.onAccent) : AnyShapeStyle(.secondary))
  }

  @ViewBuilder private func prominent(_ button: Button<Configuration.Label>) -> some View {
    if #available(iOS 26.0, *) { button.buttonStyle(.glassProminent) }
    else { button.buttonStyle(.borderedProminent) }
  }
}

// A secondary: the system's regular glass, bordered before iOS 26. Given a room, its label takes the room's ink rather
// than the page's accent tint, or system red under the destructive role. `alone`, as the one button under a page's own
// words (nothing here yet, all done, could not be read), it takes the room's accent, whatever the tint around it.
struct RoomSecondaryStyle: PrimitiveButtonStyle {
  var room: RoomColors?
  var alone = false

  @ViewBuilder func makeBody(configuration: Configuration) -> some View {
    if let room { regular(Button(configuration)).tint(configuration.role == .destructive ? RoomColors.destructive : alone ? room.accent : room.ink) }
    else { regular(Button(configuration)) }
  }

  @ViewBuilder private func regular(_ button: Button<Configuration.Label>) -> some View {
    if #available(iOS 26.0, *) { button.buttonStyle(.glass) }
    else { button.buttonStyle(.bordered) }
  }
}

// A glass circle holding one symbol, 44 pt unless a smaller seat is asked for; its target is 44 pt either way. Filled, it is
// the one that confirms, and fades while it cannot be tapped.
struct RoomSeatStyle: ButtonStyle {
  var diameter = RoomSpace.minimumTarget
  var fill: Color?
  @Environment(\.isEnabled) private var isEnabled

  func makeBody(configuration: Configuration) -> some View {
    configuration.label.frame(width: diameter, height: diameter).roomGlass(in: Circle(), interactive: true, fill: fill)
      .frame(width: RoomSpace.minimumTarget, height: RoomSpace.minimumTarget).contentShape(Circle())
      .opacity(isEnabled || fill == nil ? 1 : RoomColors.disabled)
  }
}

// Liquid Glass on iOS 26, tinted where it has a fill; before it that fill, or the regular material, with the system shadow
// under a surface that floats over a list.
struct RoomGlass<Surface: Shape>: ViewModifier {
  let shape: Surface
  var interactive = false
  var floating = false
  var fill: Color?

  @ViewBuilder func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      let glass: Glass = interactive ? .regular.interactive() : .regular
      content.glassEffect(fill.map { glass.tint($0) } ?? glass, in: shape)
    }
    else if let fill { content.background(fill, in: shape) }
    // The surface alone casts the shadow, or the words' own shows through the material.
    else if floating { content.background { shape.fill(.regularMaterial).shadow(radius: 8, y: 2) } }
    else { content.background(.regularMaterial, in: shape) }
  }
}

// The one primary of a screen, in the reach band, with an optional trailing symbol and a one-line footer that stands
// in the band with it.
struct ActionBand: View {
  let title: String
  let room: RoomColors
  var disabled = false
  var busy = false
  let actionIdentifier: String
  var footer: String?
  var symbol: String?
  var role: ButtonRole?
  let action: () -> Void

  var body: some View {
    VStack(spacing: RoomSpace.related) {
      Button(role: role, action: action) {
        HStack(spacing: RoomSpace.related) {
          if busy { ProgressView().controlSize(.regular).tint(room.onAccent) }
          Text(title)
          if let symbol { Image(systemName: symbol).accessibilityHidden(true) }
        }.frame(maxWidth: .infinity)
      }.buttonStyle(RoomPrimaryStyle(room: room))
        .disabled(disabled || busy)
        .accessibilityIdentifier(actionIdentifier)
      if let footer {
        Text(footer).font(.footnote).foregroundStyle(room.inkDim).multilineTextAlignment(.center)
          .fixedSize(horizontal: false, vertical: true)
      }
    }.padding(RoomSpace.inset)
  }
}

// How a screen's rows end at the band over its foot.
enum BandEdge {
  // The system's own edge, under a band of glass buttons alone.
  case system
  // The system's soft edge, for a band of glass buttons over a long list: iOS 27's own draws nothing there, and the rows
  // show between the buttons.
  case soft
  // The colour of the page itself, for a band that says words outside a button: no row reads through them, and the rows fade
  // into it over the band's first points, which hold no words.
  case page(Color)
  // The system's ruled line, over the bar material. Only the routine's summary asks for it (`docs/design/ios/routines.md`).
  case hard
}

// The one ask that a band owes the field being typed in as it comes or grows. It is due once the list has the band's room,
// both measured from the page's foot, whichever of the two is told first. A band that goes owes nothing.
nonisolated struct BandAsk {
  struct Band: Equatable {
    var height: CGFloat = 0
    var below: CGFloat = 0
  }

  private var band = Band()
  private var room: CGFloat = 0
  private var owed = false

  mutating func comesDue(band: Band) -> Bool {
    owed = band.height > 0 && (owed || band.height > self.band.height)
    self.band = band
    return comesDue()
  }

  mutating func comesDue(room: CGFloat) -> Bool {
    self.room = room
    return comesDue()
  }

  private mutating func comesDue() -> Bool {
    let hair: CGFloat = 1
    guard owed, room + hair > band.height + band.below else { return false }

    owed = false
    return true
  }
}

// What stands at the foot of a screen — its one primary, its transient — sits in a bar, so the list's last row clears it at
// rest and what scrolls beneath it ends at the band's edge (`BandEdge`). iOS 18 draws no scroll edge: there a band takes the
// bar material while content is beneath, or the page's colour. A band that may hold a text field stands as iOS 18's does
// wherever the bar reports no focus for the field, so the field's focus reaches the screen.
//
// The system brings the field being typed in into sight over the keyboard, but not over a band that comes after it. A page
// that names how tall its field is drawn has it brought once as a band comes or grows; the list is the person's otherwise.
@available(iOSApplicationExtension, unavailable)
struct ReachBand<Band: View>: ViewModifier {
  let edge: BandEdge
  let holdsField: Bool
  let keepsTypingInSight: CGFloat?
  let band: Band
  @Environment(\.dynamicTypeSize) private var typeSize
  @State private var beneath = false
  @State private var height = CGFloat.infinity
  @State private var ask = BandAsk()

  // iOS 26's bar reports no focus for a text field in it: a tap leaves the field's `FocusState` false. iOS 27's reports it.
  static var barReportsFocus: Bool {
    if #available(iOS 27.0, *) { return true }
    return false
  }

  func body(content: Content) -> some View {
    barred(content
      .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height > $0.visibleRect.maxY - $0.contentInsets.bottom + 1 } action: { beneath = $1 }
      .onScrollGeometryChange(for: CGFloat.self) { $0.contentInsets.bottom } action: { if ask.comesDue(room: $1) { bringFieldIntoSight() } })
      .background {
        if typeSize.isAccessibilitySize {
          Color.clear.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        }
      }
  }

  // At accessibility sizes a band takes two thirds at most of the height above the keyboard. That height is read outside the
  // band, which would otherwise measure its own answer.
  private var bandLimit: CGFloat { height * 2 / 3 }

  private var heldBand: some View {
    band.environment(\.bandLimit, bandLimit)
      .onGeometryChange(for: BandAsk.Band.self) { BandAsk.Band(height: $0.size.height, below: $0.safeAreaInsets.bottom) } action: {
        if ask.comesDue(band: $0) { bringFieldIntoSight() }
      }
  }

  private func bringFieldIntoSight() {
    guard let keepsTypingInSight else { return }
    Keyboard.bringFieldIntoSight(height: keepsTypingInSight)
  }

  @ViewBuilder func barred(_ content: some View) -> some View {
    if #available(iOS 26.0, *), !holdsField || Self.barReportsFocus {
      content.scrollEdgeEffectStyle(scrollEdge, for: .bottom)
        .safeAreaBar(edge: .bottom) {
          heldBand.background {
            switch edge {
            case .system, .soft: EmptyView()
            case .page(let color): ground(color)
            case .hard: material
            }
          }
        }
    }
    else {
      content.safeAreaInset(edge: .bottom) {
        heldBand.background {
          switch edge {
          case .system, .soft, .hard: material
          case .page(let color): ground(color)
          }
        }
      }
    }
  }

  @available(iOS 26.0, *) var scrollEdge: ScrollEdgeEffectStyle {
    switch edge {
    case .system: .automatic
    case .soft, .page: .soft
    case .hard: .hard
    }
  }

  @ViewBuilder var material: some View { if beneath { Rectangle().fill(.bar).ignoresSafeArea(edges: .bottom) } }

  func ground(_ color: Color) -> some View {
    color.mask {
      VStack(spacing: 0) {
        LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: RoomSpace.related)
        Rectangle()
      }
    }.ignoresSafeArea(edges: .bottom)
  }
}

// A scroll view that passes under a fixed head or foot, not a bar, fades that edge over the height of its inset: a line
// passing it softens away instead of being cut. With no bar there, iOS 26 draws no scroll edge of its own. Inactive, it
// leaves the content as it is.
struct SoftEdge: ViewModifier {
  let edge: VerticalEdge
  let active: Bool
  init(_ edge: VerticalEdge, active: Bool = true) { self.edge = edge; self.active = active }

  @ViewBuilder func body(content: Content) -> some View {
    if active {
      content.contentMargins(edge == .top ? .top : .bottom, RoomSpace.inset, for: .scrollContent)
        .modifier(FadedEdge(edge: edge, height: RoomSpace.inset))
    } else { content }
  }
}

// The fade itself, which takes no room: over content that ends at the edge it is not shown.
struct FadedEdge: ViewModifier {
  let edge: VerticalEdge
  let height: CGFloat
  var shown = true

  func body(content: Content) -> some View {
    content.mask {
      VStack(spacing: 0) {
        if edge == .bottom { Rectangle() }
        LinearGradient(colors: [shown ? .clear : .black, .black], startPoint: edge == .top ? .top : .bottom, endPoint: edge == .top ? .bottom : .top)
          .frame(height: height)
        if edge == .top { Rectangle() }
      }
    }
  }
}

// A thing a room offers, as a row: its symbol, its name in ink, and one line on it beneath. At the accessibility text sizes
// the symbol stands over the words, where a Label would indent the first line of each to clear it.
struct FeatureLabel: View {
  let symbol: String
  let title: String
  let detail: String
  let room: RoomColors
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    if typeSize.isAccessibilitySize {
      VStack(alignment: .leading, spacing: RoomSpace.related) {
        icon
        words
      }
    } else {
      Label { words } icon: { icon }
    }
  }

  private var icon: some View {
    Image(systemName: symbol).foregroundStyle(room.ink).accessibilityHidden(true)
  }

  private var words: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(title).foregroundStyle(room.ink)
      Text(detail).font(.subheadline).foregroundStyle(room.inkDim)
    }
  }
}

// The chevron of a door a Button opens, drawn as the system draws a NavigationLink's.
struct DoorChevron: View {
  let room: RoomColors
  var body: some View {
    Image(systemName: "chevron.forward").font(.footnote.weight(.semibold)).foregroundStyle(room.ink.tertiary)
      .dynamicTypeSize(...DynamicTypeSize.accessibility2).accessibilityHidden(true)
  }
}

// iOS 26 draws the subtitle under the inline title; iOS 18 stacks the two in the bar's principal slot.
struct RoomTitle: ViewModifier {
  let title: String
  let subtitle: String?

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *), let subtitle {
      content.navigationTitle(title).navigationSubtitle(subtitle)
    } else if let subtitle {
      content.navigationTitle(title).toolbar {
        ToolbarItem(placement: .principal) {
          VStack(spacing: 0) {
            Text(title).font(.headline)
            Text(subtitle).font(.caption).foregroundStyle(.secondary)
          }.accessibilityElement(children: .combine)
        }
      }
    } else { content.navigationTitle(title) }
  }
}

// A page's own name as its title, in the bar only once the name has scrolled from the page. iOS 26 takes its title away and
// gives it back; iOS 18 never gives one back, so there the name stands in the bar's principal slot and is shown in it.
struct ScrolledTitle: ViewModifier {
  let title: String
  let isShown: Bool

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      content.navigationTitle(title).toolbar(removing: isShown ? nil : .title)
    } else {
      content.navigationTitle(title).toolbar {
        ToolbarItem(placement: .principal) {
          Text(title).font(.headline).lineLimit(1).heldAtBarSize().opacity(isShown ? 1 : 0).accessibilityHidden(!isShown)
        }
      }
    }
  }
}

@available(iOSApplicationExtension, unavailable)
enum Keyboard {
  // The keyboard goes at once, before an act reads the words: it may correct the last one as it goes, which their owner must
  // hold by then, or the correction would come back over what the act saved, sent or let go.
  @MainActor static func resign() {
    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
  }

  // Whichever field holds the keyboard answers. An action carries one thing, here how tall that field is drawn.
  @MainActor static func bringFieldIntoSight(height: CGFloat) {
    UIApplication.shared.sendAction(#selector(UITextField.scrollIntoSight), to: nil, from: height as NSNumber, for: nil)
  }
}

private extension UITextField {
  // The list moves no farther than the field needs to stand whole, in the middle where the room is lower than that. A list
  // under a finger or still slowing down is left alone, and so is a field scrolled off it or behind the bar at its top.
  @objc func scrollIntoSight(_ height: NSNumber) {
    let holders = sequence(first: self as UIView, next: \.superview)
    guard let list = holders.lazy.compactMap({ $0 as? UIScrollView }).first, !list.isTracking, !list.isDecelerating else { return }

    let place = convert(bounds, to: list), covered = list.adjustedContentInset
    let belowTheBar = list.bounds.inset(by: UIEdgeInsets(top: covered.top, left: 0, bottom: 0, right: 0))
    guard belowTheBar.intersects(place) else { return }

    let hair: CGFloat = 1
    let room = list.bounds.inset(by: covered).height
    let drawn = min(max(bounds.height, height.doubleValue) + 2 * hair, room)
    list.scrollRectToVisible(place.insetBy(dx: 0, dy: (bounds.height - drawn) / 2), animated: !UIAccessibility.isReduceMotionEnabled)
  }
}

extension View {
  func roomTitle(_ title: String, subtitle: String?) -> some View { modifier(RoomTitle(title: title, subtitle: subtitle)) }
  func roomGlass(in shape: some Shape, interactive: Bool = false, floating: Bool = false, fill: Color? = nil) -> some View {
    modifier(RoomGlass(shape: shape, interactive: interactive, floating: floating, fill: fill))
  }
  @available(iOSApplicationExtension, unavailable)
  func reachBand(edge: BandEdge = .system, holdsField: Bool = false, keepsTypingInSight: CGFloat? = nil, @ViewBuilder _ band: () -> some View) -> some View {
    modifier(ReachBand(edge: edge, holdsField: holdsField, keepsTypingInSight: keepsTypingInSight, band: band()))
  }
  // A bar's items take the room's label colour; the accent stays with the page under the bar and with a confirmation.
  // The tint reaches the items declared before it, so it follows a screen's toolbar.
  func roomBar(_ room: RoomColors) -> some View { tint(room.ink) }
  // A menu's item heard with the line under its name, as iOS 26 says the two; iOS 18 gives VoiceOver the name alone.
  func heard(as name: String, over line: String?) -> some View {
    accessibilityLabel(Text(verbatim: line.map { "\(name), \($0)" } ?? name))
  }
  // A control of a room's bar or its foot, held at the size the system's bar items keep at every text size.
  func heldAtBarSize() -> some View { dynamicTypeSize(...DynamicTypeSize.large) }
  // The same, shown by its title and symbol in the Large Content Viewer on a long press at the accessibility sizes.
  func heldAtBarSize(_ largeContent: Label<Text, Image>) -> some View {
    heldAtBarSize().accessibilityShowsLargeContentViewer { largeContent }
  }
}

import SwiftUI

// Coach's composer in both rooms: attach, the words and Send in one glass capsule, a photo in the draft over them.
struct CoachCapsule<Draft: View, Attach: View, Words: View, Action: View>: View {
  let isTyping: Bool
  @ViewBuilder let draft: Draft
  @ViewBuilder let attach: Attach
  @ViewBuilder let words: Words
  @ViewBuilder let action: Action
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: 28, style: .continuous)
    VStack(alignment: .leading, spacing: 0) {
      draft
      CapsuleLayout(isStacked: isTyping) {
        attach
        words
        action
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading).roomGlass(in: shape).contentShape(shape)
    .animation(reduceMotion || !KeyboardProbe.ours ? nil : .spring(duration: 0.28, bounce: 0), value: isTyping)
  }
}

// One row at rest, the words over the controls while typing; the same three views move, so the field keeps its focus.
nonisolated struct CapsuleLayout: Layout {
  static let height: CGFloat = 56
  static let inset: CGFloat = 6
  static let wordsInset: CGFloat = 18

  // The room left at the composer's sides: while typing it is nearly as wide as the keyboard.
  static func margin(isTyping: Bool) -> CGFloat { isTyping ? RoomSpace.related : 20 }

  let isStacked: Bool

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    let words = subviews[1].sizeThatFits(ProposedViewSize(width: wordsWidth(in: width, subviews), height: nil)).height
    let controls = max(subviews[0].sizeThatFits(.unspecified).height, subviews[2].sizeThatFits(.unspecified).height)

    let height = isStacked ? words + controls + Self.inset : max(words, controls + 2 * Self.inset)
    return CGSize(width: width, height: height)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let foot = bounds.maxY - Self.inset
    subviews[0].place(at: CGPoint(x: bounds.minX + Self.inset, y: foot), anchor: .bottomLeading, proposal: .unspecified)
    subviews[2].place(at: CGPoint(x: bounds.maxX - Self.inset, y: foot), anchor: .bottomTrailing, proposal: .unspecified)

    let words = ProposedViewSize(width: wordsWidth(in: bounds.width, subviews), height: nil)
    guard !isStacked else {
      subviews[1].place(at: CGPoint(x: bounds.minX + Self.wordsInset, y: bounds.minY), anchor: .topLeading, proposal: words)
      return
    }

    let attach = subviews[0].sizeThatFits(.unspecified).width
    subviews[1].place(at: CGPoint(x: bounds.minX + Self.inset + attach, y: bounds.midY), anchor: .leading, proposal: words)
  }

  private func wordsWidth(in width: CGFloat, _ subviews: Subviews) -> CGFloat {
    guard !isStacked else { return max(0, width - 2 * Self.wordsInset) }
    let controls = subviews[0].sizeThatFits(.unspecified).width + subviews[2].sizeThatFits(.unspecified).width
    return max(0, width - controls - 2 * Self.inset)
  }
}

// Send and Stop: one 34 pt disc in the same 44 pt target, whose symbol changes in place.
struct CoachCapsuleAction: View {
  let title: LocalizedStringResource
  let symbol: String
  let fill: Color
  let ink: Color
  var isDimmed = false
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      Image(systemName: symbol).font(.subheadline.weight(.bold)).dynamicTypeSize(...DynamicTypeSize.xxxLarge).foregroundStyle(ink)
        .contentTransition(.symbolEffect(.replace)).frame(width: 34, height: 34).background(fill, in: Circle()).opacity(isDimmed ? 0.4 : 1)
        .frame(width: RoomSpace.minimumTarget, height: RoomSpace.minimumTarget).contentShape(Rectangle())
    }.buttonStyle(CapsulePress()).accessibilityLabel(Text(title))
  }
}

// A control that stands beside the capsule: a circle of the same glass, as tall as the capsule at rest.
struct CapsuleCircle: ButtonStyle {
  let ink: Color

  func makeBody(configuration: Configuration) -> some View {
    configuration.label.labelStyle(.iconOnly).font(.title3.weight(.medium)).foregroundStyle(ink)
      .frame(width: CapsuleLayout.height, height: CapsuleLayout.height).roomGlass(in: Circle(), interactive: true).contentShape(Circle())
      .scaleEffect(configuration.isPressed ? 0.97 : 1).animation(.easeOut(duration: 0.12), value: configuration.isPressed)
  }
}

struct CapsulePress: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.scaleEffect(configuration.isPressed ? 0.97 : 1).animation(.easeOut(duration: 0.12), value: configuration.isPressed)
  }
}

import SwiftUI

// The one band (Figma Gym · iOS 00.3): a message with at most one control, an accent action or the
// dismiss xmark. Where its host keys `roomMotion` on what it says, it rises on the system spring and leaves the way it
// came, a 200 ms fade with Reduce Motion; a band with a way to be dismissed also goes by a swipe down. It floats over the
// list it answers, so it stands on glass, never on a row's card.
//
// At accessibility sizes it stands whole where it fits (`bandLimit`). Where it does not, its sentence scrolls over the
// control, which stays in sight: a drag then reads the sentence, and the control alone sends the band away.
//
// In a column it takes what its neighbours leave it, so their keys and fields stand still as it comes and goes.
struct RoomTransient: View {
  let message: String
  let room: RoomColors
  var actionTitle: String?
  var actionSymbol: String?
  var actionIdentifier: String?
  var action: (() -> Void)?
  var dismiss: (() -> Void)?
  // The band's type, and the weight of its action word where a room draws it heavier than the message.
  var type = Font.footnote
  var actionWeight: Font.Weight?
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.bandLimit) private var limit
  @State private var reading = Reading()
  // The fade at the foot of a sentence that scrolls reaches into the last line in sight wherever the cut falls, so that line
  // never reads as the sentence's end.
  @ScaledMetric(relativeTo: .footnote) private var halfLine: CGFloat = 10
  @GestureState(resetTransaction: Transaction(animation: .spring)) private var pull: CGFloat = 0

  // How much of a sentence that may scroll is in sight. It decides the fade and the swipe, and never a height: the band would
  // answer to its own answer.
  struct Reading: Equatable {
    var scrolls = false
    var follows = false

    init() {}

    init(_ place: ScrollGeometry) {
      scrolls = place.contentSize.height > place.containerSize.height + 1
      follows = place.contentSize.height > place.visibleRect.maxY + 1
    }
  }

  var body: some View {
    let motion = RoomMotion.animation(reduceMotion: reduceMotion)
    let reads = typeSize.isAccessibilitySize && reading.scrolls
    Group {
      if typeSize.isAccessibilitySize { CappedHeight(limit: limit) { card(motion) } } else { card(motion) }
    }.offset(y: pull)
      .gesture(swipe(motion), isEnabled: dismiss != nil && !reads)
      .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
      .layoutPriority(-1)
  }

  private func card(_ motion: Animation) -> some View {
    let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: RoomSpace.small))
      : AnyLayout(HStackLayout(spacing: RoomSpace.related))
    return layout {
      if typeSize.isAccessibilitySize {
        CappedHeight {
          ScrollView { sentence }.scrollBounceBehavior(.basedOnSize)
            .onScrollGeometryChange(for: Reading.self) { Reading($0) } action: { reading = $1 }
            .modifier(FadedEdge(edge: .bottom, height: halfLine, shown: reading.follows))
        }.accessibilityElement().accessibilityLabel(message).accessibilityAddTraits(.isStaticText)
      } else { sentence }
      if let action {
        Button { withAnimation(motion, action) } label: {
          Group {
            if let actionSymbol {
              Image(systemName: actionSymbol).foregroundStyle(room.inkDim).accessibilityLabel(actionTitle ?? String(localized: "Dismiss"))
            } else { Text(actionTitle ?? String(localized: "Dismiss")).fontWeight(actionWeight).foregroundStyle(room.accent) }
          }.fixedSize(horizontal: false, vertical: true)
            .frame(minWidth: RoomSpace.minimumTarget, minHeight: RoomSpace.minimumTarget)
            .contentShape(Rectangle())
        }.buttonStyle(.plain)
          .accessibilityIdentifier(actionIdentifier ?? "transient-action")
      }
    }.font(type)
      .padding(.horizontal, RoomSpace.inset).padding(.vertical, RoomSpace.small)
      .frame(minHeight: RoomSpace.minimumTarget)
      .roomGlass(in: .card, floating: true)
      .contentShape(.card)
      .accessibilityElement(children: .contain)
      .padding(.horizontal, RoomSpace.inset).padding(.vertical, RoomSpace.small)
  }

  private var sentence: some View {
    Text(message).foregroundStyle(room.ink).fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity, alignment: .leading)
  }

  // A pull down past half a minimum target, or a flick that would carry it past a whole one, sends the band away.
  func swipe(_ motion: Animation) -> some Gesture {
    DragGesture(minimumDistance: RoomSpace.related, coordinateSpace: .global)
      .updating($pull) { drag, pull, _ in pull = max(0, drag.translation.height) }
      .onEnded { drag in
        guard drag.translation.height > RoomSpace.minimumTarget / 2 || drag.predictedEndTranslation.height > RoomSpace.minimumTarget else { return }
        withAnimation(motion) { dismiss?() }
      }
  }
}

extension EnvironmentValues {
  // The most a band at the foot of a screen takes at accessibility sizes (`ReachBand`).
  @Entry var bandLimit = CGFloat.infinity
}

// As tall as its content, up to a limit and to the height it is offered: a scroll view in it is no taller than its words.
struct CappedHeight: Layout {
  var limit = CGFloat.infinity

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let content = subviews.first else { return .zero }
    let whole = content.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
    let offered = content.sizeThatFits(ProposedViewSize(width: proposal.width, height: min(proposal.height ?? .infinity, limit)))
    return CGSize(width: offered.width, height: min(whole.height, offered.height))
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
  }
}

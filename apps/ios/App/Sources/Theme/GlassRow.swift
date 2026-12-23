import SwiftUI

// A foot's row of glass shapes, which iOS 26 draws as one so that they change into each other, and the way a screen grows out
// of one of its buttons. The container draws its shapes itself, and a zoom told to start from a button in it starts from the
// middle of the screen. So the button says where it stands (`zoomDoor`), and the row lays the zoom's source exactly there,
// behind the glass and outside the container. The source draws the faintest it can, since a view that draws nothing is not
// found either; it takes no touch and is no element for VoiceOver.
struct GlassRow<Row: View>: View {
  @ViewBuilder let row: Row

  var body: some View {
    joined.backgroundPreferenceValue(ZoomDoor.Key.self) { door in
      GeometryReader { space in
        if let door {
          let frame = space[door.bounds]
          RoomColors.unseen.matchedTransitionSource(id: door.id, in: door.zoom)
            .frame(width: frame.width, height: frame.height).offset(x: frame.minX, y: frame.minY)
        }
      }.allowsHitTesting(false).accessibilityHidden(true)
    }
  }

  @ViewBuilder private var joined: some View {
    if #available(iOS 26.0, *) { GlassEffectContainer(spacing: RoomSpace.related) { row } }
    else { row }
  }
}

// The one button of a row that a screen grows out of: the zoom's own name for it, and where in the row it stands.
struct ZoomDoor {
  let id: AnyHashable
  let zoom: Namespace.ID
  let bounds: Anchor<CGRect>

  struct Key: PreferenceKey {
    static var defaultValue: ZoomDoor? { nil }
    static func reduce(value: inout ZoomDoor?, nextValue: () -> ZoomDoor?) { value = value ?? nextValue() }
  }
}

extension View {
  func zoomDoor(id: some Hashable, in zoom: Namespace.ID) -> some View {
    anchorPreference(key: ZoomDoor.Key.self, value: .bounds) { ZoomDoor(id: AnyHashable(id), zoom: zoom, bounds: $0) }
  }
}

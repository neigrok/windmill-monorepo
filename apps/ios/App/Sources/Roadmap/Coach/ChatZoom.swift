import SwiftUI

// The zoom between a foot's Ask Coach and the chat it opens (Roadmap · iOS F.11): the page grows out of the button and goes
// back into it, whatever the button says or how it is drawn by then. Where the button has gone meanwhile the system sends
// the page to the middle of the screen it returns to, and with Reduce Motion it fades the two into each other.

// The foot a chat is opened from: the Board's or the Graph's, one place in each room on the stack, or a step's page's.
struct ChatFoot: Hashable {
  let depth: Int
  let step: String?
}

extension EnvironmentValues {
  // Where the stack's zooms find their buttons; none on a stack that opens no chat.
  @Entry var chatZoom: Namespace.ID?
}

struct OpensChat: ViewModifier {
  let foot: ChatFoot
  @Environment(\.chatZoom) private var zoom

  @ViewBuilder func body(content: Content) -> some View {
    if let zoom { content.zoomDoor(id: foot, in: zoom) } else { content }
  }
}

struct GrowsFromFoot: ViewModifier {
  let foot: ChatFoot
  @Environment(\.chatZoom) private var zoom

  @ViewBuilder func body(content: Content) -> some View {
    if let zoom, KeyboardProbe.ours { content.navigationTransition(.zoom(sourceID: foot, in: zoom)) } else { content }
  }
}

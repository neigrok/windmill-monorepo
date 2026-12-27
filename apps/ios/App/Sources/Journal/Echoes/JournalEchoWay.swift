import SwiftUI
import DomainKit

// The way an echo takes across the canvas, to its passage or to the page the trail goes back to.
extension JournalScreen {
  // A finger on the canvas has it, and another way ends this one.
  func follow(_ destination: JournalEchoDestination, by scroll: ScrollViewProxy) {
    guard !canvas.isHeld, let place = place(of: destination) else { return }
    bring(place, to: place == .today ? .bottom : .center, by: scroll, .easeInOut(duration: 0.35)) { focus(destination) }
  }

  func place(of destination: JournalEchoDestination) -> CanvasPlace? {
    guard let day = LocalDay(destination.day) else { return nil }
    if day == model.editorDay { return .today }
    return model.echoBodies[destination.day].flatMap { destination.passage(in: $0) }.map { .passage($0, on: day) } ?? .page(day)
  }

  // VoiceOver follows the canvas to the page.
  func focus(_ destination: JournalEchoDestination) {
    if echoDestination == destination && validEchoDestination(destination) { echoFocus = destination.day }
  }
}

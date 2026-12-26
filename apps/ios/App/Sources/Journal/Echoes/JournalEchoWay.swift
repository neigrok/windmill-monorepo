import SwiftUI

// The way an echo takes across the canvas, to its passage or to the page the trail goes back to.
extension JournalScreen {
  // Every page has its place from the start, so one step leads there once the page has laid the echo out, a second and more on a
  // busy phone: a glide to a page near the screen, a cut to one far from it. A page that comes in above meanwhile moves the place, so
  // the glide's end is taken once more. A finger on the canvas ends the way.
  func follow(_ destination: JournalEchoDestination, by scroll: ScrollViewProxy) async throws {
    let isToday = destination.day == model.editorDay.text, takes = canvas.takes
    for _ in 0..<60 where !isToday && echoLaidOut != destination { try await Task.sleep(for: .milliseconds(17)) }
    guard isToday || echoLaidOut == destination, !canvas.isHeld, canvas.takes == takes else { return }

    let place = isToday ? Self.today : destination.text == nil ? Self.place(of: destination.day) : EarlierPage.passagePlace
    let edge = isToday ? UnitPoint.bottom : .center
    let isNear = isToday || canvas.near?.contains { $0.text == destination.day } == true
    bring(place, to: edge, by: scroll, isNear ? .easeInOut(duration: 0.35) : nil) {
      if canvas.takes == takes { scroll.scrollTo(place, anchor: edge) }
      focus(destination)
    }
  }

  // VoiceOver follows the canvas to the page.
  func focus(_ destination: JournalEchoDestination) {
    if echoDestination == destination && validEchoDestination(destination) { echoFocus = destination.day }
  }
}

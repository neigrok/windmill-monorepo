import SwiftUI

// The way an echo takes across the canvas, to its passage or to the page the trail goes back to.
extension JournalScreenOf10 {
  // Today's page and a mounted one are laid out, so the canvas glides there. The lazy stack does not mount a page far from the
  // screen and only guesses the heights of the pages between, which can leave any single step beside it. So the canvas goes there at
  // once, without motion, a step a frame: from page to page until this one is mounted, then to its place until three frames find
  // the canvas at rest. A finger on the canvas ends the way, and so do sixty steps.
  func follow(_ destination: JournalEchoDestination, by scroll: ScrollViewProxy) async throws {
    let frame = Duration.milliseconds(17), isToday = destination.day == model.editorDay.text
    let place = isToday ? Self.today : destination.text == nil ? Self.place(of: destination.day) : EarlierPageOf10.passagePlace

    // A mounted page answers within a frame or two. Where every page is mounted the canvas waits for it, a second and more on a busy
    // phone, and takes no step.
    let patience = EarlierPagesOf10.mountsOnlyNearby ? 3 : 60
    for _ in 0..<patience where !isToday && echoLaidOut != destination { try await Task.sleep(for: frame) }
    if isToday || echoLaidOut == destination {
      return bring(place, to: isToday ? .bottom : .center, by: scroll, .easeInOut(duration: 0.35)) { focus(destination) }
    }

    let pages = model.earlierPages.map { Self.place(of: $0.day.text) }
    guard EarlierPagesOf10.mountsOnlyNearby, let page = pages.firstIndex(of: Self.place(of: destination.day)) else { return }
    var steps = PageStepsOf10(to: page), rested = 0
    for _ in 0..<60 where rested < 3 {
      if canvas.phase == .tracking || canvas.phase == .interacting { return }
      let stood = canvas.place, laidOut = echoLaidOut == destination
      if laidOut {
        bring(place, to: .center, by: scroll, nil)
      } else {
        let nearest = canvas.shown.compactMap(pages.firstIndex).min { abs($0 - page) < abs($1 - page) }
        bring(pages[steps.next(from: nearest ?? pages.count)], to: .top, by: scroll, nil)
      }

      try await Task.sleep(for: frame)
      rested = laidOut && canvas.place == stood ? rested + 1 : 0
    }
    if echoLaidOut == destination { focus(destination) }
  }

  // VoiceOver follows the canvas to the page.
  func focus(_ destination: JournalEchoDestination) {
    if echoDestination == destination && validEchoDestination(destination) { echoFocus = destination.day }
  }
}

// The steps to a page by its place in the journal's order, the first of them to the page itself. Where a step has brought it no
// nearer, the same step again would move nothing: the next goes half as far, down to the page next door, which has a sure place.
struct PageStepsOf10 {
  let goal: Int
  var reach = Int.max
  var left = Int.max

  init(to goal: Int) { self.goal = goal }

  mutating func next(from nearest: Int) -> Int {
    let distance = abs(goal - nearest)
    if distance >= left { reach = max(1, min(reach, distance) / 2) }
    left = distance
    return nearest + min(reach, distance) * (goal - nearest).signum()
  }
}

// Where the canvas stands, the earlier pages it shows and what moves it. A plain reference, so a scroll draws nothing anew.
@MainActor final class CanvasStandOf10 {
  var place = CGRect.zero
  var shown: [String] = []
  var phase = ScrollPhase.idle
}

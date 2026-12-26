import SwiftUI
import UIKit
import Synchronization



// Where an earlier page stands, in points from the top of the pages.
nonisolated struct PagePlace: Equatable, Sendable {
  let day: LocalDay
  let top: CGFloat
  let bottom: CGFloat
}

// The pages one under another, each in its room, which its content alone decides: so a page is as tall away from the screen as on it,
// and none is asked for its size. It leaves word of where it has put them.
nonisolated struct PageStack: Layout {
  final class Places: Sendable {
    private let held = Mutex<[PagePlace]>([])
    var last: [PagePlace] { held.withLock { $0 } }

    func tell(_ pages: [PagePlace]) { held.withLock { $0 = pages } }
  }
  // The room each page was last measured at.
  typealias Measured = [LocalDay: (room: PageRoom, width: CGFloat, height: CGFloat)]

  let rooms: [PageRoom]
  let places: Places

  func makeCache(subviews: Subviews) -> Measured { [:] }
  func updateCache(_ measured: inout Measured, subviews: Subviews) {}

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Measured) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    return CGSize(width: width, height: placed(in: width, &cache).last?.bottom ?? 0)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Measured) {
    let pages = placed(in: bounds.width, &cache)
    for (page, subview) in zip(pages, subviews) {
      subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + page.top), proposal: ProposedViewSize(width: bounds.width, height: page.bottom - page.top))
    }
    places.tell(pages)
  }

  private func placed(in width: CGFloat, _ measured: inout Measured) -> [PagePlace] {
    var top: CGFloat = 0
    return rooms.map { room in
      if measured[room.day].map({ $0.width != width || $0.room != room }) ?? true { measured[room.day] = (room, width, room.height(in: width)) }
      let page = PagePlace(day: room.day, top: top, bottom: top + measured[room.day]!.height)
      top = page.bottom + JournalScreen.pageSpacing
      return page
    }
  }
}

// Whether one page is near the screen. Each page watches its own, so a page that comes near draws no other again.
@MainActor @Observable final class PageNearness {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  fileprivate(set) var isNear = false
}

// Where the canvas stands over its pages: which of them are near the screen, and the page being read, which stays where the reader
// has it while pages come in, grow or go above it. The end of the canvas is SwiftUI's to keep (`defaultScrollAnchor`). A plain
// reference, so a scroll draws nothing anew.
@MainActor final class CanvasStand {
  private enum Read { case today, earlier(LocalDay) }

  // The pages within a screen of what shows and the next one on either side, so whoever reads on from page to page always comes to one
  // that is mounted.
  private(set) var near: Set<LocalDay> = []
  private var nearness: [LocalDay: PageNearness] = [:]
  let places = PageStack.Places()
  // How often the canvas has been taken, by a finger or by a way to a place. Each ends the way the canvas was on.
  private(set) var taken = 0
  var phase = ScrollPhase.idle { didSet { if isHeld { take() } } }
  fileprivate weak var ground: CanvasGround.Ground?
  // The page being read, today's under all the others included, unless the canvas is at its end.
  private var read: Read?
  // What shows of the canvas.
  private var shown = CGRect.zero
  // The places the canvas last stood over, and where.
  private var stoodOver: [PagePlace] = []
  private var stoodAt: CGFloat = 0

  var isHeld: Bool { phase == .tracking || phase == .interacting }

  @discardableResult func take() -> Int {
    taken += 1
    return taken
  }

  func nearness(of day: LocalDay) -> PageNearness {
    if let known = nearness[day] { return known }
    let first = PageNearness()
    nearness[day] = first
    return first
  }

  func scrolled(to shown: CGRect) {
    self.shown = shown
    ground?.setNeedsLayout()
  }

  // The canvas has scrolled, or its pages have come to other places. The page being read is held first, so the pages near the screen
  // are those around the reader, not those an older page would have pushed there.
  fileprivate func stands(in scroll: UIScrollView?) {
    let pages = places.last
    if let scroll { hold(pages, in: scroll) }
    mount(pages)
  }

  // The canvas goes with the page being read, in the same frame. One grown too short for where it stood is at its end by now, SwiftUI's
  // doing, so it goes from where it stood.
  private func hold(_ pages: [PagePlace], in scroll: UIScrollView) {
    let covered = scroll.adjustedContentInset, came = scroll.contentOffset.y
    var isAtEnd: Bool { scroll.contentOffset.y + scroll.bounds.height - covered.bottom > scroll.contentSize.height - 1 }
    if pages != stoodOver, let read, let stood = top(of: read, in: stoodOver), let stands = top(of: read, in: pages), stands != stood {
      scroll.contentOffset.y = (isAtEnd ? stoodAt : scroll.contentOffset.y) + stands - stood
    }
    (stoodOver, stoodAt) = (pages, scroll.contentOffset.y)
    shown.origin.y += stoodAt - came

    let top = stoodAt + covered.top - JournalScreen.canvasTop
    read = isAtEnd ? nil : pages.first { $0.bottom > top }.map { .earlier($0.day) } ?? .today
  }

  private func mount(_ pages: [PagePlace]) {
    let shown = shown.offsetBy(dx: 0, dy: -JournalScreen.canvasTop).insetBy(dx: 0, dy: -shown.height)
    let first = pages.firstIndex { $0.bottom > shown.minY } ?? pages.count
    let last = pages.lastIndex { $0.top < shown.maxY } ?? -1
    let near = Set(pages[max(0, first - 1)..<min(pages.count, last + 2)].map(\.day))
    withTransaction(\.disablesAnimations, true) {
      for day in near.subtracting(self.near) { nearness(of: day).isNear = true }
      for day in self.near.subtracting(near) { nearness(of: day).isNear = false }
    }
    self.near = near
  }

  private func top(of page: Read, in pages: [PagePlace]) -> CGFloat? {
    switch page {
    case .today: pages.last.map { $0.bottom + JournalScreen.pageSpacing } ?? 0
    case .earlier(let day): pages.first { $0.day == day }?.top
    }
  }
}

// Lies under the pages, so it is laid out in the same frame as they are, and finds the scroll view they are in. Where there is none
// to find, pages that come in move the page being read, and nothing else is lost.
struct CanvasGround: UIViewRepresentable {
  final class Ground: UIView {
    let canvas: CanvasStand

    init(_ canvas: CanvasStand) {
      self.canvas = canvas
      super.init(frame: .zero)
      isUserInteractionEnabled = false
      canvas.ground = self
    }
    required init?(coder: NSCoder) { nil }

    var scroll: UIScrollView? {
      var above = superview
      while above != nil && !(above is UIScrollView) { above = above?.superview }
      return above as? UIScrollView
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      canvas.stands(in: scroll)
    }
  }

  let canvas: CanvasStand

  func makeUIView(context: Context) -> Ground { Ground(canvas) }
  func updateUIView(_ ground: Ground, context: Context) {}
}

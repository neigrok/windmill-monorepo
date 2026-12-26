import SwiftUI
import UIKit
import Synchronization
import DomainKit
import SyncObservation

// Where an earlier page stands, in points from the top of the pages.
nonisolated struct PagePlace: Equatable, Sendable {
  let day: LocalDay
  let top: CGFloat
  let bottom: CGFloat
}

// The pages one under another, which leaves word of where it has put each of them.
nonisolated struct PageStack: Layout {
  final class Places: Sendable {
    let last = Mutex<[PagePlace]>([])
  }

  let days: [LocalDay]
  let spacing: CGFloat
  let places: Places

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width, page = ProposedViewSize(width: width, height: nil)
    let heights = subviews.reduce(0) { $0 + $1.sizeThatFits(page).height }
    return CGSize(width: width, height: heights + spacing * CGFloat(max(0, subviews.count - 1)))
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let page = ProposedViewSize(width: bounds.width, height: nil)
    var y: CGFloat = 0, placed: [PagePlace] = []
    for (day, subview) in zip(days, subviews) {
      subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + y), proposal: page)
      placed.append(PagePlace(day: day, top: y, bottom: y + subview.sizeThatFits(page).height))
      y = placed[placed.count - 1].bottom + spacing
    }
    places.last.withLock { $0 = placed }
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

  func scrolled(to geometry: ScrollGeometry) {
    let top = geometry.contentOffset.y - JournalScreen.canvasTop, screen = geometry.containerSize.height
    let pages = places.last.withLock { $0 }
    let first = pages.firstIndex { $0.bottom > top - screen } ?? pages.count
    let last = pages.lastIndex { $0.top < top + 2 * screen } ?? -1
    let near = Set(pages[max(0, first - 1)..<min(pages.count, last + 2)].map(\.day))
    withTransaction(\.disablesAnimations, true) {
      for day in near.subtracting(self.near) { nearness(of: day).isNear = true }
      for day in self.near.subtracting(near) { nearness(of: day).isNear = false }
    }
    self.near = near
    ground?.setNeedsLayout()
  }

  // The canvas has scrolled, or its pages have come to other places: then it goes with the page being read, in the same frame. A
  // canvas grown too short for where it stood is at its end by now, SwiftUI's doing, so it goes from where it stood.
  fileprivate func stands(in scroll: UIScrollView) {
    let pages = places.last.withLock { $0 }, covered = scroll.adjustedContentInset
    var isAtEnd: Bool { scroll.contentOffset.y + scroll.bounds.height - covered.bottom > scroll.contentSize.height - 1 }
    if pages != stoodOver, let read, let stood = top(of: read, in: stoodOver), let stands = top(of: read, in: pages), stands != stood {
      scroll.contentOffset.y = (isAtEnd ? stoodAt : scroll.contentOffset.y) + stands - stood
    }
    (stoodOver, stoodAt) = (pages, scroll.contentOffset.y)

    let top = stoodAt + covered.top - JournalScreen.canvasTop
    read = isAtEnd ? nil : pages.first { $0.bottom > top }.map { .earlier($0.day) } ?? .today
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
      if let scroll { canvas.stands(in: scroll) }
    }
  }

  let canvas: CanvasStand

  func makeUIView(context: Context) -> Ground { Ground(canvas) }
  func updateUIView(_ ground: Ground, context: Context) {}
}

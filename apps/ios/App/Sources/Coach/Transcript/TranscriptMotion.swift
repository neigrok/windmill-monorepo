import Foundation

// A row easing to a new height from the height and speed it has now, no faster than the eye follows a line of text.
nonisolated struct RowGrowth: Equatable, Sendable {
  static let shortest: TimeInterval = 0.22
  static let longest: TimeInterval = 0.55
  static let topSpeed: CGFloat = 1_080
  // The most a frame's movement differs from the last one's, in points at 60 Hz.
  static let frameChange: CGFloat = 1.5

  private(set) var target: CGFloat
  private let scale: CGFloat
  private var exact: CGFloat
  private var speed: CGFloat = 0
  private var from: CGFloat = 0
  private var startSpeed: CGFloat = 0
  private var elapsed: TimeInterval = 0
  private var duration: TimeInterval = 0

  init(from height: CGFloat, to target: CGFloat, scale: CGFloat) {
    self.exact = height
    self.target = target
    self.scale = scale
    retarget(target)
  }

  // Whole pixels, as the list itself moves by, so the rows under this one never tremble against it.
  var height: CGFloat { (exact * scale).rounded() / scale }

  var isFinished: Bool { elapsed >= duration }

  mutating func retarget(_ target: CGFloat) {
    let distance = target - exact
    let eased = min(max((1 / 60) * sqrt(6 * abs(distance) / Self.frameChange), Self.shortest), Self.longest)

    self.target = target
    from = exact
    elapsed = 0
    duration = max(eased, 1.5 * abs(distance) / Self.topSpeed)

    // A target behind the motion starts from rest; one ahead is never passed.
    let continues = speed * distance > 0
    if continues { duration = max(min(duration, 3 * distance / speed), 1 / 120) }
    startSpeed = continues ? speed : 0
  }

  mutating func advance(by frame: TimeInterval) {
    elapsed += frame

    guard !isFinished else {
      exact = target
      speed = 0
      return
    }

    let part = CGFloat(elapsed / duration)
    let span = target - from
    let lead = startSpeed * duration
    exact = max(0, from + lead * part * (1 - part) * (1 - part) + span * part * part * (3 - 2 * part))
    speed = (lead * (1 - 4 * part + 3 * part * part) + span * 6 * part * (1 - part)) / duration
  }
}

// Jump to latest: one glide of a fixed length, however far the end is, that always lands on the end as it is now.
nonisolated struct JumpGlide: Equatable, Sendable {
  enum Curve: Equatable, Sendable {
    case fromRest
    // Out of a cut to just above the end: fastest at once.
    case fromCut
  }

  static let duration: TimeInterval = 0.5
  // An end within this many screens is glided to all the way; a farther one is cut to `lead` screens above first.
  static let reach: CGFloat = 2.5
  static let lead: CGFloat = 1.5
  static let stiffness = 7.0

  let curve: Curve
  // Finer than the pixels the list moves by, so the last steps neither stall nor hop.
  private(set) var position: CGFloat
  private var elapsed: TimeInterval = 0

  init(curve: Curve, from position: CGFloat) {
    self.curve = curve
    self.position = position
  }

  var isFinished: Bool { elapsed >= Self.duration }

  // Covers this frame's share of the way still left to the end.
  mutating func advance(by frame: TimeInterval, toward end: CGFloat) {
    let before = covered(elapsed / Self.duration)
    elapsed += frame

    guard !isFinished else {
      position = end
      return
    }

    position += (end - position) * CGFloat((covered(elapsed / Self.duration) - before) / (1 - before))
  }

  private func covered(_ part: Double) -> Double {
    switch curve {
    case .fromRest:
      let settled = 1 - (1 + Self.stiffness) * exp(-Self.stiffness)
      return (1 - (1 + Self.stiffness * part) * exp(-Self.stiffness * part)) / settled
    case .fromCut: return 1 - pow(1 - part, 4)
    }
  }
}

// A question on its way from the composer to its place: it slows into it and never passes it.
nonisolated struct SendFlight: Equatable, Sendable {
  static let pace = 14.0
  static let duration: TimeInterval = 0.65
  static let appearing: TimeInterval = 0.12

  let row: String
  // Where on screen it left from.
  let start: CGFloat
  private var elapsed: TimeInterval = 0

  init(row: String, from start: CGFloat) {
    self.row = row
    self.start = start
  }

  var isFinished: Bool { elapsed >= Self.duration }
  var opacity: Double { min(1, elapsed / Self.appearing) }

  mutating func advance(by frame: TimeInterval) { elapsed += frame }

  // Where on screen it stands now, on its way to `place`.
  func position(toward place: CGFloat) -> CGFloat {
    guard !isFinished else { return place }
    let left = (1 + Self.pace * elapsed) * exp(-Self.pace * elapsed)
    return place + (start - place) * CGFloat(left)
  }
}

// Room kept under a finger as the keyboard leaves: the words stay with the finger and ride down after the composer.
nonisolated struct HeldRoom: Equatable, Sendable {
  static let pace = 18.0

  private(set) var height: CGFloat = 0
  private var speed = 0.0

  // The composer's top fell by `distance` under the finger, or rose. A reader stands in no more room than `standing`.
  mutating func footFell(by distance: CGFloat, standing: CGFloat) {
    height = min(max(0, height + distance), max(0, standing))
  }

  // One frame of the ride, and how far down it takes the reader. Room they scrolled out of goes without moving them.
  mutating func advance(by frame: TimeInterval, standing: CGFloat) -> CGFloat {
    let held = min(height, max(0, standing))
    let decay = exp(-Self.pace * frame)
    let push = speed + Self.pace * Double(held)
    let left = CGFloat((Double(held) + push * frame) * decay)

    speed = (speed - Self.pace * push * frame) * decay
    height = left
    if left < 0.5 { self = HeldRoom() }
    return held - height
  }
}

// Whether the reader follows the end, where new text arrives, or browses, where only their own hand moves the view.
nonisolated struct ReaderPlace: Equatable, Sendable {
  enum Mode: Equatable, Sendable {
    case following
    case browsing
  }

  // A drag this far from where it began, or from the end, leaves the end; one heading back lands on the end from as far.
  static let leaveDistance: CGFloat = 120
  static let restDistance: CGFloat = 1
  // A reader who comes to rest this near the end, or this near where their drag left it, is still there.
  static let returnDistance: CGFloat = 44

  private(set) var mode = Mode.following
  private(set) var showsJump = false
  private var dragStart: CGFloat?
  private var draggedTo: CGFloat?
  private var isReturning = false
  private var isLanding = false

  mutating func beganDrag(at offset: CGFloat) {
    dragStart = mode == .following ? offset : nil
    draggedTo = offset
    isReturning = false
    isLanding = false
  }

  // A reader who reaches the end follows from that moment, though the hand still holds the list and more text comes.
  mutating func dragged(to offset: CGFloat, end: CGFloat) {
    if let draggedTo, offset != draggedTo { isReturning = offset > draggedTo }
    draggedTo = offset

    guard end - offset > Self.restDistance else {
      mode = .following
      showsJump = false
      dragStart = offset
      return
    }

    let travelled = dragStart.map { $0 - offset } ?? (end - offset)
    guard travelled > Self.leaveDistance else { return }
    mode = .browsing
    showsJump = true
  }

  // The list moved with what it shows, not by the hand.
  mutating func carried(by shift: CGFloat) {
    dragStart = dragStart.map { $0 + shift }
    draggedTo = draggedTo.map { $0 + shift }
  }

  // The hand let go and the list would coast to `rest`: where it lands, which is the end for a reader back by it.
  mutating func released(toward rest: CGFloat, end: CGFloat) -> CGFloat {
    let reach = isReturning ? Self.leaveDistance : Self.returnDistance
    isLanding = away(at: rest, end: end) <= reach
    return isLanding ? max(rest, end) : rest
  }

  // At rest the reader follows from the end or close by it, and browses anywhere else.
  mutating func settled(at offset: CGFloat, end: CGFloat) {
    let isBack = isLanding || away(at: offset, end: end) <= Self.returnDistance
    if isBack { returned() } else { left() }
  }

  mutating func left() {
    self = ReaderPlace()
    mode = .browsing
    showsJump = true
  }

  mutating func returned() {
    self = ReaderPlace()
  }

  // Text that came under a following reader's finger put the end farther off, not the reader.
  private func away(at offset: CGFloat, end: CGFloat) -> CGFloat {
    min(end - offset, dragStart.map { $0 - offset } ?? .infinity)
  }
}

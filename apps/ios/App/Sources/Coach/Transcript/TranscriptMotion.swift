import Foundation

// A row easing to a new height from the height and speed it has now, no faster than the eye follows a line of text.
nonisolated struct RowGrowth: Equatable, Sendable {
  static let shortest: TimeInterval = 0.22
  static let longest: TimeInterval = 0.55
  static let topSpeed: CGFloat = 1_080
  // The most a frame's movement differs from the last one's, in points at 60 Hz.
  static let frameChange: CGFloat = 1.5

  private(set) var height: CGFloat
  private(set) var target: CGFloat
  private var speed: CGFloat = 0
  private var from: CGFloat = 0
  private var startSpeed: CGFloat = 0
  private var elapsed: TimeInterval = 0
  private var duration: TimeInterval = 0

  init(from height: CGFloat, to target: CGFloat) {
    self.height = height
    self.target = target
    retarget(target)
  }

  var isFinished: Bool { elapsed >= duration }

  mutating func retarget(_ target: CGFloat) {
    let distance = target - height
    let eased = min(max((1 / 60) * sqrt(6 * abs(distance) / Self.frameChange), Self.shortest), Self.longest)

    self.target = target
    from = height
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
      height = target
      speed = 0
      return
    }

    let part = CGFloat(elapsed / duration)
    let span = target - from
    let lead = startSpeed * duration
    height = max(0, from + lead * part * (1 - part) * (1 - part) + span * part * part * (3 - 2 * part))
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
  private var elapsed: TimeInterval = 0

  init(curve: Curve) {
    self.curve = curve
  }

  var isFinished: Bool { elapsed >= Self.duration }

  // The share of the way still left that this frame covers.
  mutating func advance(by frame: TimeInterval) -> CGFloat {
    let before = covered(elapsed / Self.duration)
    elapsed += frame
    guard !isFinished else { return 1 }
    return CGFloat((covered(elapsed / Self.duration) - before) / (1 - before))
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

// Whether the reader follows the end, where new text arrives, or browses, where only their own hand moves the view.
nonisolated struct ReaderPlace: Equatable, Sendable {
  enum Mode: Equatable, Sendable {
    case following
    case browsing
  }

  // A drag this far from where it began, or from the end, leaves the end.
  static let leaveDistance: CGFloat = 120
  static let restDistance: CGFloat = 1
  // A reader who comes to rest this near the end has come back to it.
  static let returnDistance: CGFloat = 44

  private(set) var mode = Mode.following
  private(set) var showsJump = false
  private var dragStart: CGFloat?

  mutating func beganDrag(at offset: CGFloat) {
    dragStart = mode == .following ? offset : nil
  }

  mutating func dragged(to offset: CGFloat, end: CGFloat) {
    let travelled = dragStart.map { $0 - offset } ?? (end - offset)

    if end - offset <= Self.restDistance {
      showsJump = false
    } else if travelled > Self.leaveDistance {
      mode = .browsing
      showsJump = true
    }
  }

  // At rest the reader follows from the end or close by it; text that came under a finger that went nowhere keeps them there.
  mutating func settled(at offset: CGFloat, end: CGFloat) {
    let travelled = dragStart.map { $0 - offset } ?? (end - offset)
    let stays = mode == .following && dragStart != nil && travelled <= Self.restDistance

    mode = stays || end - offset <= Self.returnDistance ? .following : .browsing
    showsJump = mode == .browsing
    dragStart = nil
  }

  mutating func left() {
    self = ReaderPlace()
    mode = .browsing
    showsJump = true
  }

  mutating func returned() {
    self = ReaderPlace()
  }
}

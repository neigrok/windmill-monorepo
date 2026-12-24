import QuartzCore
import SyncEngine

// How long a switch of rooms keeps the person waiting: from the tap to the display's first tick after the run loop has
// drawn and committed the new room, which is when the switch is told. Each switch is told once, in the order they were made.
// One left before its frame, for another room or as the app leaves the screen, is told then, with no duration.
@MainActor final class RoomSwitchTimer: NSObject {
  private let telemetry: any Telemetry
  private var waiting: (room: AppModel.Room, tapped: CFTimeInterval)?
  private var resting: CFRunLoopObserver?
  private var link: CADisplayLink?

  init(telemetry: any Telemetry) { self.telemetry = telemetry }

  func began(_ room: AppModel.Room) {
    left()
    waiting = (room, CACurrentMediaTime())
    // The run loop rests after everything else has run in its turn, the commit of what the tap changed too.
    resting = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, false, .max) { [weak self] _, _ in
      MainActor.assumeIsolated { self?.awaitFrame() }
    }
    CFRunLoopAddObserver(CFRunLoopGetMain(), resting, .commonModes)
  }

  func left() { tell(durationMs: nil) }

  private func awaitFrame() {
    link = CADisplayLink(target: self, selector: #selector(frame))
    link?.add(to: .main, forMode: .common)
  }

  @objc private func frame() {
    guard let waiting else { return }
    tell(durationMs: Int64((CACurrentMediaTime() - waiting.tapped) * 1_000))
  }

  private func tell(durationMs: Int64?) {
    guard let room = waiting?.room else { return }
    waiting = nil
    if let resting { CFRunLoopRemoveObserver(CFRunLoopGetMain(), resting, .commonModes) }
    resting = nil
    link?.invalidate()
    link = nil
    telemetry.event("room_switched", properties: ["room": room.rawValue], durationMs: durationMs)
  }
}

import AVFAudio
import SyncEngine
import Synchronization

// Why a capture stopped: the closed set a take's driver reads to end its take (journal-talk.md §5.4).
nonisolated enum CaptureStop: Error, Equatable {
  // Its owner stopped it.
  case stopped
  // The system took the microphone: a call, an alarm, the assistant.
  case interrupted
  // The microphone's device went away, as earbuds leaving take theirs.
  case deviceGone
  // The app left the foreground (R-5).
  case backgrounded
  // Capture failed, and the failure is reported under `journal-talk-capture`.
  case failed(CaptureFailure)
}

// What failed, the one label a failure's report carries.
nonisolated enum CaptureFailure: String, Error, CaseIterable {
  // Started without the microphone granted: the room asks first.
  case permission
  // The audio session refused its category or its activation.
  case session
  // The input would not start, or would not start again after its format changed.
  case engine
  // The input has no format a converter takes.
  case format
  // A buffer would not convert.
  case conversion
  // The system's media services were reset under the capture.
  case reset
}

nonisolated enum MicrophonePermission: Equatable, Sendable {
  case undetermined, granted, refused, restricted
}

// The system's microphone: its permission, and its input opened and closed. `hear` is called off the main actor with each
// buffer in the input's own format, in order; `lost` when the system ends the input.
protocol Microphone: AnyObject {
  var permission: MicrophonePermission { get }
  func requestPermission() async -> MicrophonePermission
  func open(hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void, lost: @escaping @MainActor (CaptureStop) -> Void) throws(CaptureStop)
  func close()
}

// Whether the app is in the foreground, and what to call when it leaves it.
protocol Foreground: AnyObject {
  var isActive: Bool { get }
  var left: (@MainActor () -> Void)? { get set }
}

// Talk's microphone (§5.2, INV-1, INV-3): once started, frames of exactly 2,400 samples at 24 kHz mono, in order, as they
// are captured, and then one stop. It starts only in the foreground with the microphone granted, and stops when the app
// leaves the foreground, when the system ends the input, when its owner stops it or stops reading it. A frame is held
// only until its reader takes it from the stream; nothing of it is written anywhere.
@MainActor final class MicrophoneCapture {
  enum Event: Sendable {
    case frame(AudioFrame)
    case stopped(CaptureStop)
  }

  // One start: its stream, which ends once, and the converter the input's buffers pass through until it ends. Frames are
  // told under the converter's lock, and the end takes the converter away under it, so no frame follows the stop.
  final class Take {
    nonisolated let events: AsyncStream<Event>.Continuation
    nonisolated let converter = Mutex<FrameConverter?>(FrameConverter())
    var open = false

    init(_ events: AsyncStream<Event>.Continuation) { self.events = events }
  }

  let microphone: any Microphone
  let foreground: any Foreground
  let telemetry: any Telemetry
  var take: Take?

  init(microphone: any Microphone, foreground: any Foreground, telemetry: any Telemetry) {
    self.microphone = microphone
    self.foreground = foreground
    self.telemetry = telemetry
  }

  var permission: MicrophonePermission { microphone.permission }

  func requestPermission() async -> MicrophonePermission { await microphone.requestPermission() }

  // A capture still running when another starts ends as stopped by its owner.
  func start() -> AsyncStream<Event> {
    stop()
    let (events, continuation) = AsyncStream.makeStream(of: Event.self)
    let take = Take(continuation)
    self.take = take
    continuation.onTermination = { [weak self] _ in Task { @MainActor in self?.end(take, .stopped) } }
    guard foreground.isActive else {
      end(take, .backgrounded)
      return events
    }
    guard microphone.permission == .granted else {
      end(take, .failed(.permission))
      return events
    }
    do throws(CaptureStop) {
      try microphone.open(hear: { [weak self] buffer in
        take.converter.withLock { converter in
          do throws(CaptureFailure) {
            for frame in try converter?.frames(from: buffer) ?? [] { take.events.yield(.frame(frame)) }
          } catch {
            converter = nil
            Task { @MainActor in self?.end(take, .failed(error)) }
          }
        }
      }, lost: { [weak self] stop in self?.end(take, stop) })
    } catch {
      end(take, error)
      return events
    }
    take.open = true
    foreground.left = { [weak self] in self?.end(take, .backgrounded) }
    return events
  }

  func stop() {
    guard let take else { return }
    end(take, .stopped)
  }

  // The microphone closes and the samples short of a frame go with the converter before the stop is told.
  func end(_ ending: Take, _ reason: CaptureStop) {
    guard take === ending else { return }
    take = nil
    foreground.left = nil
    if ending.open { microphone.close() }
    ending.converter.withLock { $0 = nil }
    if case .failed(let failure) = reason { telemetry.failure("journal-talk-capture", kind: failure.rawValue) }
    ending.events.yield(.stopped(reason))
    ending.events.finish()
  }
}

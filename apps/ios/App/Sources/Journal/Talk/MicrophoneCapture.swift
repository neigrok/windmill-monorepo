import AVFAudio
import SyncEngine
import Synchronization

// Why a capture stopped: the closed set a take's driver reads to end its take (journal-talk.md §5.4).
nonisolated enum CaptureStop: Error, Equatable {
  // Its owner stopped it, stopped reading it or let it go.
  case stopped
  // An audio interruption: a call, an alarm, the assistant, or another app holding the microphone.
  case interrupted
  // The microphone's device went away, as earbuds leaving take theirs.
  case deviceGone
  // The app went into the background (R-5). An app made inactive, under Control Centre or in the App Switcher, is still
  // in the foreground.
  case backgrounded
  // Capture failed, and the failure was reported under `journal-talk-capture` where it happened.
  case failed(CaptureFailure)
}

// What failed, as its report labels it: what kind of failure, and for a failure of the system's audio, the system's
// error as one word of a closed set and whether it met the start or a restart.
nonisolated struct CaptureFailure: Error, Equatable {
  enum Kind: String, CaseIterable {
    // Started without the microphone granted: the room asks first.
    case permission
    // The audio session refused its category, its options or its activation.
    case session
    // The input would not start, or would not start again after its format changed.
    case engine
    // The input has no format a converter takes.
    case format
    // A buffer would not convert.
    case conversion
    // The system's media services were reset under the capture.
    case reset
    // A frame found 20 frames still waiting for their reader.
    case overflow
    // The input handed over no buffer for two seconds.
    case stalled
  }

  enum Step: String, CaseIterable {
    case start, restart
  }

  static let permission = CaptureFailure(kind: .permission)
  static let format = CaptureFailure(kind: .format)
  static let conversion = CaptureFailure(kind: .conversion)
  static let reset = CaptureFailure(kind: .reset)
  static let overflow = CaptureFailure(kind: .overflow)
  static let stalled = CaptureFailure(kind: .stalled)

  let kind: Kind
  var error: AudioError?
  var step: Step?

  // Its one report: the static operation, its room, its kind, and its system error and step when it has them. No number,
  // no text.
  func report(to telemetry: any Telemetry) {
    var properties = ["room": "journal"]
    properties["audio_error"] = error?.rawValue
    properties["audio_step"] = step?.rawValue
    telemetry.failure("journal-talk-capture", kind: kind.rawValue, properties: properties)
  }
}

// An error of the system's audio as one word: `AVAudioSession.ErrorCode`'s cases, and `other` for anything else.
nonisolated enum AudioError: String, CaseIterable {
  case mediaServicesFailed, isBusy, incompatibleCategory, cannotInterruptOthers, missingEntitlement, siriIsRecording
  case cannotStartPlaying, cannotStartRecording, badParam, insufficientPriority, resourceNotAvailable, unspecified
  case expiredSession, sessionNotActive, other
}

nonisolated enum MicrophonePermission: Equatable, Sendable {
  case undetermined, granted, refused
}

// The system's microphone: its permission, and its input opened and closed. `hear` is called off the main actor with each
// buffer in the input's own format, in order; `lost` when the system ends the input.
protocol Microphone: AnyObject {
  var permission: MicrophonePermission { get }
  func requestPermission() async -> MicrophonePermission
  func open(hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void, lost: @escaping @MainActor (CaptureStop) -> Void) throws(CaptureStop)
  func close()
}

// Whether the app is in the foreground, and what to call when it goes into the background.
protocol Foreground: AnyObject {
  var isActive: Bool { get }
  var left: (@MainActor () -> Void)? { get set }
}

// Talk's microphone (§5.2, INV-1, INV-3): once started, frames of exactly 2,400 samples at 24 kHz mono, in order, as they
// are captured, and then one stop. It starts only in the foreground with the microphone granted, and stops when the app
// goes into the background, when the system ends the input, when the input falls silent for two seconds, when frames
// overflow, and when its owner stops it, stops reading it or lets it go: the capture owns its take, and the take ends
// with it. A frame is held only until its reader takes it, at most 20 of them; nothing of it is written anywhere. The app
// leaving is also told to the reader at once, in the system's own call and ahead of any frame still waiting, which may
// no longer be sent (INV-3).
@MainActor final class MicrophoneCapture {
  nonisolated enum Event: Sendable {
    case frame(AudioFrame)
    case stopped(CaptureStop)
  }

  // A start's frames, then its one stop. The stop is told after every frame and never waits in the frames' buffer, which
  // holds 20 frames, two seconds: a frame that finds it full ends the take as an overflow, so no frame is dropped unsaid.
  nonisolated struct Events: AsyncSequence, Sendable {
    let take: Take

    func makeAsyncIterator() -> Iterator { Iterator(frames: take.frames.makeAsyncIterator(), take: take) }

    struct Iterator: AsyncIteratorProtocol {
      var frames: AsyncStream<AudioFrame>.Iterator
      let take: Take
      var told = false

      mutating func next() async -> Event? {
        if let frame = await frames.next() { return .frame(frame) }
        guard !told else { return nil }
        told = true
        return .stopped(take.reason.withLock { $0 } ?? .stopped)
      }
    }
  }

  // One start: its frames, the converter the input's buffers pass through until it ends, how many buffers it has heard,
  // and its stop. Frames are passed on under the converter's lock, and the end takes the converter away under it, so no
  // frame follows the stop.
  final class Take {
    nonisolated let frames: AsyncStream<AudioFrame>
    nonisolated let continuation: AsyncStream<AudioFrame>.Continuation
    nonisolated let converter = Mutex<FrameConverter?>(FrameConverter())
    nonisolated let heard = Atomic<Int>(0)
    nonisolated let reason = Mutex<CaptureStop?>(nil)
    var open = false
    var watchdog: Task<Void, Never>?

    init() { (frames, continuation) = AsyncStream.makeStream(of: AudioFrame.self, bufferingPolicy: .bufferingOldest(20)) }
  }

  // LIVENESS: an input that hands over no buffer for this long has stalled. The watchdog looks four times as often.
  static let silence = Duration.seconds(2)

  let microphone: any Microphone
  let foreground: any Foreground
  let telemetry: any Telemetry
  let sleep: @Sendable (Duration) async throws -> Void
  var take: Take?

  init(microphone: any Microphone, foreground: any Foreground, telemetry: any Telemetry,
       sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }) {
    self.microphone = microphone
    self.foreground = foreground
    self.telemetry = telemetry
    self.sleep = sleep
  }

  isolated deinit { stop() }

  var permission: MicrophonePermission { microphone.permission }

  // Whether the last start opened the microphone and it has not stopped since.
  var isOpen: Bool { take?.open == true }

  func requestPermission() async -> MicrophonePermission { await microphone.requestPermission() }

  // A capture still running when another starts ends as stopped by its owner. Once its microphone has opened, the app
  // leaving ends it and then calls `left`; a start made outside the foreground tells its stop through its events alone.
  func start(left: @escaping @MainActor () -> Void) -> Events {
    stop()
    let take = Take()
    self.take = take
    take.continuation.onTermination = { [weak self] _ in Task { @MainActor in self?.end(take, .stopped) } }
    guard foreground.isActive else {
      end(take, .backgrounded)
      return Events(take: take)
    }
    guard microphone.permission == .granted else {
      CaptureFailure.permission.report(to: telemetry)
      end(take, .failed(.permission))
      return Events(take: take)
    }
    do throws(CaptureStop) {
      try microphone.open(hear: { [weak self, telemetry] buffer in
        take.heard.add(1, ordering: .relaxed)
        take.converter.withLock { converter in
          do throws(CaptureFailure) {
            for frame in try converter?.frames(from: buffer) ?? [] {
              guard case .dropped = take.continuation.yield(frame) else { continue }
              throw .overflow
            }
          } catch {
            converter = nil
            error.report(to: telemetry)
            Task { @MainActor in self?.end(take, .failed(error)) }
          }
        }
      }, lost: { [weak self, telemetry] stop in
        if case .failed(let failure) = stop { failure.report(to: telemetry) }
        self?.end(take, stop)
      })
    } catch {
      if case .failed(let failure) = error { failure.report(to: telemetry) }
      end(take, error)
      return Events(take: take)
    }
    take.open = true
    foreground.left = { [weak self] in
      self?.end(take, .backgrounded)
      left()
    }
    take.watchdog = Task { [weak self, sleep, telemetry] in
      var last = 0, quiet = 0
      while quiet < 4 {
        do { try await sleep(Self.silence / 4) } catch { return }
        let heard = take.heard.load(ordering: .relaxed)
        quiet = heard == last ? quiet + 1 : 0
        last = heard
      }
      guard let self, self.take === take else { return }
      CaptureFailure.stalled.report(to: telemetry)
      end(take, .failed(.stalled))
    }
    return Events(take: take)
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
    ending.watchdog?.cancel()
    if ending.open { microphone.close() }
    ending.converter.withLock { $0 = nil }
    ending.reason.withLock { $0 = reason }
    ending.continuation.finish()
  }
}

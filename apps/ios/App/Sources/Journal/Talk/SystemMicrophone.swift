import AVFAudio
import UIKit

// The capture's seams as the system answers them: the microphone through AVAudioSession and AVAudioEngine, the
// foreground through UIApplication.
//
// The session records in category Record with mode Measurement, so the system adds no voice processing, automatic gain,
// noise suppression or echo cancellation (journal-talk.md §5.2). Measurement is the mode for minimizing the system's
// processing of input; the chat and video modes are the ones that may engage it, and echo-cancelled input is offered
// only to PlayAndRecord in mode Default and to MultiRoute. Bluetooth earbuds worn are heard through their own microphone,
// over the hands-free route, with whatever processing the earbuds do themselves. Haptics and system sounds still play
// while the microphone is open. Record stops other apps' audio while it is active; closing tells them they may resume.
// Nothing here turns on the engine's voice processing. It closes when its owner lets it go.
final class SystemMicrophone: Microphone {
  let session = AVAudioSession.sharedInstance()
  var engine: AVAudioEngine?
  var observers: [any NSObjectProtocol] = []

  isolated deinit { close() }

  var permission: MicrophonePermission { MicrophonePermission(AVAudioApplication.shared.recordPermission) }

  func requestPermission() async -> MicrophonePermission {
    _ = await AVAudioApplication.requestRecordPermission()
    return permission
  }

  // The observers are in place before the engine starts, so an interruption during the start is heard.
  func open(hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void, lost: @escaping @MainActor (CaptureStop) -> Void) throws(CaptureStop) {
    do {
      try session.setCategory(.record, mode: .measurement, options: [.allowBluetoothHFP])
      try session.setAllowHapticsAndSystemSoundsDuringRecording(true)
      try session.setActive(true)
    } catch {
      try? session.setActive(false, options: .notifyOthersOnDeactivation)
      throw CaptureStop(error, failing: .session, at: .start)
    }
    let engine = AVAudioEngine()
    self.engine = engine
    let center = NotificationCenter.default
    // Each notification is read for its stop where it arrives, and only the stop crosses to the main actor.
    func stop(on name: Notification.Name, _ read: @escaping @Sendable (Notification) -> CaptureStop?) {
      observers.append(center.addObserver(forName: name, object: nil, queue: .main) { note in
        guard let stop = read(note) else { return }
        MainActor.assumeIsolated { lost(stop) }
      })
    }
    stop(on: AVAudioSession.interruptionNotification) { CaptureStop(interruption: $0.userInfo ?? [:]) }
    // From iOS 27 an interruption also arrives as the session made inactive with the interruption's context; a session
    // made inactive for any other reason ends nothing.
    if #available(iOS 27.0, *) {
      stop(on: AVAudioSession.didBecomeInactiveNotification) { note in
        let context = note.userInfo?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext
        return CaptureStop(interruptedBecause: context?.interruptionContext?.reason)
      }
    }
    stop(on: AVAudioSession.routeChangeNotification) { note in
      let reason = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt).flatMap { AVAudioSession.RouteChangeReason(rawValue: $0) }
      let previous = note.userInfo?[AVAudioSessionRouteChangePreviousRouteKey] as? AVAudioSessionRouteDescription
      let current = AVAudioSession.sharedInstance().currentRoute
      return CaptureStop(routeChange: reason ?? .unknown, from: previous?.inputs.map(\.uid) ?? [], to: current.inputs.map(\.uid))
    }
    stop(on: AVAudioSession.mediaServicesWereResetNotification) { _ in .failed(.reset) }
    // The engine stops itself when its input's rate or channel count changes, as a new route can bring; it starts again on
    // the new format, and the converter follows the buffers' format. With no input left, the device has gone.
    observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let engine = self?.engine else { return }
        engine.inputNode.removeTap(onBus: 0)
        let session = AVAudioSession.sharedInstance()
        guard session.isInputAvailable, !session.currentRoute.inputs.isEmpty else { return lost(.deviceGone) }
        do throws(CaptureStop) { try SystemMicrophone.start(engine, hear: hear, at: .restart) } catch { lost(error) }
      }
    })
    do throws(CaptureStop) {
      try Self.start(engine, hear: hear, at: .start)
    } catch {
      close()
      throw error
    }
  }

  // A session that will not deactivate leaves nothing recording, since the engine has stopped.
  func close() {
    guard let engine else { return }
    observers.forEach(NotificationCenter.default.removeObserver)
    observers = []
    engine.inputNode.removeTap(onBus: 0)
    engine.stop()
    self.engine = nil
    try? session.setActive(false, options: .notifyOthersOnDeactivation)
  }

  // Taps the input in its own format, 100 ms a buffer. Nonisolated, so the tap's block carries no actor of its own to the
  // audio thread that calls it.
  nonisolated static func start(_ engine: AVAudioEngine, hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void,
                                at step: CaptureFailure.Step) throws(CaptureStop) {
    let input = engine.inputNode
    let format = input.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else { throw .failed(CaptureFailure(kind: .format, step: step)) }
    input.installTap(onBus: 0, bufferSize: AVAudioFrameCount(format.sampleRate / 10), format: format) { buffer, _ in hear(buffer) }
    engine.prepare()
    do {
      try engine.start()
    } catch {
      input.removeTap(onBus: 0)
      throw CaptureStop(error, failing: .engine, at: step)
    }
  }
}

// The system's facts in the capture's words.
extension MicrophonePermission {
  // The system keeps no word of its own for a microphone restricted by a parent or a device's manager: that reads as
  // refused.
  nonisolated init(_ permission: AVAudioApplication.recordPermission) {
    switch permission {
    case .granted: self = .granted
    case .undetermined: self = .undetermined
    default: self = .refused
    }
  }
}

extension AudioError {
  // An error of the session or the engine, in the domain of either: the session's codes are OSStatus, and the engine
  // reports the same codes under AVFAudio's own domain.
  nonisolated init(_ error: any Error) {
    let error = error as NSError
    guard [NSOSStatusErrorDomain, "com.apple.coreaudio.avfaudio"].contains(error.domain),
          let code = AVAudioSession.ErrorCode(rawValue: error.code) else {
      self = .other
      return
    }
    switch code {
    case .mediaServicesFailed: self = .mediaServicesFailed
    case .isBusy: self = .isBusy
    case .incompatibleCategory: self = .incompatibleCategory
    case .cannotInterruptOthers: self = .cannotInterruptOthers
    case .missingEntitlement: self = .missingEntitlement
    case .siriIsRecording: self = .siriIsRecording
    case .cannotStartPlaying: self = .cannotStartPlaying
    case .cannotStartRecording: self = .cannotStartRecording
    case .badParam: self = .badParam
    case .insufficientPriority: self = .insufficientPriority
    case .resourceNotAvailable: self = .resourceNotAvailable
    case .unspecified: self = .unspecified
    case .expiredSession: self = .expiredSession
    case .sessionNotActive: self = .sessionNotActive
    default: self = .other
    }
  }
}

extension CaptureStop {
  // An error of the session or the engine: another app, a call or the assistant holding the microphone, which the system
  // also says as not being allowed to start recording; no input at all; or a failure of the step that met it.
  nonisolated init(_ error: any Error, failing kind: CaptureFailure.Kind, at step: CaptureFailure.Step) {
    switch AudioError(error) {
    case .insufficientPriority, .siriIsRecording, .cannotInterruptOthers, .cannotStartRecording: self = .interrupted
    case .resourceNotAvailable: self = .deviceGone
    case let word: self = .failed(CaptureFailure(kind: kind, error: word, step: step))
    }
  }

  // An interruption that begins: the system has taken the microphone. Its end changes nothing, since the take has ended.
  nonisolated init?(interruption: [AnyHashable: Any]) {
    guard (interruption[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init) == .began else { return nil }
    let reason = (interruption[AVAudioSessionInterruptionReasonKey] as? UInt).flatMap(AVAudioSession.InterruptionReason.init)
    self.init(interruptedBecause: reason ?? .default)
  }

  // An audio interruption, by its reason: a route disconnected takes the microphone's device; any other is the system
  // taking the microphone. No interruption, no stop.
  nonisolated init?(interruptedBecause reason: AVAudioSession.InterruptionReason?) {
    guard let reason else { return nil }
    self = reason == .routeDisconnected ? .deviceGone : .interrupted
  }

  // A route change that leaves no input, or takes away the device the input was on; one that adds a device or only
  // changes the output keeps the capture.
  nonisolated init?(routeChange reason: AVAudioSession.RouteChangeReason, from previous: [String], to current: [String]) {
    guard current.isEmpty || reason == .noSuitableRouteForCategory || (reason == .oldDeviceUnavailable && !previous.allSatisfy(current.contains)) else {
      return nil
    }
    self = .deviceGone
  }
}

final class ApplicationForeground: Foreground {
  var observer: (any NSObjectProtocol)?

  isolated deinit {
    if let observer { NotificationCenter.default.removeObserver(observer) }
  }

  var isActive: Bool { UIApplication.shared.applicationState == .active }

  var left: (@MainActor () -> Void)? {
    didSet {
      if let observer { NotificationCenter.default.removeObserver(observer) }
      observer = left.map { left in
        NotificationCenter.default.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { _ in
          MainActor.assumeIsolated { left() }
        }
      }
    }
  }
}

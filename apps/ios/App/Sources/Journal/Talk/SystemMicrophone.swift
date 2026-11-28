import AVFAudio
import AVFoundation
import UIKit

// The capture's seams as the system answers them: the microphone through AVAudioSession and AVAudioEngine, the
// foreground through UIApplication.
//
// The session records in category Record with mode Measurement and no options, so the system adds no voice processing,
// automatic gain, noise suppression or echo cancellation (journal-talk.md §5.2). Measurement is the mode for minimizing
// the system's processing of input; the chat and video modes are the ones that may engage it, and echo-cancelled input is
// offered only to PlayAndRecord in mode Default and to MultiRoute. Without the Bluetooth hands-free option no headset that
// processes its own microphone becomes the input. Nothing here turns on the engine's voice processing.
final class SystemMicrophone: Microphone {
  let session = AVAudioSession.sharedInstance()
  var engine: AVAudioEngine?
  var observers: [any NSObjectProtocol] = []

  var permission: MicrophonePermission { MicrophonePermission(AVCaptureDevice.authorizationStatus(for: .audio)) }

  func requestPermission() async -> MicrophonePermission {
    _ = await AVCaptureDevice.requestAccess(for: .audio)
    return permission
  }

  func open(hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void, lost: @escaping @MainActor (CaptureStop) -> Void) throws(CaptureStop) {
    do {
      try session.setCategory(.record, mode: .measurement, options: [])
      try session.setActive(true)
    } catch {
      throw CaptureStop(error, failing: .session)
    }
    let engine = AVAudioEngine()
    do throws(CaptureStop) {
      try Self.start(engine, hear: hear)
    } catch {
      try? session.setActive(false, options: .notifyOthersOnDeactivation)
      throw error
    }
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
    // From iOS 27 the system also tells a deactivation of its own this way.
    if #available(iOS 27.0, *) {
      stop(on: AVAudioSession.didBecomeInactiveNotification) { note in
        let context = note.userInfo?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext
        return context?.source == .app ? nil : .interrupted
      }
    }
    stop(on: AVAudioSession.routeChangeNotification) { note in
      let reason = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt).flatMap { AVAudioSession.RouteChangeReason(rawValue: $0) }
      let previous = note.userInfo?[AVAudioSessionRouteChangePreviousRouteKey] as? AVAudioSessionRouteDescription
      let current = AVAudioSession.sharedInstance().currentRoute
      return CaptureStop(routeChange: reason ?? .unknown, from: previous?.inputs.map(\.uid) ?? [], to: current.inputs.map(\.uid))
    }
    stop(on: AVAudioSession.mediaServicesWereResetNotification) { _ in .failed(.reset) }
    // The engine stops itself when its input's rate or channel count changes, as a new route can bring; it starts again
    // on the new format, and the converter follows the buffers' format.
    observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let engine = self?.engine else { return }
        engine.inputNode.removeTap(onBus: 0)
        do throws(CaptureStop) { try SystemMicrophone.start(engine, hear: hear) } catch { lost(error) }
      }
    })
  }

  // A session that will not deactivate leaves nothing recording, since the engine has stopped.
  func close() {
    observers.forEach(NotificationCenter.default.removeObserver)
    observers = []
    engine?.inputNode.removeTap(onBus: 0)
    engine?.stop()
    engine = nil
    try? session.setActive(false, options: .notifyOthersOnDeactivation)
  }

  // Taps the input in its own format, 100 ms a buffer. Nonisolated, so the tap's block carries no actor of its own to the
  // audio thread that calls it.
  nonisolated static func start(_ engine: AVAudioEngine, hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void) throws(CaptureStop) {
    let input = engine.inputNode
    let format = input.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else { throw .failed(.format) }
    input.installTap(onBus: 0, bufferSize: AVAudioFrameCount(format.sampleRate / 10), format: format) { buffer, _ in hear(buffer) }
    engine.prepare()
    do {
      try engine.start()
    } catch {
      input.removeTap(onBus: 0)
      throw CaptureStop(error, failing: .engine)
    }
  }
}

// The system's facts in the capture's words.
extension MicrophonePermission {
  // Restricted, by a parent or a device's manager, apart from refused by the person, so the room can say which.
  nonisolated init(_ status: AVAuthorizationStatus) {
    switch status {
    case .authorized: self = .granted
    case .notDetermined: self = .undetermined
    case .restricted: self = .restricted
    default: self = .refused
    }
  }
}

extension CaptureStop {
  // An error of the session or the engine: the system holding the microphone for a call or the assistant, the app no longer
  // in the foreground, no input at all, or a failure of the step that met it.
  nonisolated init(_ error: any Error, failing failure: CaptureFailure) {
    let error = error as NSError
    switch error.domain == NSOSStatusErrorDomain ? AVAudioSession.ErrorCode(rawValue: error.code) : nil {
    case .insufficientPriority, .siriIsRecording: self = .interrupted
    case .cannotInterruptOthers, .cannotStartRecording: self = .backgrounded
    case .resourceNotAvailable: self = .deviceGone
    default: self = .failed(failure)
    }
  }

  // An interruption that begins: the system has taken the microphone. Its end changes nothing, since the take has ended.
  nonisolated init?(interruption: [AnyHashable: Any]) {
    guard (interruption[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init) == .began else { return nil }
    self = .interrupted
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

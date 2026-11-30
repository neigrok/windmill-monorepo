import AVFAudio
import Foundation
import Testing
@testable import Windmill

// The system's facts as the capture reads them. The session and the engine themselves need a microphone, and a person.
@Suite struct SystemMicrophoneTests {
  @Test func eachPermissionReadsApart() {
    let read = [AVAudioApplication.recordPermission.granted, .undetermined, .denied].map(MicrophonePermission.init)
    #expect(read == [.granted, .undetermined, .refused])
  }

  // Each code of the session's, in its own domain or the engine's, is one word; anything else is `other`.
  @Test func anErrorOfTheSystemsAudioReadsAsOneWord() {
    let codes: [AVAudioSession.ErrorCode] = [.mediaServicesFailed, .isBusy, .incompatibleCategory, .cannotInterruptOthers, .missingEntitlement,
                                             .siriIsRecording, .cannotStartPlaying, .cannotStartRecording, .badParam, .insufficientPriority,
                                             .resourceNotAvailable, .unspecified, .expiredSession, .sessionNotActive]
    for domain in [NSOSStatusErrorDomain, "com.apple.coreaudio.avfaudio"] {
      let words = codes.map { AudioError(NSError(domain: domain, code: $0.rawValue)) }
      #expect(words == AudioError.allCases.filter { $0 != .other })
    }
    #expect(AudioError(NSError(domain: NSCocoaErrorDomain, code: AVAudioSession.ErrorCode.insufficientPriority.rawValue)) == .other)
    #expect(AudioError(NSError(domain: NSOSStatusErrorDomain, code: -1)) == .other)
  }

  // Another app, a call or the assistant holding the microphone is an interruption, said quietly, from either domain and
  // whether the system says it cannot interrupt or cannot start recording; no input is the device gone; anything else is
  // the failure of the step that met it, with its word.
  @Test func anErrorOfTheSessionOrTheEngineReadsAsItsStop() {
    func error(_ code: AVAudioSession.ErrorCode, _ domain: String = NSOSStatusErrorDomain) -> NSError { NSError(domain: domain, code: code.rawValue) }
    let read = [
      error(.insufficientPriority), error(.siriIsRecording, "com.apple.coreaudio.avfaudio"), error(.cannotInterruptOthers),
      error(.cannotStartRecording, "com.apple.coreaudio.avfaudio"), error(.resourceNotAvailable), error(.isBusy),
      NSError(domain: NSCocoaErrorDomain, code: 1),
    ].map { CaptureStop($0, failing: .engine, at: .restart) }
    #expect(read == [.interrupted, .interrupted, .interrupted, .interrupted, .deviceGone,
                     .failed(CaptureFailure(kind: .engine, error: .isBusy, step: .restart)),
                     .failed(CaptureFailure(kind: .engine, error: .other, step: .restart))])
  }

  // Before iOS 27: an interruption that begins, by its reason. A route disconnected takes the microphone's device.
  @Test func anInterruptionThatBeginsIsTheSystemTakingTheMicrophone() {
    func interruption(_ type: AVAudioSession.InterruptionType, _ reason: AVAudioSession.InterruptionReason? = nil) -> [AnyHashable: Any] {
      var info: [AnyHashable: Any] = [AVAudioSessionInterruptionTypeKey: NSNumber(value: type.rawValue)]
      info[AVAudioSessionInterruptionReasonKey] = reason.map { NSNumber(value: $0.rawValue) }
      return info
    }
    let read = [interruption(.began), interruption(.began, .default), interruption(.began, .builtInMicMuted),
                interruption(.began, .routeDisconnected), interruption(.ended), [:]].map(CaptureStop.init(interruption:))
    #expect(read == [.interrupted, .interrupted, .interrupted, .deviceGone, nil, nil])
  }

  // From iOS 27: a session made inactive by an audio interruption carries its reason; made inactive with none, as by the
  // app's own deactivation, it ends nothing.
  @Test func aSessionMadeInactiveEndsATakeOnlyForAnInterruption() {
    let read = [nil, AVAudioSession.InterruptionReason.default, .builtInMicMuted, .routeDisconnected].map(CaptureStop.init(interruptedBecause:))
    #expect(read == [nil, .interrupted, .interrupted, .deviceGone])
  }

  // Earbuds with a microphone leaving take the input's device; headphones leaving, or a headset arriving, do not.
  @Test func aRouteChangeStopsOnlyWhenTheInputsDeviceGoes() {
    let read = [
      CaptureStop(routeChange: .oldDeviceUnavailable, from: ["headset"], to: ["built-in"]),
      CaptureStop(routeChange: .oldDeviceUnavailable, from: ["built-in"], to: ["built-in"]),
      CaptureStop(routeChange: .newDeviceAvailable, from: ["built-in"], to: ["headset"]),
      CaptureStop(routeChange: .categoryChange, from: ["built-in"], to: []),
      CaptureStop(routeChange: .noSuitableRouteForCategory, from: ["built-in"], to: ["built-in"]),
      CaptureStop(routeChange: .override, from: ["built-in"], to: ["built-in"]),
    ]
    #expect(read == [.deviceGone, nil, nil, .deviceGone, .deviceGone, nil])
  }
}

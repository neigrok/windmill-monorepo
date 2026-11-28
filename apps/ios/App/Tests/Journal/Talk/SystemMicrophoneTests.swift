import AVFAudio
import AVFoundation
import Foundation
import Testing
@testable import Windmill

// The system's facts as the capture reads them. The session and the engine themselves need a microphone, and a person.
@Suite struct SystemMicrophoneTests {
  @Test func eachPermissionReadsApart() {
    let read = [AVAuthorizationStatus.authorized, .notDetermined, .denied, .restricted].map(MicrophonePermission.init)
    #expect(read == [.granted, .undetermined, .refused, .restricted])
  }

  // The system holding the microphone for a call or the assistant, the app gone from the foreground, no input at all, and
  // anything else as the failure of the step that met it.
  @Test func anErrorOfTheSessionOrTheEngineReadsAsItsStop() {
    func status(_ code: AVAudioSession.ErrorCode) -> NSError { NSError(domain: NSOSStatusErrorDomain, code: code.rawValue) }
    let read = [
      status(.insufficientPriority), status(.siriIsRecording), status(.cannotInterruptOthers), status(.cannotStartRecording),
      status(.resourceNotAvailable), status(.unspecified), NSError(domain: NSCocoaErrorDomain, code: AVAudioSession.ErrorCode.insufficientPriority.rawValue),
    ].map { CaptureStop($0, failing: .engine) }
    #expect(read == [.interrupted, .interrupted, .backgrounded, .backgrounded, .deviceGone, .failed(.engine), .failed(.engine)])
  }

  @Test func anInterruptionThatBeginsIsTheSystemTakingTheMicrophone() {
    let began = CaptureStop(interruption: [AVAudioSessionInterruptionTypeKey: NSNumber(value: AVAudioSession.InterruptionType.began.rawValue)])
    let ended = CaptureStop(interruption: [AVAudioSessionInterruptionTypeKey: NSNumber(value: AVAudioSession.InterruptionType.ended.rawValue)])
    #expect(began == .interrupted)
    #expect(ended == nil)
    #expect(CaptureStop(interruption: [:]) == nil)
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

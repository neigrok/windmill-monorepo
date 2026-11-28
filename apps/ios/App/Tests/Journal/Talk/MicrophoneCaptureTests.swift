import AVFAudio
import Foundation
import SyncEngine
import Synchronization
import Testing
@testable import Windmill

// The system's microphone as a test plays it: it opens or refuses, keeps what the capture handed it, and counts closes.
@MainActor final class PlayedMicrophone: Microphone {
  var permission = MicrophonePermission.granted
  var refusal: CaptureStop?
  var hear: (@Sendable (AVAudioPCMBuffer) -> Void)?
  var lost: (@MainActor (CaptureStop) -> Void)?
  var opened = 0
  var closed = 0

  func requestPermission() async -> MicrophonePermission { permission }

  func open(hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void, lost: @escaping @MainActor (CaptureStop) -> Void) throws(CaptureStop) {
    if let refusal { throw refusal }
    opened += 1
    self.hear = hear
    self.lost = lost
  }

  func close() { closed += 1 }
}

@MainActor final class PlayedForeground: Foreground {
  var isActive = true
  var left: (@MainActor () -> Void)?
}

// Every failure as the capture hands it to telemetry, its properties whole.
nonisolated final class CaptureReports: Telemetry {
  struct Report: Equatable { let operation: String; let kind: String; let properties: [String: String]; let durationMs: Int64? }
  let reports = Mutex<[Report]>([])
  let events = Mutex<[String]>([])
  func event(_ name: String, properties: [String: String], durationMs: Int64?) { events.withLock { $0.append(name) } }
  func failure(_ operation: String, kind: String, properties: [String: String], durationMs: Int64?) {
    reports.withLock { $0.append(Report(operation: operation, kind: kind, properties: properties, durationMs: durationMs)) }
  }
}

@Suite(.timeLimit(.minutes(1))) @MainActor struct MicrophoneCaptureTests {
  // 24 kHz mono 16-bit holding the running numbers from `start`.
  func ramp(from start: Int, count: Int) -> AVAudioPCMBuffer {
    let buffer = AVAudioPCMBuffer(pcmFormat: FrameConverter.format, frameCapacity: AVAudioFrameCount(count))!
    buffer.frameLength = AVAudioFrameCount(count)
    for index in 0..<count { buffer.int16ChannelData![0][index] = Int16(start + index) }
    return buffer
  }

  // What a stream told, read to its end: the first sample of each frame, and its stops.
  func told(_ events: AsyncStream<MicrophoneCapture.Event>) async -> (firstSamples: [Int16], stops: [CaptureStop]) {
    var firstSamples: [Int16] = [], stops: [CaptureStop] = []
    for await event in events {
      switch event {
      case .frame(let frame): firstSamples.append(frame.samples[0])
      case .stopped(let stop): stops.append(stop)
      }
    }
    return (firstSamples, stops)
  }

  func waitUntil(_ condition: () -> Bool) async throws {
    for _ in 0..<1_000 {
      if condition() { return }
      try await Task.sleep(for: .milliseconds(1))
    }
    try #require(condition())
  }

  @Test func aStartedCaptureTellsItsFramesInOrderThenItsOwnersStop() async {
    let microphone = PlayedMicrophone(), foreground = PlayedForeground(), reports = CaptureReports()
    let capture = MicrophoneCapture(microphone: microphone, foreground: foreground, telemetry: reports)
    let events = capture.start()
    let hear = microphone.hear
    hear?(ramp(from: 0, count: 3_000))
    hear?(ramp(from: 3_000, count: 1_800))
    capture.stop()
    // A buffer the tap delivers as the input closes reaches no one.
    hear?(ramp(from: 4_800, count: 2_400))
    let (firstSamples, stops) = await told(events)
    #expect(firstSamples == [0, 2_400])
    #expect(stops == [.stopped])
    #expect(microphone.opened == 1 && microphone.closed == 1)
    #expect(foreground.left == nil)
    #expect(reports.reports.withLock { $0 }.isEmpty && reports.events.withLock { $0 }.isEmpty)
  }

  @Test func aSecondStartStopsTheFirst() async {
    let microphone = PlayedMicrophone()
    let capture = MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: CaptureReports())
    let first = capture.start()
    let second = capture.start()
    capture.stop()
    #expect(await told(first).stops == [.stopped])
    #expect(await told(second).stops == [.stopped])
    #expect(microphone.opened == 2 && microphone.closed == 2)
  }

  // Each way the system ends the input is the take's stop; a failure alone is reported, under its static operation with
  // its one label.
  @Test(arguments: [CaptureStop.interrupted, .deviceGone, .failed(.engine), .failed(.reset)])
  func theSystemEndingTheInputIsTheStop(_ stop: CaptureStop) async {
    let microphone = PlayedMicrophone(), reports = CaptureReports()
    let capture = MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: reports)
    let events = capture.start()
    microphone.lost?(stop)
    #expect(await told(events).stops == [stop])
    #expect(microphone.closed == 1)
    let expected: [CaptureReports.Report] = if case .failed(let failure) = stop {
      [CaptureReports.Report(operation: "journal-talk-capture", kind: failure.rawValue, properties: [:], durationMs: nil)]
    } else { [] }
    #expect(reports.reports.withLock { $0 } == expected)
  }

  // An input the system will not open, held for a call, the assistant or a session that refused, ends the take at once.
  @Test(arguments: [CaptureStop.interrupted, .backgrounded, .deviceGone, .failed(.session), .failed(.format)])
  func anInputTheSystemWillNotOpenEndsTheTakeAtOnce(_ refusal: CaptureStop) async {
    let microphone = PlayedMicrophone()
    microphone.refusal = refusal
    let capture = MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: CaptureReports())
    #expect(await told(capture.start()).stops == [refusal])
    #expect(microphone.opened == 0 && microphone.closed == 0)
  }

  @Test func aCaptureCannotStartOutsideTheForeground() async {
    let microphone = PlayedMicrophone(), foreground = PlayedForeground(), reports = CaptureReports()
    foreground.isActive = false
    let capture = MicrophoneCapture(microphone: microphone, foreground: foreground, telemetry: reports)
    #expect(await told(capture.start()).stops == [.backgrounded])
    #expect(microphone.opened == 0)
    #expect(reports.reports.withLock { $0 }.isEmpty)
  }

  @Test func leavingTheForegroundStopsTheCapture() async {
    let microphone = PlayedMicrophone(), foreground = PlayedForeground()
    let capture = MicrophoneCapture(microphone: microphone, foreground: foreground, telemetry: CaptureReports())
    let events = capture.start()
    foreground.left?()
    #expect(await told(events).stops == [.backgrounded])
    #expect(microphone.closed == 1)
    #expect(foreground.left == nil)
  }

  // The room asks before it starts; a start without the microphone granted is a defect, reported, and opens nothing.
  @Test(arguments: [MicrophonePermission.undetermined, .refused, .restricted])
  func aCaptureWithoutTheMicrophoneGrantedNeverOpensIt(_ permission: MicrophonePermission) async {
    let microphone = PlayedMicrophone(), reports = CaptureReports()
    microphone.permission = permission
    let capture = MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: reports)
    #expect(await told(capture.start()).stops == [.failed(.permission)])
    #expect(microphone.opened == 0)
    #expect(reports.reports.withLock { $0 } == [CaptureReports.Report(operation: "journal-talk-capture", kind: "permission", properties: [:], durationMs: nil)])
  }

  // A buffer that will not convert ends the take and reports only what failed, and its label survives the allowlist and
  // the Sentry scrubber.
  @Test func aBufferThatWillNotConvertEndsTheTakeAndReportsItsLabel() async throws {
    let microphone = PlayedMicrophone(), reports = CaptureReports()
    let capture = MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: reports)
    let events = capture.start()
    let unreadable = AVAudioPCMBuffer(pcmFormat: AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 0, channels: 1, interleaved: false)!,
                                      frameCapacity: 100)!
    unreadable.frameLength = 100
    microphone.hear?(unreadable)
    #expect(await told(events).stops == [.failed(.format)])
    #expect(microphone.closed == 1)
    #expect(reports.reports.withLock { $0 } == [CaptureReports.Report(operation: "journal-talk-capture", kind: "format", properties: [:], durationMs: nil)])
    for failure in CaptureFailure.allCases {
      let tags = ["operation": "journal-talk-capture", "failure_kind": failure.rawValue]
      #expect(TelemetryPrivacy.properties(tags) == tags.mapValues { .label($0) })
    }
  }

  // A reader that stops reading, its task cancelled, closes the microphone: nobody records for no one.
  @Test func aReaderThatStopsReadingClosesTheMicrophone() async throws {
    let microphone = PlayedMicrophone()
    let capture = MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: CaptureReports())
    let events = capture.start()
    let reader = Task { for await _ in events {} }
    reader.cancel()
    try await waitUntil { microphone.closed == 1 }
    #expect(capture.take == nil)
  }

  // INV-3: the app declares no audio background mode, so the system suspends it, microphone and all, once it leaves.
  @Test func theAppDeclaresNoAudioBackgroundMode() {
    let modes = Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String] ?? []
    #expect(!modes.contains("audio"))
  }

  // INV-1 and INV-4: Talk's capture writes nothing to storage and logs nothing; a frame is handed on and gone.
  @Test func talksCaptureWritesAndLogsNothing() throws {
    let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent().appending(path: "Sources/Journal/Talk")
    let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil).filter { $0.pathExtension == "swift" }
    let forbidden = ["print(", "debugPrint(", "dump(", "NSLog", "os_log", "Logger", "FileManager", "FileHandle", "write(to", "UserDefaults",
                     "AVAudioFile", "AVAudioRecorder", "URLCache", "Keychain", "SentrySDK"]
    var found: [String] = []
    for file in files {
      let text = try String(contentsOf: file, encoding: .utf8)
      found += forbidden.filter(text.contains).map { "\(file.lastPathComponent): \($0)" }
    }
    #expect(Set(files.map(\.lastPathComponent)) == ["AudioFrame.swift", "MicrophoneCapture.swift", "SystemMicrophone.swift"])
    #expect(found == [])
  }
}

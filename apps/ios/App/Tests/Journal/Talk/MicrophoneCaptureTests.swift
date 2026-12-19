import AVFAudio
import Foundation
import SyncEngine
import Synchronization
import Testing
@testable import Windmill

// The system's microphone as a test plays it: it opens or refuses, keeps what the capture handed it, and counts closes; asked
// for, it counts the ask, waits out what the test does while the system's prompt is up, and takes the person's answer.
@MainActor final class TestMicrophone: Microphone {
  var permission = MicrophonePermission.granted
  var answer = MicrophonePermission.granted
  var asked = 0
  var prompt: (@MainActor () async -> Void)?
  var refusal: CaptureStop?
  var hear: (@Sendable (AVAudioPCMBuffer) -> Void)?
  var lost: (@MainActor (CaptureStop) -> Void)?
  var opened = 0
  var closed = 0

  func requestPermission() async -> MicrophonePermission {
    asked += 1
    await prompt?()
    permission = answer
    return answer
  }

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

// The watchdog's clock as a test plays it: each sleep waits for the test's tick, or ends when its task is cancelled.
nonisolated final class PlayedTicks: Sendable {
  let sleepers = Mutex<[CheckedContinuation<Void, Never>]>([])

  func sleep(_: Duration) async throws {
    await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        sleepers.withLock { sleepers in
          guard !Task.isCancelled else { return continuation.resume() }
          sleepers.append(continuation)
        }
      }
    } onCancel: {
      sleepers.withLock { sleepers in
        sleepers.forEach { $0.resume() }
        sleepers.removeAll()
      }
    }
    try Task.checkCancellation()
  }

  // Wakes the sleeping watchdog, waiting a bounded time for it to sleep.
  func tick() async throws {
    for _ in 0..<1_000 {
      if let sleeper = sleepers.withLock({ $0.isEmpty ? nil : $0.removeFirst() }) { return sleeper.resume() }
      try await Task.sleep(for: .milliseconds(1))
    }
    Issue.record("The watchdog never slept")
  }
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
  // A capture of played seams whose watchdog sleeps for good unless a test hands it `ticks`.
  func capture(_ microphone: TestMicrophone, _ foreground: PlayedForeground = PlayedForeground(), _ reports: CaptureReports = CaptureReports(),
               ticks: PlayedTicks = PlayedTicks()) -> MicrophoneCapture {
    MicrophoneCapture(microphone: microphone, foreground: foreground, telemetry: reports, sleep: ticks.sleep)
  }

  // 24 kHz mono 16-bit holding the running numbers from `start`.
  func ramp(from start: Int, count: Int) -> AVAudioPCMBuffer {
    let buffer = AVAudioPCMBuffer(pcmFormat: FrameConverter.format, frameCapacity: AVAudioFrameCount(count))!
    buffer.frameLength = AVAudioFrameCount(count)
    for index in 0..<count { buffer.int16ChannelData![0][index] = Int16(truncatingIfNeeded: start + index) }
    return buffer
  }

  // What a start told, read to its end: the first sample of each frame, and its stops.
  func told(_ events: MicrophoneCapture.Events) async -> (firstSamples: [Int16], stops: [CaptureStop]) {
    var firstSamples: [Int16] = [], stops: [CaptureStop] = []
    for await event in events {
      switch event {
      case .frame(let frame): firstSamples.append(frame.samples[0])
      case .stopped(let stop): stops.append(stop)
      }
    }
    return (firstSamples, stops)
  }

  func report(_ kind: String, _ properties: [String: String] = [:]) -> CaptureReports.Report {
    CaptureReports.Report(operation: "journal-talk-capture", kind: kind, properties: properties.merging(["room": "journal"]) { $1 }, durationMs: nil)
  }

  func waitUntil(_ condition: () -> Bool) async throws {
    for _ in 0..<1_000 {
      if condition() { return }
      try await Task.sleep(for: .milliseconds(1))
    }
    try #require(condition())
  }

  @Test func aStartedCaptureTellsItsFramesInOrderThenItsOwnersStop() async {
    let microphone = TestMicrophone(), foreground = PlayedForeground(), reports = CaptureReports()
    let capture = capture(microphone, foreground, reports)
    let events = capture.start(left: {})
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
    let microphone = TestMicrophone()
    let capture = capture(microphone)
    let first = capture.start(left: {})
    let second = capture.start(left: {})
    capture.stop()
    #expect(await told(first).stops == [.stopped])
    #expect(await told(second).stops == [.stopped])
    #expect(microphone.opened == 2 && microphone.closed == 2)
  }

  // The capture owns its take: let go mid-take, it ends the take as its owner's stop and closes the microphone.
  @Test func aCaptureLetGoMidTakeEndsItsTake() async {
    let microphone = TestMicrophone(), foreground = PlayedForeground()
    var held: MicrophoneCapture? = capture(microphone, foreground)
    let events = held!.start(left: {})
    microphone.hear?(ramp(from: 0, count: 2_400))
    held = nil
    microphone.hear?(ramp(from: 2_400, count: 2_400))
    let (firstSamples, stops) = await told(events)
    #expect(firstSamples == [0])
    #expect(stops == [.stopped])
    #expect(microphone.closed == 1)
    #expect(foreground.left == nil)
  }

  // Each way the system ends the input is the take's stop; a failure alone is reported, under its static operation with
  // its labels.
  @Test(arguments: [CaptureStop.interrupted, .deviceGone, .failed(CaptureFailure(kind: .engine, error: .isBusy, step: .restart)), .failed(.reset)])
  func theSystemEndingTheInputIsTheStop(_ stop: CaptureStop) async {
    let microphone = TestMicrophone(), reports = CaptureReports()
    let capture = capture(microphone, PlayedForeground(), reports)
    let events = capture.start(left: {})
    microphone.lost?(stop)
    #expect(await told(events).stops == [stop])
    #expect(microphone.closed == 1)
    let expected: [CaptureReports.Report] = switch stop {
    case .failed(.reset): [report("reset")]
    case .failed: [report("engine", ["audio_error": "isBusy", "audio_step": "restart"])]
    default: []
    }
    #expect(reports.reports.withLock { $0 } == expected)
  }

  // An input the system will not open, held for a call or another app, gone, or refused, ends the take at once.
  @Test(arguments: [CaptureStop.interrupted, .deviceGone, .failed(CaptureFailure(kind: .session, error: .incompatibleCategory, step: .start)),
                    .failed(CaptureFailure(kind: .format, step: .start))])
  func anInputTheSystemWillNotOpenEndsTheTakeAtOnce(_ refusal: CaptureStop) async {
    let microphone = TestMicrophone(), reports = CaptureReports()
    microphone.refusal = refusal
    let capture = capture(microphone, PlayedForeground(), reports)
    #expect(await told(capture.start(left: {})).stops == [refusal])
    #expect(microphone.opened == 0 && microphone.closed == 0)
    let expected: [CaptureReports.Report] = switch refusal {
    case .failed(let failure) where failure.kind == .session: [report("session", ["audio_error": "incompatibleCategory", "audio_step": "start"])]
    case .failed: [report("format", ["audio_step": "start"])]
    default: []
    }
    #expect(reports.reports.withLock { $0 } == expected)
  }

  // A start outside the foreground tells its stop through its events alone, so its reader is never called back from
  // inside its own start.
  @Test func aCaptureCannotStartOutsideTheForeground() async {
    let microphone = TestMicrophone(), foreground = PlayedForeground(), reports = CaptureReports()
    foreground.isActive = false
    let capture = capture(microphone, foreground, reports)
    var leaves = 0
    #expect(await told(capture.start(left: { leaves += 1 })).stops == [.backgrounded])
    #expect(microphone.opened == 0 && leaves == 0)
    #expect(reports.reports.withLock { $0 }.isEmpty)
  }

  // INV-3: the app leaving closes the microphone and is told to the reader at once, in the system's own call, ahead of
  // the frame still waiting; the events still end with that frame and the stop.
  @Test func goingIntoTheBackgroundStopsTheCaptureAndTellsItsReaderAtOnce() async {
    let microphone = TestMicrophone(), foreground = PlayedForeground()
    let capture = capture(microphone, foreground)
    var closedWhenLeft: [Int] = []
    let events = capture.start(left: { closedWhenLeft.append(microphone.closed) })
    microphone.hear?(ramp(from: 0, count: 2_400))

    foreground.left?()
    #expect(closedWhenLeft == [1] && foreground.left == nil)

    let (firstSamples, stops) = await told(events)
    #expect(firstSamples == [0] && stops == [.backgrounded])
    #expect(microphone.closed == 1 && closedWhenLeft == [1])
  }

  // The room asks before it starts; a start without the microphone granted is a defect, reported, and opens nothing.
  @Test(arguments: [MicrophonePermission.undetermined, .refused])
  func aCaptureWithoutTheMicrophoneGrantedNeverOpensIt(_ permission: MicrophonePermission) async {
    let microphone = TestMicrophone(), reports = CaptureReports()
    microphone.permission = permission
    let capture = capture(microphone, PlayedForeground(), reports)
    #expect(await told(capture.start(left: {})).stops == [.failed(.permission)])
    #expect(microphone.opened == 0)
    #expect(reports.reports.withLock { $0 } == [report("permission")])
  }

  // A buffer that will not convert is reported where it happens, so the owner's stop in the same turn loses no report;
  // the labels survive the allowlist.
  @Test func aBufferThatWillNotConvertIsReportedWhereItHappens() async throws {
    let microphone = TestMicrophone(), reports = CaptureReports()
    let capture = capture(microphone, PlayedForeground(), reports)
    let events = capture.start(left: {})
    let unreadable = AVAudioPCMBuffer(pcmFormat: AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 0, channels: 1, interleaved: false)!,
                                      frameCapacity: 100)!
    unreadable.frameLength = 100
    microphone.hear?(unreadable)
    capture.stop()
    #expect(await told(events).stops == [.stopped])
    #expect(reports.reports.withLock { $0 } == [report("format")])
    for kind in CaptureFailure.Kind.allCases {
      let tags = ["operation": "journal-talk-capture", "failure_kind": kind.rawValue, "audio_error": "insufficientPriority", "audio_step": "restart",
                  "room": "journal"]
      #expect(TelemetryPrivacy.properties(tags) == tags.mapValues { .label($0) })
    }
    let words = AudioError.allCases.map { TelemetryPrivacy.properties(["audio_error": $0.rawValue]) == ["audio_error": .label($0.rawValue)] }
    #expect(!words.contains(false))
  }

  // A reader that falls behind holds at most 20 frames, two seconds; the frame that finds them waiting ends the take as an
  // overflow, reported, and the 20 are still told before the stop.
  @Test func aReaderTwentyFramesBehindEndsTheTakeAsAnOverflow() async {
    let microphone = TestMicrophone(), reports = CaptureReports()
    let capture = capture(microphone, PlayedForeground(), reports)
    let events = capture.start(left: {})
    let hear = microphone.hear
    for frame in 0..<20 { hear?(ramp(from: frame * AudioFrame.length, count: AudioFrame.length)) }
    #expect(capture.take != nil)
    for frame in 20..<6_000 { hear?(ramp(from: frame * AudioFrame.length, count: AudioFrame.length)) }
    let (firstSamples, stops) = await told(events)
    #expect(firstSamples == (0..<20).map { Int16(truncatingIfNeeded: $0 * AudioFrame.length) })
    #expect(stops == [.failed(.overflow)])
    #expect(microphone.closed == 1)
    #expect(reports.reports.withLock { $0 } == [report("overflow")])
  }

  // An input that hands over no buffer for two seconds, four of the watchdog's looks after the one that saw its last
  // buffer, ends the take as stalled.
  @Test func anInputThatFallsSilentEndsTheTakeAsStalled() async throws {
    let microphone = TestMicrophone(), reports = CaptureReports(), ticks = PlayedTicks()
    let capture = capture(microphone, PlayedForeground(), reports, ticks: ticks)
    let events = capture.start(left: {})
    microphone.hear?(ramp(from: 0, count: 2_400))
    for _ in 0..<5 { try await ticks.tick() }
    #expect(await told(events).stops == [.failed(.stalled)])
    #expect(microphone.closed == 1)
    #expect(reports.reports.withLock { $0 } == [report("stalled")])
  }

  // An input that keeps handing over buffers is never stalled, however long the watchdog watches.
  @Test func anInputThatKeepsHandingOverBuffersIsNeverStalled() async throws {
    let microphone = TestMicrophone(), reports = CaptureReports(), ticks = PlayedTicks()
    let capture = capture(microphone, PlayedForeground(), reports, ticks: ticks)
    let events = capture.start(left: {})
    for look in 0..<12 {
      if look % 3 == 0 { microphone.hear?(ramp(from: look * 800, count: 800)) }
      try await ticks.tick()
    }
    capture.stop()
    #expect(await told(events).stops == [.stopped])
    #expect(reports.reports.withLock { $0 }.isEmpty)
  }

  // A reader that stops reading, its task cancelled, closes the microphone: nobody records for no one.
  @Test func aReaderThatStopsReadingClosesTheMicrophone() async throws {
    let microphone = TestMicrophone()
    let capture = capture(microphone)
    let events = capture.start(left: {})
    let reader = Task { for await _ in events {} }
    reader.cancel()
    try await waitUntil { microphone.closed == 1 }
    #expect(capture.take == nil)
  }

  // INV-3: the app declares no audio background mode, so the system suspends it, microphone and all, once it leaves.
  // The microphone's purpose is the words the owner approved for Talk, in the Info.plist itself and as the catalog
  // localizes it: the localized lookup alone answers from the catalog even when the Info.plist lacks the key.
  @Test func theAppAsksForTheMicrophoneInTalksWordsAndNeverRecordsInTheBackground() {
    let purpose = "Talk uses the microphone to write what you say on today’s page."
    let modes = Bundle.main.infoDictionary?["UIBackgroundModes"] as? [String] ?? []
    #expect(!modes.contains("audio"))
    #expect(Bundle.main.infoDictionary?["NSMicrophoneUsageDescription"] as? String == purpose)
    #expect(Bundle.main.object(forInfoDictionaryKey: "NSMicrophoneUsageDescription") as? String == purpose)
  }

  // INV-1 and INV-4: Talk's capture, its check, the subscription read it makes, the driver of a take, the room's parts and
  // words, and the service a test or a board plays write nothing to storage and log nothing; a frame is handed on and gone.
  // D-7's standing is kept through the app's port, `TalkStandings`, which no file of Talk implements.
  @Test func talksCaptureWritesAndLogsNothing() throws {
    let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent().appending(path: "Sources")
    let files = try FileManager.default.contentsOfDirectory(at: sources.appending(path: "Journal/Talk"), includingPropertiesForKeys: nil)
      .filter { $0.pathExtension == "swift" } + [sources.appending(path: "Subscription.swift")]
    let forbidden = ["print(", "debugPrint(", "dump(", "NSLog", "os_log", "Logger", "FileManager", "FileHandle", "write(to", "UserDefaults",
                     "forKey:", "AVAudioFile", "AVAudioRecorder", "URLCache", "Keychain", "SentrySDK"]
    var found: [String] = []
    for file in files {
      let text = try String(contentsOf: file, encoding: .utf8)
      found += forbidden.filter(text.contains).map { "\(file.lastPathComponent): \($0)" }
    }
    #expect(Set(files.map(\.lastPathComponent)) == ["AudioFrame.swift", "MicrophoneCapture.swift", "SystemMicrophone.swift", "TalkAccess.swift",
                                                     "TalkDriver.swift", "PlayedTalkService.swift", "TalkFixture.swift", "TalkPress.swift",
                                                     "TalkViews.swift", "TalkWords.swift", "Subscription.swift"])
    #expect(found == [])
  }
}

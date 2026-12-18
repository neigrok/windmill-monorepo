import Foundation
import WindmillPlatform
#if DEBUG && targetEnvironment(simulator)
import AVFAudio
import DomainKit
import JournalDomain
import SyncCore
import SyncEngine
import SyncSchema
#endif

// Talk's boards (journal-talk.md §9: no test calls the service). A simulator board `journal-talk-<script>` writes the
// design's Thursday, Friday and Saturday pages and gives the room a driver of played parts, the AI service, the
// subscription read and the microphone, so a press of Talk plays the script by its name. `-DWC` and `-RM` at its end draw
// unsettled words as Differentiate Without Colour and Reduce Motion do. Debug simulator builds alone carry it.
enum TalkFixture {
  static func prepare(_ board: String, model: AppModel) async -> Bool {
    #if DEBUG && targetEnvironment(simulator)
    guard board.hasPrefix("journal-talk-") else { return false }
    let script = PlayedTake.Script(board: board)
    do {
      guard let runtime = model.runtime, let server = runtime.auth.fake else { throw PlayedTake.Unavailable() }
      if script.signedIn { try await model.signIn(server.identity(email: "talk-fixture@example.com")) }
      model.journal.markInkShown()
      model.openJournal()
      model.keepDismissed = true
      for (offset, body) in [(2, "Quiet day. Parser notes done; nothing else moved at all."),
                             (1, "Long day. The walk home was the best part — the rain had just stopped and the street smelled of it.")] {
        let zone = FixedZone(offsetSeconds: DeviceZone().offsetSeconds(at: Instant(ms: BoardClock().nowMs())) - offset * 86_400)
        let runner = ActionRunner(replica: runtime.journalEngine, registry: SyncSchema.registry, zone: zone)
        let saved = try runner.run(SavePage(day: model.journal.today.adding(days: -offset), document: PageDocument(body: body), retiring: ["placeholder", "scales"]))
        guard saved.refusal == nil else { throw PlayedTake.Unavailable() }
      }
      let saved = try runtime.runner.run(SavePage(day: model.journal.today, document: PageDocument(body: script.page), retiring: ["placeholder", "scales"]))
      guard saved.refusal == nil else { throw PlayedTake.Unavailable() }
      model.refresh()
      let take = try PlayedTake(script, model: model, runtime: runtime)
      model.journal.talk = take.driver
      Task { await take.play() }
    } catch {
      model.journal.error = "Couldn't prepare the Talk fixture."
    }
    return true
    #else
    return false
    #endif
  }

  // Talk's AI service where the app runs on the model server: always played, so no board talks to the service (§9). A
  // board whose take speaks, launched again over its store (`-restore-board`) after the app was ended during that take,
  // answers the take's first session with its settled words a moment after launch, so the recovery of its mark is seen
  // (§5.6).
  static func transport(for runtime: AppRuntime) -> (any AiTransport)? {
    #if DEBUG && targetEnvironment(simulator)
    guard runtime.settings.modelServer else { return nil }
    let service = PlayedTalkService(allowance: PlayedTake.allowance())
    guard let board = runtime.settings.board, board.hasPrefix("journal-talk-"), runtime.settings.restoreBoard,
          case .speaks = PlayedTake.Script(board: board).service else { return service }
    // The page is seen holding the words as they arrived for 12 s, longer than a test's read of it can take on a runner.
    Task {
      try? await Task.sleep(for: .seconds(12))
      let settled = PlayedTake.ended(PlayedTake.turns[0..<3], stop: "completed", code: nil, allowance: PlayedTake.allowance())
      service.results.give(.json(settled, status: 200), to: PlayedTake.call(1))
    }
    return service
    #else
    return nil
    #endif
  }

  // Talk's microphone where a launch says `-talk-microphone played`: the played one speaking phrases, so a take runs
  // through a real server's door with no voice (journal-talk.md §9, through the real door).
  static func microphone() -> (any Microphone)? {
    #if DEBUG && targetEnvironment(simulator)
    let arguments = RelaunchArguments.current
    guard let index = arguments.firstIndex(of: "-talk-microphone"), arguments.dropFirst(index + 1).first == "played" else { return nil }
    return PlayedMicrophone(.granted, voice: .phrases)
    #else
    return nil
    #endif
  }
}

#if DEBUG && targetEnvironment(simulator)
// One played take: the driver over the played parts, and the script the service plays once Talk is pressed.
@MainActor final class PlayedTake {
  struct Unavailable: Error {}

  // What a board's script names: who is signed in, the connection, Windmill One, the allowance, the pass door, the
  // microphone's permission, today's page, the hour the store's day is at, and what the service does once the take opens.
  struct Script {
    enum Service {
      case none, holdsTheDoor, listens, speaks, lastMinute, limit, dayEnd, cut(String), failsAfterStarted(String)
      case firstFailure(String), bridges, bridgeFails, takesTheMicrophone(CaptureStop), fillsThePage, meetsAChangeElsewhere
    }

    let name: String
    var signedIn = true
    var online = true
    var windmillOne = true
    var allowance = PlayedTake.allowance()
    var passRefusal: String?
    var microphone = PlayedMicrophone.Permission.granted
    var page = PlayedTake.today
    // Seconds before the store's midnight the board's moment stands, as the driver's day reads it; nil for the day's noon.
    var beforeMidnight: Int?
    var service = Service.speaks
    // How long after Talk's `end` the service settles what it heard: under the take's `END_WAIT`, which would end it first.
    var settlesAfter = Duration.seconds(2)

    init(board: String) {
      name = String(board.dropFirst("journal-talk-".count)).replacingOccurrences(of: "-DWC", with: "").replacingOccurrences(of: "-RM", with: "")
      switch name {
      case "signed-out": signedIn = false
      case "offline": online = false; service = .none
      case "update": passRefusal = "client-update-required"; service = .none
      case "no-windmill-one": windmillOne = false; service = .none
      case "unfunded": allowance = PlayedTake.allowance(transcription: false); service = .none
      case "allowance-used": allowance = PlayedTake.allowance(code: "subject_exhausted", returnsAt: PlayedTake.firstOfOctober); service = .none
      case "microphone-off": microphone = .refused; service = .none
      case "microphone-ask": microphone = .asked; service = .listens
      case "page-full-press": page = PlayedTake.filled(leaving: 2); service = .none
      case "day-end-press": beforeMidnight = 10; service = .none
      case "connecting": service = .holdsTheDoor
      case "listening": service = .listens
      case "finishing": settlesAfter = .seconds(12)
      case "last-minute": service = .lastMinute
      case "limit": service = .limit
      case "midnight": beforeMidnight = 90; service = .dayEnd
      case "microphone-taken": service = .takesTheMicrophone(.interrupted)
      case "microphone-gone": service = .takesTheMicrophone(.deviceGone)
      case "capture-failed": service = .takesTheMicrophone(.failed(CaptureFailure(kind: .engine)))
      case "idle": service = .cut("idle")
      case "allowance-cut": service = .cut("subject_exhausted")
      case "funding-cut": service = .cut("funding_required")
      case "paused-cut": service = .cut("paused")
      case "unnamed-cut": service = .cut("went_away")
      case "busy-failed": service = .failsAfterStarted("accounting_unavailable")
      case "another-request": service = .firstFailure("concurrency_exhausted")
      case "busy": service = .firstFailure("busy")
      case "off": service = .firstFailure("provider_unavailable")
      case "defect": service = .firstFailure("invalid_request")
      case "bridge": service = .bridges
      case "bridge-failed": service = .bridgeFails
      case "page-full": page = PlayedTake.filled(leaving: 120); service = .fillsThePage
      case "undo-page-changed": service = .meetsAChangeElsewhere
      default: break
      }
    }
  }

  // The design's fixture (docs/design/ios/journal-talk.md): today's page, and what the take says, turn by turn.
  static let today = "Short walk, then an early night. The rain had stopped by six and I finally finished the book."
  static let turns = ["Walked the long way round the park.", "The light was low and gold,", "and for once I didn't reach for my phone.",
                      "Then soup, and the radio on low.", "Tomorrow I want to walk it again."]
  static let firstOfOctober: Int64 = 1_790_856_000_000

  let script: Script
  let driver: TalkDriver
  let service: PlayedTalkService
  let microphone: PlayedMicrophone
  let clock: SkippingClock
  // The room's own hand on the store, which writes as another device's change lands (03.34P).
  let elsewhere: (String) throws -> Void

  init(_ script: Script, model: AppModel, runtime: AppRuntime) throws {
    let service = PlayedTalkService(allowance: script.allowance), microphone = PlayedMicrophone(script.microphone), clock = SkippingClock()
    (self.script, self.service, self.microphone, self.clock) = (script, service, microphone, clock)
    let day = model.journal.today
    elsewhere = { body in _ = try runtime.runner.run(SaveWords(day: day, body: body, retiring: [])) }
    let telemetry = TalkTelemetry(model.telemetry)
    let transport: any AiTransport = script.passRefusal.map { PassDoorRefusing(service, code: $0) } ?? service
    let online = script.online
    let client = ServiceAiClient(transport: transport, clock: AiSystemClock(), diagnostics: telemetry,
                                 credentials: { seat in AiCredentials(session: runtime.journalEngine.tokens.token(for: seat.key)?.value) },
                                 connection: { online })
    let engine = runtime.journalEngine
    let access = TalkAccess(session: { TalkAccess.Session(runtime) }, pulled: { engine.pulledSinceStart(Journal.scope) },
                            subscription: BoardSubscription(windmillOne: script.windmillOne), client: client, microphone: microphone,
                            telemetry: telemetry, standings: model.talkStandings, services: model.aiServices, clock: clock)
    let runner = script.beforeMidnight.map { seconds in
      ActionRunner(replica: runtime.journalEngine, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 43_200 - seconds), holdRemovals: false)
    } ?? runtime.runner
    var calls = 0
    driver = try TalkDriver(
      runner: runner, access: access,
      capture: MicrophoneCapture(microphone: microphone, foreground: ApplicationForeground(), telemetry: telemetry),
      room: model.journal,
      backgroundTime: runtime.background, keepAwake: { ScreenAwake.app.keep($0, for: .talk) }, clock: clock,
      mint: {
        calls += 1
        return PlayedTake.call(calls)
      })
  }

  static func call(_ number: Int) -> String { String(format: "fixturecall%011ld", number) }

  // The service's side of the script, from the moment the live door is asked for.
  func play() async {
    switch script.service {
    case .none, .holdsTheDoor: return
    case .firstFailure(let code):
      guard let socket = await opened(1, starting: false) else { return }
      socket.say(Self.failed(code))
    case .listens:
      _ = await opened(1)
    case .speaks:
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<2], then: "and for once I didn't reach for my", on: socket)
      await finish(Self.turns[0..<3], on: socket)
    case .lastMinute:
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<4], then: "Tomorrow I want to", on: socket)
      if let mustEndBy = driver.mustEndBy { clock.skipped += mustEndBy - 42_000 - driver.now() }
      await finish(Self.turns[0..<5], on: socket)
    case .limit, .dayEnd:
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<5], then: nil, on: socket)
      if let mustEndBy = driver.mustEndBy { clock.skipped += mustEndBy - driver.now() }
      await finish(Self.turns[0..<5], on: socket)
    case .takesTheMicrophone(let stop):
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<3], then: nil, on: socket)
      microphone.end(stop)
      await finish(Self.turns[0..<3], on: socket)
    case .cut(let code):
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<3], then: nil, on: socket)
      socket.say(Self.ended(Self.turns[0..<3], stop: "cut", code: code,
                            allowance: code == "subject_exhausted" ? Self.allowance(code: code, returnsAt: Self.firstOfOctober) : Self.allowance()))
    case .failsAfterStarted(let code):
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<3], then: nil, on: socket)
      socket.say(.object(["type": "failed", "code": .string(code), "text": .string(Self.turns[0..<3].joined(separator: " ")), "seconds": 3,
                          "charged": .null, "allowance": Self.allowance()]))
    case .bridges, .bridgeFails:
      // The lost session heard up to "reach for my", which its result says once the bridge has stood a while; the new
      // session hears the rest.
      guard let first = await opened(1) else { return }
      await speak(Self.turns[0..<2], then: "and for once I didn't reach for my", on: first)
      first.hangUp()
      try? await Task.sleep(for: .seconds(6))
      let heard = Self.turns[0..<2] + ["and for once I didn't reach for my"]
      service.results.give(.json(Self.ended(heard, stop: "completed", code: nil, allowance: Self.allowance()), status: 200), to: Self.call(1))
      if case .bridgeFails = script.service { return service.upgrades.give(.offline, to: Self.call(2)) }
      guard let second = await opened(2) else { return }
      await speak(["phone."], then: nil, on: second)
      await finish(["phone."], on: second)
    case .fillsThePage:
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<4], then: nil, on: socket)
      await finish(Self.turns[0..<4], on: socket)
    case .meetsAChangeElsewhere:
      guard let socket = await opened(1) else { return }
      await speak(Self.turns[0..<3], then: nil, on: socket)
      await finish(Self.turns[0..<3], on: socket)
      while driver.phase != .ended {
        do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
      }
      try? elsewhere(Self.today + " Rang home after.\n\n" + Self.turns[0..<3].joined(separator: " "))
    }
  }

  // The session's door answered once Talk asks for it, and `started` said, unless it opens to refuse.
  func opened(_ number: Int, starting: Bool = true) async -> PlayedLiveSocket? {
    let callId = Self.call(number)
    while service.upgrades.waiters(for: callId) == 0 {
      do { try await Task.sleep(for: .milliseconds(100)) } catch { return nil }
    }
    try? await Task.sleep(for: .milliseconds(600))
    let socket = service.open(callId)
    if starting { socket.say(["type": "started", "callId": .string(callId), "remainingSeconds": 24_705]) }
    return socket
  }

  // Whole turns, each its words one by one and then settled, and then a turn's first words left unsettled.
  func speak(_ turns: ArraySlice<String>, then unsettled: String?, on socket: PlayedLiveSocket) async {
    for (number, text) in zip(turns.indices, turns) {
      await say(text, turn: number + 1, on: socket)
      socket.say(["type": "turn", "turn": JSON(number + 1), "text": .string(text)])
    }
    if let unsettled { await say(unsettled, turn: turns.endIndex + 1, on: socket) }
  }

  func say(_ text: String, turn: Int, on socket: PlayedLiveSocket) async {
    for (index, word) in text.split(separator: " ").enumerated() {
      try? await Task.sleep(for: .milliseconds(140))
      socket.say(["type": "text", "turn": JSON(turn), "delta": .string((index == 0 ? "" : " ") + word)])
    }
  }

  // Once Talk sends `end`, the service settles what it heard after the script's wait, so the take is seen finishing.
  func finish(_ turns: ArraySlice<String>, on socket: PlayedLiveSocket) async {
    while !socket.sent.contains(.text(#"{"type":"end"}"#)) && !socket.closed {
      do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
    }
    try? await Task.sleep(for: script.settlesAfter)
    socket.say(["type": "turn", "turn": JSON(turns.endIndex), "text": .string(turns.last ?? "")])
    socket.say(Self.ended(turns, stop: "completed", code: nil, allowance: Self.allowance()))
  }

  static func ended(_ turns: ArraySlice<String>, stop: String, code: String?, allowance: JSON) -> JSON {
    .object(["type": "ended", "stop": .string(stop), "code": code.map(JSON.string) ?? .null, "text": .string(turns.joined(separator: " ")),
             "seconds": 3, "charged": "0.000850002", "allowance": allowance])
  }

  static func failed(_ code: String) -> JSON {
    .object(["type": "failed", "code": .string(code), "text": "", "seconds": 0, "charged": .null, "allowance": allowance()])
  }

  // An allowance in the AI service's shape (AI service §6.3): Windmill One's, funded unless told otherwise.
  static func allowance(transcription: Bool = true, code: String = "ok", returnsAt: Int64? = nil) -> JSON {
    .object(["tier": transcription ? "one" : "free", "period": "billing_period", "limit": "7", "used": "0.1", "reserved": "0",
             "remaining": "6.9", "resetsAt": 1_802_592_000_000, "budgetResetsAt": returnsAt.map { JSON($0) } ?? .null, "code": .string(code),
             "capabilities": ["text": ["large": "large", "medium": "medium", "small": "small"], "transcription": .bool(transcription)]])
  }

  // Today's page with Thursday's words repeated before it until it leaves `room` bytes of the page's limit.
  static func filled(leaving room: Int) -> String {
    let filler = "Quiet day. Parser notes done; nothing else moved at all. "
    let target = JournalRules.body.max - room - today.utf8.count - 2
    return String(repeating: filler, count: target / filler.utf8.count) + String(repeating: ".", count: target % filler.utf8.count) + "\n\n" + today
  }
}

// The AI service's pass door refusing every pass with `code`, as it does a retired build; everything else is the played
// service's.
@MainActor final class PassDoorRefusing: AiTransport {
  let service: PlayedTalkService
  let code: String

  init(_ service: PlayedTalkService, code: String) { self.service = service; self.code = code }

  func send(_ request: AiRequest) async throws -> AiResponse {
    guard request.path == "/v1/ai/passes" else { return try await service.send(request) }
    return PlayedTalkService.json(["error": "AI access could not be started.", "code": .string(code)], status: 426)
  }

  func upgrade(_ request: AiRequest, subprotocol: String) async throws -> AiUpgrade { try await service.upgrade(request, subprotocol: subprotocol) }
}

@MainActor final class BoardSubscription: SubscriptionReading {
  let windmillOne: Bool

  init(windmillOne: Bool) { self.windmillOne = windmillOne }

  func read() async throws -> Subscription { Subscription(windmillOne: windmillOne) }
}

// A microphone that hears a voice a tenth of a second at a time, with the permission it is given or, asked, the system's
// own; and that a script can take away as the system does. The boards' voice rises and falls and is never a pause; the
// real door's says a second of speech and pauses two, over and over: the pause rule commits each phrase after seven quiet
// frames, and two quiet seconds hold a whole quiet block whatever the phase a session begins at, so its floor stays zero.
@MainActor final class PlayedMicrophone: Microphone {
  enum Permission {
    case granted, refused, asked
  }

  enum Voice {
    case risingAndFalling, phrases
  }

  let permitting: Permission
  let voice: Voice
  let system = SystemMicrophone()
  var hearing: Task<Void, Never>?
  var lost: (@MainActor (CaptureStop) -> Void)?

  init(_ permitting: Permission, voice: Voice = .risingAndFalling) {
    self.permitting = permitting
    self.voice = voice
  }

  var permission: MicrophonePermission {
    switch permitting {
    case .granted: .granted
    case .refused: .refused
    case .asked: system.permission
    }
  }

  func requestPermission() async -> MicrophonePermission {
    guard permitting == .asked else { return permission }
    return await system.requestPermission()
  }

  func open(hear: @escaping @Sendable (AVAudioPCMBuffer) -> Void, lost: @escaping @MainActor (CaptureStop) -> Void) throws(CaptureStop) {
    self.lost = lost
    guard let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 24_000, channels: 1, interleaved: false) else {
      throw .failed(.format)
    }
    let voice = voice
    hearing = Task {
      var frame = 0
      while !Task.isCancelled {
        guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 2_400), let samples = buffer.floatChannelData?[0] else { return }
        buffer.frameLength = 2_400
        let loudness = switch voice {
        case .risingAndFalling: 0.01 + 0.09 * (1 + sin(Double(frame) / 2)) / 2
        case .phrases: frame % 30 < 10 ? 0.1 : 0
        }
        for index in 0..<2_400 { samples[index] = Float(loudness * sin(2 * .pi * 220 * Double(index) / 24_000)) }
        hear(buffer)
        frame += 1
        try? await Task.sleep(for: .milliseconds(100))
      }
    }
  }

  func close() {
    hearing?.cancel()
    hearing = nil
  }

  func end(_ stop: CaptureStop) {
    close()
    lost?(stop)
  }
}

// The take's clock as the system's monotonic one, moved on by what the script skips, so ten minutes or a day's end come
// at once; a wait wakes when the clock reaches its instant either way.
@MainActor final class SkippingClock: AiClock {
  let system = AiSystemClock()
  var skipped: Int64 = 0

  var nowMs: Int64 { system.nowMs + skipped }

  func wait(ms: Int64) async throws { try await waitUntil(nowMs + ms) }

  func waitUntil(_ deadline: Int64) async throws {
    while nowMs < deadline { try await Task.sleep(for: .milliseconds(min(100, deadline - nowMs))) }
  }
}
#endif

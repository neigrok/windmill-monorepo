import Foundation
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncCore
import SyncEngine
import SyncIOS
import SyncSchema
import SyncStore
import SyncTesting
import WindmillPlatform
@testable import Windmill

// The model server as a phone reaches it with its pulls held while the gate is shut: every other request is answered at
// once and the live socket never opens, so a page another device wrote reaches the phone only by a pull the test lets go.
nonisolated final class HeldPulls: SyncTransport {
  let server: JournalModelTransport
  let gate = RecoveryGate()

  init(_ server: JournalModelTransport) { self.server = server }

  func hello(token: SessionToken?) async -> Reply<HelloResponse> { await server.hello(token: token) }
  func push(_ request: PushRequest, token: SessionToken) async -> Reply<PushResponse> { await server.push(request, token: token) }
  func pull(_ request: PullRequest, token: SessionToken?) async -> Reply<PullResponse> {
    guard await gate.wait() else { return .unreachable }
    return await server.pull(request, token: token)
  }
  func openLive(token: SessionToken) async -> Reply<any LiveConnection> { .unreachable }
}

// §5.1 step 1 and §5.6 on a phone launched again over the copy it stored, after another device of the account wrote
// today's page: a slow press, a quick open and a recovery each wait until a pull of this launch has brought the journal's
// scope to its head, so a take never writes over a page the phone has not pulled.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct TalkPullTests {
  // Talk on the phone launched again, its pulls held: the check and the driver over its runtime, reading its session and
  // its pull as the app composes them, with Windmill One and the AI service played and the microphone allowed.
  @MainActor struct Phone {
    let runtime: AppRuntime
    let pulls: HeldPulls
    let account: String
    let driver: TalkDriver
    let room: PlayedRoom
    let subscription: PlayedSubscription
    let service: PlayedTalkService
    let telemetry: TelemetryLog

    // Today's page and the mark as the phone's store holds them.
    func stored() throws -> HeldPage { try runtime.runner.read(Journal.scope) { try HeldPage($0) } }

    func close() {
      driver.end()
      try? runtime.journalEngine.tokens.delete(for: account)
    }
  }

  // The phone as a process left it: signed in and the journal pulled whole, and, where `marked`, a take's page and its
  // mark stored and the page pushed. Another device then writes today's page, and the phone launches again over the same
  // copy and keychain, its pulls held; a quick open's standing is kept where `quick`.
  func relaunched(marked: Bool = false, quick: Bool = false) async throws -> Phone {
    let directory = URL.temporaryDirectory.appending(path: UUID().uuidString), keychain = "works.windmill.talk-pull-tests.\(UUID())"
    let server = JournalModelTransport(), identity = server.identity(email: "talk-pull@example.com")
    let today = try await firstLaunch(over: directory, keychain: keychain, server: server, identity: identity, marked: marked)
    try await Self.laptopWrites(today, to: server, as: identity)
    let pulls = HeldPulls(server)
    await pulls.gate.setBlocked()
    let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory, service: keychain, transports: GivenTransports(shared: pulls),
                                 connectivity: SwitchedConnectivity())
    await runtime.journalEngine.start()
    try await Self.eventually("the phone asks for the journal") { await pulls.gate.waiting }
    let telemetry = TelemetryLog(), talk = TalkTelemetry(telemetry), clock = AiSystemClock(), engine = runtime.journalEngine
    let service = PlayedTalkService(allowance: try Contract.wire().member("allowances").member("one_subscription"))
    let client = ServiceAiClient(transport: service, clock: clock, diagnostics: talk,
                                 credentials: { seat in AiCredentials(session: runtime.journalEngine.tokens.token(for: seat.key)?.value) },
                                 connection: { engine.status.online })
    let microphone = TestMicrophone(), subscription = PlayedSubscription(), room = PlayedRoom()
    let standings = TalkStandingPreferences(UserDefaults(suiteName: UUID().uuidString)!)
    if quick { standings.keep(TalkAccess.Standing(account: identity.account, opensQuick: true)) }
    let access = TalkAccess(session: { TalkAccess.Session(runtime) }, pulled: { engine.pulledSinceStart(Journal.scope) },
                            subscription: subscription, client: client, microphone: microphone, telemetry: talk, standings: standings,
                            services: .answered(on: [.talk]), clock: clock)
    let driver = try TalkDriver(
      runner: runtime.runner, access: access,
      capture: MicrophoneCapture(microphone: microphone, foreground: PlayedForeground(), telemetry: talk, sleep: PlayedTicks().sleep),
      room: room, backgroundTime: BackgroundActivity(time: PlayedBackgroundTime()), keepAwake: { _ in }, clock: clock,
      mint: { "BBBBBBBBBBBBBBBBBBBBBB" })
    return Phone(runtime: runtime, pulls: pulls, account: identity.account, driver: driver, room: room, subscription: subscription,
                 service: service, telemetry: telemetry)
  }

  // The phone's first launch, stopped once it has pulled the journal whole and, where `marked`, pushed a take's page with
  // its mark stored: offline, then let go until its store closes, so nothing of it reaches the copy again. Answers its
  // today.
  func firstLaunch(over directory: URL, keychain: String, server: JournalModelTransport, identity: AuthIdentity,
                   marked: Bool) async throws -> LocalDay {
    weak var store: Store?
    let today: LocalDay
    do {
      let network = SwitchedConnectivity()
      let runtime = try AppRuntime(settings: AppSettings(arguments: ["app"], bundle: .tests), directory: directory, service: keychain,
                                   transports: GivenTransports(shared: HeldPulls(server)), connectivity: network)
      _ = try await runtime.journalEngine.signIn(account: identity.account, token: identity.token)
      await runtime.journalEngine.start()
      try await Self.eventually("the first launch pulls the journal whole") { runtime.journalEngine.pulledSinceStart(Journal.scope) }

      let moment = try runtime.runner.moment()
      if marked {
        let page = "Up early.\n\nWalked to"
        let mark = TalkMark(day: moment.today.text, bytesBefore: 9, pageDigest: TalkMark.digest(of: page),
                            sessions: [TalkMark.Session(callId: "AAAAAAAAAAAAAAAAAAAAAA", bytesSaved: 9, heardAt: moment.now.ms)])
        _ = try runtime.runner.run(SaveSpoken(day: moment.today, body: page, source: "spoken", mark: mark))
        let row = RecordKey("page", RecordID(moment.today.text))
        try await Self.eventually("the take's page reaches the server") {
          server.state.withLock { $0.server.state.rows.values.contains { $0[row] != nil } }
        }
      }

      network.set(online: false)
      store = runtime.journalEngine.store
      today = moment.today
    }
    try await Self.eventually("the first launch's engine stops and closes its store") { store == nil }
    return today
  }

  // Another device of the account writes today's page: its push of the journal's save, stamped now, which the server
  // applies.
  static func laptopWrites(_ day: LocalDay, to server: JournalModelTransport, as identity: AuthIdentity) async throws {
    let stamp = try ContentClock.next(now: Int64(Date().timeIntervalSince1970 * 1_000) + 1, actor: "laptop")
    let save = try SavePageCommand(day: day, document: PageDocument(body: "Written on the laptop."), stamp: stamp)
    let command = Command(name: SavePageCommand.name, args: .object(JSON.Object(uniqueKeysWithValues: save.args.map { ($0.key, $0.value) })))
    let push = PushRequest(replica: "rp_00000000000000000000000000000002", account: identity.account, ackThrough: 0,
                           intents: [Intent(n: 1, scope: Journal.scope, command: command)])
    let reply = await server.push(push, token: identity.token)
    let applied = if case .answered(.ok(let response)) = reply, case .ok? = response.results.first?.verdict { true } else { false }
    try #require(applied, "the other device's save is applied")
  }

  // Waits, within ten seconds, until `condition` holds.
  static func eventually(_ what: Comment, _ condition: () async -> Bool) async throws {
    for _ in 0..<1_000 {
      if await condition() { return }
      try await Task.sleep(for: .milliseconds(10))
    }
    try #require(await condition(), what)
  }

  // Another device wrote today's page, and the phone presses before its pull lands: the press waits as connecting, reading
  // and writing nothing, and once the pull lands its take's head is the page the other device wrote.
  @Test func aSlowPressWaitsForThePullAndTakesTheOtherDevicesPageAsItsHead() async throws {
    let phone = try await relaunched()
    defer { phone.close() }
    let press = phone.driver.press()
    try await Task.sleep(for: .milliseconds(500))
    #expect(phone.driver.checking && phone.driver.phase == nil && phone.subscription.reads == 0)
    #expect(try phone.stored().mark == nil)
    await phone.pulls.gate.release()
    await press?.value
    try await TalkDriverTests.waitUntil { phone.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    let held = try phone.stored()
    TalkDriverTests.same(held.text, "Written on the laptop.", "the page the other device wrote")
    TalkDriverTests.same(held.mark?.pageDigest, TalkMark.digest(of: "Written on the laptop."), "the take's head")

    // The door refuses the take, so the test ends with none left opening.
    phone.service.upgrades.give(.refused(status: 400), to: "BBBBBBBBBBBBBBBBBBBBBB")
    try await TalkDriverTests.waitUntil { phone.driver.ended != nil }
  }

  // A quick open listens at the touch while its check waits for the pull, writing nothing; once the pull lands the check
  // passes, and the take reads its head only then: the page the other device wrote.
  @Test func aQuickOpenListensWhileItsCheckWaitsForThePullAndReadsItsHeadAfter() async throws {
    let phone = try await relaunched(quick: true)
    defer { phone.close() }
    let press = phone.driver.press()
    #expect(phone.driver.microphoneOpen)
    try await Task.sleep(for: .milliseconds(500))
    #expect(phone.driver.checking && phone.driver.microphoneOpen && phone.subscription.reads == 0)
    #expect(try phone.stored().mark == nil && phone.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 0)
    await phone.pulls.gate.release()
    await press?.value
    try await TalkDriverTests.waitUntil { phone.service.upgrades.waiters(for: "BBBBBBBBBBBBBBBBBBBBBB") == 1 }
    let held = try phone.stored()
    TalkDriverTests.same(held.text, "Written on the laptop.", "the page the other device wrote")
    TalkDriverTests.same(held.mark?.pageDigest, TalkMark.digest(of: "Written on the laptop."), "the take's head")

    // The door refuses the take, so the test ends with none left opening.
    phone.service.upgrades.give(.refused(status: 400), to: "BBBBBBBBBBBBBBBBBBBBBB")
    try await TalkDriverTests.waitUntil { phone.driver.ended != nil }
  }

  // The phone relaunches with its stored cursor, its pull held and a take's mark standing: the room's word begins no
  // recovery and tells why it waits. Once the pull lands the recovery reads the session's result, finds the page the
  // other device wrote, and clears the mark with nothing written over it.
  @Test func aRecoveryWaitsForThePullAndLeavesThePageTheOtherDeviceWrote() async throws {
    let phone = try await relaunched(marked: true)
    defer { phone.close() }
    phone.driver.recover()
    #expect(phone.driver.phase == nil && phone.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 0)
    #expect(try phone.stored().mark != nil && phone.telemetry.all == [TalkDriverTests.waiting("scope")])
    await phone.pulls.gate.release()
    try await Self.eventually("the pull lands") { phone.runtime.journalEngine.pulledSinceStart(Journal.scope) }
    phone.driver.recover()
    try await TalkDriverTests.waitUntil { phone.service.results.waiters(for: "AAAAAAAAAAAAAAAAAAAAAA") == 1 }
    phone.service.results.give(.json(try Contract.last("completed", "Walked to the river."), status: 200), to: "AAAAAAAAAAAAAAAAAAAAAA")
    try await TalkDriverTests.waitUntil { phone.driver.phase == .recovered }
    let held = try phone.stored()
    TalkDriverTests.same(held.text, "Written on the laptop.", "the page the other device wrote")
    #expect(held.mark == nil)
    #expect(phone.telemetry.all == [TalkDriverTests.waiting("scope"), TalkDriverTests.recovered("recovered", answered: 1)])
  }
}

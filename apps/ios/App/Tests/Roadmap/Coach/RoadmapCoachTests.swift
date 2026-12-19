import Foundation
import UIKit
import Testing
import RoadmapLayout
import Agent
import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
import Synchronization
import WindmillPlatform
@testable import Windmill

// Roadmap Coach in the room (roadmap-ios.md §8): a turn on the Coach engine over the room's runner, played by the service a
// Debug launch plays, so no test calls the AI service or a provider.
@Suite(.serialized) @MainActor struct RoadmapCoachTests {
  final class NoLease: CoachWorkLease {
    func acquire(expired: @escaping @MainActor () -> Void) {}
    func release() {}
  }

  // The played service, but for the allowance a test sets, which every read after answers, and the allowance a test has a
  // round's `subject_exhausted` refusal carry.
  @MainActor final class Answering: AiTransport {
    let played: PlayedAiService
    var allowance: JSON?
    var refused: JSON?
    var reads = 0

    init(_ played: PlayedAiService) { self.played = played }

    func send(_ request: AiRequest) async throws -> AiResponse {
      if let refused, request.method == "PUT", request.path.hasPrefix("/v1/calls/") {
        return PlayedAiService.json(429, ["code": "subject_exhausted", "allowance": refused])
      }
      guard let allowance, request.method == "GET", request.path == "/v1/allowance" else { return try await played.send(request) }
      reads += 1
      return PlayedAiService.json(200, allowance)
    }

    func cancel() { played.cancel() }
  }

  // The phone's replica, but for what a test has it do: refuse the writes `refuses` names, `stale`, as a sync engine refuses
  // a write it cannot take; and fail the first read after a write `breaksReads` names has landed.
  nonisolated final class FaultyReplica: Replica {
    struct Broken: Error {}
    let base: any Replica
    let refuses = Mutex<@Sendable (SyncAPI.Gesture) -> Bool>({ _ in false })
    let breaksReads = Mutex<@Sendable (SyncAPI.Gesture) -> Bool>({ _ in false })
    let broken = Mutex(false)

    init(_ base: any Replica) { self.base = base }

    func commitAct<T>(planned: ActiveBinding?, _ prepare: (any ActContext) throws -> (ActRequest?, T),
                      segment: (T, Int, any CommitContext) throws -> SyncAPI.Gesture) throws -> (outcome: ActCommitOutcome?, value: T) {
      let (refuses, breaks) = (self.refuses.withLock { $0 }, breaksReads.withLock { $0 })
      var prepared: T?
      var breaking = false
      do {
        let committed = try base.commitAct(planned: planned, { context in
          let made = try prepare(context)
          prepared = made.1
          return made
        }, segment: { value, index, context in
          let gesture = try segment(value, index, context)
          if refuses(gesture) { throw Broken() }
          breaking = breaking || breaks(gesture)
          return gesture
        })
        if breaking { broken.withLock { $0 = true } }
        return committed
      } catch is Broken {
        return (.refused(segment: 0, code: .stale, detail: nil), prepared!)
      }
    }

    func read<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
      if broken.withLock({ let was = $0; $0 = false; return was }) { throw Broken() }
      return try base.read(scope, body)
    }

    func commit<T>(_ scope: ScopeRef, planned: ActiveBinding?, _ body: (any CommitContext) throws -> (SyncAPI.Gesture?, T)) throws -> (outcome: CommitOutcome?, value: T) {
      try base.commit(scope, planned: planned, body)
    }
    func cancelHeld(_ gestureId: String) throws -> Bool { try base.cancelHeld(gestureId) }
    func requestInverse(_ actId: String, slots: [ActUndo.Segment]?) throws -> InverseResult { try base.requestInverse(actId, slots: slots) }
    func readInverseResult(_ requestId: String) throws -> InverseResult { try base.readInverseResult(requestId) }
    func releaseReversibleAct(_ actId: String) throws -> Bool { try base.releaseReversibleAct(actId) }
    func mintID(_ type: String) throws -> RecordID { try base.mintID(type) }
    func physNow() throws -> Int64 { try base.physNow() }
    func dismissNotice(_ id: String) throws -> Bool { try base.dismissNotice(id) }
  }

  // A write of Coach's message that opens it, that ends it, its end or its failure, and that takes it back.
  static let opens: @Sendable (SyncAPI.Gesture) -> Bool = { gesture in
    gesture.changes.contains { change in
      guard change.type == CoachMessage.type, case .create = change.operation else { return false }
      return true
    }
  }
  static let ends: @Sendable (SyncAPI.Gesture) -> Bool = { gesture in
    gesture.changes.contains { change in
      guard change.type == CoachMessage.type, case .update = change.operation, let state = change.values["state"] else { return false }
      return state != .string("running")
    }
  }
  static let takesBack: @Sendable (SyncAPI.Gesture) -> Bool = { gesture in
    gesture.changes.contains { change in
      guard change.type == CoachMessage.type, case .delete = change.operation else { return false }
      return true
    }
  }

  // The AI client as the turn uses it, over the phone's: a round a test plays in the service's place, and what a test does
  // once a round's refusal has come back and before the turn hears of it.
  @MainActor final class Relay: Agent.AiClient {
    let base: any Agent.AiClient
    var round: [AiEvent]?
    var afterRefusal: (@MainActor (Agent.Profile, Agent.Seat) async -> Void)?

    init(_ base: any Agent.AiClient) { self.base = base }

    var connected: Bool { base.connected }

    func allowance(profile: Agent.Profile, seat: Agent.Seat) async throws -> JSON { try await base.allowance(profile: profile, seat: seat) }

    func upload(_ pictures: [Agent.Picture], profile: Agent.Profile, seat: Agent.Seat) async throws {
      try await base.upload(pictures, profile: profile, seat: seat)
    }

    func call(id: String, request: JSON, profile: Agent.Profile, seat: Agent.Seat, pictures: [Agent.Picture],
              receive: @escaping @MainActor (AiEvent) async throws -> Void) async throws {
      if let round {
        for event in round { try await receive(event) }
        return
      }
      do { try await base.call(id: id, request: request, profile: profile, seat: seat, pictures: pictures, receive: receive) } catch let refused as AiFailure {
        await afterRefusal?(profile, seat)
        throw refused
      }
    }

    func recover(id: String, profile: Agent.Profile, seat: Agent.Seat, receive: @escaping @MainActor (AiEvent) async throws -> Void) async throws {
      try await base.recover(id: id, profile: profile, seat: seat, receive: receive)
    }

    func invalidAnswer() { base.invalidAnswer() }
    func stopAskingAgain() { base.stopAskingAgain() }
    func seatWillChange() { base.seatWillChange() }
  }

  struct Phone {
    let engine: SteppedEngine
    let replica: FaultyReplica
    let runner: ActionRunner
    let room: RoadmapModel
    let coach: RoadmapCoach
    let telemetry: TelemetryRecorder
    let planted: CreateRoadmap.Result
    let answering: Answering
    let relay: Relay
  }

  // A phone on the model server, signed in as `account` or signed out when nil, with *Learn to sail* open, two of its steps
  // done, and Coach on the played service; `seat` reads the seat a turn runs under, the account's by default, and `textEvery`
  // how often an answer's words are written.
  func phone(account: String? = "acct-1", allowance: PlayedAiService.Allowance = .ok, online: Bool = true,
             seat read: (@MainActor () throws -> Agent.Seat)? = nil, installation: @escaping @MainActor () async throws -> Void = {},
             textEvery: Duration = .zero, services: AiServicesModel = .answered(on: [.coach])) async throws -> Phone {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, seed: 1, account: account,
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let replica = FaultyReplica(engine.replica)
    let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: true)
    let telemetry = TelemetryRecorder()
    let room = RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner,
                            phone: UserDefaults(suiteName: "coach-\(UUID().uuidString)")!, telemetry: telemetry,
                            wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
    let profile = try CoachProfile()
    let bound = Agent.Seat(kind: .bound, key: "acct-1")
    let seat = read ?? { bound }
    let host = RoadmapTurnHost(runner: runner, profile: profile, telemetry: telemetry, seat: seat, textEvery: textEvery)
    let ports = CoachTelemetry(telemetry: telemetry, truncated: { [weak host] in host?.lastEnd?.truncated ?? false },
                               door: { [weak host] in host?.door ?? "room" })
    let played = PlayedAiService(allowance: allowance, pace: .zero)
    let answering = Answering(played)
    let client = WitnessedAiClient(ServiceAiClient(transport: answering, clock: AiSystemClock(), diagnostics: ports,
                                                   credentials: { _ in AiCredentials(session: "session") }, connection: { online }))
    let relay = Relay(client)
    let turn = Turn(host: host, client: relay, telemetry: ports, runtime: CoachRuntime(clock: AiSystemClock(), lease: NoLease(), answers: services, expired: {}))
    let coach = RoadmapCoach(runner: runner, engine: .init(turn: turn, client: client, host: host), profile: profile, telemetry: telemetry,
                             seat: seat, installation: installation, online: { online }, services: services, freshness: { SyncFreshness() })
    coach.played = played
    coach.room = room
    room.coach = coach
    let planted = try RoadmapFixture.plantLearnToSail(runner, done: ["choose", "parts"])
    for _ in 0..<100 where room.shown == nil {
      await engine.settleViews()
      room.observe()
    }
    #expect(room.shown != nil)
    return Phone(engine: engine, replica: replica, runner: runner, room: room, coach: coach, telemetry: telemetry, planted: planted, answering: answering, relay: relay)
  }

  func step(_ key: String, of phone: Phone) -> (id: String, label: String) {
    let id = phone.planted.steps.first { $0.key == key }!.id.description
    return (id, phone.room.label(of: id, in: phone.planted.tree.description) ?? "")
  }

  func events(_ phone: Phone, _ name: String) -> [[String: String]] {
    phone.telemetry.entries.withLock { $0 }.filter { $0.name == name }.map(\.properties)
  }

  func subtasks(_ phone: Phone, of tree: ID<RoadmapEntry>? = nil) throws -> [String] {
    try phone.runner.read((tree ?? phone.planted.tree).overlay) { try $0.repository(Subtask.self).all(in: .drawn).map(\.label) }
  }

  func coachMessages(_ phone: Phone) throws -> [CoachMessage] {
    try phone.runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).all(in: .drawn) }.filter(\.isCoach)
  }

  func marks(_ phone: Phone) throws -> Int {
    try phone.runner.read(CoachMessage.scope) { try $0.devices(prefix: "runningTurn:") }.members.count
  }

  // The engine settles each Undo asked as the server answers it, and the room tells it on its next read of the copy.
  func settle(_ phone: Phone, until done: () -> Bool = { false }) async {
    for _ in 0..<20 where !done() {
      phone.engine.sync()
      await phone.engine.settleViews()
      phone.room.observe()
    }
  }

  @Test func aQuestionsAnswerStreamsIntoTheSheetAndItsRecordKeepsWhatCoachRead() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "What’s next?"
    await phone.coach.send()

    let conversation = try #require(phone.coach.conversation)
    #expect(conversation.thread.treeId == phone.planted.tree.description && conversation.thread.title == "What’s next?")
    #expect(conversation.messages.map(\.role) == ["person", "coach"])
    let answer = conversation.messages[1]
    #expect(answer.state == .completed)
    #expect(answer.text == "Rig the boat. It’s open now, and Read the wind can wait.")
    #expect(answer.calls == [CoachCall(ability: CoachCall.context, treeId: phone.planted.tree.description, steps: 8, done: 2)])
    #expect(answer.receipts == [])
    #expect(phone.coach.sheet && phone.coach.running == nil && phone.coach.field.isEmpty)
    #expect(CoachThreadView.readLine(answer.calls) == "Read your roadmap · 8 steps")
    #expect(try marks(phone) == 0, "the end lets go of the mark")
    #expect(phone.coach.hosts.isEmpty, "a turn that wrote nothing keeps no tool host")
    #expect(events(phone, "roadmap_coach_opened") == [["entry": "foot"]])
    let turn = try #require(events(phone, "roadmap_coach_turn").first)
    #expect(turn["state"] == "completed" && turn["seat"] == "bound" && turn["truncated"] == "false" && turn["ability_calls"] == "0" && turn["code"] == nil)
  }

  @Test func aDirectWriteIsItsReceiptInTheBandAndItsUndoIsTheReceiptsFateOnEveryDevice() async throws {
    let phone = try await phone()
    let read = step("read", of: phone)
    phone.coach.open(in: phone.room, about: read, from: .row)
    await phone.coach.send("add a subtask: note the wind direction")

    let receipt = CoachReceipt(ability: "update_node", treeId: phone.planted.tree.description, nodeId: read.id, label: "Read the wind", change: .changed,
                               items: ["Note the wind direction"])
    let answer = try #require(phone.coach.conversation?.messages.last)
    #expect(answer.state == .completed && answer.text.isEmpty && answer.receipts == [.read(receipt)])
    #expect(answer.calls?.map(\.ability) == [CoachCall.context, "update_node"])
    #expect(phone.coach.conversation?.thread.stepId == read.id)
    #expect(try subtasks(phone) == ["Note the wind direction"])
    #expect(phone.room.band?.says == .coachWrote(receipt) && phone.room.band?.says.words == "Subtask added · Note the wind direction")
    #expect(!phone.coach.sheet, "a direct write raises no sheet")
    #expect(events(phone, "roadmap_coach_ability") == [["name": "update_node", "outcome": "ok"]])

    // The band's Undo, asked twice, is told once; the turn's tool host closes once its one write is settled.
    let write = try #require(phone.room.band?.coach)
    phone.room.undo()
    phone.coach.undo(write)
    await settle(phone) { phone.room.band?.says == .coachUndone }
    #expect(try subtasks(phone) == [])
    #expect(phone.room.band?.says == .coachUndone && phone.room.band?.says.words == "Undone")
    let fates = try #require(phone.coach.conversation?.fates)
    #expect(fates.map(\.receipt) == [0] && fates.map(\.fate) == ["undone"])
    #expect(events(phone, "roadmap_coach_write_undone") == [["ability": "update_node", "outcome": "undone"]])
    #expect(phone.coach.hosts.isEmpty, "an Undo told leaves no tool host open")
  }

  // Signed out, the phone's own copy sends nothing until a sign-in adds its work: the band's Undo of Coach's write is told at
  // once as the phone draws it, so the receipt reads Undone with no server to wait for.
  @Test func aSignedOutUndoOfCoachsWriteIsFinalAsThePhoneDrawsItAndItsReceiptReadsUndone() async throws {
    let phone = try await phone(account: nil, seat: { Agent.Seat(kind: .anon, key: "installation") })
    let read = step("read", of: phone)
    phone.coach.open(in: phone.room, about: read, from: .row)
    await phone.coach.send("add a subtask: note the wind direction")
    #expect(try subtasks(phone) == ["Note the wind direction"])

    phone.room.undo()
    #expect(try subtasks(phone) == [])
    #expect(phone.room.band?.says == .coachUndone)
    let fates = try #require(phone.coach.conversation?.fates)
    #expect(fates.map(\.receipt) == [0] && fates.map(\.fate) == ["undone"])
    #expect(events(phone, "roadmap_coach_write_undone") == [["ability": "update_node", "outcome": "undone"]])
    #expect(phone.coach.hosts.isEmpty, "an Undo told leaves no tool host open")
  }

  // Two turns' Undos the engine settles at once each come to the write of their own turn.
  @Test func twoTurnsUndosPendingAtOnceSettleOntoTheirOwnReceipts() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, about: step("read", of: phone), from: .row)
    await phone.coach.send("add a subtask: note the wind direction")
    let first = try #require(phone.room.band?.coach)
    phone.room.undo()
    await phone.coach.send("add a subtask: check the tide")
    let second = try #require(phone.room.band?.coach)
    phone.room.undo()
    #expect(first.message != second.message && phone.coach.hosts.count == 2)
    await settle(phone) { phone.coach.hosts.isEmpty }

    let fates = try #require(phone.coach.conversation?.fates)
    #expect(Set(fates.map { "\($0.messageId.description) \($0.receipt) \($0.fate)" }) == [
      "\(first.message.description) 0 undone", "\(second.message.description) 0 undone",
    ])
    #expect(try subtasks(phone) == [])
    #expect(events(phone, "roadmap_coach_write_undone").count == 2 && phone.coach.hosts.isEmpty)
  }

  @Test func aCompletionCoachWritesIsToldInTheBoardsOwnWords() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("I finished Read the wind")
    #expect(phone.room.band?.says.words == "Read the wind done")
    #expect(phone.coach.conversation?.messages.last?.receipts?.map { $0.receipt?.change } == [.completed])
  }

  // A conversation continued from History is about what its record says, here every roadmap: Coach is told of every
  // roadmap, offered no direct write, and writes into none.
  @Test func aConversationContinuedFromHistoryRunsAboutItsOwnScope() async throws {
    let phone = try await phone()
    guard case .committed(let other, _) = try phone.runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: nil), question: "Which roadmap first?")) else {
      throw AppFailure(message: "no turn")
    }
    _ = try phone.runner.runAct(RoadmapDomain.EndTurn(other.coach, state: .completed, text: "Sailing first."))
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.show(other.thread)
    #expect(phone.coach.about == .init(treeId: nil, step: nil, stepLabel: nil, writes: false))
    await phone.coach.send("add a subtask: check the tide")

    let conversation = try #require(phone.coach.conversation)
    let answer = try #require(conversation.messages.last)
    #expect(conversation.thread.id == other.thread && conversation.thread.treeId == nil)
    #expect(answer.calls?.first?.ability == CoachCall.context && answer.calls?.first?.treeId == nil, "an all-roadmaps conversation is told of every roadmap")
    #expect(try answer.receipts == [] && (subtasks(phone)) == [], "a conversation about every roadmap writes into none")
    #expect(CoachSheet(coach: phone.coach, roadmap: phone.room).scope == "All roadmaps")
  }

  // In a roadmap gone into, two rooms deep, the composer, a row's Ask Coach and a step's page ask about that roadmap and its
  // step, and a direct write lands there.
  @Test func aRoadmapGoneIntoTwoDeepIsWhatCoachAsksAboutAndWritesIn() async throws {
    let phone = try await phone()
    let sail = phone.planted
    let skipper = try RoadmapFixture.plant(RoadmapFixture.others[1], opening: sail.tree, by: phone.runner)
    let spanish = try RoadmapFixture.plant(RoadmapFixture.others[0], opening: sail.tree, by: phone.runner)
    let wind = try #require(sail.steps.first { $0.key == "read" }?.id)
    guard case .committed = try phone.runner.runAct(PointStep.set(tree: sail.tree, step: wind, opens: spanish.tree)) else { throw AppFailure(message: "no pointer") }
    for _ in 0..<100 where phone.room.roadmaps.count < 3 { await phone.engine.settleViews(); phone.room.observe() }
    phone.room.open(skipper.tree.description, from: .menu)
    for _ in 0..<100 where phone.room.shown?.listed.title != "Become a day skipper" { await phone.engine.settleViews(); phone.room.observe() }
    let learn = try #require(phone.room.shown?.rows.values.first { $0.step.label == "Learn to sail" })
    phone.room.goIn(learn, by: .foot)
    let inside = try #require(phone.room.inside)
    let read = try #require(inside.shown?.rows.values.first { $0.step.label == "Read the wind" })
    inside.goIn(read, by: .foot)
    let deepest = try #require(inside.inside)
    let order = try #require(deepest.shown?.rows.values.first { $0.step.label == "Order at a café" })

    phone.coach.open(in: deepest, about: (order.id, order.step.label), from: .row)
    #expect(phone.coach.about == .init(treeId: spanish.tree.description, step: order.id, stepLabel: "Order at a café", writes: true))
    await phone.coach.send("add a subtask: practise ordering")
    let thread = try #require(phone.coach.conversation?.thread)
    #expect(thread.treeId == spanish.tree.description && thread.stepId == order.id)
    #expect(try subtasks(phone, of: spanish.tree) == ["Practise ordering"])
    #expect(try subtasks(phone, of: skipper.tree) == [] && (subtasks(phone, of: sail.tree)) == [])

    // The composer at the foot of the room one deep asks about *Learn to sail*, and starts a conversation of its own.
    phone.coach.focused = false
    phone.coach.open(in: inside, from: .foot)
    #expect(phone.coach.about?.treeId == sail.tree.description && phone.coach.thread == nil)
  }

  // While a turn this phone marked is read back, a question waits in the field and no record is written.
  @Test func aQuestionSentWhileATurnIsRecoveredWaitsInTheField() async throws {
    let phone = try await phone()
    guard case .committed(let stale, _) = try phone.runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: phone.planted.tree.description),
                                                                                            question: "What’s next?")) else { throw AppFailure(message: "no turn") }
    _ = try phone.runner.runAct(BeginRound(stale.coach, callId: "AAAAAAAAAAAAAAAAAAAAAA", text: ""))
    let recovering = Task { await phone.coach.recover() }
    for _ in 0..<3 { await Task.yield() }
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Is this realistic?"
    await phone.coach.send()
    await recovering.value

    #expect(try coachMessages(phone).map(\.id) == [stale.coach] && (coachMessages(phone)).allSatisfy { $0.state != .running })
    #expect(try marks(phone) == 0)
    #expect(phone.coach.field == "Is this realistic?" && phone.coach.running == nil)
  }

  // A seat change holds Coach from its start until it has finished: a question sent between waits in the field.
  @Test func aQuestionSentWhileTheSeatChangesWaitsInTheField() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.seatWillChange()
    phone.coach.field = "Is this realistic?"
    await phone.coach.send()
    #expect(try phone.coach.field == "Is this realistic?" && phone.coach.thread == nil && (coachMessages(phone)).isEmpty)
    phone.coach.seatChangeFinished()
    await phone.coach.send()
    #expect(try phone.coach.field.isEmpty && (coachMessages(phone)).map(\.state) == [.completed])
  }

  @Test func aSeatChangeMidTurnEndsItInterrupted() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    let asking = Task { await phone.coach.send("take your time") }
    for _ in 0..<500 where phone.coach.running == nil { await Task.yield() }
    try await Task.sleep(for: .milliseconds(500))
    await phone.coach.seatWillChange()
    await asking.value
    #expect(try coachMessages(phone).map(\.state) == [.interrupted] && (marks(phone)) == 0 && phone.coach.running == nil)
  }

  // A seat the phone cannot read is reported and refuses the send, the question kept; it never becomes the anonymous seat.
  @Test func aSeatThePhoneCannotReadKeepsTheQuestion() async throws {
    let phone = try await phone(seat: { throw AppFailure(message: "the account could not be read") })
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Should I add a night sail?"
    await phone.coach.send()
    #expect(try phone.coach.field == "Should I add a night sail?" && phone.coach.thread == nil && (coachMessages(phone)).isEmpty)
    #expect(events(phone, "client_error") == [["operation": "roadmap-coach-turn", "failure_kind": "storage"]])
  }

  // A question from a composer Coach never opened has nothing to ask about: it stays in the field, nothing is written, and
  // the phone's fault is reported.
  @Test func aQuestionFromAComposerCoachNeverOpenedStaysAndIsReported() async throws {
    let phone = try await phone()
    phone.coach.field = "What’s next?"
    await phone.coach.send()
    #expect(try phone.coach.field == "What’s next?" && phone.coach.thread == nil && phone.coach.running == nil && (coachMessages(phone)).isEmpty)
    #expect(events(phone, "client_error") == [["operation": "roadmap-coach-turn", "failure_kind": "unexpected"]])
    #expect(phone.telemetry.failures.withLock { $0 }.map { [$0.name: $0.properties] } == [["roadmap-coach-turn": ["failure_kind": "unexpected", "cause": "unopened"]]])
    #expect(TelemetryPrivacy.properties(["cause": "unopened"])["cause"] != nil)
  }

  @Test func withNoConnectionTheQuestionStaysInTheFieldAndNothingIsWritten() async throws {
    let phone = try await phone(online: false)
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Should I add a night sail?"
    await phone.coach.send()
    #expect(phone.coach.field == "Should I add a night sail?" && phone.coach.notice == .offline && phone.coach.thread == nil)
    #expect(try phone.runner.read(CoachThread.scope) { try $0.repository(CoachThread.self).all(in: .drawn) }.isEmpty)
    #expect(events(phone, "roadmap_coach_ask_refused") == [["reason": "offline", "door": "room"]])
  }

  @Test func aSpentAllowanceGivesTheQuestionBackWithTheDayItRenews() async throws {
    let phone = try await phone(allowance: .spent)
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Should I add a night sail?"
    await phone.coach.send()
    #expect(phone.coach.field == "Should I add a night sail?" && phone.coach.thread == nil)
    #expect(phone.coach.notice == .allowanceUsed(signedIn: true, renews: Instant(ms: 1_796_083_200_000)))
    #expect(try phone.runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).all(in: .drawn) }.isEmpty, "a turn never admitted is withdrawn")
    #expect(events(phone, "roadmap_coach_ask_refused") == [["reason": "allowanceUsed", "door": "room"]])
  }

  // The day a refusal names is its own allowance's, though a request after it, before the turn hears of the refusal, reads
  // another.
  @Test func aRefusalIsSaidWithTheAllowanceItsOwnRequestCarriedThoughALaterRequestReadsAnother() async throws {
    let phone = try await phone(allowance: .spent)
    let later = try JSON(parsing: phone.answering.played.allowanceJSON.jcsText.replacingOccurrences(of: "1796083200000", with: "1798761600000"))
    phone.relay.afterRefusal = { profile, seat in
      phone.answering.allowance = later
      _ = try? await phone.relay.base.allowance(profile: profile, seat: seat)
    }
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Should I add a night sail?"
    await phone.coach.send()
    #expect(phone.answering.reads == 1, "the later request read the other allowance")
    #expect(phone.coach.notice == .allowanceUsed(signedIn: true, renews: Instant(ms: 1_796_083_200_000)))
  }

  // An allowance earlier requests hold is not used up: the notice says what holds the request, in gym Coach's words since
  // no board draws it, and signed out goes on to say how to continue.
  @Test func anAllowanceEarlierRequestsHoldSaysWhatHoldsTheRequest() async throws {
    let held = "Your earlier AI requests hold the rest of your AI allowance until their cost is confirmed, at most 10 minutes after each began."
    for (seat, said) in [(Agent.Seat(kind: .bound, key: "acct-1"), held), (Agent.Seat(kind: .anon, key: "installation"), held + " Sign in to continue.")] {
      let phone = try await phone(seat: { seat })
      phone.answering.refused = ["tier": "free", "period": "calendar_month_utc", "limit": "0.5", "used": "0.3", "reserved": "0.2", "remaining": "0",
                                 "resetsAt": 1_796_083_200_000, "budgetResetsAt": .null, "code": "subject_exhausted",
                                 "capabilities": ["text": ["large": "medium", "medium": "medium", "small": "small"], "transcription": false]]
      phone.coach.open(in: phone.room, from: .foot)
      phone.coach.field = "Should I add a night sail?"
      await phone.coach.send()
      #expect(phone.coach.notice == .allowanceHeld(signedIn: seat.kind == .bound))
      #expect(phone.coach.notice?.words == said)
      #expect(events(phone, "roadmap_coach_ask_refused") == [["reason": "allowanceUsed", "door": "room"]])
    }
  }

  // A request that needs more than the allowance has left is not the allowance used up: the notice says so, in gym Coach's
  // words since no board draws it, and signed out goes on to say how to continue.
  @Test func aRequestLargerThanWhatIsLeftSaysItNeedsMoreThanIsLeft() async throws {
    let short = "This request needs more AI capacity than your remaining allowance."
    for (seat, said) in [(Agent.Seat(kind: .bound, key: "acct-1"), short), (Agent.Seat(kind: .anon, key: "installation"), short + " Sign in to continue.")] {
      let phone = try await phone(seat: { seat })
      phone.answering.refused = ["tier": "free", "period": "calendar_month_utc", "limit": "0.5", "used": "0.4", "reserved": "0", "remaining": "0.1",
                                 "resetsAt": 1_796_083_200_000, "budgetResetsAt": .null, "code": "subject_exhausted",
                                 "capabilities": ["text": ["large": "medium", "medium": "medium", "small": "small"], "transcription": false]]
      phone.coach.open(in: phone.room, from: .foot)
      phone.coach.field = "Should I add a night sail?"
      await phone.coach.send()
      #expect(phone.coach.notice == .allowanceShort(signedIn: seat.kind == .bound))
      #expect(phone.coach.notice?.words == said)
      #expect(events(phone, "roadmap_coach_ask_refused") == [["reason": "allowanceUsed", "door": "room"]])
    }
  }

  // An answer that outgrows what its message holds: its words wait for the round's next second, so only the end carries
  // them, and the record refuses it.
  @Test func anEndTheRecordRefusesEndsTheTurnFailedItsStateAloneWithItsMarkClearedReportedOnce() async throws {
    let phone = try await phone(textEvery: .seconds(3_600))
    phone.relay.round = [AiEvent(id: 1, name: "text", data: ["delta": .string(String(repeating: "x", count: 140_000))]),
                         AiEvent(id: 2, name: "ended", data: ["stop": "completed"])]
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Tell me everything"
    await phone.coach.send()
    let answer = try #require(try coachMessages(phone).first)
    #expect(answer.state == .failed && answer.text.isEmpty && answer.refusal == nil && answer.calls == nil && answer.receipts == nil)
    #expect(try marks(phone) == 0, "the failure lets go of the mark")
    #expect(phone.telemetry.failures.withLock { $0 }.map { [$0.name, $0.properties["failure_kind"], $0.properties["code"]] } == [["roadmap-coach-turn", "refusal", "invalid"]])
    #expect(TelemetryPrivacy.properties(["failure_kind": "refusal", "code": "invalid"]) == ["failure_kind": .label("refusal"), "code": .label("invalid")])
    let turn = try #require(events(phone, "roadmap_coach_turn").first)
    #expect([turn["state"], turn["code"], turn["answer_bytes"]] == ["failed", "host-fault", "0"])
    #expect(phone.coach.running == nil)

    phone.relay.round = nil
    phone.coach.field = "And then?"
    await phone.coach.send()
    #expect(Set(try coachMessages(phone).map(\.state)) == [.failed, .completed], "the conversation takes the next question")
  }

  // An end the record refuses, and its failure after it: the mark lets go of the turn for another device's sweep to end, and
  // nothing is taken back: the question stays in the conversation and Coach's message as the record holds it, reported once.
  @Test func aTurnLetGoOfKeepsItsQuestionAndCoachsMessageWithNoMarkReportedOnce() async throws {
    let phone = try await phone()
    phone.replica.refuses.withLock { $0 = Self.ends }
    phone.relay.round = [AiEvent(id: 1, name: "text", data: ["delta": .string("Tie a bowline.")]), AiEvent(id: 2, name: "ended", data: ["stop": "completed"])]
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Where do I start?"
    await phone.coach.send()
    let messages = try phone.runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).all(in: .drawn) }
    #expect(messages.filter { !$0.isCoach }.map(\.text) == ["Where do I start?"])
    #expect(messages.filter(\.isCoach).map(\.state) == [.running])
    #expect(try marks(phone) == 0)
    #expect(phone.coach.field.isEmpty && phone.coach.running == nil)
    #expect(phone.telemetry.failures.withLock { $0 }.map { [$0.name: $0.properties] } == [["roadmap-coach-turn": ["failure_kind": "refusal", "code": "stale"]]])
  }

  // A turn refused before its answer began whose taking back the record refuses stands, failed, its state alone with its
  // mark cleared: its question stays in the conversation, not the field, its refusal is said, and it is reported once.
  @Test func aTurnWhoseTakingBackTheRecordRefusesStandsFailedWithItsRefusalSaid() async throws {
    let phone = try await phone()
    phone.replica.refuses.withLock { $0 = Self.takesBack }
    phone.answering.refused = ["tier": "free", "period": "calendar_month_utc", "limit": "0.5", "used": "0.5", "reserved": "0", "remaining": "0",
                               "resetsAt": 1_796_083_200_000, "budgetResetsAt": .null, "code": "subject_exhausted",
                               "capabilities": ["text": ["large": "medium", "medium": "medium", "small": "small"], "transcription": false]]
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Should I add a night sail?"
    await phone.coach.send()
    let messages = try phone.runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).all(in: .drawn) }
    #expect(messages.filter { !$0.isCoach }.map(\.text) == ["Should I add a night sail?"])
    #expect(messages.filter(\.isCoach).map { [$0.state.rawValue, $0.refusal ?? "none"] } == [["failed", "none"]])
    #expect(try marks(phone) == 0)
    #expect(phone.coach.field.isEmpty)
    #expect(phone.coach.notice == .allowanceUsed(signedIn: true, renews: Instant(ms: 1_796_083_200_000)))
    #expect(events(phone, "roadmap_coach_ask_refused").isEmpty)
    #expect(events(phone, "roadmap_coach_turn").map { [$0["state"], $0["code"]] } == [["failed", "subject_exhausted"]])
    #expect(phone.telemetry.failures.withLock { $0 }.map { [$0.name: $0.properties] } == [["roadmap-coach-turn": ["failure_kind": "refusal", "code": "stale"]]])
  }

  // A turn whose open breaks after its records opened never reached the engine: they are the host's still, so they go, and
  // the question is back in the field with Coach didn't answer.
  @Test func aTurnWhoseOpenBreaksAfterItsRecordsOpenedIsTakenBackWithItsQuestionGivenBack() async throws {
    let phone = try await phone()
    phone.replica.breaksReads.withLock { $0 = Self.opens }
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Where do I start?"
    await phone.coach.send()
    #expect(try phone.runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).all(in: .drawn) }.isEmpty)
    #expect(try marks(phone) == 0)
    #expect(phone.coach.field == "Where do I start?" && phone.coach.notice == .didNotAnswer)
    #expect(events(phone, "roadmap_coach_ask_refused") == [["reason": "didNotAnswer", "door": "room"]])
    #expect(phone.telemetry.failures.withLock { $0 }.map { [$0.name: $0.properties] } == [["agent-host": ["failure_kind": "host"]]])
  }

  @Test func aTurnWhoseProcessEndedIsReadBackByItsRoundAndEnded() async throws {
    let phone = try await phone()
    guard case .committed(let turn, _) = try phone.runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: phone.planted.tree.description),
                                                                                           question: "What’s next?")) else { throw AppFailure(message: "no turn") }
    _ = try phone.runner.runAct(BeginRound(turn.coach, callId: "AAAAAAAAAAAAAAAAAAAAAA", text: ""))
    await phone.coach.recover()
    let message = try #require(try phone.runner.read(CoachMessage.scope) { try $0.repository(CoachMessage.self).find(turn.coach, in: .drawn) })
    #expect(message.state == .completed)
    #expect(try marks(phone) == 0)
  }

  // History's swipe holds the conversation's delete with the room's band, which names what went (11.7b), and its Undo, which
  // brings it back.
  @Test func historyListsTheOpenRoadmapsConversationsAndItsSwipeIsHeldWithUndo() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("What’s next?")
    let thread = try #require(phone.coach.thread)
    #expect(phone.coach.history()?.current.map(\.thread.id) == [thread])
    phone.room.letBandGo()
    phone.coach.delete(thread)
    #expect(phone.coach.history()?.current == [] && phone.coach.thread == nil)
    #expect(phone.room.band?.says == .deletedConversation && phone.room.band?.says.words == "Conversation deleted")
    #expect(phone.room.band?.undo?.held == true && phone.room.band?.undo?.act == .conversation)
    phone.room.undo()
    #expect(phone.coach.history()?.current.map(\.thread.id) == [thread])
  }

  // What Coach Read says only what a call recorded: a roadmap's done count where the read kept one, and a step the copy
  // still holds by its name, never its id.
  @Test func whatCoachReadSaysOnlyWhatTheRecordHolds() async throws {
    let phone = try await phone()
    let tree = phone.planted.tree.description, read = step("read", of: phone)
    let page = WhatCoachRead(coach: phone.coach, roadmap: phone.room, message: ID(RecordID("m")))
    let rows = page.rows([CoachCall(ability: "get_tree", treeId: tree, steps: 8), CoachCall(ability: CoachCall.context, treeId: tree, steps: 8, done: 2),
                          CoachCall(ability: "get_nodes", treeId: tree, nodeIds: [read.id, "n_gone"])])
    #expect(rows.map { "\($0.title) · \($0.detail)" } == ["Learn to sail · 8 steps", "Learn to sail · 8 steps · 2 done", "Read the wind · Its line on the Board"])
    let states: JSON = ["steps": [["id": "a", "state": "complete"], ["id": "b", "state": "locked"], ["id": "c", "state": "complete"]]]
    let call = ToolCall(id: "c1", name: "get_tree", input: ["treeId": .string(tree), "fields": ["state"]])
    #expect(RoadmapTurnHost.call(call, outcome: "ok", answer: states).done == 2)
    #expect(RoadmapTurnHost.call(call, outcome: "ok", answer: ["steps": [["id": "a"]]]).done == nil)
  }

  // MARK: - Proposals

  func proposals(_ phone: Phone) -> [RoadmapCoach.Proposal] {
    (phone.coach.conversation?.proposals ?? []).compactMap { phone.coach.proposal($0) }
  }

  func labels(_ phone: Phone) throws -> [String] {
    try phone.runner.read(phone.planted.tree.tree) { try $0.repository(RoadmapStep.self).all(in: .drawn).map(\.label) }.sorted()
  }

  // 11.9 to 11.12, 11.24: a turn that proposes shows its card, which never applies; the review draws the changes on the Graph
  // and lists them; Apply writes them to the copy as one act, settled, with the room's band offering its Undo, which takes all
  // of them back and marks the card Undone.
  @Test func aProposalIsItsCardItsReviewAndOneApplyThatOneUndoTakesBack() async throws {
    let phone = try await phone()
    let before = try labels(phone)
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")

    let card = try #require(proposals(phone).first)
    #expect(proposals(phone).count == 1 && card.state == .pending && card.outcome == nil && phone.coach.sheet)
    #expect(card.rows.map { ProposalWords.headline($0).0 } == ["Add Sail with an instructor", "Sail solo follows the new step", "Rewrite Rig the boat’s description"])
    #expect(ProposalWords.count(card.rows.count) == "3 suggested changes")
    let answer = try #require(phone.coach.conversation?.messages.last)
    #expect(answer.proposalId == card.record.id && answer.calls?.map(\.ability) == [CoachCall.context, RoadmapProposals.name])
    #expect(events(phone, "roadmap_coach_ability") == [["name": RoadmapProposals.name, "outcome": "ok"]])

    phone.coach.review(card.record)
    let reviewed = try #require(phone.coach.reviewed()?.review)
    let marks = GraphMarks(reviewed)
    let id = { (key: String) in UTF16Text(self.step(key, of: phone).id) }
    let added = try #require(reviewed.steps.first { $0.mark == .added })
    #expect(added.label == "Sail with an instructor" && marks.steps[UTF16Text(added.id)] == .added && marks.steps[id("rig")] == .changed)
    #expect(marks.links[GraphMarks.Link(id("solo"), UTF16Text(added.id))] == .added && marks.links[GraphMarks.Link(id("solo"), id("tri"))] == .removed)
    #expect(events(phone, "roadmap_proposal_review_opened").count == 1)

    phone.coach.apply(card.record.id)
    #expect(phone.coach.reviewing == nil && phone.coach.sheet, "Apply gives the review's place back to the conversation")
    #expect(try labels(phone) == (before + ["Sail with an instructor"]).sorted())
    #expect(proposals(phone).first?.state == .applied && proposals(phone).first?.outcome == .applied)
    #expect(phone.room.band?.says == .applied(changes: 3) && phone.room.band?.says.words == "Applied · 3 changes")
    #expect(try phone.runner.read(CoachProposal.scope) { try $0.devices(prefix: ApplyingRow.prefix) }.members.isEmpty, "Apply settles its row")
    #expect(events(phone, "roadmap_proposal_decided") == [["decision": "applied", "door": "review"]])

    phone.room.undo()
    #expect(try labels(phone) == before, "the Undo draws at once")
    #expect(proposals(phone).first?.outcome == .applied && events(phone, "roadmap_proposal_undone").isEmpty,
            "signed in, what the Undo came to is told once the server has settled it")
    await settle(phone) { proposals(phone).first?.outcome == .undone }
    #expect(try labels(phone) == before)
    #expect(proposals(phone).first?.outcome == .undone && phone.room.band?.says == .coachUndone)
    #expect(events(phone, "roadmap_proposal_undone") == [["outcome": "undone"]])
  }

  // Signed out, the phone's own copy sends nothing until a sign-in adds its work: an Apply's Undo is told at once as the phone
  // draws it, so the card reads Undone with no server to wait for.
  @Test func aSignedOutUndoOfAnApplyIsFinalAsThePhoneDrawsIt() async throws {
    let phone = try await phone(account: nil, seat: { Agent.Seat(kind: .anon, key: "installation") })
    let before = try labels(phone)
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    phone.coach.review(card.record)
    phone.coach.apply(card.record.id)
    #expect(phone.room.band?.says == .applied(changes: 3))

    phone.room.undo()
    #expect(try labels(phone) == before)
    #expect(proposals(phone).first?.outcome == .undone && phone.room.band?.says == .coachUndone)
    #expect(events(phone, "roadmap_proposal_undone") == [["outcome": "undone"]])
  }

  // 11.9b: a newer proposal about the roadmap replaces the pending one, whose card stays as the record with no buttons.
  @Test func aNewerProposalReplacesThePendingOne() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    await phone.coach.send("Add a night sail too")

    let cards = proposals(phone)
    #expect(cards.map(\.state) == [.replaced, .pending] && cards.first?.outcome == .replaced)
    #expect(cards.last?.rows.map { ProposalWords.headline($0).0 }.prefix(3) == ["Add Sail with an instructor", "Add Night sail", "Sail solo follows both"])
    #expect(cards.last.map { ProposalWords.more($0.rows.count - CoachProposalCard.shown) } == "and 1 more")
  }

  // §10: the review of a proposal about a roadmap the room does not show opens that roadmap behind the sheet first.
  @Test func theReviewOfAProposalAboutAnotherRoadmapOpensItFirst() async throws {
    let phone = try await phone()
    let spanish = try RoadmapFixture.plant(RoadmapFixture.others[0], opening: phone.planted.tree, by: phone.runner)
    for _ in 0..<100 where phone.room.roadmaps.count < 2 { await phone.engine.settleViews(); phone.room.observe() }
    let first = try #require(phone.runner.read(spanish.tree.tree) { try $0.repository(RoadmapStep.self).all(in: .drawn).first?.id })
    guard case .committed(let turn, _) = try phone.runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: spanish.tree.description), question: "Tidy this")) else {
      throw AppFailure(message: "no turn")
    }
    let id = try RoadmapFixture.mint([["op": "describe", "nodeId": .string(first.description), "description": "Ten minutes a day."]], about: spanish.tree,
                                     in: turn, by: phone.runner)
    let proposal = try #require(phone.runner.read(CoachProposal.scope) { try $0.repository(CoachProposal.self).find(id, in: .drawn) })
    #expect(phone.room.shown?.id != spanish.tree)

    phone.coach.review(proposal)
    await settle(phone) { phone.room.shown?.id == spanish.tree }
    #expect(phone.room.shown?.id == spanish.tree && phone.coach.reviewing?.proposal == id)
  }

  // §6.1: a proposal about a roadmap the phone does not hold in the person's list is answered as the domain answers it, unknown
  // or still arriving, never as another's.
  @Test func aProposalAboutARoadmapNotInThePersonsListIsAnsweredAsTheDomainAnswersIt() async throws {
    let phone = try await phone()
    let unknown = "t_0000000000000099"
    let input: JSON = ["treeId": .string(unknown), "changes": [["op": "add_step", "ref": "new:one", "label": "One"]]]
    guard case .refused(let refusal) = RoadmapProposals.answer(input, over: try StandingRoadmaps(reading: phone.runner), about: nil, ids: { _ in "" }) else {
      throw AppFailure(message: "the domain proposed about a roadmap it does not hold")
    }
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail in \(unknown)")
    let told = events(phone, "roadmap_coach_ability")
    #expect(refusal.code != .notOwner && told == [["name": RoadmapProposals.name, "outcome": refusal.code.rawValue]], "\(told)")
    #expect(proposals(phone).isEmpty)
  }

  // A proposal about `tree`, minted as Coach's answer in a conversation of its own.
  func proposal(_ changes: JSON, about tree: ID<RoadmapEntry>, on phone: Phone) throws -> CoachProposal {
    guard case .committed(let turn, _) = try phone.runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: tree.description), question: "Tidy this")) else {
      throw AppFailure(message: "no turn")
    }
    let id = try RoadmapFixture.mint(changes, about: tree, in: turn, by: phone.runner)
    return try #require(try phone.runner.read(CoachProposal.scope) { try $0.repository(CoachProposal.self).find(id, in: .drawn) })
  }

  // §10: the review of a proposal about a subtree goes into it through its parent's step, from the roadmap the room shows.
  @Test func theReviewOfAProposalAboutASubtreeGoesIntoItThroughItsParentsStep() async throws {
    let phone = try await phone()
    let sail = phone.planted
    let wind = try #require(sail.steps.first { $0.key == "read" }?.id)
    guard case .committed(let made, _) = try phone.runner.runAct(CreateSubtree(tree: sail.tree, step: wind)),
          case .committed = try phone.runner.runAct(CreateStep(tree: made.subtree, step: RoadmapStep.Changes(label: "Watch the flag"), prerequisites: [])) else {
      throw AppFailure(message: "no subtree")
    }
    await settle(phone) { phone.room.shown?.rows.values.contains { $0.opening?.tree == made.subtree.description } == true }
    let proposal = try proposal([["op": "add_step", "ref": "new:telltales", "label": "Read the telltales"]], about: made.subtree, on: phone)
    phone.coach.review(proposal)
    await settle(phone) { phone.room.deepest.standing == made.subtree.description }
    #expect(phone.room.deepest.standing == made.subtree.description && phone.room.deepest.depth == 1 && phone.room.standing == sail.tree.description)
  }

  // §10: the review of a proposal about the roadmap the room stands on lets a roadmap gone into from it go.
  @Test func theReviewOfAProposalAboutTheRootLetsARoadmapVisitedFromItGo() async throws {
    let phone = try await phone()
    let sail = phone.planted
    let spanish = try RoadmapFixture.plant(RoadmapFixture.others[0], opening: sail.tree, by: phone.runner)
    let wind = try #require(sail.steps.first { $0.key == "read" }?.id)
    guard case .committed = try phone.runner.runAct(PointStep.set(tree: sail.tree, step: wind, opens: spanish.tree)) else { throw AppFailure(message: "no pointer") }
    await settle(phone) { phone.room.shown?.rows.values.contains { $0.opening?.tree == spanish.tree.description } == true }
    let row = try #require(phone.room.shown?.rows.values.first { $0.opening?.tree == spanish.tree.description })
    phone.room.goIn(row, by: .swipe)
    await settle(phone) { phone.room.deepest.shown != nil }
    #expect(phone.room.deepest.standing == spanish.tree.description)
    let proposal = try proposal([["op": "rename", "nodeId": .string(wind.description), "label": "Read the sky"]], about: sail.tree, on: phone)
    phone.coach.review(proposal)
    #expect(phone.room.deepest.standing == sail.tree.description && phone.room.inside == nil)
  }

  // 11.14d through the real flow: the review of a proposal about a roadmap deleted since keeps its rows and says the roadmap is
  // gone, Apply off; an Apply anyway is told with its code.
  @Test func theReviewOfAProposalAboutADeletedRoadmapKeepsItsRowsAndSaysItIsGone() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    _ = try phone.runner.runAct(LeavesTheList(tree: phone.planted.tree))
    await settle(phone)
    phone.coach.review(card.record)
    #expect(phone.coach.reviewing?.refused == .gone && phone.coach.reviewed()?.rows.count == 3 && phone.coach.reviewed()?.state == .pending)
    phone.coach.apply(card.record.id)
    #expect(events(phone, "roadmap_proposal_decided") == [["door": "review", "code": "gone"]])
  }

  // 11.14b through the real flow: a proposal about a roadmap this phone has not brought yet keeps its rows from the record, and
  // its review says the roadmap is still arriving with Apply on.
  @Test func theReviewOfAProposalAboutARoadmapStillArrivingKeepsItsRowsAndSaysSo() async throws {
    let phone = try await phone()
    guard case .committed(let turn, _) = try phone.runner.runAct(RoadmapDomain.OpenTurn(about: .init(treeId: phone.planted.tree.description), question: "And the other one?")),
          case .committed = try phone.runner.runAct(MintProposal(proposal: ID(RecordID("proposalarriving")), treeId: "t_0000000000000099", thread: turn.thread,
                                                                  message: turn.coach, changes: [["op": "add_step", "nodeId": "n000000000000001", "label": "Watch the tide"]],
                                                                  base: [])) else {
      throw AppFailure(message: "no proposal")
    }
    let record = try #require(try phone.runner.read(CoachProposal.scope) { try $0.repository(CoachProposal.self).find(ID(RecordID("proposalarriving")), in: .drawn) })
    phone.coach.review(record)
    let read = phone.coach.reviewed()
    #expect(phone.coach.reviewing?.refused == .arriving && read?.state == .pending && read?.review == nil)
    #expect(read?.rows.map { ProposalWords.headline($0).0 } == ["Add Watch the tide"])
  }

  // A pull while the review is open: once its changes stop folding, the proposal is out of date at once, and the foot says so.
  @Test func aChangeUnderAnOpenReviewMakesItsProposalOutOfDateAtOnce() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    phone.coach.review(card.record)
    #expect(phone.coach.reviewed()?.state == .pending)
    let rig = try #require(phone.planted.steps.first { $0.key == "rig" }?.id)
    guard case .committed = try phone.runner.runAct(DeleteStep(tree: phone.planted.tree, step: rig)) else { throw AppFailure(message: "not deleted") }
    await settle(phone) { phone.coach.reviewed()?.state == .stale }
    #expect(phone.coach.reviewed()?.state == .stale && phone.coach.reviewed()?.outcome == .stale)
  }

  // An Apply that finds the proposal decided on another device writes nothing and is told with its own code.
  @Test func anApplyOfAProposalDecidedElsewhereIsToldAsAlreadyDecided() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    phone.coach.review(card.record)
    guard case .committed = try phone.runner.runAct(RejectProposal(card.record.id)) else { throw AppFailure(message: "not rejected") }
    phone.coach.apply(card.record.id)
    #expect(events(phone, "roadmap_proposal_decided") == [["door": "review", "code": "already-decided"]])
  }

  // 11.13: Reject on the card writes nothing to the roadmap, and the card says so quietly.
  @Test func rejectOnTheCardWritesNothing() async throws {
    let phone = try await phone()
    let before = try labels(phone)
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    phone.coach.reject(card.record.id, from: .card)
    let after = try labels(phone)
    #expect(proposals(phone).first?.outcome == .rejected && after == before)
    #expect(events(phone, "roadmap_proposal_decided") == [["decision": "rejected", "door": "card"]])
  }

  // 11.14: a step the proposal rewrites, written since, makes it out of date at Apply, and nothing is written.
  @Test func anApplyOverAStepWrittenSinceIsOutOfDate() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    let rig = step("rig", of: phone)
    _ = try phone.runner.runAct(ChangeStep(tree: phone.planted.tree, step: ID(RecordID(rig.id)), changes: .init(description: "Rig it on the trailer.")))
    await settle(phone)
    phone.coach.review(card.record)
    phone.coach.apply(card.record.id)
    let after = try labels(phone)
    #expect(proposals(phone).first?.outcome == .stale && phone.coach.reviewing == nil && !after.contains("Sail with an instructor"))
    #expect(events(phone, "roadmap_proposal_decided") == [["decision": "stale", "door": "review"]])
  }

  // 11.11c, R-17: the review opened over changes that no longer fold, a step they change deleted since, marks the suggestion
  // out of date at once, draws nothing over the Graph and says which step went.
  @Test func theReviewOverAStepDeletedSinceIsOutOfDateAtOnce() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    _ = try phone.runner.runAct(DeleteStep(tree: phone.planted.tree, step: ID(RecordID(step("rig", of: phone).id))))
    await settle(phone)
    phone.coach.review(card.record)
    let reviewed = try #require(phone.coach.reviewed())
    #expect(reviewed.state == .stale && reviewed.review == nil && reviewed.deleted.map(\.label) == ["Rig the boat"])
    #expect(ProposalWords.deleted(reviewed.deleted) == "Rig the boat was deleted after this suggestion. Ask Coach for a new one.")
    #expect(events(phone, "roadmap_proposal_decided") == [["decision": "stale", "door": "review"]])
  }

  // 11.14b to 11.14d: an Apply the domain refuses writes nothing, keeps the review, and says why in the boards' words.
  @Test func anApplyRefusedSaysWhyInTheBoardsWords() {
    let refused = { (code: String) in RoadmapRefusal(Refused(RefusalCode(code), subject: nil, path: .predicted)) }
    #expect(RoadmapCoach.refused(refused("roadmap-unavailable")) == .arriving)
    #expect(RoadmapCoach.refused(refused("roadmap-not-ready")) == .heldDelete)
    #expect(RoadmapCoach.refused(.gone(ID<RoadmapEntry>(RecordID("t_0000000000000001")).ref, .predicted)) == .gone)
    #expect(ProposalWords.refused(.arriving) == "Your roadmap is still arriving on this phone. Apply again in a moment.")
  }

  // §7: a row found `applying` as Coach starts, its act landed before the process ended, is settled: the proposal is applied.
  @Test func aRowFoundApplyingAsCoachStartsIsSettled() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    _ = try phone.runner.runAct(ApplyProposal(card.record.id))
    phone.coach.start()
    phone.coach.stopSweeping()
    #expect(proposals(phone).first?.state == .applied)
    #expect(try phone.runner.read(CoachProposal.scope) { try $0.devices(prefix: ApplyingRow.prefix) }.members.isEmpty)
  }

  // §7, changes.json: each row, outcome, refusal and count reads its words.
  @Test(arguments: try Contract.json("roadmap/coach/changes.json").asArray().indices)
  func changeWords(_ index: Int) throws {
    let each = try Contract.json("roadmap/coach/changes.json").asArray()[index]
    let (input, expect) = (try each.member("input"), try each.member("expect"))
    let words: JSON
    if let row = input["row"] {
      let after = try input.member("after")
      let section = ProposalWords.section(try ProposalReview.Row(json: row), after: (Int(try after.member("done").asInteger()), Int(try after.member("total").asInteger())))
      words = ["line": .string(section.line), "subtitle": .string(section.subtitle),
               "details": .array(section.details.map { ["label": .string($0.label), "value": .string($0.value)] }), "footer": .of(section.footer)]
    } else if let outcome = input["outcome"] {
      words = ["line": .string(ProposalWords.outcome(try #require(ProposalWords.Outcome(rawValue: try outcome.asString()))))]
    } else if let refused = input["refused"] {
      words = ["line": .string(ProposalWords.refused(try #require(ProposalWords.Refused(rawValue: try refused.asString()))))]
    } else if let deleted = input["deleted"] {
      words = ["line": .string(ProposalWords.deleted(try deleted.asArray().map(ProposalReview.Named.init(json:))))]
    } else if let count = input["count"] {
      words = ["line": .string(ProposalWords.count(Int(try count.asInteger())))]
    } else if let more = input["more"] {
      words = ["line": .string(ProposalWords.more(Int(try more.asInteger())))]
    } else {
      words = ["line": .string(ProposalWords.applied(Int(try input.member("applied").asInteger())))]
    }
    let name = try each.member("name").asString()
    #expect(words == expect, "\(name)")
  }

  // MARK: - A photo

  // A photo drawn on the phone, as the library would hand one over.
  static func photo() -> Data {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    return UIGraphicsImageRenderer(size: CGSize(width: 64, height: 48), format: format).image { context in
      UIColor.gray.setFill()
      context.fill(CGRect(x: 0, y: 0, width: 64, height: 48))
    }.pngData() ?? Data()
  }

  // 11.16a to 11.16c: a photo joins the draft, goes with its question once, is kept on this phone in its row and nowhere in
  // the records, and becomes a proposal whose answer says the photo was read.
  @Test func aPhotoGoesWithItsQuestionStaysOnThisPhoneAndBecomesAProposal() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.attach(Self.photo(), from: .library)
    let picture = try #require(phone.coach.picture)
    #expect(picture.width == 64 && picture.height == 48 && picture.model.count <= CoachPhotoPreparation.modelBytes)
    #expect(events(phone, "roadmap_coach_picture_added") == [["source": "library"]])
    phone.coach.field = "Turn this into steps"
    await phone.coach.send()

    #expect(phone.coach.picture == nil && phone.coach.field.isEmpty)
    let question = try #require(phone.coach.conversation?.messages.first)
    #expect(question.pictures == [CoachPicture(id: picture.id, mediaType: picture.mediaType, localOnly: true)])
    #expect(phone.coach.kept(question.pictures[0]) == picture, "the photo is kept on this phone, in its row")
    let card = try #require(proposals(phone).first)
    #expect(card.rows.map { ProposalWords.headline($0).0 } == ["Add Sail with an instructor", "Add Capsize drill", "Add Man overboard", "Add Heave to"])
    let answer = try #require(phone.coach.conversation?.messages.last)
    #expect(CoachThreadView.readLine(answer.calls, photo: true) == "Read the photo · your roadmap · 8 steps")
    let told = phone.telemetry.entries.withLock { $0 }.flatMap(\.properties.values)
    #expect(!told.contains { $0.contains(picture.original.base64EncodedString().prefix(16)) || $0.contains(picture.id) }, "no event carries the photo or its id")
  }

  // A file the phone cannot read as a photo is the person's to choose again; a photo the camera takes is prepared as a library
  // photo is, and Take Photo is offered only where the phone has a camera.
  @Test func aFileThatIsNoPhotoIsRefusedAndTheCamerasPhotoIsPreparedAsALibrarysIs() async throws {
    let phone = try await phone()
    await phone.coach.attach(Data("not a photo".utf8), from: .file)
    #expect(phone.coach.picture == nil && phone.coach.notice == .photo)
    await phone.coach.attach(Self.photo(), from: .camera)
    #expect(phone.coach.picture?.width == 64 && phone.coach.notice == nil)
    #expect(events(phone, "roadmap_coach_picture_added") == [["source": "camera"]])
    #expect(events(phone, "roadmap_coach_picture_failed") == [["source": "file", "reason": "unsupported"]])
    #expect(CoachComposer.sources(camera: false) == [.library, .file] && CoachComposer.sources(camera: true) == [.library, .camera, .file])
  }

  // A photo the library, a file or the camera could not hand over says so, and an error the phone did not expect reports; a
  // photo taken out of the draft is told.
  @Test func aPhotoThatCannotBeLoadedSaysSoAndOneRemovedFromTheDraftIsTold() async throws {
    let phone = try await phone()
    phone.coach.photoFailed(from: .library, unexpected: true)
    #expect(phone.coach.notice == .photoUnloaded && phone.coach.picture == nil)
    #expect(events(phone, "roadmap_coach_picture_failed") == [["source": "library", "reason": "unloaded"]])
    #expect(events(phone, "client_error") == [["operation": "roadmap-coach-photo", "failure_kind": "unexpected"]])
    await phone.coach.attach(Self.photo(), from: .library)
    #expect(phone.coach.notice == nil && phone.coach.picture != nil)
    phone.coach.removePhoto()
    #expect(phone.coach.picture == nil && events(phone, "roadmap_coach_picture_removed") == [[:]])
  }

  // Coach not on: no allowance read, a send asks over its place with nothing sent, and the place going takes its ask.
  @Test func aSendAsksToTurnCoachOnAndNothingLeavesThePhoneBeforeIt() async throws {
    var installations = 0
    let services = AiServicesModel.answered(on: [])
    let phone = try await phone(seat: { Agent.Seat(kind: .anon, key: "installation") }, installation: { installations += 1 }, services: services)
    phone.answering.allowance = phone.answering.played.allowanceJSON

    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Half a question"
    phone.coach.sheet = true
    await phone.coach.send()
    let overSheet = phone.coach.ask(over: .sheet)
    let overRoom = phone.coach.ask(over: .room)
    phone.coach.withdrawAsk(over: .sheet)
    phone.coach.sheet = false

    #expect(overSheet == AiAsk(feature: .coach, kind: .ask) && overRoom == nil)
    #expect(phone.coach.ask(over: .sheet) == nil && phone.coach.field == "Half a question" && phone.coach.thread == nil)

    await phone.coach.send("What’s next?")
    let ask = try #require(phone.coach.ask(over: .room))
    phone.coach.answered(ask, services.answer(ask, with: .notNow))
    for _ in 0..<10 { await Task.yield() }

    #expect(phone.coach.ask(over: .room) == nil && phone.coach.field == "Half a question" && phone.coach.thread == nil)
    #expect(installations == 0 && phone.answering.reads == 0)

    await phone.coach.send("What’s next?")
    let again = try #require(phone.coach.ask(over: .room))
    await phone.coach.answered(again, services.answer(again, with: .turnOn))?.value

    let conversation = try #require(phone.coach.conversation)
    #expect(conversation.thread.title == "What’s next?" && conversation.messages.map(\.role) == ["person", "coach"])
    #expect(installations == 1)
  }

  // A followed link sends the ask away with the room's other sheets, unanswered: the question stays in the field, and the next send asks again.
  @Test func aLinkSendsTheAskAwayUnansweredWithTheRoomsSheets() async throws {
    let telemetry = TelemetryLog()
    let services = AiServicesModel(door: UnreachableAiServicesDoor(), preferences: try #require(UserDefaults(suiteName: UUID().uuidString)), account: nil,
                                   clock: SimClock(wallMs: 5_000), telemetry: telemetry)
    let phone = try await phone(seat: { Agent.Seat(kind: .anon, key: "installation") }, services: services)

    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Half a question"
    phone.coach.sheet = true
    await phone.coach.send()
    let raised = phone.room.raisesSheet

    phone.room.sendSheetsAway()

    #expect(raised && !phone.room.raisesSheet && phone.coach.ask(over: .sheet) == nil && !phone.coach.sheet)
    #expect(phone.coach.field == "Half a question" && telemetry.all.isEmpty)
  }

  // Coach turned off while a send signed out takes the installation's credential: no turn opens, and the question stays in the field.
  @Test func coachTurnedOffWhileTheInstallationIsTakenOpensNoTurn() async throws {
    let services = AiServicesModel.answered(on: [.coach])
    let phone = try await phone(seat: { Agent.Seat(kind: .anon, key: "installation") },
                                installation: { services.change(.coach, to: .off, from: .settings) }, services: services)

    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "Half a question"
    await phone.coach.send()

    #expect(phone.coach.field == "Half a question" && phone.coach.thread == nil && phone.coach.conversation == nil)
    #expect(phone.coach.running == nil && phone.coach.ask(over: .room) == nil)
  }

  // The first question signed out waits for the installation: the draft as it stands once it is taken goes, a photo removed
  // meanwhile with it no longer, and one added meanwhile with it.
  @Test func theFirstQuestionSignedOutSendsTheDraftAsItStandsOnceThePhoneMayAsk() async throws {
    let installing = AsyncStream<Void>.makeStream()
    let phone = try await phone(seat: { Agent.Seat(kind: .anon, key: "installation") }, installation: { for await _ in installing.stream { return } })
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "What’s next?"
    let sending = Task { await phone.coach.send() }
    await Task.yield()
    await phone.coach.attach(Self.photo(), from: .library)
    let added = try #require(phone.coach.picture)
    installing.continuation.yield()
    await sending.value
    let question = try #require(phone.coach.conversation?.messages.first)
    #expect(question.pictures.map(\.id) == [added.id] && phone.coach.picture == nil)
  }

  // Sign-out takes the room's Coach draft with the seat: its words, its photo, the conversation and the review open.
  @Test func aSeatChangeClearsTheDraftTheConversationAndTheReview() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.send("Plan a supervised sail")
    let card = try #require(proposals(phone).first)
    phone.coach.review(card.record)
    phone.coach.field = "Half a question"
    await phone.coach.attach(Self.photo(), from: .library)
    await phone.coach.seatWillChange()
    phone.coach.seatChangeFinished()
    #expect(phone.coach.field.isEmpty && phone.coach.picture == nil && phone.coach.thread == nil && phone.coach.reviewing == nil && !phone.coach.sheet)
  }

  // A conversation deleted forgets at once the photo its question kept on this phone; its Undo brings the conversation back,
  // whose question then shows the photo as not on this phone.
  @Test func aDeletedConversationsPhotoIsForgottenAndItsUndoBringsTheConversationBackWithoutIt() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    await phone.coach.attach(Self.photo(), from: .library)
    phone.coach.field = "What is this?"
    await phone.coach.send()
    let thread = try #require(phone.coach.thread)
    let picture = try #require(phone.coach.conversation?.messages.first?.pictures.first)
    #expect(phone.coach.kept(picture) != nil)
    phone.room.letBandGo()
    phone.coach.delete(thread)
    #expect(phone.coach.kept(picture) == nil)
    phone.room.undo()
    phone.coach.show(thread)
    #expect(phone.coach.conversation?.messages.first?.pictures == [picture] && phone.coach.kept(picture) == nil && phone.coach.image(picture) == nil)
  }

  // As Coach starts, the photo of a conversation deleted on another device, whose message left by a pull, leaves this phone,
  // once its copy has caught up with its log: before, a message naming it may not have arrived yet, and it stays.
  @Test func coachStartingSweepsThePhotosNoMessageNames() async throws {
    let phone = try await phone()
    let kept = { try phone.runner.read(CoachMessage.scope) { try $0.device(CoachPicture.rowKey("stray0000000001")) } != nil }
    _ = try phone.runner.runAct(StrayPicture(id: "stray0000000001"))
    #expect(try kept())

    phone.coach.start()
    phone.coach.stopSweeping()
    #expect(try kept(), "a copy behind its log forgets no photo")

    phone.engine.sync()
    phone.coach.start()
    phone.coach.stopSweeping()
    #expect(try !kept())
  }

  // MARK: - The New step form (Roadmap · iOS 05.9 to 05.15)

  // The New step form over the room, its composer the one Coach has, as the form's sheet enters it as it appears.
  func form(_ phone: Phone) throws -> StepDraft {
    phone.room.newStep(from: .foot)
    let draft = try #require(phone.room.draft)
    phone.coach.enter(draft)
    return draft
  }

  // The draft as the form shows it: its name, description, kind and the names of what it requires and opens.
  func shown(_ draft: StepDraft) -> [String] {
    [draft.name, draft.description, draft.kind, draft.names(.requires).joined(separator: ", "), draft.names(.opens).joined(separator: ", ")]
  }

  func steps(_ phone: Phone) throws -> Int {
    try phone.runner.read(phone.planted.tree.tree) { try $0.repository(RoadmapStep.self).all(in: .drawn).count }
  }

  // 05.9, 05.9b, 05.15: *Draft this step* sends its own words; Coach fills the fields it names onto the draft as it stands,
  // keeping the name the person typed, and writes nothing; the band says Draft updated, and its Undo puts back the fields
  // Coach wrote and the sentence, and reads Undone in the form's conversation. Create then writes the person's step.
  @Test func aSentenceInTheFormFillsTheDraftAndUndoPutsTheFieldsAndTheSentenceBack() async throws {
    let phone = try await phone()
    phone.coach.field = "What’s next?"
    let draft = try form(phone)
    #expect(phone.coach.field.isEmpty && phone.coach.about?.treeId == phone.planted.tree.description && phone.coach.thread == nil)
    draft.name = "Reefing basics"
    await phone.coach.send(CoachComposer.drafting[0])

    let learnToSail = ["Reefing basics", "How to reduce sail area safely in stronger wind.", "olive", "Read the wind", "Leave the dock"]
    #expect(shown(draft) == learnToSail)
    #expect(try steps(phone) == 8, "nothing is written until Create")
    #expect(phone.room.band?.says == .draftUpdated && phone.room.band?.offersUndo == true && phone.room.band?.says.words == "Draft updated")
    #expect(!phone.coach.sheet && draft.answer == nil && draft.commits)
    let conversation = try #require(phone.coach.conversation)
    #expect(conversation.form == .newStep && conversation.thread.stepId == nil && conversation.messages.map(\.text) == ["Draft this step", ""])
    let answer = conversation.messages[1]
    #expect(answer.calls?.map(\.ability) == [CoachCall.context, CoachCall.draft, DraftStep.name] && answer.calls?.last?.outcome == "ok")
    let receipt = CoachReceipt(ability: DraftStep.name, treeId: phone.planted.tree.description, nodeId: draft.step.description, label: "",
                               change: .drafted, fields: ["description", "kind", "requires", "opens"])
    #expect(answer.receipts == [.read(receipt)])
    #expect(CoachReceiptLine.words(receipt) == "Draft updated · Description, Kind, Requires, Opens")

    phone.room.undo()
    #expect(shown(draft) == ["Reefing basics", "", "sky", "", ""])
    #expect(phone.coach.field == "Draft this step" && !phone.coach.focused && phone.room.band?.says == .draftUndone && phone.room.band?.offersUndo == false)
    #expect(phone.coach.conversation?.fates.map(\.fate) == ["undone"] && phone.coach.conversation?.fates.map(\.receipt) == [0])

    draft.save()
    #expect(try steps(phone) == 9)
    #expect(events(phone, "roadmap_coach_draft") == [["step": "requested", "via": "suggestion"], ["step": "filled", "fields": "4"], ["step": "undone"]])
    #expect(events(phone, "roadmap_coach_ability") == [["name": "draft_step", "outcome": "ok"]])
    #expect(events(phone, "roadmap_coach_turn").first?["door"] == "form")
    #expect(events(phone, "roadmap_board_create").last == ["step": "saved", "column": "upNext", "coached": "false"], "Undo took back every field Coach wrote")
  }

  // 05.12, R-6: the form stays live while Coach writes, and only Create waits; a sentence typed fills only the fields Coach
  // names, and a hand edit of one of them takes the draft back as the person's own: the band goes, and no Undo takes back
  // what they typed. The next send retires a band, and Coach's words, too.
  @Test func aHandEditOfAFieldCoachWroteRetiresItsBandAndUndo() async throws {
    let phone = try await phone()
    let draft = try form(phone)
    draft.description = "My own words."
    phone.coach.field = "Reefing"
    await phone.coach.send()
    #expect(shown(draft) == ["Reefing basics", "How to reduce sail area safely in stronger wind.", "olive", "Read the wind", ""])
    #expect(phone.coach.conversation?.messages.last?.receipts?.first?.receipt?.fields == ["label", "description", "kind", "requires"])
    #expect(events(phone, "roadmap_coach_draft").last == ["step": "filled", "fields": "4"])
    draft.description = "Reduce sail before the wind builds."
    #expect(phone.room.band == nil && draft.coachFill?.written == [.label, .kind, .requires])
    phone.room.undo()
    #expect(shown(draft) == ["Reefing basics", "Reduce sail before the wind builds.", "olive", "Read the wind", ""])
    #expect(events(phone, "roadmap_coach_draft").last == ["step": "retired"])
  }

  // 05.11, 05.11b: a question back, or a fill the check refused, leaves the draft as it was and raises no band; Coach's words
  // stand over the composer, which asks for a reply, until the first hand edit.
  @Test func aQuestionBackOrARefusedFillLeavesTheDraftAndItsWordsStandUntilAHandEdit() async throws {
    let phone = try await phone()
    let draft = try form(phone)
    draft.name = "Reef"
    phone.coach.field = "Something for stronger wind"
    await phone.coach.send()
    #expect(shown(draft) == ["Reef", "", "sky", "", ""] && phone.room.band == nil && !phone.coach.sheet)
    let asked = try #require(phone.coach.conversation?.messages.last)
    #expect(draft.answer == asked.id && asked.text == "Reefing or heaving to? Each is a step of its own." && asked.receipts == [])

    phone.engine.advance(ms: 1_000)
    phone.coach.field = "Make it need and open Read the wind"
    await phone.coach.send()
    let refused = try #require(phone.coach.conversation?.messages.last)
    #expect(refused.calls?.compactMap { $0.ability == DraftStep.name ? $0.outcome : nil } == ["closes-cycle"])
    #expect(refused.text.hasPrefix("Read the wind can’t come both before and after this step") && refused.receipts == [])
    #expect(shown(draft) == ["Reef", "", "sky", "", ""] && phone.room.band == nil && draft.answer == refused.id)
    #expect(events(phone, "roadmap_coach_ability") == [["name": "draft_step", "outcome": "closes-cycle"]])
    #expect(events(phone, "roadmap_coach_draft") == [["step": "requested", "via": "typed"], ["step": "requested", "via": "typed"]])

    draft.kind = "gold"
    #expect(draft.answer == nil)
  }

  // 05.12, 05.15: while Coach writes, Create waits; closing the form stops the turn, which fills nothing and reads Stopped in
  // the form's conversation, and the room's composer comes back as it was.
  @Test func closingTheFormStopsItsTurnAndGivesTheRoomItsComposerBack() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    phone.coach.field = "What’s next?"
    let draft = try form(phone)
    draft.name = "Reefing basics"
    let asking = Task { await phone.coach.send("Make it open Leave the dock") }
    for _ in 0..<500 where phone.coach.running == nil { await Task.yield() }
    // The turn has opened, told the draft, before the form closes.
    try await Task.sleep(for: .milliseconds(500))
    #expect(phone.coach.running?.drafting == true && phone.coach.running?.line == "Drafting the step…" && !draft.commits && draft.drafting)
    let thread = phone.coach.thread
    phone.coach.leave(draft)
    await asking.value
    #expect(phone.coach.form == nil && phone.coach.field == "What’s next?" && phone.coach.thread == nil && phone.coach.running == nil)
    #expect(shown(draft) == ["Reefing basics", "", "sky", "", ""] && phone.room.band == nil)
    #expect(try coachMessages(phone).map(\.state) == [.stopped])
    phone.coach.show(try #require(thread))
    #expect(phone.coach.conversation?.form == .newStep)
    #expect(events(phone, "roadmap_coach_stopped") == [["cause": "form_closed"]])
  }

  // 05.13, 05.14: offline, or with the allowance used, nothing is sent: the sentence stays in the form's field, the band slot
  // says why, and the draft is untouched.
  @Test func offlineOrWithTheAllowanceUsedTheSentenceStaysAndTheDraftIsUntouched() async throws {
    for (online, allowance) in [(false, PlayedAiService.Allowance.ok), (true, .spent)] {
      let phone = try await phone(allowance: allowance, online: online)
      let draft = try form(phone)
      phone.coach.field = "Reefing"
      await phone.coach.send()
      #expect(phone.coach.field == "Reefing" && phone.coach.thread == nil && shown(draft) == ["", "", "sky", "", ""] && phone.room.band == nil)
      #expect(phone.coach.notice == (online ? .allowanceUsed(signedIn: true, renews: Instant(ms: 1_796_083_200_000)) : .offline))
      #expect(events(phone, "roadmap_coach_ask_refused").map { $0["door"] } == ["form"])
    }
  }

  // A Draft updated band goes with the form it names: discarded, the form leaves no Undo in the room.
  @Test func aDiscardedFormLeavesNoDraftUpdatedBand() async throws {
    let phone = try await phone()
    let draft = try form(phone)
    phone.coach.field = "Reefing"
    await phone.coach.send()
    #expect(phone.room.band?.says == .draftUpdated)
    draft.discard()
    phone.coach.leave(draft)
    #expect(phone.room.band == nil)
  }

  // A hand edit of a field Coach wrote, mid-turn, makes that field the person's own; a later call of the same turn still
  // fills the draft, Create counts it as Coach's, and Undo takes back only what Coach wrote, never the person's words.
  @Test func aLaterFillOfTheTurnLandsAfterAHandEditAndUndoKeepsThePersonsWords() async throws {
    let phone = try await phone()
    let draft = try form(phone)
    let tools = RoadmapToolHost(runner: phone.runner, about: phone.planted.tree.description, settles: true) { _, _ in }
    let tree = JSON.string(phone.planted.tree.description)
    draft.asked("two calls", answeredBy: ID(RecordID("m_review")))
    guard case .success(let first) = try tools.draft(["treeId": tree, "label": "Reefing"], into: draft.drafted) else { Issue.record("refused"); return }
    draft.fill(first)
    draft.name = "Reefing basics"
    #expect(draft.coachFill?.written == [] && !draft.coached)
    guard case .success(let second) = try tools.draft(["treeId": tree, "description": "Before the wind builds."], into: draft.drafted) else { Issue.record("refused"); return }
    #expect(second.filled == [.description])
    draft.fill(second)
    #expect(draft.description == "Before the wind builds." && draft.coachFill?.written == [.description] && draft.coached)
    #expect(draft.undoFill() != nil)
    #expect(draft.name == "Reefing basics" && draft.description.isEmpty && !draft.coached)
  }

  // A room turn still running as a New step form opens is the room's: it holds nothing of the form's, whose Create stays on.
  @Test func aRoomTurnHoldsNothingOfTheForm() async throws {
    let phone = try await phone()
    phone.coach.open(in: phone.room, from: .foot)
    let asking = Task { await phone.coach.send("take your time") }
    for _ in 0..<500 where phone.coach.running == nil { await Task.yield() }
    try await Task.sleep(for: .milliseconds(500))
    let draft = try form(phone)
    draft.name = "Reefing basics"
    #expect(phone.coach.running?.drafting == false && !draft.drafting && draft.commits)
    phone.coach.stop()
    await asking.value
    #expect(phone.coach.form === draft && phone.coach.field.isEmpty && phone.coach.notice == nil && phone.coach.thread == nil)
    #expect(events(phone, "roadmap_coach_stopped") == [["cause": "person"]])
  }
}

// A picture row no message names, as a conversation deleted on another device leaves one once its messages are pulled away.
struct StrayPicture: ActAction {
  let id: String

  func load(_ read: ActReader) throws {}

  func decide(_ loaded: Void, ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    var plan = Plan()
    plan.device(CoachPicture.rowKey(id), ["mediaType": "image/png", "width": 4, "height": 3, "original": "iVBORw0KGgo=", "model": "/9j/4AAQ"])
    return .write(ActPlan([ScopedPlan(Roadmap.scope, plan)]), ())
  }
}

// The roadmap's record leaving the person's list alone, as another device's delete of it arrives before the proposals the
// server takes with it.
struct LeavesTheList: ActAction {
  let tree: ID<RoadmapEntry>

  func load(_ read: ActReader) throws {}

  func decide(_ loaded: Void, ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    var plan = Plan()
    plan.remove(tree)
    return .write(ActPlan([ScopedPlan(Roadmap.scope, plan)]), ())
  }
}

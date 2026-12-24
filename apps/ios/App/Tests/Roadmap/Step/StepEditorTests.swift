import Foundation
import Testing
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
@testable import Windmill

@Suite(.serialized) @MainActor struct StepEditorTests {
  // A phone's engine in step mode on the model server, the runner roadmap's actions take, and what the phone remembers.
  func phone(account: String? = "acct-1") -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: account,
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "step-editor-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  // The room's model over the engine's views and its runner; a band's time never ends, and neither does a word's rest,
  // unless `wait` ends them.
  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry(),
            wait: @escaping RoadmapModel.Wait = { _ in try await Task.sleep(for: .seconds(3_600)) }) -> RoadmapModel {
    RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                 telemetry: telemetry, wait: wait)
  }

  // *Learn to sail* with its first three steps completed a minute apart, each received before the next, so Done has an order.
  func learnToSail(on engine: SteppedEngine, _ runner: ActionRunner) throws -> CreateRoadmap.Result {
    let planted = try RoadmapFixture.plantLearnToSail(runner, done: [])
    for step in ["choose", "parts", "rig"] {
      engine.advance(ms: 60_000)
      try RoadmapFixture.complete(step, of: planted, by: runner)
      engine.sync()
    }
    engine.advance(ms: 60_000)
    return planted
  }

  // The open roadmap's Board as its rows tell it: its progress, then each group with its steps' labels in order.
  func board(_ model: RoadmapModel) -> [String] {
    guard case .open(let open) = model.phase else { return ["no roadmap is open"] }
    return ["\(open.board.overall.done) of \(open.board.overall.total)"] + open.groups.map { (group: RoadmapModel.Group) -> String in
      "\(group.id.rawValue): " + group.rows.map(\.step.label).joined(separator: ", ")
    }
  }

  // The model reads again once the views hold every change committed so far, until its Board is the one expected.
  func shows(_ model: RoadmapModel, board expected: [String], on engine: SteppedEngine) async {
    for _ in 0..<100 {
      await engine.settleViews()
      model.observe()
      if board(model) == expected { break }
    }
    #expect(board(model) == expected)
  }

  func row(_ label: String, in model: RoadmapModel) throws -> RoadmapModel.Row {
    guard case .open(let open) = model.phase, let row = open.groups.flatMap(\.rows).first(where: { $0.step.label == label }) else {
      throw AppFailure(message: "no open roadmap holds \(label)")
    }
    return row
  }

  // A step's page as its parts tell it: its row with its kind and group, and the steps it requires and the steps it
  // opens by name: the fixture's steps were made in one moment, so the roadmap's order among them is not fixed.
  func page(_ label: String, in model: RoadmapModel) throws -> [String] {
    guard case .open(let open) = model.phase else { throw AppFailure(message: "no roadmap is open") }
    let page = try #require(open.page(of: try row(label, in: model).id))
    return ["\(page.row.step.label) \(page.row.card.column.rawValue) [\(page.row.kind?.label ?? page.row.step.color)] \(page.row.step.description)",
            "requires: " + page.requires.map(\.step.label).sorted().joined(separator: ", "),
            "opens: " + page.opens.map(\.step.label).sorted().joined(separator: ", ")]
  }

  // The model reads again until a step's page is the one expected.
  func shows(_ model: RoadmapModel, page label: String, _ expected: [String], on engine: SteppedEngine) async {
    for _ in 0..<100 where (try? page(label, in: model)) != expected {
      await engine.settleViews()
      model.observe()
    }
    #expect((try? page(label, in: model)) == expected)
  }

  // The app's engine is the test bundle's copy as well, and syncs on its own, so each read is asked for a moment apart.
  func settle(_ model: RoadmapModel, until done: (RoadmapModel) -> Bool) async throws {
    for _ in 0..<800 where !done(model) {
      try await Task.sleep(for: .milliseconds(10))
      model.observe()
    }
    #expect(done(model))
  }

  // The account's other phone, whose runner writes what this one reads after a sync.
  func otherPhone(of engine: SteppedEngine) -> (engine: SteppedEngine, runner: ActionRunner) {
    let other = engine.device()
    engine.sync()
    return (other, ActionRunner(replica: other.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false))
  }

  // The words an editor holds: its name, its description, its note and the line being written.
  func words(_ editor: StepEditor?) -> [String]? {
    editor.map { [$0.name, $0.description, $0.note, $0.line] }
  }

  // A list as it offers its steps: the chosen checked, and by name among the ones it puts first and within each state, where
  // the fixture fixes no order.
  func listed(_ side: StepDraftFields.Side, in editor: StepEditor, first opened: [String]? = nil, finding query: String = "") -> [String] {
    let first = opened ?? editor.fields.chosen(side)
    let choices = editor.choices(of: side, first: first, finding: query)
    let names = { (rows: [RoadmapModel.Row]) -> String in
      var runs: [(state: String, names: [String])] = []
      for row in rows {
        let state = first.contains(row.id) ? "first" : row.card.column.rawValue
        if runs.last?.state == state { runs[runs.count - 1].names.append(row.name) } else { runs.append((state, [row.name])) }
      }
      let chosen = Set(editor.names(side))
      return runs.flatMap { $0.names.sorted() }.map { chosen.contains($0) ? "[x] \($0)" : $0 }.joined(separator: ", ")
    }
    return ["offered: " + names(choices.offered), "blocked: " + names(choices.blocked)]
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock { $0.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" } }
  }

  // Roadmap · iOS S.13 to S.15: a new step starts on Sky with nothing to create; named, it lands where what it requires puts
  // it; Create writes the step, what it requires and what it opens as one gesture, closes New Step and washes the step's row
  // on the Board; and the account's other phone has it.
  @Test func aNewStepIsWrittenInOneGestureAndShownOnTheBoard() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)

    model.newStep(from: .foot)
    let editor = try #require(model.creating)
    #expect(editor.isNew && editor.fields.color == "sky" && !editor.draft.isReady && !editor.draft.isChanged && editor.offersSteps)
    #expect(NewStep.landing(editor) == "Lands in Up next")

    editor.name = "  Reefing basics "
    editor.description = "How to reduce sail area safely in stronger wind."
    editor.take(.kind("olive"))
    editor.toggle(try row("Read the wind", in: model), in: .requires)
    editor.toggle(try row("Leave the dock", in: model), in: .opens)
    #expect(editor.draft.isReady && NewStep.landing(editor) == "Lands in Locked · Needs Read the wind")
    #expect(editor.names(.requires) == ["Read the wind"] && editor.names(.opens) == ["Leave the dock"])
    editor.toggle(try row("Tie a bowline", in: model), in: .requires)
    #expect(NewStep.landing(editor) == "Lands in Locked · Needs 2 steps")
    editor.toggle(try row("Tie a bowline", in: model), in: .requires)

    editor.confirm()
    #expect(model.creating == nil && model.band == nil && model.felt?.touch == .success)
    let made = ["3 of 9", "upNext: Read the wind, Tie a bowline", "locked: Reefing basics, Leave the dock, Sail a triangle, Sail solo",
                "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: made, on: engine)
    #expect(model.reading.settling.washed == [editor.step.description])
    #expect(try page("Reefing basics", in: model) == [
      "Reefing basics locked [Learn] How to reduce sail area safely in stronger wind.", "requires: Read the wind", "opens: Leave the dock",
    ])

    let other = otherPhone(of: engine)
    let elsewhere = room(other.engine, other.runner, memory)
    elsewhere.roomOpened()
    await shows(elsewhere, board: made, on: other.engine)
    #expect(try page("Leave the dock", in: elsewhere) == [
      "Leave the dock locked [Build] Cast off safely and steer clear of the dock.", "requires: Read the wind, Reefing basics, Rig the boat", "opens: Sail a triangle",
    ])
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_create door=foot step=open view=board", "roadmap_board_create column=locked step=saved",
    ])
  }

  // Roadmap · iOS 02.15, signed out: a roadmap with no step offers no step to require or to open, and its first step lands
  // Up next.
  @Test func aRoadmapsFirstStepIsMadeSignedOutWithNoStepToChooseFrom() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    guard case .committed = try runner.runAct(CreateRoadmap(title: "Night sailing")) else {
      Issue.record("Night sailing was not planted")
      return
    }
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["0 of 0"], on: engine)

    model.newStep(from: .empty)
    let editor = try #require(model.creating)
    #expect(!editor.offersSteps && editor.names(.requires).isEmpty && editor.names(.opens).isEmpty)
    #expect(listed(.requires, in: editor) == ["offered: ", "blocked: "])
    editor.name = "Sail after dark"
    editor.confirm()
    #expect(model.creating == nil)
    await shows(model, board: ["0 of 1", "upNext: Sail after dark"], on: engine)
    #expect(try page("Sail after dark", in: model) == ["Sail after dark upNext [sky] ", "requires: ", "opens: "])
  }

  // Roadmap · iOS S.10 and S.12: a step's page has one editor, which Details stand over too. What Details choose is written
  // at once, one gesture each, while the words typed on the page wait for their check; and the check writes them all, the
  // note among them.
  @Test func wordsWaitForTheCheckWhileAChoiceInDetailsIsWrittenAtOnce() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)

    let tie = try row("Tie a bowline", in: model)
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    #expect(!editor.isNew && !editor.draft.isChanged && editor.name == "Tie a bowline")
    editor.name = " Tie two knots "
    editor.description = "The bowline, then the cleat hitch."
    editor.note = "Practise with **cold** hands."

    model.edit(try #require(model.shown?.page(of: tie.id)), from: .page)
    #expect(model.stepDetails === editor)
    editor.take(.kind("plum"))
    editor.toggle(try row("Name the boat parts", in: model), in: .requires)
    editor.toggle(try row("Read the wind", in: model), in: .requires)
    model.closeStepDetails()
    await shows(model, page: "Tie a bowline", [
      "Tie a bowline locked [plum] Tie a secure loop that is easy to undo, then practise it with your eyes closed.", "requires: Read the wind", "opens: Sail solo",
    ], on: engine)
    #expect(words(editor) == [" Tie two knots ", "The bowline, then the cleat hitch.", "Practise with **cold** hands.", ""])

    editor.confirm()
    #expect(!editor.draft.isChanged && editor.unsaved == nil && model.path == [.step(tie.id, by: .card)])
    let edited = ["Tie two knots locked [plum] The bowline, then the cleat hitch.", "requires: Read the wind", "opens: Sail solo"]
    await shows(model, page: "Tie two knots", edited, on: engine)
    #expect(model.shown?.page(of: tie.id)?.workspace.note?.text == "Practise with **cold** hands.")

    let other = otherPhone(of: engine)
    let elsewhere = room(other.engine, other.runner, memory)
    elsewhere.roomOpened()
    await shows(elsewhere, page: "Tie two knots", edited, on: other.engine)
    let parts = "links=false name=false opens=false"
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_step_open column=upNext door=card surface=document", "roadmap_step_edit door=page step=open",
      "roadmap_board_edit description=false kind=true \(parts) prerequisites=false step=saved",
      "roadmap_board_edit description=false kind=false \(parts) prerequisites=true step=saved",
      "roadmap_board_edit description=false kind=false \(parts) prerequisites=true step=saved",
      "roadmap_step_edit step=close", "roadmap_board_workspace action=noteSave",
      "roadmap_board_edit description=true kind=false links=false name=true opens=false prerequisites=false step=saved",
    ])
  }

  // Roadmap · iOS S.15: a list puts what was chosen as it opened first, then the steps by their state, and apart at its end
  // the ones that would close a loop over the two sides the draft holds: what comes after the steps it opens cannot be
  // required, and what comes before the steps it requires cannot be opened.
  @Test func aListPutsTheChosenFirstAndSetsApartTheStepsThatWouldCloseALoop() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)

    model.newStep(from: .foot)
    let new = try #require(model.creating)
    #expect(listed(.requires, in: new) == [
      "offered: Read the wind, Tie a bowline, Leave the dock, Sail a triangle, Sail solo, Choose a sailing course, Name the boat parts, Rig the boat", "blocked: ",
    ])
    new.toggle(try row("Rig the boat", in: model), in: .requires)
    new.toggle(try row("Leave the dock", in: model), in: .opens)
    #expect(listed(.requires, in: new) == [
      "offered: [x] Rig the boat, Read the wind, Tie a bowline, Choose a sailing course, Name the boat parts", "blocked: Leave the dock, Sail a triangle, Sail solo",
    ])
    #expect(listed(.requires, in: new, first: []) == [
      "offered: Read the wind, Tie a bowline, Choose a sailing course, Name the boat parts, [x] Rig the boat", "blocked: Leave the dock, Sail a triangle, Sail solo",
    ])
    #expect(listed(.opens, in: new, finding: "  THE ") == ["offered: [x] Leave the dock, Read the wind", "blocked: Name the boat parts, Rig the boat"])
    new.discard()

    // A step's own lists leave the step out, and once it opens a step no more it may require it.
    let leave = try row("Leave the dock", in: model)
    model.path = [.step(leave.id, by: .card)]
    let editor = try #require(model.editor(of: leave.id))
    #expect(listed(.requires, in: editor) == [
      "offered: [x] Read the wind, [x] Rig the boat, Tie a bowline, Choose a sailing course, Name the boat parts", "blocked: Sail a triangle, Sail solo",
    ])
    let triangle = try row("Sail a triangle", in: model)
    editor.toggle(triangle, in: .opens)
    await shows(model, page: "Leave the dock", [
      "Leave the dock locked [Build] Cast off safely and steer clear of the dock.", "requires: Read the wind, Rig the boat", "opens: ",
    ], on: engine)
    editor.toggle(triangle, in: .requires)
    await shows(model, page: "Leave the dock", [
      "Leave the dock locked [Build] Cast off safely and steer clear of the dock.", "requires: Read the wind, Rig the boat, Sail a triangle", "opens: ",
    ], on: engine)
  }

  // What a person typed and has not confirmed is on the phone once it leaves the front, and an app opened again shows it on
  // the same step and in New Step, where Add Next Step then joins what it follows. The check and Create let the phone's
  // copy go with what they write.
  @Test func wordsTypedBeforeTheAppClosedComeBackInTheirPlace() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    let closed = room(engine, runner, memory)
    closed.roomOpened()
    await shows(closed, board: atRest, on: engine)
    let tie = try row("Tie a bowline", in: closed)
    closed.path = [.step(tie.id, by: .card)]
    let typing = try #require(closed.editor(of: tie.id))
    typing.description = "Tied with my eyes closed."
    typing.note = "Ask about the cleat hitch."
    typing.startLine(.subtask)
    typing.line = "Buy a short rope"
    closed.newStep(from: .foot)
    try #require(closed.creating).name = "Reefing basics"
    closed.flush()

    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, board: atRest, on: engine)
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    #expect(words(editor) == ["Tie a bowline", "Tied with my eyes closed.", "Ask about the cleat hitch.", "Buy a short rope"])
    editor.confirm()

    model.newStep(from: .page, after: tie.id)
    let new = try #require(model.creating)
    #expect(words(new) == ["Reefing basics", "", "", ""] && new.names(.requires) == ["Tie a bowline"])
    new.confirm()
    await shows(model, board: ["3 of 9", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Reefing basics, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let page = try #require(model.shown?.page(of: tie.id))
    #expect([page.row.step.description, page.workspace.note?.text] + page.workspace.subtasks.map(\.label)
            == ["Tied with my eyes closed.", "Ask about the cleat hitch.", "Buy a short rope"])
    #expect(model.keptDrafts(of: sail.tree)?.drafts.isEmpty == true)
    #expect(told(telemetry).filter { $0.contains("step=resume") } == ["roadmap_step_edit door=page step=resume", "roadmap_board_create door=page step=resume"])
  }

  // A read of what the phone keeps of a step that failed is no empty page. Left alone, the page lets go of nothing; typed on,
  // it writes nothing until a read answers, and then the kept words stand in every field the person left alone, before the
  // check that writes them. A delete asked while it fails says that words may go.
  @Test func aReadThatFailedLosesNoWordsKeptOfAStep() async throws {
    let (engine, _, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let replica = RoadmapCoachTests.FaultyReplica(engine.replica)
    let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let sail = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let tie = try row("Tie a bowline", in: model)
    let kept = { model.keptDrafts(of: sail.tree)?.drafts.map { [$0.held.fields.description, $0.held.note] } }
    model.path = [.step(tie.id, by: .card)]
    let typing = try #require(model.editor(of: tie.id))
    typing.description = "Tied with my eyes closed."
    typing.note = "Ask about the cleat hitch."
    model.path = []

    replica.failsAfter.withLock { $0 = 0 }
    model.path = [.step(tie.id, by: .card)]
    #expect(words(model.editor(of: tie.id)) == ["Tie a bowline", tie.step.description, "", ""])
    replica.failsAfter.withLock { $0 = 0 }
    model.path = []
    #expect(kept() == [["Tied with my eyes closed.", "Ask about the cleat hitch."]])

    replica.failsAfter.withLock { $0 = 0 }
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    editor.description = "Tied behind my back."
    replica.failsAfter.withLock { $0 = 0 }
    editor.confirm()
    #expect(editor.unsaved == .words && words(editor) == ["Tie a bowline", "Tied behind my back.", "", ""])
    #expect(kept() == [["Tied with my eyes closed.", "Ask about the cleat hitch."]])

    editor.confirm()
    #expect(editor.unsaved == .words && words(editor) == ["Tie a bowline", "Tied behind my back.", "Ask about the cleat hitch.", ""])
    editor.confirm()
    #expect(editor.unsaved == nil && kept() == [])
    for _ in 0..<100 where model.shown?.page(of: tie.id)?.workspace.note == nil {
      await engine.settleViews()
      model.observe()
    }
    let page = try #require(model.shown?.page(of: tie.id))
    #expect([page.row.step.description, page.workspace.note?.text] == ["Tied behind my back.", "Ask about the cleat hitch."])

    replica.failsAfter.withLock { $0 = 0 }
    #expect(DeleteQuestion.message(model.belongings(of: try row("Read the wind", in: model)), openers: nil) == "Your unsaved words go too. You can’t undo this.")
    #expect(DeleteQuestion.message(model.belongings(of: try row("Read the wind", in: model)), openers: nil) == "You can’t undo this.")
  }

  // New Step opened while its kept draft cannot be read begins another step, and both are kept.
  @Test func aNewStepBegunWhileTheKeptOneCannotBeReadIsKeptBesideIt() async throws {
    let (engine, _, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let replica = RoadmapCoachTests.FaultyReplica(engine.replica)
    let runner = ActionRunner(replica: replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false)
    let sail = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    model.newStep(from: .foot)
    try #require(model.creating).name = "Reefing basics"
    model.putStepAway()

    // The room reads first whether the roadmap takes one more step.
    replica.failsAfter.withLock { $0 = 1 }
    model.newStep(from: .foot)
    #expect(words(model.creating) == ["", "", "", ""])
    try #require(model.creating).name = "Splice a rope"
    model.putStepAway()
    #expect(model.keptDrafts(of: sail.tree)?.drafts.map(\.held.fields.label).sorted() == ["Reefing basics", "Splice a rope"])

    model.newStep(from: .foot)
    let first = try #require(model.creating)
    first.discard()
    model.newStep(from: .foot)
    #expect(Set([first.name, try #require(model.creating).name]) == ["Reefing basics", "Splice a rope"])
  }

  // Roadmap · iOS S.9, S.10, S.13 and S.16: the cross and Back let a name or a line go at once and ask where a description or
  // a note goes with them, New Step's close asks where a description does, and a note emptied asks before its check deletes
  // it. Sent away, a question leaves everything as it was.
  @Test func onlyWordsThatStandNowhereElseAreAskedAbout() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)

    model.newStep(from: .foot)
    var new = try #require(model.creating)
    new.name = "Reefing basics"
    new.cancel()
    #expect(model.creating == nil)
    model.newStep(from: .foot)
    new = try #require(model.creating)
    #expect(words(new) == ["", "", "", ""])
    new.description = "How to reduce sail area."
    new.cancel()
    #expect(new.question == .discard(goesBack: false) && model.creating === new)
    new.discard()
    #expect(model.creating == nil)

    let wind = try row("Read the wind", in: model)
    model.path = [.step(wind.id, by: .card)]
    let editor = try #require(model.editor(of: wind.id))
    let standing = [wind.name, wind.step.description, "", ""]
    editor.name = "Feel the wind"
    editor.cancel()
    #expect(editor.question == nil && words(editor) == standing)
    editor.note = "Gusts show as dark patches."
    editor.cancel(goesBack: true)
    #expect(editor.question == .discard(goesBack: true))
    editor.question = nil
    #expect(editor.note == "Gusts show as dark patches.")
    editor.confirm()
    #expect(editor.question == nil && !editor.draft.isChanged)

    editor.note = "  "
    editor.confirm()
    #expect(editor.question == .deleteNote(saves: true))
    editor.keepNote()
    #expect(editor.question == nil && editor.note == "Gusts show as dark patches.")
    editor.note = ""
    editor.confirm()
    editor.deleteNote()
    #expect(editor.question == nil && !editor.draft.isChanged)
    for _ in 0..<100 where model.shown?.page(of: wind.id)?.workspace.note != nil {
      await engine.settleViews()
      model.observe()
    }
    #expect(model.shown?.page(of: wind.id)?.workspace.note == nil && board(model) == atRest)
    #expect(model.keptDrafts(of: sail.tree)?.drafts.isEmpty == true)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_create door=foot step=open view=board", "roadmap_board_create door=foot step=cancel",
      "roadmap_board_create door=foot step=open view=board", "roadmap_board_create door=foot step=discard",
      "roadmap_board_step_open column=upNext door=card surface=document", "roadmap_step_edit door=page step=cancel",
      "roadmap_board_workspace action=noteSave", "roadmap_board_workspace action=noteDelete",
    ])
  }

  // A field holds no more than the domain takes, a name of blanks alone is no name, and the six kinds are the roadmap's named
  // ones first, then the hues no kind names.
  @Test func aFieldHoldsNoMoreThanTheDomainTakesAndTheKindsAreAlwaysSix() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)

    model.newStep(from: .find, named: "  reef")
    let editor = try #require(model.creating)
    #expect(editor.name == "  reef" && editor.draft.isReady)
    editor.name = "   "
    #expect(!editor.draft.isReady && !editor.draft.asksBeforeGoing)
    editor.name = String(repeating: "n", count: 250)
    editor.description = String(repeating: "d", count: 16_001)
    editor.note = String(repeating: "é", count: 16_001)
    #expect(editor.name.count == 200 && editor.description.count == 16_000 && editor.note.count == 16_000)
    #expect(editor.kinds.map { "\($0.hue) \($0.name)" } == ["terracotta Build", "olive Learn", "gold Milestone", "brick Brick", "sky Sky", "plum Plum"])
  }

  // A save that fails, and one the domain refuses over links made since the list was read, write nothing, keep the words and
  // say so; the next one writes them.
  @Test func aSaveThatFailsOrIsRefusedKeepsTheWordsAndSaysSo() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)

    let tie = try row("Tie a bowline", in: model)
    let read = try row("Read the wind", in: model)
    model.newStep(from: .foot)
    let editor = try #require(model.creating)
    editor.name = "Reefing basics"
    editor.toggle(tie, in: .requires)
    editor.toggle(read, in: .opens)
    // Tie a bowline now requires Read the wind, so the step would stand between them both ways.
    guard case .committed = try runner.runAct(ChangePrerequisites(tree: sail.tree, step: ID(RecordID(tie.id)), add: [ID(RecordID(read.id))])) else {
      Issue.record("the link was not made")
      return
    }
    editor.confirm()
    #expect(model.creating === editor && editor.unsaved == .words && words(editor) == ["Reefing basics", "", "", ""])

    editor.toggle(tie, in: .requires)
    engine.failNextCommit()
    editor.confirm()
    #expect(model.creating === editor && editor.unsaved == .words && model.said?.words == "Couldn’t save. Your words are still here.")
    editor.confirm()
    #expect(model.creating == nil && editor.unsaved == nil)
    await shows(model, board: ["3 of 9", "upNext: Reefing basics", "locked: Read the wind, Leave the dock, Tie a bowline, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_create door=foot step=open view=board", "roadmap_write_refused refusal=invalid write=CreateNode",
      "client_error failure_kind=storage operation=roadmap_write", "roadmap_board_create column=upNext step=saved",
    ])
  }

  // Roadmap on the sync engine §6, INV-1: the account's other phone deletes a step while the person types on its page. The
  // page stays with the words, and the check brings the step back with them, which the band says once it lands. A page
  // that holds no words goes to the Board with its step, and so does one deleted here, its words with it.
  @Test func wordsOfAStepDeletedElsewhereStayOnItsPageAndTheCheckBringsItBack() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let other = otherPhone(of: engine)
    let model = room(engine, runner, memory)
    model.roomOpened()
    model.faces = true
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)
    let tie = try row("Tie a bowline", in: model)
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    editor.description = "Tied with my eyes closed."

    let without = ["3 of 7", "upNext: Read the wind", "locked: Leave the dock, Sail a triangle, Sail solo",
                   "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    guard case .committed = try other.runner.runAct(DeleteStep(tree: sail.tree, step: ID(RecordID(tie.id)))) else {
      Issue.record("the other phone did not delete Tie a bowline")
      return
    }
    engine.sync()
    await shows(model, board: without, on: engine)
    #expect(model.path == [.step(tie.id, by: .card)] && model.editor(of: tie.id) === editor && editor.isGone)
    #expect(words(editor) == ["Tie a bowline", "Tied with my eyes closed.", "", ""] && model.landed.setAside.changes.isEmpty)
    #expect(model.said?.words == "The step was deleted elsewhere.")

    // Return on a new line writes nothing under a step that is gone, and the line stays for the check.
    editor.startLine(.subtask)
    editor.line = "Buy a short rope"
    editor.take(.line)
    #expect(words(editor) == ["Tie a bowline", "Tied with my eyes closed.", "", "Buy a short rope"])
    #expect(try runner.read(sail.tree.overlay) { try $0.repository(Subtask.self).all(in: .drawn) }.isEmpty)

    editor.confirm()
    #expect(!editor.draft.isChanged)
    engine.sync()
    for _ in 0..<100 where model.band == nil {
      await engine.settleViews()
      model.observe()
    }
    #expect(board(model) == atRest && !editor.isGone && model.shown?.tree.step(tie.id)?.description == "Tied with my eyes closed.")
    guard case .landed(let line)? = model.band else {
      Issue.record("the step's return was not told")
      return
    }
    #expect([line.heading, line.detail] == ["Tie a bowline is back", "You edited it while it was removed elsewhere"])
    #expect(try runner.read(sail.tree.overlay) { try $0.repository(Subtask.self).all(in: .drawn) }.map(\.label) == ["Buy a short rope"])

    guard case .committed = try other.runner.runAct(DeleteStep(tree: sail.tree, step: ID(RecordID(tie.id)))) else {
      Issue.record("the other phone did not delete Tie a bowline again")
      return
    }
    engine.sync()
    await shows(model, board: without, on: engine)
    #expect(model.path.isEmpty)

    let wind = try row("Read the wind", in: model)
    model.path = [.step(wind.id, by: .card)]
    try #require(model.editor(of: wind.id)).note = "Gusts show as dark patches."
    model.askDelete(wind, by: .page)
    model.answer(delete: true)
    #expect(model.path.isEmpty && model.editors.isEmpty && model.keptDrafts(of: sail.tree)?.drafts.isEmpty == true)
    await shows(model, board: ["3 of 6", "upNext: Leave the dock", "locked: Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(model.landed.setAside.changes.isEmpty)
  }

  // Words no page or sheet holds any more wait in Set Aside: those of a step deleted elsewhere while its page was closed, and
  // those of a new step whose roadmap was deleted elsewhere, which closes New Step. Discard lets them go from the phone.
  @Test func wordsWhoseStepOrRoadmapWentElsewhereWaitInSetAside() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    guard case .committed = try runner.runAct(CreateRoadmap(title: "Harbour days", steps: ImportedSteps(steps: [ImportedStep(key: "berth", RoadmapStep.Changes(label: "Find a berth"))]))) else {
      Issue.record("Harbour days was not planted")
      return
    }
    memory.set(sail.tree.description, forKey: RoadmapModel.lastOpen)
    let other = otherPhone(of: engine)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let listed = { () -> [String] in
      model.landed.setAside.groups.flatMap { (group: SetAside.Group) in
        group.changes.map { "\(group.name ?? "-") · \(group.reason.rawValue) · \($0.title) · \($0.line) · \($0.text)" }
      }
    }

    let tie = try row("Tie a bowline", in: model)
    model.path = [.step(tie.id, by: .card)]
    try #require(model.editor(of: tie.id)).description = "Tied with my eyes closed."
    model.path = []
    #expect(model.editors.isEmpty && listed().isEmpty)
    guard case .committed = try other.runner.runAct(DeleteStep(tree: sail.tree, step: ID(RecordID(tie.id)))) else {
      Issue.record("the other phone did not delete Tie a bowline")
      return
    }
    engine.sync()
    await shows(model, board: ["3 of 7", "upNext: Read the wind", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    #expect(listed() == ["Learn to sail · stepDeleted · Tie a bowline · Step edited · Tied with my eyes closed."])
    #expect(model.dismiss(model.landed.setAside.changes) == 1 && listed().isEmpty)

    model.newStep(from: .foot)
    let new = try #require(model.creating)
    new.name = "Reef the main"
    new.description = "Before the wind builds."
    guard case .committed = try other.runner.runAct(DeleteRoadmap(tree: sail.tree)) else {
      Issue.record("the other phone did not delete Learn to sail")
      return
    }
    engine.sync()
    await shows(model, board: ["0 of 1", "upNext: Find a berth"], on: engine)
    #expect(model.creating == nil)
    #expect(listed() == ["Learn to sail · roadmapDeleted · Reef the main · New step · Reef the main\n\nBefore the wind builds."])
    #expect(told(telemetry).filter { $0.hasPrefix("roadmap_write_cannot_land") }
            == ["roadmap_write_cannot_land reason=stepDeleted", "roadmap_write_cannot_land reason=roadmapDeleted"])
  }

  // Words being typed as the phone signs in to an account that takes its roadmaps along go with them: the step's page holds
  // them, and what is typed after is kept in the account's row.
  @Test func wordsBeingTypedGoAlongWithTheirRoadmapAtASignIn() async throws {
    let server = JournalModelTransport()
    let app = try LineageFlowTests().fixture(server)
    defer { app.gym.stop() }
    let model = try #require(app.roadmap)
    let sail = try RoadmapFixture.plantLearnToSail(try #require(app.runtime).roadmapRunner)
    await app.runtime?.roadmapEngine.start()
    model.roomOpened()
    try await settle(model) { $0.shown?.listed.counts?.done == 3 }

    let tie = try row("Tie a bowline", in: model)
    model.path = [.step(tie.id, by: .card)]
    try #require(model.editor(of: tie.id)).description = "Tied with my eyes"
    let signedOut = model.seat
    try await app.signIn(server.identity(email: "roadmap-words@example.com"))
    try await settle(model) { $0.seat != signedOut && $0.shown?.listed.counts?.done == 3 }
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    editor.description += " closed."
    model.flush()

    #expect(words(editor) == ["Tie a bowline", "Tied with my eyes closed.", "", ""])
    #expect(model.keptDrafts(of: sail.tree)?.drafts.map(\.held.fields.description) == ["Tied with my eyes closed."])
  }

  // Roadmap · iOS S.12: the links a step shares are listed with it, one added by its address at the list's end, one renamed in
  // its place, and one let go; and a list as long as the domain takes offers no place for another.
  @Test func theLinksAStepSharesAreWrittenOneByOne() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let links = { (editor: StepEditor) -> [String] in editor.fields.links.map { "\($0.label) | \($0.url)" } }

    model.newStep(from: .foot)
    let new = try #require(model.creating)
    new.name = "Reefing basics"
    new.startLine(.shared)
    new.line = "rya.org.uk/reefing"
    new.take(.line)
    #expect(links(new) == [" | https://rya.org.uk/reefing"] && !new.writesLine)
    new.rename("https://rya.org.uk/reefing", .shared, called: "")
    new.line = " Reefing guide "
    new.confirm()
    for _ in 0..<100 where (try? row("Reefing basics", in: model)) == nil {
      await engine.settleViews()
      model.observe()
    }
    #expect(try row("Reefing basics", in: model).step.links == [RoadmapDomain.Step.Link(url: "https://rya.org.uk/reefing", label: "Reefing guide")])

    let wind = try row("Read the wind", in: model)
    model.path = [.step(wind.id, by: .card)]
    let editor = try #require(model.editor(of: wind.id))
    #expect(links(editor) == ["Beaufort wind scale | https://metoffice.gov.uk/weather/guides/coast-and-sea/beaufort-scale"])
    editor.startLine(.shared)
    editor.line = "not an address"
    editor.take(.line)
    #expect(editor.writesLine && editor.draft.line?.isReady == false && editor.fields.links.count == 1)
    editor.line = "https://rya.org.uk/telltales"
    editor.take(.line)
    editor.take(.dropLink(editor.fields.links[0]))
    #expect(links(editor) == [" | https://rya.org.uk/telltales"] && editor.takesLink)
    for _ in 0..<100 where model.shown?.tree.step(wind.id)?.links.count != 1 || model.shown?.tree.step(wind.id)?.links.first?.label != "" {
      await engine.settleViews()
      model.observe()
    }
    #expect(model.shown?.tree.step(wind.id)?.links == [RoadmapDomain.Step.Link(url: "https://rya.org.uk/telltales", label: "")])

    for number in 1..<RoadmapSpecs.links.max {
      editor.startLine(.shared)
      editor.line = "https://rya.org.uk/\(number)"
      editor.take(.line)
      editor.dropLine()
    }
    #expect(editor.fields.links.count == RoadmapSpecs.links.max && !editor.takesLink)
  }

  // A link typed on a step that stands waits for its page's check once its list is left, whether it is an address yet or
  // not: leaving writes nothing, and brings back no step deleted elsewhere meanwhile.
  @Test func aLinkHalfTypedInDetailsWaitsForTheCheck() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let other = otherPhone(of: engine)
    let model = room(engine, runner, memory)
    model.roomOpened()
    let atRest = ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                  "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: atRest, on: engine)

    let tie = try row("Tie a bowline", in: model)
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    model.edit(try #require(model.shown?.page(of: tie.id)), from: .page)
    editor.startLine(.shared)
    editor.line = "rya.org.uk/kno"
    editor.leaveLine()
    model.closeStepDetails()
    #expect(editor.line == "rya.org.uk/kno" && editor.draft.isChanged && editor.fields.links.isEmpty)
    #expect(try runner.read(sail.tree.tree) { try $0.repository(RoadmapStep.self).find(ID(RecordID(tie.id)), in: .drawn) }?.links.isEmpty == true)
    editor.line = "rya org uk"
    editor.leaveLine()
    #expect(editor.line == "rya org uk" && !editor.draft.isReady)

    editor.line = "rya.org.uk/knots"
    guard case .committed = try other.runner.runAct(DeleteStep(tree: sail.tree, step: ID(RecordID(tie.id)))) else {
      Issue.record("the other phone did not delete Tie a bowline")
      return
    }
    engine.sync()
    let without = ["3 of 7", "upNext: Read the wind", "locked: Leave the dock, Sail a triangle, Sail solo",
                   "done: Rig the boat, Name the boat parts, Choose a sailing course"]
    await shows(model, board: without, on: engine)
    editor.leaveLine()
    await shows(model, board: without, on: engine)
    #expect(editor.isGone && editor.line == "rya.org.uk/knots")

    editor.confirm()
    await shows(model, board: atRest, on: engine)
    #expect(model.shown?.tree.step(tie.id)?.links == [RoadmapDomain.Step.Link(url: "https://rya.org.uk/knots", label: "")])
  }

  // The account's other phone takes the first link while the menu of the second stands open here: its Delete takes the
  // second alone, and once more, with the link gone, nothing.
  @Test func aLinkDeletedDuringASyncIsTheOneItsMenuStoodOver() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let other = otherPhone(of: engine)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let links = ["first", "second", "third"].map { RoadmapDomain.Step.Link(url: "https://rya.org.uk/\($0)", label: $0) }
    let tie = try row("Tie a bowline", in: model)
    let step = DomainKit.ID<RoadmapStep>(RecordID(tie.id))
    guard case .committed = try runner.runAct(ChangeStep(tree: sail.tree, step: step, changes: RoadmapStep.Changes(links: links))) else {
      Issue.record("the links were not written")
      return
    }
    model.path = [.step(tie.id, by: .card)]
    let editor = try #require(model.editor(of: tie.id))
    let holds = { (expected: [String]) async -> Void in
      for _ in 0..<100 where editor.fields.links.map(\.label) != expected {
        await engine.settleViews()
        model.observe()
      }
      #expect(editor.fields.links.map(\.label) == expected)
    }
    await holds(["first", "second", "third"])
    engine.sync()

    let menu = editor.fields.links[1]
    guard case .committed = try other.runner.runAct(ChangeStep(tree: sail.tree, step: step, changes: RoadmapStep.Changes(links: Array(links.dropFirst())))) else {
      Issue.record("the other phone did not take the first link")
      return
    }
    engine.sync()
    await holds(["second", "third"])
    editor.take(.dropLink(menu))
    await holds(["third"])
    editor.take(.dropLink(menu))
    await holds(["third"])
  }

  // Create ends a new step's draft. The field may give its last word corrected as New Step leaves the screen, which starts
  // no draft again: the next New Step opens with nothing in it.
  @Test func aWordCorrectedAsNewStepLeavesStartsNoDraftOfAStepAlreadyMade() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory, wait: { _ in })
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)

    model.newStep(from: .foot)
    let made = try #require(model.creating)
    made.name = "Reefing basisc"
    made.confirm()
    #expect(model.creating == nil)
    made.name = "Reefing basics"
    for _ in 0..<100 { await Task.yield() }

    #expect(model.keptDrafts(of: sail.tree)?.drafts.isEmpty == true)
    model.newStep(from: .foot)
    #expect(words(model.creating) == ["", "", "", ""])
  }

  // A choice in Details that could not be written is not made, says so there, and is forgotten with Details.
  @Test func aChoiceThatFailsSaysSoWhereItWasMade() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let tie = try row("Tie a bowline", in: model)
    model.edit(try #require(model.shown?.page(of: tie.id)), from: .menu)
    let editor = try #require(model.stepDetails)

    engine.failNextCommit()
    editor.take(.kind("plum"))
    #expect(editor.unsaved == .choice && editor.fields.color == tie.step.color && model.said?.words == "Your choice couldn’t be saved. Try again.")
    editor.take(.kind("plum"))
    #expect(editor.unsaved == nil && editor.fields.color == "plum")

    engine.failNextCommit()
    editor.take(.kind("sky"))
    model.closeStepDetails()
    #expect(editor.unsaved == nil)
  }

  // Delete Step takes what was typed of the step and not saved, so its question says so, whether the step was asked of on
  // its page or on the Board, where the words are the device's. So does Delete Roadmap's.
  @Test func aDeleteNamesTheWordsNotSaved() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let sail = try learnToSail(on: engine, runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, board: ["3 of 8", "upNext: Read the wind, Tie a bowline", "locked: Leave the dock, Sail a triangle, Sail solo",
                               "done: Rig the boat, Name the boat parts, Choose a sailing course"], on: engine)
    let tie = try row("Tie a bowline", in: model)
    let wind = try row("Read the wind", in: model)
    let asked = { DeleteQuestion.message(model.belongings(of: tie), openers: nil) }

    model.path = [.step(tie.id, by: .card)]
    #expect(asked() == "You can’t undo this.")
    try #require(model.editor(of: tie.id)).description = "Tied with my eyes closed."
    model.askDelete(tie, by: .page)
    #expect(asked() == "Your unsaved words go too. You can’t undo this.")
    model.answer(delete: false)

    model.path = []
    #expect(asked() == "Your unsaved words go too. You can’t undo this.")
    #expect(DeleteStepsQuestion.message([tie, wind], in: model) == "Your unsaved words go too. You can’t undo this.")
    #expect(DeleteStepsQuestion.message([wind], in: model) == "You can’t undo this.")
    model.askDelete(try #require(model.shown?.listed), from: .details)
    #expect(DeleteRoadmapQuestion(roadmap: model, row: nil).asked?.message == "Your unsaved words go too. You can’t undo this.")
    model.answer(delete: true)
    #expect(model.keptDrafts(of: sail.tree)?.drafts.isEmpty == true)
  }

  // Words typed before a sign-out are their account's: they count among the work it has not taken, another account that signs
  // in finds none of them, and once their own is back they stand on the step, never listed as lost while its roadmaps come.
  @Test func wordsKeptThroughASignOutComeBackWithTheirAccountAlone() async throws {
    let server = JournalModelTransport()
    let app = try LineageFlowTests().fixture(server)
    defer { app.gym.stop() }
    let model = try #require(app.roadmap)
    try await app.signIn(server.identity(email: "roadmap-first@example.com"))
    let sail = try RoadmapFixture.plantLearnToSail(try #require(app.runtime).roadmapRunner)
    await app.runtime?.roadmapEngine.start()
    model.roomOpened()
    try await settle(model) { $0.shown?.listed.counts?.done == 3 }
    let tie = try row("Tie a bowline", in: model)
    model.path = [.step(tie.id, by: .card)]
    try #require(model.editor(of: tie.id)).description = "Tied with my eyes closed."

    await app.beginSignOut()
    #expect((app.signOutSession?.pending ?? 0) > 0)
    await app.finishSignOut(.keep)
    #expect(app.account == nil)
    try await app.signIn(server.identity(email: "roadmap-second@example.com"))
    for _ in 0..<20 {
      try await Task.sleep(for: .milliseconds(10))
      model.observe()
    }
    #expect(model.editors.isEmpty && model.keptDrafts(of: sail.tree)?.drafts.isEmpty == true && model.landed.setAside.changes.isEmpty)

    await app.beginSignOut()
    if app.signOutSession != nil { await app.finishSignOut(.keep) }
    try await app.signIn(server.identity(email: "roadmap-first@example.com"))
    try await settle(model) {
      #expect($0.landed.setAside.changes.isEmpty)
      return $0.shown?.listed.counts?.done == 3
    }
    model.path = [.step(tie.id, by: .card)]
    #expect(words(model.editor(of: tie.id)) == ["Tie a bowline", "Tied with my eyes closed.", "", ""])
  }
}

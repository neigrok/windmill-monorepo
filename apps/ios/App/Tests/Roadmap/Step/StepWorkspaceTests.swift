import Foundation
import SwiftUI
import Testing
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
import UIKit
@testable import Windmill

// The owner of one line, which notes each change of it and after twenty takes no more: a field that changed it for ever
// would hold the test for ever.
@MainActor @Observable private final class LineOwner {
  private(set) var told: [String] = []
  private(set) var returns = 0
  private var held = ""

  var text: String {
    get { held }
    set {
      guard newValue != held, told.count < 20 else { return }
      told.append(newValue)
      held = newValue
    }
  }

  func goOn() {
    returns += 1
    text = ""
  }
}

@Suite(.serialized) @MainActor struct StepWorkspaceTests {
  // A phone's engine in step mode on the model server, the runner roadmap's actions take, and what the phone remembers.
  func phone(account: String? = "acct-1") -> (engine: SteppedEngine, runner: ActionRunner, memory: UserDefaults, suite: String) {
    let engine = SteppedEngine(registry: SyncSchema.registry, startMs: 1_790_424_000_000, account: account,
                               rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let suite = "step-workspace-\(UUID().uuidString)"
    return (engine, ActionRunner(replica: engine.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false),
            UserDefaults(suiteName: suite)!, suite)
  }

  // The room's model over the engine's views and its runner; a band's time never ends.
  func room(_ engine: SteppedEngine, _ runner: ActionRunner, _ memory: UserDefaults, telemetry: any Telemetry = NoopTelemetry()) -> RoadmapModel {
    RoadmapModel(records: { scope, type in try engine.records(scope, type, .drawn, visibleOnly: false) }, runner: runner, phone: memory,
                 telemetry: telemetry, wait: { _ in try await Task.sleep(for: .seconds(3_600)) })
  }

  func step(_ label: String, in model: RoadmapModel) throws -> String {
    guard case .open(let open) = model.phase else { throw AppFailure(message: "no roadmap is open") }
    return try #require(open.tree.nodes.first { $0.label == label }).id
  }

  func workspace(of label: String, in model: RoadmapModel) throws -> StepWorkspace {
    guard case .open(let open) = model.phase else { throw AppFailure(message: "no roadmap is open") }
    return try #require(open.page(of: try step(label, in: model))).workspace
  }

  // The editor of a step's page, which goes on the stack for it.
  func editor(of label: String, in model: RoadmapModel) throws -> StepEditor {
    let id = try step(label, in: model)
    if model.editor(of: id) == nil { model.path = [.step(id, by: .card)] }
    return try #require(model.editor(of: id))
  }

  // Lines written at the end of a step's list, one after another, as Return adds each.
  func write(_ lines: [String], of label: String, in model: RoadmapModel) throws {
    let editor = try editor(of: label, in: model)
    for line in lines {
      editor.startLine(.subtask)
      editor.line = line
      editor.take(.line)
    }
  }

  // A step's workspace as its page reads it: its subtasks in their order, each checked or not, its note's text, and
  // its links, each by the title its row says, its host and the address it opens.
  func read(_ label: String, in model: RoadmapModel) -> [String] {
    guard let workspace = try? workspace(of: label, in: model) else { return ["no page"] }
    let subtasks: [String] = workspace.subtasks.map { (subtask: Subtask) -> String in "\(subtask.done ? "[x]" : "[ ]") \(subtask.label)" }
    let links: [String] = workspace.links.map { (link: StepWorkspace.Link) -> String in
      "\(link.title) | \(link.address.host ?? "") | \(link.address.url.absoluteString)"
    }
    return ["subtasks: " + subtasks.joined(separator: ", "), "note: \(workspace.note?.text ?? "none")", "links: " + links.joined(separator: ", ")]
  }

  // The model reads again once the views hold every change committed so far, until the step's workspace is the one expected.
  func shows(_ model: RoadmapModel, _ label: String, _ expected: [String], on engine: SteppedEngine) async {
    for _ in 0..<100 {
      await engine.settleViews()
      model.observe()
      if read(label, in: model) == expected { break }
    }
    #expect(read(label, in: model) == expected)
  }

  func told(_ telemetry: TelemetryRecorder) -> [String] {
    telemetry.entries.withLock { $0.map { "\($0.name) \($0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))" } }
  }

  // Roadmap · iOS S.1 and S.9, on a phone never signed in: Return adds each subtask at the end of the list and starts the
  // next; one is checked and unchecked where it stands, and every one checked leaves the step where it stands; one is renamed
  // in its place, one goes at once. Every write is the overlay's: the roadmap's shared scope holds none of it, and no event
  // carries a word of it.
  @Test func subtasksAreAddedCheckedRenamedAndRemovedInThePersonsOverlay() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let planted = try RoadmapFixture.plantLearnToSail(runner)
    let shared = { () throws -> [String] in
      try runner.read(planted.tree.tree) { try $0.records(in: .drawn) }.map { "\($0.type) \($0.id) \($0.stamps.count)" }
    }
    let before = try shared()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "Read the wind", ["subtasks: ", "note: none", "links: "], on: engine)

    let editor = try editor(of: "Read the wind", in: model)
    editor.startLine(.subtask)
    editor.line = "   "
    editor.take(.line)
    #expect(!editor.writesLine)
    editor.line = "  Watch the telltales for ten minutes "
    editor.take(.line)
    #expect(editor.draft.line == StepDraft.Line(.subtask))
    editor.line = "Check the harbour flag"
    editor.take(.line)
    await shows(model, "Read the wind", ["subtasks: [ ] Watch the telltales for ten minutes, [ ] Check the harbour flag", "note: none", "links: "], on: engine)

    let telltales = try #require(try workspace(of: "Read the wind", in: model).subtasks.first)
    model.toggle(telltales)
    await shows(model, "Read the wind", ["subtasks: [x] Watch the telltales for ten minutes, [ ] Check the harbour flag", "note: none", "links: "], on: engine)
    model.toggle(try #require(try workspace(of: "Read the wind", in: model).subtasks.first))
    await shows(model, "Read the wind", ["subtasks: [ ] Watch the telltales for ten minutes, [ ] Check the harbour flag", "note: none", "links: "], on: engine)

    for subtask in try workspace(of: "Read the wind", in: model).subtasks { model.toggle(subtask) }
    await shows(model, "Read the wind", ["subtasks: [x] Watch the telltales for ten minutes, [x] Check the harbour flag", "note: none", "links: "], on: engine)
    #expect(model.shown?.step(editor.step.description)?.card.column == .upNext && model.shown?.board.overall.done == 3)

    editor.rename(telltales.id.description, .subtask, called: telltales.label)
    #expect(editor.line == "Watch the telltales for ten minutes" && !editor.draft.isChanged)
    editor.line = "Watch the telltales"
    editor.take(.line)
    #expect(editor.draft.line == nil)
    model.remove(try #require(try workspace(of: "Read the wind", in: model).subtasks.last))
    await shows(model, "Read the wind", ["subtasks: [x] Watch the telltales", "note: none", "links: "], on: engine)
    #expect(model.band == nil)

    #expect(try shared() == before)
    #expect(told(telemetry) == [
      "roadmap_room_opened ", "roadmap_board_step_open column=upNext door=card surface=document",
      "roadmap_board_workspace action=subtaskAdd", "roadmap_board_workspace action=subtaskAdd",
      "roadmap_board_workspace action=subtaskToggle", "roadmap_board_workspace action=subtaskToggle",
      "roadmap_board_workspace action=subtaskToggle", "roadmap_board_workspace action=subtaskToggle",
      "roadmap_board_workspace action=subtaskRename", "roadmap_board_workspace action=subtaskDelete",
    ])
  }

  // Roadmap · iOS S.9, as the field hands over what is typed: Return adds the line, though the keyboard corrected its last
  // word in the same stroke, and wherever the caret stood; a pasted address is a link; and a text pasted over several lines
  // is one line of words, which waits for its Return.
  @Test func returnAddsALineTheKeyboardCorrectedAndAPasteWaitsForItsReturn() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try RoadmapFixture.plantLearnToSail(runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "Read the wind", ["subtasks: ", "note: none", "links: "], on: engine)
    let editor = try editor(of: "Read the wind", in: model)
    editor.startLine(.subtask)
    let line = Bindable(editor).line
    let add: () -> Void = { editor.take(.line) }

    editor.line = "Buy onins"
    HeldField.takeLines("Buy onions\n", in: line, returned: add)
    editor.line = "Sharpen the knife"
    HeldField.takeLines("Sharpen \nthe knife", in: line, returned: add)
    #expect(!editor.writesLine)
    await shows(model, "Read the wind", ["subtasks: [ ] Buy onions, [ ] Sharpen the knife", "note: none", "links: "], on: engine)

    editor.line = "https://example.com/knives"
    HeldField.takeLines("https://example.com/knives\n", in: line, returned: add)
    #expect(!editor.writesLine)
    await shows(model, "Read the wind", ["subtasks: [ ] Buy onions, [ ] Sharpen the knife", "note: none",
                                         "links: example.com | example.com | https://example.com/knives"], on: engine)

    HeldField.takeLines("Dice them\n\nFry them\n", in: line, returned: add)
    #expect(editor.line == "Dice them Fry them")
    HeldField.takeLines("Dice them Fry them\n", in: line, returned: add)
    await shows(model, "Read the wind", ["subtasks: [ ] Buy onions, [ ] Sharpen the knife, [ ] Dice them Fry them", "note: none",
                                         "links: example.com | example.com | https://example.com/knives"], on: engine)
  }

  // Roadmap · iOS S.9: the last words and their Return may come in one frame, as they do when the keyboard corrects the word
  // that Return ends. The words come and go once, and the field is empty for the next line. A second Return in that frame
  // is not lost: it goes on once more, which on an empty line lowers the keyboard. Pasted lines are joined and go on not once.
  @Test func wordsAndTheirReturnInOneFrameAreOneLine() async throws {
    let owner = LineOwner()
    let window = try window(showing: HeldField(prompt: "New Subtask", text: Bindable(owner).text) { owner.goOn() })
    defer { window.isHidden = true; window.rootViewController = nil }

    let field = try await textView(in: window)
    field.insertText("Buy onions")
    field.insertText("\n")
    for _ in 0..<50 where owner.told.count < 2 || !field.text.isEmpty { try await Task.sleep(for: .milliseconds(100)) }

    #expect(owner.told == ["Buy onions", ""] && owner.returns == 1)
    #expect(field.text == "")

    field.insertText("Sharpen the knife")
    field.insertText("\n")
    field.insertText("\n")
    for _ in 0..<50 where owner.told.count < 4 || !field.text.isEmpty { try await Task.sleep(for: .milliseconds(100)) }
    #expect(owner.told == ["Buy onions", "", "Sharpen the knife", ""] && owner.returns == 3)
    #expect(field.text == "")

    field.insertText("Dice them\nFry them")
    for _ in 0..<50 where field.text != "Dice them Fry them" { try await Task.sleep(for: .milliseconds(100)) }
    #expect(field.text == "Dice them Fry them" && owner.text == field.text && owner.returns == 3)
  }

  // Roadmap · iOS S.12: New Link keeps the keyboard from the first tap, and its first key begins a link's line, though the
  // keys may come before the field's focus is told.
  @Test func newLinkKeepsTheKeyboardAndBeginsALinksLine() async throws {
    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    _ = try RoadmapFixture.plantLearnToSail(runner)
    let model = room(engine, runner, memory)
    model.roomOpened()
    await shows(model, "Read the wind", ["subtasks: ", "note: none", "links: "], on: engine)
    let editor = try editor(of: "Read the wind", in: model)
    let window = try window(showing: NavigationStack { StepLinks(roadmap: model, editor: editor) })
    defer { window.isHidden = true; window.rootViewController = nil }

    let field = try await textView(in: window)
    field.becomeFirstResponder()
    for _ in 0..<10 { try await Task.sleep(for: .milliseconds(100)) }
    #expect(field.isFirstResponder)
    #expect(editor.draft.line?.kind.rawValue == "shared")

    editor.dropLine()
    field.insertText("rya.org.uk/telltales")
    #expect(editor.draft.line?.kind.rawValue == "shared" && editor.line == "rya.org.uk/telltales")

    // The bar's Cancel, with a word the keyboard still holds: it comes as the keyboard goes, and the line stays dropped.
    field.becomeFirstResponder()
    field.setMarkedText("/flags", selectedRange: NSRange(location: 6, length: 0))
    StepField.resign()
    #expect(editor.line == "rya.org.uk/telltales/flags")
    editor.dropLine()
    for _ in 0..<10 { try await Task.sleep(for: .milliseconds(100)) }
    #expect(editor.draft.line?.text == nil && field.text == "" && !field.isFirstResponder)
  }

  // A window of the phone's own size over the app, showing the view.
  func window(showing view: some View) throws -> UIWindow {
    let window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first))
    window.rootViewController = UIHostingController(rootView: view)
    window.makeKeyAndVisible()
    return window
  }

  // The system's view the shown field types into, once it is drawn.
  func textView(in window: UIWindow) async throws -> UITextView {
    func find(_ view: UIView) -> UITextView? { (view as? UITextView) ?? view.subviews.lazy.compactMap(find).first }
    for _ in 0..<50 where find(window) == nil { try await Task.sleep(for: .milliseconds(100)) }
    return try #require(find(window))
  }

  // Roadmap · iOS S.9: an address pasted whole on a new line makes it a link, and so does the symbol over the keyboard, with
  // https where the address names no scheme; words that are no address are added nowhere. A link goes by its host until it is
  // renamed, a link the page cannot open is not listed, and a link removed is gone. The other symbol makes a line's words the
  // step's note, where it has none.
  @Test func anAddressOnANewLineIsALinkAndItsWordsMayBeTheNote() async throws {
    let held = ["https://www.rya.org.uk", "mailto:crew@example.com", "MAILTO:crew@example.com", "javascript:alert(1)", "rya.org.uk", ""].map {
      LinkAddress($0).map { "\($0.url.absoluteString) | \($0.host ?? "")" } ?? "nil"
    }
    #expect(held == ["https://www.rya.org.uk | rya.org.uk", "mailto:crew@example.com | ", "MAILTO:crew@example.com | ", "nil", "nil", "nil"])

    let (engine, runner, memory, suite) = phone(account: nil)
    defer { memory.removePersistentDomain(forName: suite) }
    let planted = try RoadmapFixture.plantLearnToSail(runner)
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "Read the wind", ["subtasks: ", "note: none", "links: "], on: engine)
    let editor = try editor(of: "Read the wind", in: model)

    editor.startLine(.subtask)
    editor.line = "https://www.metoffice.gov.uk/weather"
    #expect(editor.draft.line?.kind == .link)
    editor.take(.line)
    editor.line = "Telltale guide"
    editor.turnLine()
    editor.take(.line)
    #expect(editor.writesLine && editor.draft.line?.isReady == false)
    editor.line = "rya.org.uk/telltales"
    editor.take(.line)
    // A link another surface wrote with an address no page opens stays in the overlay and off the page.
    guard case .committed = try runner.runAct(AddStepLink(tree: planted.tree, step: editor.step, item: WorkspaceLink.Changes(url: "javascript:alert(1)", title: "Run"))) else {
      Issue.record("the unopenable link was not written")
      return
    }
    await shows(model, "Read the wind", [
      "subtasks: ", "note: none",
      "links: metoffice.gov.uk | metoffice.gov.uk | https://www.metoffice.gov.uk/weather, rya.org.uk | rya.org.uk | https://rya.org.uk/telltales",
    ], on: engine)

    let guide = try #require(try workspace(of: "Read the wind", in: model).links.last)
    editor.rename(guide.id.description, .link, called: guide.link.title)
    editor.line = "Telltale guide"
    editor.take(.line)
    model.remove(try #require(try workspace(of: "Read the wind", in: model).links.first))
    editor.startLine(.subtask)
    editor.line = "Gusts show as dark patches."
    #expect(editor.takesNote)
    editor.makeNote()
    #expect(!editor.takesNote && editor.draft.line == nil && editor.note == "Gusts show as dark patches.")
    editor.confirm()
    await shows(model, "Read the wind", ["subtasks: ", "note: Gusts show as dark patches.", "links: Telltale guide | rya.org.uk | https://rya.org.uk/telltales"],
                on: engine)
    #expect(told(telemetry).suffix(5) == [
      "roadmap_board_workspace action=linkAdd", "roadmap_board_workspace action=linkAdd", "roadmap_board_workspace action=linkRename",
      "roadmap_board_workspace action=linkDelete", "roadmap_board_workspace action=noteSave",
    ])
  }

  // Contract: a second phone's change to the same step's workspace arrives on an open page, a note left alone shows what the
  // other phone wrote, one being written keeps the person's words and is merged with theirs at its save, and a write to a
  // subtask that is gone is refused and told by its kind.
  @Test func aSecondPhonesChangesArriveOnAnOpenPageAndUnderANoteBeingWritten() async throws {
    let (engine, runner, memory, suite) = phone()
    defer { memory.removePersistentDomain(forName: suite) }
    let planted = try RoadmapFixture.plantLearnToSail(runner)
    engine.sync()
    let telemetry = TelemetryRecorder()
    let model = room(engine, runner, memory, telemetry: telemetry)
    model.roomOpened()
    await shows(model, "Read the wind", ["subtasks: ", "note: none", "links: "], on: engine)
    let editor = try editor(of: "Read the wind", in: model)

    let other = engine.device()
    engine.sync()
    let elsewhere = room(other, ActionRunner(replica: other.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0), holdRemovals: false), memory)
    elsewhere.roomOpened()
    await shows(elsewhere, "Read the wind", ["subtasks: ", "note: none", "links: "], on: other)
    try write(["Ask about the tide table", "https://rya.org.uk/telltales"], of: "Read the wind", in: elsewhere)
    let theirs = try self.editor(of: "Read the wind", in: elsewhere)
    theirs.note = "Gusts show as dark patches."
    theirs.confirm()
    engine.sync()
    let arrived = ["subtasks: [ ] Ask about the tide table", "note: Gusts show as dark patches.", "links: rya.org.uk | rya.org.uk | https://rya.org.uk/telltales"]
    await shows(model, "Read the wind", arrived, on: engine)
    #expect(model.path == [.step(editor.step.description, by: .card)] && editor.note == "Gusts show as dark patches.")

    // The note left alone follows the other phone; once written in, it keeps the person's words.
    await shows(elsewhere, "Read the wind", arrived, on: other)
    editor.note = "Reef early. Gusts show as dark patches."
    theirs.note = "Gusts show as dark patches. Then go."
    theirs.confirm()
    engine.sync()
    await shows(model, "Read the wind", [arrived[0], "note: Gusts show as dark patches. Then go.", arrived[2]], on: engine)
    #expect(editor.note == "Reef early. Gusts show as dark patches.")
    editor.confirm()
    engine.sync()
    let merged = [arrived[0], "note: Reef early. Gusts show as dark patches. Then go.", arrived[2]]
    await shows(model, "Read the wind", merged, on: engine)
    await shows(elsewhere, "Read the wind", merged, on: other)

    // The other phone removes the subtask; a tap this phone made on what it still showed is refused, and told.
    let tide = try #require(try workspace(of: "Read the wind", in: model).subtasks.first)
    elsewhere.remove(try #require(try workspace(of: "Read the wind", in: elsewhere).subtasks.first))
    engine.sync()
    await engine.settleViews()
    model.toggle(tide)
    #expect(model.band == nil)
    await shows(model, "Read the wind", ["subtasks: ", merged[1], merged[2]], on: engine)
    #expect(Array(told(telemetry).suffix(2)) == ["roadmap_board_workspace action=noteSave", "roadmap_write_refused refusal=gone write=workspace"])

    // Nothing of the workspace is in the roadmap's shared scope: every record of it is the overlay's.
    let types = Set(try runner.read(planted.tree.tree) { try $0.records(in: .drawn) }.map(\.type))
    #expect(types.isDisjoint(with: [Subtask.type, WorkspaceLink.type, StepNote.type]))
    let owned = Set(try runner.read(planted.tree.overlay) { try $0.records(in: .drawn) }.map(\.type))
    #expect(owned.isSuperset(of: [WorkspaceLink.type, StepNote.type]))
  }
}

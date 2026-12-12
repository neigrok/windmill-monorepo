import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore

// Each act of roadmap's corpus as a case names it (the corpus README's Actions table), built from its `action` and `input`:
// decided over a case's records, or run on a phone of the harness, its result in the form the corpus states it.
struct RoadmapAct {
  let decide: (Vector) throws -> JSON
  let run: (ActionRunner) throws -> ActOutcome<JSON, RoadmapRefusal>

  init<A: ActAction>(_ act: A, result: @escaping (A.Result) -> JSON) where A.Refusal == RoadmapRefusal {
    decide = { vector in try ProductCorpus(RoadmapRules.book).act(Scened(act: act, input: vector.input), vector, result: result, refusal: \.form) }
    run = { runner in
      switch try runner.runAct(act) {
      case .committed(let value, let receipt): .committed(result(value), receipt)
      case .unchanged(let value): .unchanged(result(value))
      case .refused(let refusal): .refused(refusal)
      }
    }
  }

  // A case's complete decision over its records.
  static func decision(_ vector: Vector) throws -> JSON {
    try RoadmapAct(try vector.input.member("action").asString(), try vector.input.member("input")).decide(vector)
  }

  // Every act but a roadmap's creation and a turn's names its roadmap.
  init(_ action: String, _ input: JSON) throws {
    switch action {
    case "CreateRoadmap":
      let steps = try input["steps"].map(ImportedSteps.init(form:)) ?? ImportedSteps()
      let kinds = try input.optional("kinds") { try $0.asArray().map(NewKind.init(form:)) }
      self.init(CreateRoadmap(title: try input.member("title").asString(), steps: steps, kinds: kinds), result: \.form)
      return
    case "OpenTurn":
      let pictures = try (input["pictures"]?.asArray() ?? []).map(CoachPicture.init(form:))
      let question = try input.member("question").asString()
      let kept = try Dictionary(uniqueKeysWithValues: (input["kept"]?.asObject().members ?? []).map { ($0.key, $0.value) })
      let act = try input.optionalID("thread").map { (thread: ID<CoachThread>) in OpenTurn(thread: thread, question: question, pictures: pictures, kept: kept) }
        ?? OpenTurn(about: try OpenTurn.About(form: input.member("about")), question: question, pictures: pictures, kept: kept)
      self.init(act, result: { ["thread": $0.thread.json, "person": $0.person.json, "coach": $0.coach.json] })
      return
    case "EndTurn":
      guard let state = CoachMessageState(rawValue: try input.member("state").asString()) else { throw ContractError("no message state in \(input)") }
      self.init(EndTurn(try input.id("message"), state: state, text: try input.optionalString("text"), truncated: try input.optionalBool("truncated") ?? false,
                        refusal: try input.optionalString("refusal")), result: { .null })
      return
    case "FailTurn":
      self.init(FailTurn(try input.id("message")), result: { .null })
      return
    case "WithdrawTurn":
      let turn = OpenTurn.Turn(thread: try input.id("thread"), person: try input.id("person"), coach: try input.id("coach"))
      self.init(WithdrawTurn(turn: turn), result: { .strings($0) })
      return
    case "MintProposal":
      let act = MintProposal(proposal: try input.id("proposal"), treeId: try input.member("treeId").asString(), thread: try input.id("thread"),
                             message: try input.id("message"), changes: try input.member("changes").asArray(), base: try input.member("base").asArray())
      self.init(act, result: { $0.json })
      return
    case "ApplyProposal":
      self.init(ApplyProposal(try input.id("proposal")), result: { .string($0.rawValue) })
      return
    case "ReviewProposal":
      self.init(ReviewProposal(try input.id("proposal")), result: { .string($0.rawValue) })
      return
    case "SweepPictures":
      self.init(SweepPictures(), result: { .strings($0) })
      return
    case "SettleApplying":
      self.init(SettleApplying(), result: { .array($0.map(\.json)) })
      return
    case "RejectProposal":
      self.init(RejectProposal(try input.id("proposal")), result: { .string($0.rawValue) })
      return
    case "ProposalUndone":
      // The Undo's result as a case states it, without the ids of its request and its act.
      var undo = try input.member("undo").asObject()
      undo["requestId"] = undo["kind"] == "unavailable" ? .null : "request"
      undo["inverseActId"] = "inverse"
      self.init(ProposalUndone(try input.id("proposal"), undo: try InverseResult(json: .object(undo))), result: { .string($0.rawValue) })
      return
    default: break
    }
    let tree: ID<RoadmapEntry> = try input.id("tree")
    switch action {
    case "DeleteRoadmap": self.init(DeleteRoadmap(tree: tree), result: { .null })
    case "SetVisibility": self.init(SetVisibility(tree: tree, visibility: try input.member("visibility").asString()), result: { .null })
    case "CreateSubtree": self.init(CreateSubtree(tree: tree, step: try input.id("step")), result: \.form)
    case "WriteRoadmap":
      self.init(WriteRoadmap(tree: tree, title: try input.optionalString("title"), guide: try input.optionalString("guide")), result: { .null })
    case "CreateStep":
      let act = CreateStep(tree: tree, step: try RoadmapStep.Changes(form: input.member("step")), prerequisites: try input.ids("prerequisites"),
                           id: try input.optionalID("id"))
      self.init(act, result: \.json)
    case "ChangeStep":
      self.init(ChangeStep(tree: tree, step: try input.id("step"), changes: try RoadmapStep.Changes(form: input.member("changes"))), result: { .null })
    case "MoveStep":
      self.init(MoveStep(tree: tree, step: try input.id("step"), below: try input.optionalID("below"), siblings: try input.ids("siblings")),
                result: { .null })
    case "DeleteStep": self.init(DeleteStep(tree: tree, step: try input.id("step")), result: { .null })
    case "ChangePrerequisites":
      self.init(ChangePrerequisites(tree: tree, step: try input.id("step"), add: try input.ids("add"), remove: try input.ids("remove")), result: { .null })
    case "ImportSteps":
      let act = ImportSteps(tree: tree, imported: try ImportedSteps(form: input.member("imported")), under: try input.optionalID("under"),
                            done: try input.optional("done") { try $0.asArray().map { try $0.asString() } } ?? [])
      self.init(act) { (planted: [(key: String, id: ID<RoadmapStep>)]) -> JSON in
        .object(JSON.Object(uniqueKeysWithValues: planted.map { ($0.key, $0.id.json) }))
      }
    case "CreateKind": self.init(CreateKind(tree: tree, kind: try NewKind(form: input.member("kind"))), result: \.json)
    case "ChangeKind":
      let changes = try input.member("changes")
      let act = ChangeKind(tree: tree, kind: try input.id("kind"), label: try changes.optionalString("label"),
                           description: try changes.optionalString("description"))
      self.init(act, result: { .null })
    case "MoveKind": self.init(MoveKind(tree: tree, kind: try input.id("kind"), below: try input.optionalID("below")), result: { .null })
    case "RecolourKind": self.init(RecolourKind(tree: tree, kind: try input.id("kind"), hue: try input.member("hue").asString()), result: { .null })
    case "DeleteKind": self.init(DeleteKind(tree: tree, kind: try input.id("kind")), result: { .null })
    case "Complete":
      let act = MarkStep.complete(tree: tree, step: try input.id("step"), outOfOrder: try input.optionalBool("outOfOrder") ?? false)
      self.init(act, result: { .null })
    case "Reset": self.init(MarkStep.reset(tree: tree, step: try input.id("step")), result: { .null })
    case "SetPointer": self.init(PointStep.set(tree: tree, step: try input.id("step"), opens: try input.id("opens")), result: { .null })
    case "ClearPointer": self.init(PointStep.clear(tree: tree, step: try input.id("step")), result: { .null })
    case "AddSubtask":
      self.init(AddSubtask(tree: tree, step: try input.id("step"), item: try Subtask.Changes(form: input), id: try input.optionalID("id")),
                result: \.json)
    case "ChangeSubtask":
      self.init(ChangeSubtask(tree: tree, id: try input.id("subtask"), changes: try Subtask.Changes(form: input.member("changes"))), result: { .null })
    case "MoveSubtask": self.init(MoveSubtask(tree: tree, id: try input.id("subtask"), below: try input.optionalID("below")), result: { .null })
    case "DeleteSubtask": self.init(DeleteSubtask(tree: tree, id: try input.id("subtask")), result: { .null })
    case "AddStepLink":
      let act = AddStepLink(tree: tree, step: try input.id("step"), item: try WorkspaceLink.Changes(form: input.member("link")),
                            id: try input.optionalID("id"))
      self.init(act, result: \.json)
    case "ChangeStepLink":
      self.init(ChangeStepLink(tree: tree, id: try input.id("link"), changes: try WorkspaceLink.Changes(form: input.member("changes"))), result: { .null })
    case "MoveStepLink": self.init(MoveStepLink(tree: tree, id: try input.id("link"), below: try input.optionalID("below")), result: { .null })
    case "DeleteStepLink": self.init(DeleteStepLink(tree: tree, id: try input.id("link")), result: { .null })
    case "ClearLanding":
      let told = try input.member("told")
      let act = ClearLanding(tree: tree, nodes: try told.ids("nodes"), edges: try (told["edges"]?.asArray() ?? []).map(RoadmapLink.init(ends:)),
                             revived: try told.ids("revived"))
      self.init(act, result: { .null })
    case let name: throw ContractError("no roadmap act \(name)")
    }
  }
}

// An act read through a roadmap scene: the kit's, each scope's reader also answering whether the copy is the phone's own
// signed out (`anonymous`) and how far its log stands clean (`checkpoint`, `{epoch, cleanSeq}`), which the kit's act scene
// does not state; absent, a bound copy with no clean checkpoint, as the kit's reads.
struct Scened<A: ActAction>: ActAction {
  let act: A
  let input: JSON

  func load(_ read: ActReader) throws -> A.Loaded {
    let scened = ActReader(try RoadmapScene(input, now: read.moment.now.ms), registry: RoadmapRules.book.registry, moment: read.moment)
    defer { scened.end() }
    return try act.load(scened)
  }

  func decide(_ loaded: A.Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<A.Result, A.Refusal> {
    try act.decide(loaded, ids: ids)
  }
}

final class RoadmapScene: ActContext {
  let kit: VectorScene
  let isAnonymous: Bool
  let proof: ScopeCheckpoint
  var now: Int64 { kit.now }
  var replica: String { kit.replica }
  var actor: String { kit.actor }

  init(_ input: JSON, now: Int64) throws {
    kit = try VectorScene(input, now: now, registry: RoadmapRules.book.registry)
    isAnonymous = try input["anonymous"]?.asBool() ?? false
    let checkpoint = input["checkpoint"]
    proof = ScopeCheckpoint(epoch: try checkpoint?["epoch"].flatMap { $0.isNull ? nil : try $0.asString() },
                            cleanSeq: try checkpoint?["cleanSeq"].flatMap { $0.isNull ? nil : try $0.asInteger() })
  }

  func inScope<T>(_ scope: ScopeRef, _ body: (any ScopeReader) throws -> T) throws -> T {
    try kit.inScope(scope) { try body(StatedReader(rows: $0, isAnonymous: isAnonymous, proof: proof)) }
  }

  func finishLoad() throws { try kit.finishLoad() }
  func mintID(_ type: String, in scope: ScopeRef) throws -> RecordID { try kit.mintID(type, in: scope) }
  func opaqueID() throws -> String { try kit.opaqueID() }
  func stage(_ scope: ScopeRef, _ segment: (any CommitContext) throws -> Gesture) throws -> StagedRefusal? { try kit.stage(scope, segment) }
  func beginPart() throws { try kit.beginPart() }
}

struct StatedReader: ScopeReader {
  let rows: any ScopeReader
  let isAnonymous: Bool
  let proof: ScopeCheckpoint

  func checkpoint() throws -> ScopeCheckpoint { proof }
  func drawn(_ type: String, _ id: RecordID) throws -> Record? { try rows.drawn(type, id) }
  func stored(_ type: String, _ id: RecordID) throws -> Record? { try rows.stored(type, id) }
  func drawn(_ type: String) throws -> [Record] { try rows.drawn(type) }
  func stored(_ type: String) throws -> [Record] { try rows.stored(type) }
  func records(_ type: String, in view: ViewMode) throws -> [Record] { try rows.records(type, in: view) }
  func drawn(_ type: String, where field: String, is id: RecordID) throws -> [Record] { try rows.drawn(type, where: field, is: id) }
  func stored(_ type: String, where field: String, is id: RecordID) throws -> [Record] { try rows.stored(type, where: field, is: id) }
  func spentBorn(_ type: String, _ id: RecordID) throws -> Stamp? { try rows.spentBorn(type, id) }
  func spentSeq(_ type: String, _ id: RecordID) throws -> Int64? { try rows.spentSeq(type, id) }
  func device(_ key: String) throws -> JSON? { try rows.device(key) }
  func devices(prefix: String) throws -> JSON.Object { try rows.devices(prefix: prefix) }
  func firstPullComplete() throws -> Bool { try rows.firstPullComplete() }
  func freshness() throws -> SyncFreshness { try rows.freshness() }
  func confirmed(_ type: String, _ id: RecordID) throws -> Record? { try rows.confirmed(type, id) }
}

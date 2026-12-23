import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// The person's own words a proposal's Apply replaces or removes (Roadmap · iOS F.34): each step it renames, rewrites or
// removes as it stood before, with the links it changes, with the note, the subtasks and every link of one that goes, and
// each kind's name before it is renamed. Apply cannot be taken back on the phone, so its record is where these words are read
// and copied. The device that applied keeps them in one row of the proposal's, written in the act itself (`ApplyKeepingWords`),
// and no other device has them. The row goes with the conversation and with the roadmap, whichever device deleted them
// (`ForgetReplacedWords`), and with the seat.
public struct ReplacedWords: Equatable, Sendable {
  // A step or a kind by its id and the name it had. A step that stays keeps its note, its subtasks and the person's own links,
  // so none of them is told of it, and the links it shares are where the change replaced them.
  public struct Held: Equatable, Sendable {
    public let id: String
    public let label: String
    public var description = ""
    public var note = ""
    public var subtasks: [String] = []
    // The links the step shared, and the person's own.
    public var shared: [Step.Link] = []
    public var links: [Step.Link] = []
  }

  static let keyPrefix = "replaced:"
  static func key(of proposal: ID<CoachProposal>) -> String { "\(keyPrefix)\(proposal)" }

  public let steps: [Held]
  public let kinds: [Held]

  init(steps: [Held], kinds: [Held]) {
    self.steps = steps
    self.kinds = kinds
  }

  // What the changes a review's `rows` tell replace in the roadmap `treeId` as the copy holds it now.
  public init(by rows: [ProposalReview.Row], of treeId: String, over standing: StandingRoadmaps, reading read: some CopyReading) throws {
    let kinds = rows.filter { $0.subject == .kind }.compactMap { row in row.renamed.map { Held(id: row.id, label: $0) } }
    let gone = rows.filter { $0.subject == .step && $0.removed }.map(\.id) + rows.flatMap(\.merged).map(\.id)
    let rewritten = rows.filter { $0.subject == .step && !$0.removed && ($0.renamed != nil || $0.described != nil || $0.linksChanged) }
    guard let tree = standing.account.byId[treeId], !gone.isEmpty || !rewritten.isEmpty else {
      self.init(steps: [], kinds: kinds)
      return
    }

    let workspace = try read.reading(ID<RoadmapEntry>(RecordID(treeId)).overlay) { (overlay: Reader) in
      (notes: try overlay.repository(StepNote.self).all(in: .drawn), subtasks: try overlay.repository(Subtask.self).all(in: .drawn),
       links: try overlay.repository(WorkspaceLink.self).all(in: .drawn))
    }
    let kept = rewritten.compactMap { row in
      tree.step(row.id).map { Held(id: $0.id, label: $0.label, description: $0.description, shared: row.linksChanged ? $0.links : []) }
    }
    let lost = gone.compactMap { tree.step($0) }.map { step in
      let id = ID<RoadmapStep>(RecordID(step.id))
      return Held(id: step.id, label: step.label, description: step.description,
                  note: workspace.notes.first { $0.id.record == id.record }?.text ?? "",
                  subtasks: workspace.subtasks.filter { $0.step == id }.map(\.label),
                  shared: step.links, links: workspace.links.filter { $0.step == id }.map { Step.Link(url: $0.url, label: $0.title) })
    }
    self.init(steps: kept + lost, kinds: kinds)
  }

  // The words the device kept as it applied `proposal`; none on another device.
  public init?(of proposal: ID<CoachProposal>, in account: Reader) throws {
    guard let row = try account.device(Self.key(of: proposal)) else { return nil }
    try self.init(json: row)
  }

  public var isEmpty: Bool { steps.isEmpty && kinds.isEmpty }

  public func step(_ id: String) -> Held? { steps.first { $0.id.utf8.elementsEqual(id.utf8) } }

  public func kind(_ id: String) -> Held? { kinds.first { $0.id.utf8.elementsEqual(id.utf8) } }
}

extension ReplacedWords {
  var json: JSON { ["steps": .array(steps.map(\.json)), "kinds": .array(kinds.map(\.json))] }

  init(json: JSON) throws {
    self.init(steps: try json.member("steps").asArray().map(Held.init(json:)), kinds: try json.member("kinds").asArray().map(Held.init(json:)))
  }
}

extension ReplacedWords.Held {
  var json: JSON {
    ["id": .string(id), "label": .string(label), "description": .string(description), "note": .string(note),
     "subtasks": .array(subtasks.map(JSON.string)), "shared": .array(shared.map(\.json)), "links": .array(links.map(\.json))]
  }

  init(json: JSON) throws {
    self.init(id: try json.member("id").asString(), label: try json.member("label").asString(), description: try json.member("description").asString(),
              note: try json.member("note").asString(), subtasks: try json.member("subtasks").asArray().map { try $0.asString() },
              shared: try json.member("shared").asArray().map(Step.Link.init(json:)), links: try json.member("links").asArray().map(Step.Link.init(json:)))
  }
}

private extension Step.Link {
  init(json: JSON) throws {
    self.init(url: try json.text("url"), label: try json.text("label"))
  }
}

// Apply as this phone presses it: the proposal's act (`ApplyProposal`), and in its one transaction the words it replaces.
public struct ApplyKeepingWords: ActAction {
  public let apply: ApplyProposal

  public init(_ proposal: ID<CoachProposal>) {
    apply = ApplyProposal(proposal)
  }

  public func load(_ read: ActReader) throws -> (apply: ApplyProposal.Loaded, words: ReplacedWords?) {
    let loaded = try apply.load(read)
    guard let pending = loaded.found.proposal, let treeId = pending.treeId, let standing = loaded.standing,
          case .success(let review) = ProposalReview.over(standing, treeId: treeId, changes: pending.changes) else { return (loaded, nil) }
    return (loaded, try ReplacedWords(by: review.rows, of: treeId, over: standing, reading: read))
  }

  public func decide(_ loaded: (apply: ApplyProposal.Loaded, words: ReplacedWords?), ids: ActIDSource) throws(Violation)
    -> ActDecision<CoachProposalState, RoadmapRefusal> {
    let decision = try apply.decide(loaded.apply, ids: ids)
    guard case .write(let act, .applied) = decision, let words = loaded.words, !words.isEmpty else { return decision }
    var kept = Plan()
    kept.device(ReplacedWords.key(of: apply.proposal), words.json)
    return .write(ActPlan(act.segments + [ScopedPlan(Roadmap.scope, kept)]), .applied)
  }
}

// The words the device kept go with what they belong to: those of a proposal the copy no longer draws, its conversation or
// its roadmap deleted on another device, once the device has read the person's list whole; and all of them as the account that
// applied signs out. Only the ids of the proposals are read, so a record this build cannot read in full stands in no other's
// way.
public struct ForgetReplacedWords: ActAction {
  public enum Reach: Sendable {
    case orphaned, all
  }

  public let reach: Reach

  public init(_ reach: Reach) {
    self.reach = reach
  }

  public func load(_ read: ActReader) throws -> [String] {
    try read.inScope(Roadmap.scope) { (account: Reader) throws -> [String] in
      let kept = try account.devices(prefix: ReplacedWords.keyPrefix).members.map(\.key)
      switch reach {
      case .all: return kept
      case .orphaned:
        guard !kept.isEmpty, try account.caughtUpWithItsLog() else { return [] }
        let standing = Set(try account.repository(CoachProposal.self).records(in: .drawn).filter(\.isVisible).map { ReplacedWords.key(of: ID($0.id)) })
        return kept.filter { !standing.contains($0) }
      }
    }
  }

  public func decide(_ rows: [String], ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    guard !rows.isEmpty else { return .unchanged(()) }
    var plan = Plan()
    for row in rows { plan.device(row, nil) }
    return .write(plan, in: Roadmap.scope, ())
  }
}

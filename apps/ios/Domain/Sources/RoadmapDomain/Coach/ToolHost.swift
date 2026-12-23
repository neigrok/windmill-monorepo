import DomainKit
import SyncAPI
import SyncCore

// Roadmap Coach §6, INV-2: the tool host over the phone's copy. A call runs in one task with no suspension in it: it reads
// the standing roadmap as the room shows it now (D-2), decides through the ability, and hands the write at once to the
// room's act runner, the door every gesture of the room goes through, which decides each act again over the copy as it
// commits. So no change the room shows comes between the check and the write, and the write is saved, sent, merged and
// refused as the person's own. The door then says what it wrote: an act it refused is `roadmap-not-ready`, one that
// changed nothing `no-change`, never a success, and such a write leaves no receipt. A write that landed answers with
// its receipt (D-4), and the engine holds its act until the receipt is forgotten or the turn's host closes. The iPhone takes
// none of Coach's writes back.
//
// A call tells no product event and reports nothing: the turn's engine tells each call it runs and reports, once, anything
// that throws out of one, the standing roadmap's read, the ability or the door, a write the phone could not store among
// them (§13).

// D-4: one direct write, for the conversation's receipt: the ability, the roadmap and the step it wrote, and its act, which
// the engine holds.
public struct WriteReceipt: Equatable, Sendable {
  public let ability: String
  public let treeId: String
  public let nodeId: String
  let act: String
}

public final class RoadmapToolHost {
  let runner: ActionRunner
  let about: String?
  let standing: () throws -> StandingRoadmaps
  // Each act the engine still holds of the turn's landed writes, until its receipt is forgotten.
  var held: [String] = []
  // §5 The stamps of the registers the turn's context and reads returned, a later read's after an earlier one's, which a
  // proposal's base is checked against; and §8 the roadmaps the turn has proposed about. A host serves one turn.
  public private(set) var seen: [RecordStamps] = []
  var proposed: [String] = []

  // `runner` is the room's act runner over the phone's copy; `about` the roadmap the conversation is about, none for all of
  // the person's; and `standing` reads the standing roadmap, by default the copy's through the runner.
  public init(runner: ActionRunner, about: String?, standing: (() throws -> StandingRoadmaps)? = nil) {
    self.runner = runner
    self.about = about
    self.standing = standing ?? { try StandingRoadmaps(reading: runner) }
  }

  // One call of an ability the catalog runs on the copy: the answer the model reads, what it read or wrote or the refusal,
  // and, for a write that landed, its receipt. An input outside the ability's schema never reaches it.
  public func run(_ name: String, _ input: JSON) throws -> (answer: Result<JSON, CoachRefusal>, receipt: WriteReceipt?) {
    guard let ability = Catalog.roadmap.ability(named: name), ability.agent == .runs, RoadmapAbilities.names.contains(name) else {
      preconditionFailure("the tool host runs no \(name)")
    }
    guard JSONSchema(ability.input).fault(in: input) == nil else { return (.failure(CoachRefusal(.invalidInput)), nil) }
    let standing = try standing()
    switch RoadmapAbilities.answer(name, input, over: standing, about: about, ids: mintStep) {
    case .result(let read):
      seen += RecordStamps.seen(by: read, of: try input.text(ifAny: "treeId"), over: standing)
      return (.success(read), nil)
    case .refused(let refusal): return (.failure(refusal), nil)
    case .writes(let acts, let result):
      let named = try input.text(ifAny: "nodeId")
      switch try runner.runComposed(acts.map(\.part)) {
      case .committed(_, let committed):
        held.append(committed.undo.actId)
        let receipt = WriteReceipt(ability: name, treeId: try input.text("treeId"), nodeId: try result.text(ifAny: "nodeId") ?? named ?? "",
                                   act: committed.undo.actId)
        // §7 The step the turn wrote is what the turn holds since: a proposal over the field it just wrote folds.
        seen += RecordStamps.seen(by: ["steps": [["id": .string(receipt.nodeId)]]], of: receipt.treeId, over: try self.standing())
        return (.success(result), receipt)
      case .unchanged: return (.failure(CoachRefusal(.noChange, named)), nil)
      case .refused: return (.failure(CoachRefusal(.roadmapNotReady, named)), nil)
      }
    }
  }

  // §5 The context the turn was told, read over the standing roadmap as it is now: what it saw is noted as a read's is.
  public func context(step: String?) throws -> Result<JSON, CoachRefusal> {
    let standing = try standing()
    let context = RoadmapContext.read(standing, about: about, step: step)
    if case .success(let told) = context { seen += RecordStamps.seen(by: told, of: about, over: standing) }
    return context
  }

  // §6.2 `draft_step`: the call checked over the standing roadmap as it is now and the draft of the New step form the turn
  // was asked from, none once the form has closed. It writes nothing: what it answers is the form's to take. An input
  // outside the ability's schema never reaches the check.
  public func draft(_ input: JSON, into draft: DraftedStep?) throws -> Result<DraftStep.Fill, CoachRefusal> {
    guard let ability = Catalog.roadmap.ability(named: DraftStep.name), JSONSchema(ability.input).fault(in: input) == nil else {
      return .failure(CoachRefusal(.invalidInput))
    }
    return DraftStep.answer(input, over: try standing(), draft: draft)
  }

  // §8 The draft a turn asked from the New step form is told beside the context, read over the standing roadmap as it is now.
  public func context(of draft: DraftedStep) throws -> JSON {
    DraftStep.context(draft, over: try standing())
  }

  // §7 `propose_roadmap_change`: the proposal decided over the standing roadmap as it is now, against what the turn saw and
  // the roadmaps it has proposed about, and minted at once in the person's records, in one task with no suspension in it, as
  // Coach's message `message` of the conversation `thread` naming it. The proposal and its new steps and kinds take ids the
  // room's controls would mint. A mint the records refuse, the message gone with its conversation, wrote nothing:
  // `roadmap-not-ready`, as a door that wrote nothing is.
  public func propose(_ input: JSON, thread: ID<CoachThread>, message: ID<CoachMessage>) throws -> Result<JSON, CoachRefusal> {
    let answer = RoadmapProposals.answer(input, over: try standing(), about: about, seen: seen, proposed: proposed) { (mint: ProposalMint) -> String in
      let tree = ID<RoadmapEntry>(RecordID((try? input.text("treeId")) ?? "")).tree
      switch mint {
      case .coachProposal: return runner.mint(CoachProposal.self).description
      case .node: return runner.mint(RoadmapStep.self, in: tree).description
      case .kind: return runner.mint(RoadmapKind.self, in: tree).description
      }
    }
    guard case .minted(let record, let result) = answer else {
      guard case .refused(let refusal) = answer else { preconditionFailure("a proposal is minted or refused") }
      return .failure(refusal)
    }
    let treeId = try input.text("treeId")
    let proposal = ID<CoachProposal>(RecordID(try result.text("proposalId")))
    let mint = MintProposal(proposal: proposal, treeId: treeId, thread: thread, message: message, changes: record.changes, base: record.base.map(\.json))
    guard case .committed = try runner.runAct(mint) else { return .failure(CoachRefusal(.roadmapNotReady, treeId)) }
    proposed.append(treeId)
    return .success(result)
  }

  // A receipt told: the engine keeps nothing more of its act.
  public func forget(_ receipt: WriteReceipt) throws {
    try letGo(receipt.act)
  }

  // The turn is over: the engine keeps nothing more of any act the host holds.
  public func close() throws {
    for act in held { try letGo(act) }
  }

  // Lets the engine forget an act; one it could not let go of stays held, for `close`.
  func letGo(_ act: String) throws {
    try runner.release(act)
    held.removeAll { $0 == act }
  }

  // §6 rule 6: a new step's id, minted as the room's controls mint one, from the engine's source, in the conversation's
  // roadmap, the one a direct write may name.
  func mintStep() -> String {
    guard let about else { preconditionFailure("a direct write names the conversation's roadmap") }
    return runner.mint(RoadmapStep.self, in: ID<RoadmapEntry>(RecordID(about)).tree).description
  }
}

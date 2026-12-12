import DomainKit
import SyncAPI
import SyncCore

// Roadmap Coach §6, INV-2: the tool host over the phone's copy. A call runs in one task with no suspension in it: it reads
// the standing roadmap as the room shows it now (D-2), decides through the ability, and hands the write at once to the
// room's act runner, the door every gesture of the room goes through, which decides each act again over the copy as it
// commits. So no change the room shows comes between the check and the write, and the write is saved, sent, merged and
// refused as the person's own. The door then says what it wrote: an act it refused is `roadmap-not-ready`, one that
// changed nothing `no-change`, never a success, and such a write leaves nothing to undo. A write that landed answers with
// its receipt (D-4), which carries its act's Undo as the runner handed it out. The iPhone's room keeps no stack of Undos, so
// a structure act, a mark and a new subtask alike keep theirs here, off the room's band, which offers a receipt's Undo
// where the conversation shows it.
//
// A call tells no product event and reports nothing: the turn's engine tells each call it runs and reports, once, anything
// that throws out of one, the standing roadmap's read, the ability or the door, a write the phone could not store among
// them (§13). An Undo runs outside a turn, so the host tells what each came to, and what an Undo throws reaches its caller,
// whose wiring reports it under the room's own write-failure operation (§13).

// D-4: one direct write, for the conversation's receipt: the ability, the roadmap and the step it wrote, and the Undo of
// its act, the handle the room's act runner answered with the checks its plans named, held in this process's memory.
public struct WriteReceipt: Equatable, Sendable {
  public let ability: String
  public let treeId: String
  public let nodeId: String
  let undo: UndoHandle
}

public final class RoadmapToolHost {
  // An Undo the engine still settles: the receipt it takes back, and the request the engine answers.
  struct Settling {
    let receipt: WriteReceipt
    let request: String
  }

  let runner: ActionRunner
  let about: String?
  let settles: Bool
  let standing: () throws -> StandingRoadmaps
  let told: (_ receipt: WriteReceipt, _ undo: UndoOutcome) -> Void
  // Each act the host keeps the engine holding: a landed write's, until its Undo is asked or its receipt forgotten, and an
  // Undo's own, until the engine has settled it.
  var held: [String] = []
  var settling: [Settling] = []
  // §5 The stamps of the registers the turn's context and reads returned, a later read's after an earlier one's, which a
  // proposal's base is checked against; and §8 the roadmaps the turn has proposed about. A host serves one turn.
  public private(set) var seen: [RecordStamps] = []
  var proposed: [String] = []

  // `runner` is the room's act runner over the phone's copy; `about` the roadmap the conversation is about, none for all of
  // the person's; `settles` whether a server settles the Undos of that copy, as it does an account's, where the phone's own
  // signed out sends nothing until a sign-in adds its work; `standing` reads the standing roadmap, by default the copy's
  // through the runner; and `told` hears what each Undo came to, by the receipt it takes back.
  public init(runner: ActionRunner, about: String?, settles: Bool, standing: (() throws -> StandingRoadmaps)? = nil,
              told: @escaping (_ receipt: WriteReceipt, _ undo: UndoOutcome) -> Void) {
    self.runner = runner
    self.about = about
    self.settles = settles
    self.standing = standing ?? { try StandingRoadmaps(reading: runner) }
    self.told = told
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
        hold(committed.undo.actId)
        let receipt = WriteReceipt(ability: name, treeId: try input.text("treeId"), nodeId: try result.text(ifAny: "nodeId") ?? named ?? "",
                                   undo: committed.undo)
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

  // Takes back one direct write by the kit's Undo of its act, asked with the receipt's handle and so with every check the
  // act's plans named. Where a server settles it, it spares anything written since: a later write of the same field, the
  // person's change of an item it added, or a mark the person set since; on a copy that sends nothing, it writes back what
  // the act replaced over them. A completion's first date is not restored. One a check refuses where it is asked takes
  // nothing back and is unavailable, as the room's own Undo is. What it came to is told once the engine has settled it, at
  // once or as the copy changes (`follow`); on a copy that sends nothing, at once as the phone draws it, though the server a
  // sign-in later adds the copy's work to may still skip it. An Undo asked again while the engine settles the first asks
  // nothing.
  public func undo(_ receipt: WriteReceipt) throws {
    guard !settling.contains(where: { $0.receipt == receipt }) else { return }
    try settle(receipt, try runner.undo(receipt.undo))
    try letGo(receipt.undo.actId)
  }

  // The copy changed: each Undo the engine has settled since it was asked is told. One the host could not finish stays to
  // be told, and an act it could not let go of stays held.
  public func follow() throws {
    for each in settling {
      let result = try runner.inverseResult(each.request)
      if case .pending = result { continue }
      settling.removeAll { $0.receipt == each.receipt }
      try settle(each.receipt, result)
    }
  }

  // A receipt whose Undo is offered no longer: the engine keeps nothing more of its act.
  public func forget(_ receipt: WriteReceipt) throws {
    try letGo(receipt.undo.actId)
  }

  // The conversation is over: the engine keeps nothing more of any act the host holds, and an Undo it still settles is
  // told no more.
  public func close() throws {
    settling = []
    for act in held { try letGo(act) }
  }

  // An Undo the engine answered: one a server settles and has not yet waits, its own act held until it has, as the engine
  // forgets an Undo whose act it let go of. Any other is told as the phone draws it, a pending one on a copy that sends
  // nothing among them, and its act let go of last.
  func settle(_ receipt: WriteReceipt, _ result: InverseResult) throws {
    switch result {
    case .unavailable: told(receipt, .unavailable)
    case .pending(let request, let inverse, _) where settles:
      hold(inverse)
      settling.append(Settling(receipt: receipt, request: request))
    case .pending(_, let inverse, _), .cancelled(_, let inverse, _), .settled(_, let inverse, _, _, _):
      told(receipt, UndoOutcome(result))
      hold(inverse)
      try letGo(inverse)
    }
  }

  func hold(_ act: String) {
    if !held.contains(act) { held.append(act) }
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

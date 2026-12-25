import SwiftUI
import GymDomain
import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// The decision a proposal waits on the log for; an unreadable queue may hold one, and cannot say which. Signed out this
// phone is the log: a decision settles as it is made and waits on nothing.
nonisolated enum CoachQueuedDecision: String { case apply, reject, unreadable }
// Why a proposal can no longer be applied: a newer proposal took its place, its routine changed under it, or, for a change
// to the open workout, the workout's plan changed, the workout finished or a movement it changes was logged.
nonisolated enum CoachOutOfDate: Equatable {
  case replaced, routineChanged, workoutChanged, workoutFinished
  case workoutMoved(ID<Exercise>)

  init(_ outOfDate: WorkoutProposalState.OutOfDate) {
    switch outOfDate.reason {
    case .replaced: self = .replaced
    case .workoutFinished: self = .workoutFinished
    case .workoutChanged: self = .workoutChanged
    case .workoutMoved: self = outOfDate.exerciseId.map(CoachOutOfDate.workoutMoved) ?? .workoutChanged
    }
  }
}
// Where a proposal stands, as its card draws it: waiting on the lifter (or on the log for an Apply), applied, rejected, or
// out of date and why.
nonisolated enum ProposalStance: Equatable { case open, applied, rejected, outOfDate(CoachOutOfDate) }
// A proposal an answer names, as the room can draw it: read with the log, held by the phone and not read yet, or gone from it.
nonisolated enum NamedProposal<Value: Equatable & Sendable>: Equatable, Sendable { case read(Value), unread, gone }
// When a proposal was made: the stamp that orders it among the others, and the log's time of taking it, none while the phone
// has not yet sent it.
nonisolated struct ProposalStamps: Equatable {
  let born: Stamp
  let taken: Instant?
}
// The proposals, their stamps, their removal receipts, the decisions still queued and the proposals out of date, as one
// read saw them; beside them, the workout proposals the same way.
nonisolated struct CoachProposalsRead {
  let replica: String
  let receipts: [RoutineRemovalReceipt]
  let proposals: [Proposal]
  let stamps: [ID<Proposal>: ProposalStamps]
  let queued: [ID<Proposal>: CoachQueuedDecision]
  let outOfDate: [ID<Proposal>: CoachOutOfDate]
  let workoutProposals: [WorkoutProposal]
  let workoutQueued: [ID<WorkoutProposal>: CoachQueuedDecision]
  let workoutOutOfDate: [ID<WorkoutProposal>: CoachOutOfDate]
}

extension Reader {
  // The proposals of one kind the phone holds, each its record and its value: all of them, or the one of an id. The room's
  // read lists by it and a proposal an answer names is looked for by it, so the list leaves out nothing the lookup finds.
  nonisolated func heldProposals<E: Entity>(_ type: E.Type, only id: ID<E>? = nil) throws -> [(record: Record, value: E)] {
    let repository = repository(type)
    let records = try id.map { try repository.record($0, in: .drawn).map { [$0] } ?? [] } ?? repository.records(in: .drawn)

    return try records.filter(\.isVisible).map { ($0, try E(Fields($0))) }
  }
}

extension CoachProposalsRead {
  // Over the queue its read holds, so a decision the queue let go is judged by the proposal state that came with it. A
  // proposal the lifter has not decided is out of date by the domain's own Apply rule over the routine as this phone stores
  // it and as the log confirmed it.
  nonisolated init(_ read: Reader, queue: [QueuedCommand]) throws {
    // Signed out the queue holds what a sign-in will send, and no decision waits on an answer.
    let unanswered = read.isAnonymous ? [] : queue
    let queued = Self.decisions(on: Proposal.self, apply: Gym.Commands.applyProposal, dismiss: Gym.Commands.dismissProposal, in: unanswered)
    let workoutQueued = Self.decisions(on: WorkoutProposal.self, apply: Gym.Commands.applyWorkoutProposal, dismiss: Gym.Commands.dismissWorkoutProposal, in: unanswered)

    let held = try read.heldProposals(Proposal.self)
    let stamps = held.map { ($0.value.id, ProposalStamps(born: $0.record.born ?? .unset, taken: $0.record.rc.map { Instant(ms: $0) })) }
    let receipts = try RoutineRemovalReceipt.read(read, queue: queue)
    let proposals = try held.map(\.value).map { proposal in
      if let receipt = receipts.first(where: { $0.proposal.id == proposal.id }) { return receipt.proposal }
      guard queued[proposal.id] != nil, let confirmed = try read.confirmed(Proposal.self, proposal.id) else { return proposal }
      return try Proposal(Fields(confirmed))
    }

    var outOfDate: [ID<Proposal>: CoachOutOfDate] = [:]
    for proposal in proposals where !["applied", "dismissed"].contains(proposal.state) {
      let state = try ProposalState(read, id: proposal.id)
      guard state.outOfDate else { continue }
      // The domain's refusal names the reason, *routine-changed* or a replacement; a routine gone counts as changed.
      switch state.refusal(for: proposal.id, applying: true) {
      case .proposalSuperseded(let refused): outOfDate[proposal.id] = (try? refused.detail?.member("reason").asString()) == "routine-changed" ? .routineChanged : .replaced
      case .gone: outOfDate[proposal.id] = .routineChanged
      default: outOfDate[proposal.id] = .replaced
      }
    }

    let workoutProposals = try read.heldProposals(WorkoutProposal.self).map(\.value)
    var workoutOutOfDate: [ID<WorkoutProposal>: CoachOutOfDate] = [:]
    for proposal in workoutProposals where !["applied", "dismissed"].contains(proposal.state) {
      guard let reason = try WorkoutProposalState(read, id: proposal.id).outOfDate else { continue }
      workoutOutOfDate[proposal.id] = CoachOutOfDate(reason)
    }

    self.init(replica: read.replica, receipts: receipts, proposals: proposals, stamps: Dictionary(uniqueKeysWithValues: stamps),
              queued: queued, outOfDate: outOfDate, workoutProposals: workoutProposals, workoutQueued: workoutQueued,
              workoutOutOfDate: workoutOutOfDate)
  }

  // The first decision queued on each proposal.
  nonisolated static func decisions<E: Entity>(on type: E.Type, apply: String, dismiss: String,
                                               in queue: [QueuedCommand]) -> [ID<E>: CoachQueuedDecision] {
    let decided = queue.compactMap { queued -> (ID<E>, CoachQueuedDecision)? in
      guard [apply, dismiss].contains(queued.command.name), let id = queued.command.args["proposalId"].flatMap({ try? RecordID(json: $0) }) else { return nil }
      return (ID(id), queued.command.name == apply ? .apply : .reject)
    }
    return Dictionary(decided) { first, _ in first }
  }
}

extension Proposal {
  // The name a connected tool gave, its agent, as it gave it; none for Coach's or a tool that gave none. The connection
  // is the credential's opaque id, never a name to show.
  nonisolated var toolName: String? {
    guard case .mcp(_, let agent) = provenance, !agent.isEmpty else { return nil }
    return agent
  }
  // Who proposed it, said on the Routines row and under its sheet's title: Coach, the tool's name, or *a connected tool*.
  nonisolated var sourceName: String {
    if case .ask = provenance { return "Coach" }
    return toolName ?? String(localized: "a connected tool")
  }
  // The symbol beside that name on its Routines row and its sheet: Coach's bubbles, a connected tool's link (02L.1P).
  nonisolated var sourceSymbol: String {
    if case .ask = provenance { return "bubble.left.and.bubble.right" }
    return "link"
  }
}

extension GymModel {
  // The log's refusal of a proposal out of date, said as its card says it (08.57): the refusal's reason, the movement a
  // change to this workout touches that took a set since, and the routine a routine proposal changes.
  func supersededReason(_ refused: Refused) -> String {
    let workout = workoutProposals.first { $0.id.ref == refused.subject }
    let routine = proposals.first { $0.id.ref == refused.subject }
    let moved = workout.flatMap { proposal in
      proposal.changes.first { change in change.kind != "kept" && sets.contains { $0.sessionId == proposal.sessionId && $0.exerciseId == change.exerciseId } }
    }
    let reason: CoachOutOfDate? = switch try? refused.detail?.member("reason").asString() {
    case "replaced": .replaced
    case "routine-changed": .routineChanged
    case "workout-changed": .workoutChanged
    case "workout-finished": .workoutFinished
    case "workout-moved": moved.map { .workoutMoved($0.exerciseId) } ?? .workoutChanged
    default: nil
    }
    guard let reason else { return String(localized: "This suggestion is out of date. Nothing was applied.") }
    return CoachCopy.outOfDateReason(reason, routine: routine.flatMap { $0.baseName ?? coachRoutine($0)?.name } ?? String(localized: "The routine"), catalogue: catalogue)
  }
  func updateCoachProposals(_ read: CoachProposalsRead) {
    if proposalReadReplica != read.replica {
      shownCoachRemovals = [:]; awaitedCoachDecisions = [:]; stalledCoachDecisions = []; waitingCoachDiffs = [:]
      sentCoachApplies = []; landedCoachApplies = []; refusedCoachApplies = []
    }
    proposalReadReplica = read.replica
    publish(\.workoutProposals, read.workoutProposals)
    publish(\.outOfDateWorkoutProposals, read.workoutOutOfDate)
    // A decision on a workout proposal is recorded once the log's answer reaches the replica that queued it, as a routine
    // proposal's is; a read of another replica, another account's or a signed-out one, leaves it waiting.
    for (id, decision) in awaitedWorkoutDecisions[read.replica] ?? [:] where read.workoutQueued[id] == nil {
      awaitedWorkoutDecisions[read.replica]?[id] = nil
      let taken = read.workoutProposals.first { $0.id == id }?.state == (decision == .apply ? "applied" : "dismissed")
      telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "workout", "action": decision.rawValue, "outcome": taken ? "decided" : "failed"])
    }
    publish(\.coachRemovalReceipts, read.receipts)
    var visible = read.proposals
    for proposal in coachRemovalReceipts.map(\.proposal) + Array(shownCoachRemovals.values) where !visible.contains(where: { $0.id == proposal.id }) {
      visible.append(proposal)
    }
    publish(\.proposals, visible)
    publish(\.proposalStamps, read.stamps)
    publish(\.outOfDateProposals, read.outOfDate)
    publish(\.queuedCoachDecisions, read.queued)
    queuedWorkoutDecisions = read.workoutQueued
    // A removal's answer is its receipt, recorded once: the receipt keeps that it was, across launches, until it is seen.
    if coachRemovalReceipts.contains(where: { $0.outcome != .pending && !$0.recorded }) {
      do {
        if case .committed(let settled, _) = try runner.run(RecordRoutineRemovalOutcomes(replica: read.replica)) {
          for receipt in settled {
            telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "routine", "action": "apply", "outcome": receipt.outcome == .applied ? "decided" : "failed"])
          }
        }
      } catch { report("gym_action", error) }
    }
    // An Apply this phone sent is judged once the log's answer reaches it: taken, it has landed; refused, its card says so.
    for id in sentCoachApplies where read.queued[id] == nil {
      sentCoachApplies.remove(id)
      if visible.first(where: { $0.id == id })?.state == "applied" { landedCoachApplies.insert(id) } else { refusedCoachApplies.insert(id) }
    }
    // Any other decision is recorded once the log's answer reaches the phone: the queue lets it go, the proposal says how.
    for (id, decision) in awaitedCoachDecisions where read.queued[id] == nil {
      awaitedCoachDecisions[id] = nil
      let taken = visible.first { $0.id == id }?.state == (decision == .apply ? "applied" : "dismissed")
      telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "routine", "action": decision.rawValue, "outcome": taken ? "decided" : "failed"])
    }
  }
  // An answer and the proposals it names are written at once, and the answer can be drawn a moment before the room has read
  // that write. So the room's own list never says a proposal is gone: the phone does, asked once the answer is there, and
  // asked again after each read of the room, which either brings the proposal or leaves it gone.
  func proposal<E: Entity>(named id: String, in read: KeyPath<GymModel, [E]>) -> NamedProposal<E> {
    let id = ID<E>(RecordID(id))
    if let value = self[keyPath: read].first(where: { $0.id == id }) { return .read(value) }

    _ = readThrough
    guard let held = try? runner.read(Gym.scope, { try $0.heldProposals(E.self, only: id) }) else { return .unread }
    return held.isEmpty ? .gone : .unread
  }
  // The decision on a proposal the log has not answered yet. While the log cannot be read one may wait there, and counts as
  // waiting.
  func coachQueuedDecision(_ id: ID<Proposal>) -> CoachQueuedDecision? {
    if coachRemovalReceipts.contains(where: { $0.proposal.id == id && $0.outcome == .pending }) { return .apply }
    return readFailed ? .unreadable : queuedCoachDecisions[id]
  }
  func coachProposalAwaitingReceipt(_ id: ID<Proposal>) -> Bool { coachQueuedDecision(id) != nil }
  // After the card's wait, a decision still queued has stalled. Its event names it unless the queue cannot be read, and is
  // recorded once for the decision, however many waits run out on it after: a Retry's, or its card drawn again.
  func coachDecisionStalled(_ id: ID<Proposal>) -> Bool {
    guard let decision = coachQueuedDecision(id) else { return false }
    guard stalledCoachDecisions.insert(id).inserted else { return true }
    var properties = ["screen": "coach", "target": "routine", "outcome": "stalled"]
    if decision != .unreadable { properties["action"] = decision.rawValue }
    telemetry.event("gym_proposal_outcome", properties: properties)
    return true
  }
  func coachRemovalReceiptShown(_ id: ID<Proposal>, owner: String?) {
    guard owner == account, coachAccountAvailable, !readFailed, let replica = proposalReadReplica,
          let receipt = coachRemovalReceipts.first(where: { $0.proposal.id == id && $0.outcome != .pending }) else { return }
    do {
      _ = try runner.run(AcknowledgeRoutineRemoval(id, replica: replica))
      if receipt.outcome == .applied { shownCoachRemovals[id.description] = receipt.proposal }
      refresh()
    } catch { report("gym_action", error) }
  }
  func coachDecideProposal(_ proposal: Proposal, apply: Bool) -> Bool {
    guard !accountTransition, !coachNeedsSignIn else { error = String(localized: "Sign in to review this proposal."); return false }
    start()
    stalledCoachDecisions.remove(proposal.id); refusedCoachApplies.remove(proposal.id)
    let decision: CoachQueuedDecision = apply ? .apply : .reject
    let outcome = apply ? run(ApplyProposalKeepingReceipt(proposal.id)) : run(DismissProposal(proposal.id))
    let ok = outcome != nil && outcome?.refusal == nil
    let receipted = apply && proposal.intent == "remove" && !isAnonymous
    let queued = ok && coachProposalAwaitingReceipt(proposal.id)
    if queued, apply { sentCoachApplies.insert(proposal.id) }
    if ok, apply, isAnonymous { landedCoachApplies.insert(proposal.id) }
    // A removal's answer is its receipt; any other queued decision waits for updateCoachProposals to see the log's answer.
    if queued, !receipted { awaitedCoachDecisions[proposal.id] = decision }
    else if !ok || !receipted {
      telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "routine", "action": decision.rawValue, "outcome": proposalOutcome(outcome?.refusal, ok: ok)])
    }
    if ok, let runtime { Task { await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground() } }
    return ok
  }
  func coachRoutine(_ proposal: Proposal) -> Routine? { routines.first { $0.id == proposal.routineId } }
  // A change block's title on either card: its movement's name, none for a rename.
  func coachTitle(_ block: ProposalDiff.Block) -> String? {
    block.exerciseId.map { catalogue.find($0)?.name ?? String(localized: "Movement unavailable") }
  }
  // Out of date, it can no longer be applied: the domain's own Apply rule says so (CoachProposalsRead).
  func coachProposalOutOfDate(_ proposal: Proposal) -> Bool { outOfDateProposals[proposal.id] != nil }
  // A proposal as its card reads it: against its routine while it waits, a dumbbell pair's load said per hand. Once a
  // decision is on its way the routine no longer holds the order it replaced, so the card keeps the blocks this phone last
  // read while the proposal waited on the lifter, its moves among them.
  func coachDiff(_ proposal: Proposal) -> ProposalDiff {
    if let kept = waitingCoachDiffs[proposal.id], proposal.state != "pending" || coachQueuedDecision(proposal.id) != nil { return kept }
    let each = proposal.changes.map(\.exerciseId).filter { MovementEquipment(catalogue.find($0)).each }
    let diff = ProposalDiff(proposal, routine: coachRoutine(proposal), each: Set(each))
    if proposal.state == "pending", !coachProposalOutOfDate(proposal) { waitingCoachDiffs[proposal.id] = diff }
    return diff
  }
  // The store's count wherever a proposal's changes are counted; the domain's count over its routine until the store has
  // counted it.
  func coachChangeCount(_ proposal: Proposal) -> Int {
    proposal.changeCount ?? coachRoutine(proposal).map(proposal.countChanges) ?? coachDiff(proposal).blocks.count
  }
  // Reject settles a proposal at once; an Apply keeps it open until the log answers.
  func coachProposalStance(_ proposal: Proposal) -> ProposalStance {
    let waiting = coachQueuedDecision(proposal.id)
    if waiting == .reject || (proposal.state == "dismissed" && waiting == nil) { return .rejected }
    if waiting != nil { return .open }
    if proposal.state == "applied" { return .applied }
    if let reason = outOfDateProposals[proposal.id] { return .outOfDate(reason) }
    return .open
  }
  // The one word a proposal's card stands on, said again on its Routines row: Applied or Removed, Rejected, Out of date, or
  // Not applied while the log's refusal of its Apply stands; none while it waits.
  func coachProposalWord(_ proposal: Proposal) -> String? {
    switch coachProposalStance(proposal) {
    case .applied: CoachCopy.settled("applied", removal: proposal.intent == "remove")
    case .rejected: CoachCopy.settled("dismissed", removal: proposal.intent == "remove")
    case .outOfDate: CoachCopy.outOfDate
    case .open: coachQueuedDecision(proposal.id) == nil && coachApplyRefusal(proposal) != nil ? CoachCopy.notApplied : nil
    }
  }
  // Why the log refused the Apply this phone sent, while the proposal still waits: the cause its notice names, where the card
  // can say it, else only that nothing was applied. A refusal this phone saw arrive counts when the notice is gone.
  func coachApplyRefusal(_ proposal: Proposal) -> String? {
    guard proposal.state == "pending" else { return nil }
    let notice = notices.last { notice in
      notice.notice.content.command.map { $0.name == Gym.Commands.applyProposal && $0.args["proposalId"] == proposal.id.json } ?? false
    }
    let receipt = coachRemovalReceipts.contains { $0.proposal.id == proposal.id && $0.outcome == .refused }
    guard notice != nil || receipt || refusedCoachApplies.contains(proposal.id) else { return nil }
    return CoachCopy.notApplied(notice?.refusal, routine: proposal.baseName ?? coachRoutine(proposal)?.name ?? String(localized: "The routine"))
  }
  // Whether the engine says a decision could not reach the log: no network, or a push that got no answer. A wait alone
  // never says so.
  var coachDecisionUnreached: Bool {
    guard let status = runtime?.gymEngine.status else { return false }
    return !status.online || status.unansweredPushes.contains(Gym.scope)
  }
  // The decision on a proposal as the queue holds it now.
  nonisolated static func queuedDecision(_ id: ID<Proposal>, in read: Reader) throws -> QueuedCommand? {
    try read.commands().first {
      [Gym.Commands.applyProposal, Gym.Commands.dismissProposal].contains($0.command.name) && $0.command.args["proposalId"] == id.json
    }
  }
  // Try again pushes the queued decision once more, never writing it twice, and records whether the log took it.
  @discardableResult func coachResendDecision(_ id: ID<Proposal>) -> Task<Void, Never>? {
    guard coachAccountAvailable, !authPaused, let runtime else {
      telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "routine", "action": "retry", "outcome": "failed"]); return nil
    }
    start()
    if coachQueuedDecision(id) == .apply { sentCoachApplies.insert(id) }
    return Task {
      await runtime.gymEngine.flushOnLeave()
      let taken: Bool
      do { taken = try runner.read(Gym.scope) { try Self.queuedDecision(id, in: $0)?.isAdmitted ?? true } }
      catch { report("gym_read", error); taken = false }
      // Offline when nothing reached the log, no network or no answer; failed when the log answered with a failure.
      let outcome = taken ? "ok" : coachDecisionUnreached ? "offline" : "failed"
      telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "routine", "action": "retry", "outcome": outcome])
      runtime.gymEngine.foreground()
    }
  }

  // MARK: - Changes to the open workout

  // Apply rewrites the running plan at once and the log confirms it; Reject sets the change aside. Neither touches a
  // routine. Its event waits for the log's answer while the decision is queued.
  func coachDecideWorkoutProposal(_ proposal: WorkoutProposal, apply: Bool) -> Bool {
    guard !accountTransition, !coachNeedsSignIn else { error = String(localized: "Sign in to review this proposal."); return false }
    start()
    let decision: CoachQueuedDecision = apply ? .apply : .reject
    let outcome = apply ? run(ChangeWorkoutPlan(sessionId: proposal.sessionId, change: ApplyWorkoutProposal(proposal.id)))
      : run(DismissWorkoutProposal(proposal.id))
    let ok = outcome != nil && outcome?.refusal == nil
    if ok, apply { workout.reconcile() }
    // The decision waits in the queue of the replica it was made on; signed out it waits on nothing.
    if ok, !readFailed, queuedWorkoutDecisions[proposal.id] != nil, let replica = proposalReadReplica {
      awaitedWorkoutDecisions[replica, default: [:]][proposal.id] = decision
    } else { telemetry.event("gym_proposal_outcome", properties: ["screen": "coach", "target": "workout", "action": decision.rawValue, "outcome": proposalOutcome(outcome?.refusal, ok: ok)]) }
    if ok, let runtime { Task { await runtime.gymEngine.flushOnLeave(); runtime.gymEngine.foreground() } }
    return ok
  }
  // A decision's outcome label: decided when the phone queued it, refused when the rules refuse it (a target under its
  // movement's load floor), failed otherwise (out of date, gone, or not saved).
  func proposalOutcome(_ refusal: GymRefusal?, ok: Bool) -> String {
    if ok { return "decided" }
    if case .invalid = refusal { return "refused" }
    return "failed"
  }
  func coachWorkout(_ proposal: WorkoutProposal) -> Session? { sessions.first { $0.id == proposal.sessionId } }
  // A workout proposal as its card reads it: against the workout's plan while it waits, a dumbbell pair's load said per hand.
  func coachWorkoutDiff(_ proposal: WorkoutProposal) -> ProposalDiff {
    let each = proposal.changes.map(\.exerciseId).filter { MovementEquipment(catalogue.find($0)).each }
    return ProposalDiff(proposal, plan: coachWorkout(proposal)?.plan, each: Set(each))
  }
  func coachWorkoutChangeCount(_ proposal: WorkoutProposal) -> Int {
    proposal.changeCount ?? coachWorkout(proposal)?.plan.map { RoutineChange.count(proposal.changes, against: $0.entries) }
      ?? coachWorkoutDiff(proposal).blocks.count
  }
  // The decision stands on the card as soon as it is made, the plan already rewritten; out of date, it can no longer be
  // applied, by the domain's own rule (CoachProposalsRead).
  func coachWorkoutProposalStance(_ proposal: WorkoutProposal) -> ProposalStance {
    switch proposal.state {
    case "applied": return .applied
    case "dismissed": return .rejected
    default: return outOfDateWorkoutProposals[proposal.id].map(ProposalStance.outOfDate) ?? .open
    }
  }
}

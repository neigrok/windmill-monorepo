import SwiftUI
import DomainKit
import GymDomain
import SyncEngine
import SyncSchema

// Before the engine changes the replica the gym writes to, training pauses, the Live Activity ends and each signed-out workout is snapshotted.
@MainActor final class GymBinding: ProductBinding {
  nonisolated let product = "gym"
  weak var gym: GymModel?
  // Coach, whose running turn ends before the seat it runs under is replaced (Coach engine §5).
  weak var coach: GymCoach?
  // Coach's signed-out conversations, which go to the account with the replica that holds their messages.
  var adoption: CoachAdoption?
  var changingGym: GymModel?
  var seatChanges = 0
  func seatWillChange() async throws {
    if seatChanges == 0 { gym?.workout.flushRack(); changingGym = gym; changingGym?.replicaChanging = true }
    seatChanges += 1
    await coach?.seatWillChange()
    guard let gym = changingGym else { return }
    if let controller = gym.existingWorkoutActivity {
      controller.seatChanging = true
      while controller.reconciling { try Task.checkCancellation(); await Task.yield() }
      await controller.end()
      controller.requestedSession = nil
    }
    try Task.checkCancellation()
    do { try gym.prepareWorkoutAdoption() }
    catch { gym.report("gym_action", error); throw error }
  }
  // The gym reads its new seat, and the log with it, before the change ends. The seat before is given up first, so a read that
  // fails leaves the room nobody's, and Coach shut, until one succeeds.
  func seatChangeFinished() async {
    coach?.seatChangeFinished()
    seatChanges -= 1
    guard seatChanges == 0 else { return }
    changingGym?.existingWorkoutActivity?.seatChanging = false
    settleConversations()
    changingGym?.seat = GymSeat()
    changingGym?.refresh()
    changingGym?.replicaChanging = false
    changingGym = nil
  }

  // Moves the conversations owed to the account this phone is bound to: while its seat is still changing, so Coach reads the
  // account's only once they are there, and at launch, for a move the last one failed or never reached. A failure is
  // reported and stays owed, and Coach opens on what the account has here.
  func settleConversations() {
    guard let gym = changingGym ?? gym, let engine = gym.runtime?.gymEngine else { return }
    do { try adoption?.settle(for: engine.signedInAccount()) } catch { gym.report("auth_adopt", error) }
  }
}

extension GymModel {
  func prepareWorkoutAdoption() throws {
    guard try runner.read(Gym.scope, { $0.isAnonymous }) else { return }
    let workouts = try runner.read(Gym.scope) { try $0.repository(Session.self).all(in: .drawn) }
    // A copy an earlier sign-in saved of a workout deleted since goes with it, so a workout deleted signed out never comes back.
    for copy in try runner.read(Gym.scope, { try SignedOutWorkout.read($0) }) where !workouts.contains(where: { $0.id == copy.session.id }) {
      _ = try runner.run(DiscardSignedOutWorkout(copy.session.id))
    }
    for workout in workouts {
      if let refusal = try runner.run(AdoptWorkout(workout.id, mode: .prepare)).refusal {
        throw AppFailure(message: String(localized: "Your signed-out workout is kept on this phone. \(message(refusal))"))
      }
    }
    // An open copy's set the superseded start took with it is recorded again. One stored past the load bound stays in the
    // copy alone, which offers it to fix and restore once the account holds the workout.
    let saved = try runner.read(Gym.scope) { try SignedOutWorkout.read($0) }
    for workout in saved where workout.session.isOpen {
      for set in workout.sets {
        let present = try runner.read(Gym.scope) { try $0.repository(TrainingSet.self).find(set.id, in: .drawn) != nil }
        guard !present, let refusal = try runner.run(AppendSet(set).recorded).refusal else { continue }
        if case .invalid(let violation) = refusal, violation.rule == SetRules.loadBound { continue }
        throw AppFailure(message: String(localized: "Your signed-out sets are kept on this phone. \(message(refusal))"))
      }
    }
  }

  // The proposals a signed-out workout held, minted again once the account holds it: the fold that replaced its start took
  // them. A finished workout has nothing left to apply; any other refusal is a lost proposal, reported once.
  func reissueHeldProposals(of saved: [SignedOutWorkout]) throws {
    for workout in saved where !workout.proposals.isEmpty {
      guard try runner.read(Gym.scope, { try !$0.isAnonymous && $0.confirmed(Session.self, workout.session.id) != nil }) else { continue }
      for proposal in workout.proposals {
        guard let refusal = try runner.run(ReissueWorkoutProposal(proposal)).refusal else { continue }
        if case .sessionFinished = refusal { continue }
        if lostProposals.insert(proposal.id).inserted { telemetry.failure("gym_reissue_workout_proposal", kind: "refused") }
      }
    }
  }

  // The saved workouts The log draws: every one the account has not taken.
  var waitingWorkouts: [SignedOutWorkout] { adoptionWorkouts }

  // The waiting workouts, each with why; their count is the Log tab's badge.
  var workoutsToReview: [WorkoutRecovery] {
    guard let log else { return [] }
    return WorkoutRecovery.review(waitingWorkouts, notices: recoveryNotices, log: log, catalogue: catalogue)
  }

  // A waiting workout with no reason to give is on its way: Inspect says so until the log confirms it and the copy leaves.
  func addingLine(_ id: ID<Session>) -> String? {
    guard let saved = waitingWorkouts.first(where: { $0.session.id == id }), !workoutsToReview.contains(where: { $0.id == id }) else { return nil }
    return String(localized: "Adding \(saved.name) to your log.")
  }

  // A queued Keep, Retry or Save and retry is recorded `completed`; when the log's answer reaches the copy's row it is
  // recorded `refused`, once, with the row's new reason. A copy the account took has nothing more to say.
  func recordAnsweredRecoveries() {
    for (id, action) in awaitedRecoveries {
      if let recovery = workoutsToReview.first(where: { $0.id == id }), !recovery.noticeIds.isEmpty {
        awaitedRecoveries[id] = nil
        recorded(action, recovery.reason, outcome: "refused")
      } else if !adoptionWorkouts.contains(where: { $0.session.id == id }) { awaitedRecoveries[id] = nil }
    }
  }

  // Keep, Retry and Save and retry queue an account write: they wait for the account's first pull and a live session.
  var canSendRecovery: Bool { !accountTransition && !authPaused && !readFailed && log?.firstPullComplete == true }

  func inspectWorkout(_ id: ID<Session>) -> WorkoutRecovery? {
    guard let recovery = workoutsToReview.first(where: { $0.id == id }) else { return nil }
    recorded(.inspect, recovery.reason)
    return recovery
  }

  func fixWorkout(_ id: ID<Session>) -> WorkoutFix? {
    guard let recovery = workoutsToReview.first(where: { $0.id == id }), recovery.canFix else { return nil }
    recorded(.fix, recovery.reason)
    return WorkoutFix(recovery)
  }

  func fixRefusal(_ fix: WorkoutFix) -> GymRefusal? {
    guard let log else { return nil }
    return fix.refusal(at: log.moment, among: log.drawnSessions, catalogue: catalogue)
  }

  @discardableResult
  func keepAdoptedWorkout(_ id: ID<Session>) -> Bool {
    recover(id, .keep) { failure in run(AdoptWorkout(id, mode: .keep), failure: failure) }
  }

  @discardableResult
  func retryWorkout(_ id: ID<Session>) -> Bool {
    guard let recovery = workoutsToReview.first(where: { $0.id == id }) else { return false }
    return recover(id, .retry) { failure in retry(recovery.retry, id, revised: nil, failure: failure) }
  }

  // The corrected copy replaces the saved one only once its retry is queued; a refusal reaches the editor, which keeps the draft.
  @discardableResult
  func saveAndRetryWorkout(_ fix: WorkoutFix) -> Bool {
    let id = fix.original.session.id
    let retry: WorkoutRecovery.Retry = fix.landed ? .restoreSets : fix.isOpen ? .restartWorkout : .importWorkout
    return recover(id, .fix) { failure in self.retry(retry, id, revised: fix.workout, failure: failure) }
  }

  // The saved copy and the notices it carried go.
  @discardableResult
  func discardWorkout(_ id: ID<Session>) -> Bool {
    recover(id, .discard) { failure in run(DiscardSignedOutWorkout(id), failure: failure) }
  }

  // One recovery commit over a saved workout: its attempt under the action's own failure operation, the notices it
  // answers dismissed once queued (so none outlives the copy into the room's band) or its refusal said in recovery's
  // words, and the action recorded with its outcome.
  @discardableResult
  func recover(_ id: ID<Session>, _ action: RecoveryAction, _ attempt: (String) -> Outcome<Void, GymRefusal>?) -> Bool {
    let recovery = workoutsToReview.first { $0.id == id }
    let outcome = attempt("gym_import_\(action.rawValue)")
    if outcome?.receipt != nil { for notice in recovery?.noticeIds ?? [] { dismissNotice(notice) } }
    if let refusal = outcome?.refusal { error = WorkoutRecovery.Reason(refusal).line(stranded: recovery?.strandedSets.count ?? 0) }
    let result = outcome == nil ? "failed" : outcome?.refusal == nil ? "completed" : "refused"
    recorded(action, recovery?.reason ?? .unsent, outcome: result)
    if result == "completed", action != .discard { awaitedRecoveries[id] = action }
    return result == "completed"
  }

  // The import of a finished copy, the start of an open one with its sets, or a landed workout's stranded sets: the
  // ones inside its window back into it first, then the ones outside as a copy of their own.
  func retry(_ retry: WorkoutRecovery.Retry, _ id: ID<Session>, revised: SignedOutWorkout?, failure: String) -> Outcome<Void, GymRefusal>? {
    switch retry {
    case .importWorkout: return run(AdoptWorkout(id, mode: .keep, revised: revised), failure: failure)
    case .restartWorkout: return run(AdoptWorkout(id, mode: .restart, revised: revised), failure: failure)
    case .restoreSets:
      let inside = run(RecoverStrandedSets(id, .intoWorkout, revised: revised), failure: failure)
      guard let inside, inside.refusal == nil else { return inside }
      let outside = run(RecoverStrandedSets(id, .separately, revised: revised), failure: failure)
      guard let outside, outside.refusal == nil else { return outside }
      return inside.receipt != nil ? inside : outside
    }
  }

  enum RecoveryAction: String { case inspect, fix, keep, retry, discard }

  // Content-free, in the vocabulary Android's `gym_import_recovery` uses: a screen opening is `state=opened`; a commit or
  // a close carries its outcome; the bounded reason rides along.
  func recorded(_ action: RecoveryAction, _ reason: WorkoutRecovery.Reason, outcome: String? = nil) {
    var properties = ["action": action.rawValue, "reason": reason.rawValue]
    if let outcome { properties["outcome"] = outcome } else { properties["state"] = "opened" }
    telemetry.event("gym_import_recovery", properties: properties)
  }
}

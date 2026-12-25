import DomainKit
import GymDomain
import SyncAPI
import SyncCore

// Whose log the phone holds, one value set whole: its own while signed out, or an account's, whose session may be paused.
nonisolated struct GymSeat: Equatable {
  var replica: String?
  var isAnonymous = true
  var account: String?
  var authPaused = false

  // The name Coach keeps this seat's conversations under; none before the first read.
  var owner: String? { isAnonymous ? replica.map { "anonymous:" + $0 } : account }
}

// The training log as one read finds it. Each type is listed once as the phone holds it and once as the room draws it, the
// counts are taken from those lists, and the queue is read once. Only a proposal the lifter has not decided asks for more:
// the domain's Apply rule loads what it judges it by, for a workout proposal its own workout and the movements again.
nonisolated struct GymRead {
  let replica: String
  let isAnonymous: Bool
  let log: TrainingLog
  let routines: [Routine]
  let notes: [Note]
  let bodyweight: Bodyweight
  let preferences: GymPreferences
  let restSettings: RestSettings
  let proposals: CoachProposalsRead
  // How many records of each type the phone holds. A set is one of its workout's, which is counted.
  let counts: [String: Int]
  // The workouts whose `gym.finish` the log holds unanswered, and those of them this phone has removed since.
  let queuedFinishes: Set<ID<Session>>
  let removedFinishes: Set<ID<Session>>
  let workoutHidden: Bool
  // A workout holds a plan this build cannot read.
  let planUnreadable: Bool

  init(_ read: Reader) throws {
    let queue = try read.commands()
    let finishes = queue.finishes
    let log = try TrainingLog(read)
    let heldSessions = try read.repository(Session.self).all(in: .stored)
    let heldWeighIns = try read.repository(WeighIn.self).all(in: .stored)

    replica = read.replica
    isAnonymous = read.isAnonymous
    self.log = log
    routines = Routine.ordered(try read.repository(Routine.self).all(in: .drawn))
    notes = try read.repository(Note.self).all(in: .drawn)
    bodyweight = Bodyweight(stored: heldWeighIns, drawn: try read.repository(WeighIn.self).all(in: .drawn),
                            firstPullComplete: log.firstPullComplete, at: read.moment)
    preferences = try read.repository(GymPreferences.self).find(ID("prefs"), in: .drawn) ?? GymPreferences()
    restSettings = try GymDomain.restSettings(read)
    proposals = try CoachProposalsRead(read, queue: queue)

    func held<E: Entity>(_ type: E.Type) throws -> Int { try read.repository(type).records(in: .stored).count(where: \.isVisible) }
    counts = [Session.type: heldSessions.count, WeighIn.type: heldWeighIns.count,
              Routine.type: try held(Routine.self), Note.type: try held(Note.self), Exercise.type: try held(Exercise.self),
              ExerciseName.type: try held(ExerciseName.self), Proposal.type: try held(Proposal.self),
              GymPreferences.type: try held(GymPreferences.self)]

    queuedFinishes = finishes
    removedFinishes = try read.removedFinishes(among: finishes)
    workoutHidden = try log.open.map { try WorkoutWalk(read.device(WorkoutWalk.key($0.id))).hidden } ?? false
    planUnreadable = (heldSessions + log.sessions).contains(where: \.planUnreadable)
  }
}

// A session whose saved plan this build cannot read: the session still draws, and the read reports it once.
nonisolated struct UnreadablePlan: Error {}

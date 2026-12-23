import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

extension [QueuedCommand] {
  // The workouts whose `gym.finish` the log holds unanswered: the finish this phone predicted, or one an earlier build
  // queued without its prediction.
  public var finishes: Set<ID<Session>> {
    Set(compactMap { queued in
      guard queued.command.name == Gym.Commands.finish, let id = queued.command.args["sessionId"] else { return nil }
      return try? ID(RecordID(json: id))
    })
  }
}

extension Reader {
  public func queuedFinishes() throws -> Set<ID<Session>> { try commands().finishes }

  // The workouts among these finishes that this phone has removed since: it draws the workout no more, while the account's
  // copy still stands.
  public func removedFinishes(among finishes: Set<ID<Session>>) throws -> Set<ID<Session>> {
    let sessions = try repository(Session.self)
    return try finishes.filter { id in
      try sessions.find(id, in: .drawn) == nil && confirmed(Session.self, id)?.life?.state == .alive
    }
  }
}

extension DomainNotice where R == GymRefusal {
  // The workout whose finish the log refused because the workout is gone.
  var refusedFinish: DomainKit.ID<Session>? {
    guard case .gone(let subject, _) = refusal, subject.type == Session.type, notice.content.command?.name == Gym.Commands.finish else { return nil }
    return DomainKit.ID(subject.id)
  }
}

// The workouts Finish ended on this phone, until the log settles each finish. A discard sends a finish too, and the refusal
// of either reads the same, so they are told apart while the finish waits: this phone still draws the workout it finished,
// and no longer the one it discarded. They are followed from one read of the log to the next, since by the refusal the
// workout is gone.
public struct PhoneFinishes: Equatable, Sendable {
  public private(set) var workouts: Set<ID<Session>> = []

  public init() {}

  // A finish is settled once the log took it, or once its refusal is dismissed.
  public mutating func follow(_ log: TrainingLog, queued: Set<ID<Session>>, removed: Set<ID<Session>>, notices: [DomainNotice<GymRefusal>]) {
    let finished = queued.filter { id in log.sessions.contains { $0.id == id } }
    let refused = Set(notices.filter { !$0.notice.isDismissed }.compactMap(\.refusedFinish))
    workouts = workouts.union(finished).intersection(queued.union(refused)).subtracting(removed)
  }

  // Two phones discarded the same workout: the later discard's finish finds nothing to finish, which is what it asked for, so
  // its notice has nothing to say. A workout this phone finished and another phone discarded is news.
  public func answers(_ notice: DomainNotice<GymRefusal>, in log: TrainingLog) -> Bool {
    guard let refused = notice.refusedFinish else { return false }
    return !workouts.contains(refused) && !log.sessions.contains { $0.id == refused }
  }
}

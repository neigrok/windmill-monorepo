import Foundation
import DomainKit
import GymDomain
import SyncAPI
import SyncCore
import SyncSchema

// What a turn keeps and reads on this phone beside the domain's turn writes and the executor: the pictures a message keeps
// on this phone (Coach §9.3, `CoachPictureRow` in Sources/Coach), and the pure reads the driver and the room take over a
// conversation's messages.

struct KeepPicture: Action {
  let picture: CoachPictureRow

  var scope: ScopeRef { Gym.scope }

  func load(_ read: Reader) throws {}

  func decide(_ loaded: Void, ids: IDSource) throws(Violation) -> Decision<Void, GymRefusal> {
    var plan = Plan()
    plan.device(Picture.rowKey(picture.id), picture.json)
    return .write(plan)
  }
}

// MARK: - Reads over a conversation's messages

// A conversation's messages in the order they were said: by moment, then by id.
nonisolated extension Array where Element == CoachMessage {
  var inOrder: [CoachMessage] {
    sorted { ($0.at, $0.role == .coach ? 1 : 0, $0.id) < ($1.at, $1.role == .coach ? 1 : 0, $1.id) }
  }

  // Coach §4.1 step 4: the newest completed turns, each a lifter message and the Coach answer that completed it, within
  // the turn and byte bounds, oldest first; the turn being opened is not among them.
  func history(before turn: ID<CoachMessage>, turns: Int = CoachTurnBounds.contextTurns, bytes: Int = CoachTurnBounds.contextBytes) -> [TurnOpenRequest.Line] {
    let ordered = inOrder
    var lines: [TurnOpenRequest.Line] = []
    var used = 0, taken = 0
    for (index, answer) in ordered.enumerated().reversed() {
      guard answer.role == .coach, answer.id != turn, answer.state == .completed, index > 0 else { continue }
      let question = ordered[index - 1]
      guard question.role == .lifter else { continue }
      let cost = question.text.utf8.count + answer.text.utf8.count
      guard taken < turns, used + cost <= bytes else { break }
      lines.insert(contentsOf: [TurnOpenRequest.Line(role: .lifter, text: question.text), TurnOpenRequest.Line(role: .coach, text: answer.text)], at: 0)
      used += cost; taken += 1
    }
    return lines
  }

  // Coach §4.1 step 5: the pictures of the lifter message being sent and of the one before it, newest first.
  func contextPictures(sending lifter: ID<CoachMessage>, limit: Int = CoachTurnBounds.contextPictures) -> [Picture] {
    let questions = inOrder.filter { $0.role == .lifter }
    guard let at = questions.lastIndex(where: { $0.id == lifter }) else { return [] }
    var pictures: [Picture] = []
    for question in questions[...at].reversed() { pictures += question.pictures }
    return [Picture](pictures.prefix(limit))
  }
}

// A run's value, whether it committed or changed nothing.
extension Outcome {
  var value: Result? {
    switch self {
    case .committed(let value, _), .unchanged(let value): value
    case .refused: nil
    }
  }
}

nonisolated enum CoachTurnBounds {
  static let contextTurns = 24
  static let contextBytes = 24_000
  static let contextPictures = 2
  static let contextReadBytes = 64 * 1024
  static let modelPictureEdge = CoachPhotoPreparation.modelEdge
  static let modelPictureBytes = CoachPhotoPreparation.modelBytes
  static let textCoalescing = Duration.milliseconds(250)
  static let contextReads = ["list_sessions", "list_notes", "list_exercises", "list_routines"]
}

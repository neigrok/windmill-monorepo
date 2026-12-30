import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncAPI
import SyncCore
import Testing

// Roadmap Coach's records (conversation-actions.json): each case by its complete result, a turn's opening, end and
// withdrawal, a proposal minted, and the read of one conversation and of a roadmap's pending proposal.
struct ConversationTests {
  @Test(arguments: try Contract.vectors("roadmap/domain/conversation-actions.json"))
  func action(_ vector: Vector) throws {
    for scene in [vector, vector.withRecordsReversed] {
      let actual = try Self.decision(scene)
      #expect(actual == vector.expect, "\(vector)\n  got    \(actual.jcsText)\n  expect \(vector.expect.jcsText)")
    }
  }

  @Test func theEarlierConversationIsTheLastTurnsThatEndedButADeclinedOne() throws {
    let thread = CoachThread(id: ID(RecordID("thread0001")), treeId: nil, title: "Tasks")
    let ends: [CoachMessageState] = [.completed, .completed, .failed, .stopped, .interrupted, .declined, .running]
    let states = Array(repeating: .completed, count: Conversation.historyTurns - 4) + ends
    let messages = states.enumerated().flatMap { index, state in
      let at = Instant(ms: Int64(index))
      return [CoachMessage(id: ID(RecordID("person\(1000 + index)")), threadId: thread.id, role: "person", text: "Question \(index)", at: at),
              CoachMessage(id: ID(RecordID("coach\(1000 + index)")), threadId: thread.id, role: "coach", text: "Answer \(index)", state: state, at: at)]
    }
    let asking = OpenTurn.Turn(thread: thread.id, person: messages[messages.count - 2].id, coach: messages[messages.count - 1].id)

    let earlier = Conversation(thread: thread, messages: messages, fates: []).earlier(than: asking)

    let told = (1...Conversation.historyTurns).flatMap { ["Question \($0)", "Answer \($0)"] }
    #expect(earlier.map(\.text) == told)
    #expect(earlier.filter(\.isUnfinished).map(\.state) == [.failed, .stopped, .interrupted])
  }

  // A read's case, or a turn's act.
  static func decision(_ vector: Vector) throws -> JSON {
    guard let read = try vector.input["read"]?.asString() else { return try RoadmapAct.decision(vector) }
    if read == "pendingProposal" {
      let treeId = try vector.input.member("input").member("treeId").asString()
      return try ProductCorpus(RoadmapRules.book).read(vector, in: CoachProposal.scope) { (reader: Reader) throws -> JSON in
        try CoachProposal.pending(about: treeId, in: reader)?.id.json ?? .null
      }
    }
    guard read == "conversation" else { throw ContractError("no conversation read \(read)") }
    let thread: ID<CoachThread> = try vector.input.member("input").id("thread")
    return try ProductCorpus(RoadmapRules.book).read(vector, in: CoachThread.scope) { (reader: Reader) throws -> JSON in
      guard let conversation = try Conversation.read(reader, thread: thread) else { return .null }
      return ["thread": conversation.thread.id.json, "messages": .array(conversation.messages.map(\.id.json)),
              "fates": .array(conversation.fates.map(\.id.json)),
              "proposals": .array(conversation.proposals.map { ["id": $0.proposal.id.json, "state": .string($0.state.rawValue)] })]
    }
  }
}

import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncCore
import Testing

// §7 The review of a proposal's record over the copy as it stands (packages/api-contract/roadmap/domain/proposal-review.json),
// and the count a person reads of a record's changes, the review's rows.
struct ProposalReviewTests {
  @Test(arguments: try Contract.vectors("roadmap/domain/proposal-review.json"))
  func review(_ vector: Vector) throws {
    let input = vector.input
    let given = try input.member("given")
    let stamps = try (given["stamps"]?.asArray() ?? []).map {
      RecordStamps(scope: try $0.member("scope").asString(), t: try $0.member("t").asString(), id: try $0.member("id"),
                   life: try $0.member("life").nullable { try $0.asString() },
                   f: Dictionary(uniqueKeysWithValues: try $0.member("f").asObject().members.map { ($0.key, try $0.value.asString()) }))
    }
    let standing = StandingRoadmaps(trees: try given.member("trees").asArray().map(RoadmapTree.init(form:)), stamps: stamps)
    let changes = try input.member("changes").asArray()
    let treeId = try input.member("treeId").asString()
    let recorded = JSON.array(try ProposalReview.recorded(standing, treeId: treeId, changes: changes).get().map(\.json))
    let deleted = JSON.array(try ProposalReview.deleted(standing, treeId: treeId, changes: changes).get().map(\.json))
    let form: JSON = switch ProposalReview.over(standing, treeId: treeId, changes: changes) {
    case .success(let review): ["review": review.json, "recorded": recorded, "deleted": deleted]
    case .failure(let refusal): ["refused": refusal.form, "recorded": recorded, "deleted": deleted]
    }
    #expect(form == vector.expect, "\(vector)\n  got    \(form.jcsText)\n  expect \(vector.expect.jcsText)")
    if case .success(let review) = ProposalReview.over(standing, treeId: try input.member("treeId").asString(), changes: changes) {
      #expect(ProposalReview.count(changes) == review.rows.count, "a record's count is its review's rows")
    }
  }
}

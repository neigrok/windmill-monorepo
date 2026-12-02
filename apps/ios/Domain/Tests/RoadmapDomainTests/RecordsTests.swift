import DomainKitTesting
import RoadmapDomain
import SyncCore
import Testing

struct RecordsTests {
  // Swift's own String equality folds the two spellings into one; the web and the server read two steps.
  @Test func idsThatDifferOnlyInSpellingAreTwoSteps() {
    let composed = "\u{E9}"
    let decomposed = "e\u{301}"
    let tree = RoadmapTree(id: "T", meta: RoadmapTree.Metadata(root: "T"), nodes: [Step(id: composed, ord: "a0"), Step(id: decomposed, ord: "a1")],
                           edges: [RoadmapTree.Edge(from: composed, to: decomposed, present: true)],
                           marks: [RoadmapTree.Mark(node: composed, status: "complete", outOfOrder: false, recordedAt: nil, deviceAt: nil)])
    let expected: JSON = [
      "presentIds": [.string(composed), .string(decomposed)],
      "states": [["id": .string(composed), "state": "complete"], ["id": .string(decomposed), "state": "available"]],
      "steps": [
        ["id": .string(composed), "followed": [], "unmet": [], "owed": [], "owedCount": 0, "unlocks": []],
        ["id": .string(decomposed), "unmet": [], "owed": [], "owedCount": 0, "unlocks": [],
         "followed": [["id": .string(composed), "incoming": [[.string(composed), .string(decomposed)]], "throughAbsent": false]]],
      ],
    ]
    #expect(FollowGraph(tree).form(subjects: [composed, decomposed]) == expected)
  }

  // A tree scope holds nothing its roadmap's overlay changes, and one read over another decodes again only the records
  // that differ, which lets the room keep a scope while only marks change and read a new one over it when records change:
  // each roadmap case of `replica.json`, its scope read over every case's, read under its overlay after a read with
  // none, reads as the case expects, and a read one's graph as the one read from all its records.
  @Test(arguments: try Self.roadmaps())
  func aRoadmapReadOverATreeScopeItHeldReadsAsItsRecords(_ vector: Vector) throws {
    let held = try RoadmapTree.records(replica: vector.input)
    let whole = try RoadmapTree(replica: vector.input)
    for before in try Self.roadmaps() {
      let scope = try RoadmapTree.TreeScope(held.tree, over: RoadmapTree.TreeScope(RoadmapTree.records(replica: before.input).tree))
      let bare = try RoadmapTree(id: held.id, listed: held.listed, scope: scope, overlay: nil, read: held.read, made: held.made)
      let again = try RoadmapTree(id: held.id, listed: held.listed, scope: scope, overlay: held.overlay, read: held.read, made: held.made)
      #expect(bare.marks.isEmpty)
      #expect(again.form == vector.expect, "\(vector) over \(before)\n  got    \(again.form.jcsText)\n  expect \(vector.expect.jcsText)")
      guard whole.read == .loaded else { continue }
      #expect(FollowGraph(again).form(subjects: again.index.ids) == FollowGraph(whole).form(subjects: whole.index.ids))
    }
  }

  // The cases of `replica.json` that read one roadmap from its records.
  static func roadmaps() throws -> [Vector] {
    try Contract.vectors("roadmap/domain/replica.json").filter { $0.input["operation"] == "roadmap" }
  }
}

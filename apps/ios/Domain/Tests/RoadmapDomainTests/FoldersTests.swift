import DomainKitTesting
import RoadmapDomain
import SyncCore
import Testing

// What a person does with their folders: each case of folders-actions.json by its complete decision.
struct FoldersTests {
  @Test(arguments: try Contract.vectors("roadmap/domain/folders-actions.json"))
  func action(_ vector: Vector) throws {
    for scene in [vector, vector.withRecordsReversed] {
      let actual = try RoadmapAct.decision(scene)
      #expect(actual == vector.expect, "\(vector)\n  got    \(actual.jcsText)\n  expect \(vector.expect.jcsText)")
    }
  }
}

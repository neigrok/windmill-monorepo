import Foundation
import Testing
import DomainKit
import DomainKitTesting
import RoadmapDomain
import SyncCore
import SyncModelServer
import SyncSchema
@testable import Windmill

@Suite @MainActor struct RoadmapStepPageTests {
  // Roadmap · iOS S.1, S.3, S.4 and S.7: a step's page in its own words over the domain's read of *Learn to sail*. Its one
  // line names the kind and what finishing the step unlocks, what it waits for, or what it opened; a Locked one shows the
  // steps it waits for, the ones to do now first; and a row of a step it requires or opens ends with that step's state.
  @Test func aStepsPageSaysItsStateItsKindAndTheStateOfEachStepAroundIt() throws {
    let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let planted = try RoadmapFixture.plantLearnToSail(phone.runner)
    let said = { (label: String) throws -> [String] in
      let id = planted.tree
      let tree = try RoadmapTree(id: id, listed: phone.runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).record(id, in: .drawn) },
                                 tree: phone.runner.read(id.tree) { try $0.records(in: .drawn) },
                                 overlay: phone.runner.read(id.overlay) { try $0.records(in: .drawn) })
      let account = RoadmapAccount([tree])
      let listed = try #require(account.list().first)
      let open = try #require(RoadmapModel.OpenRoadmap(listed, in: account))
      let step = try #require(tree.nodes.first { $0.label == label })
      let page = try #require(open.page(of: step.id))
      let rows = { (rows: [RoadmapModel.Row]) -> String in
        rows.map { (row: RoadmapModel.Row) -> String in "\(row.name) | \(RoadmapStepRow.state(row.card))" }.joined(separator: ", ")
      }
      return ["\(page.row.name): \(page.row.card.column.title) | \(RoadmapStepPage.words(of: page, in: open))",
              "waits for: " + rows(page.waits), "requires: " + rows(page.requires), "opens: " + rows(page.opens)]
    }

    #expect(try said("Read the wind") == [
      "Read the wind: Up next | Sky · Unlocks Leave the dock", "waits for: ", "requires: Name the boat parts | Done", "opens: Leave the dock | 1 to go",
    ])
    #expect(try said("Sail solo") == [
      "Sail solo: Locked | Milestone · Needs 2 steps", "waits for: Tie a bowline | Up next, Sail a triangle | 2 to go",
      "requires: Sail a triangle | 2 to go, Tie a bowline | Up next", "opens: ",
    ])
    #expect(try said("Name the boat parts") == [
      "Name the boat parts: Done | Sky · Opened 3 steps", "waits for: ", "requires: Choose a sailing course | Done",
      "opens: Rig the boat | Done, Read the wind | Up next, Tie a bowline | Up next",
    ])

    try RoadmapFixture.complete("read", of: planted, by: phone.runner)
    #expect(try said("Read the wind") == [
      "Read the wind: Done | Sky · Opened Leave the dock", "waits for: ", "requires: Name the boat parts | Done", "opens: Leave the dock | Up next",
    ])
  }
}

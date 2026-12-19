import Foundation
import RoadmapSchema
import SyncCore
import SyncTesting
import Testing

// Roadmap's rails (engine.md §2.4 Product rails): the generated registry is the roadmap contract's one registry, composed
// under its composition's name, and extends the shared composition's roadmap without changing a name it had.

struct RoadmapSchemaTests {
  @Test func theRegistryIsTheRoadmapContractsRegistryComposedUnderRoadmap() throws {
    let contract = try Corpus.root().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("roadmap/sync")
    let file = try JSON(parsing: [UInt8](Data(contentsOf: contract.appendingPathComponent("roadmap.registry.json")))).asObject()
    var expected = file
    expected["$schema"] = nil
    expected["registry"] = "roadmap"

    #expect(RoadmapSchema.registry.json == .object(expected))
    #expect([RoadmapSchema.version, RoadmapSchema.registry.minVersion] == [17, 17] as [Int])
    #expect(RoadmapSchema.registry.products.map(\.name) == ["roadmap"])
  }

  @Test func theRailsRegistryKeepsEverySharedRoadmapName() throws {
    let shared = try Registry(json: Corpus.registryFile("roadmap"))

    let missingTypes = shared.types.map(\.name).filter { RoadmapSchema.registry.type($0) == nil }
    let missingCommands = shared.commands.map(\.name).filter { RoadmapSchema.registry.command($0) == nil }
    let missingCodes = Set(shared.products.flatMap(\.codes)).subtracting(RoadmapSchema.registry.products.flatMap(\.codes))

    #expect(missingTypes == [])
    #expect(missingCommands == [])
    #expect(missingCodes == [])
    #expect(Roadmap.Types.folder == "folder")
  }
}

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
    #expect([RoadmapSchema.version, RoadmapSchema.registry.minVersion] == [18, 17] as [Int])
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

  // Roadmap's rows are the same in the shared composition and on its own rails.
  @Test func roadmapsDeviceRowsKeepItsPicturesDraftsAndReplacedWordsLocalOnly() throws {
    for registry in [try Registry(json: Corpus.registryFile("roadmap")), RoadmapSchema.registry] {
      let roadmap = try #require(registry.product("roadmap"))
      #expect(roadmap.device.map(\.name) == ["applying", "carry", "chatDrafts", "landing", "made", "picture", "replaced", "runningTurn", "stepDrafts"])
      #expect(roadmap.device.filter(\.localOnly).map(\.name) == ["chatDrafts", "picture", "replaced", "stepDrafts"])
      let stepDrafts = try #require(roadmap.device.first { $0.name == "stepDrafts" })
      #expect(stepDrafts.keyPattern.matches("stepDrafts:t_0123456789abcdef"))
      #expect(!stepDrafts.keyPattern.matches("stepDrafts"))
      let chatDrafts = try #require(roadmap.device.first { $0.name == "chatDrafts" })
      #expect(["chatDrafts:t_0123456789abcdef", "chatDrafts:all", "chatDrafts"].map(chatDrafts.keyPattern.matches) == [true, true, false])
    }
  }
}

import Foundation
import Testing
import DomainKit
import DomainKitTesting
import RoadmapDomain
import RoadmapLayout
import SyncCore
import SyncModelServer
import SyncSchema
@testable import Windmill

@Suite @MainActor struct GraphPictureTests {
  // The domain's read of the one roadmap a phone holds, as the room's model takes it.
  func read(_ id: ID<RoadmapEntry>, on phone: Harness) throws -> FollowGraph {
    let tree = try RoadmapTree(id: id, listed: phone.runner.read(RoadmapEntry.scope) { try $0.repository(RoadmapEntry.self).record(id, in: .drawn) },
                               tree: phone.runner.read(id.tree) { try $0.records(in: .drawn) },
                               overlay: phone.runner.read(id.overlay) { try $0.records(in: .drawn) })
    let account = RoadmapAccount([tree])
    let listed = try #require(account.list().first)
    return try #require(account.graph(listed.id))
  }

  // A picture as its parts tell it: each step's name at its seat in its tier and its hue, by name. The steps the
  // fixture planted share their order keys among siblings, so the roadmap's order falls to their ids, which a phone mints.
  func drawn(_ picture: GraphPicture) -> [String] {
    picture.model.nodes.enumerated().map { (place: Int, node: RenderModel.Node) -> String in
      "\(node.label) at \(node.x), \(node.y) in tier \(node.tier.rawValue), \(picture.hues[picture.hueOf[place]])\(node.crowned ? ", crowned" : "")"
    }.sorted()
  }

  // Each link from the step followed to its follower, and whether it is lit, by name.
  func bows(_ picture: GraphPicture) -> [String] {
    picture.bows.map { "\(picture.model.nodes[$0.from].label) → \(picture.model.nodes[$0.to].label)\($0.lit ? ", lit" : "")" }.sorted()
  }

  // Roadmap on iOS P-4: the Graph draws the web's picture. *Learn to sail*, planted through the domain under ids of the
  // phone's own, is seated and tiered as the layout's shared fixture seats and tiers it, and each link leaving a done
  // step is lit.
  @Test func theDomainsReadOfLearnToSailIsDrawnWhereTheSharedFixtureDrawsIt() async throws {
    struct Fixture: Decodable {
      struct Roadmap: Decodable {
        struct Step: Decodable {
          let label: String
          let color: String
        }
        let steps: [Step]
      }
      let roadmap: Roadmap
      let seats: [[Double]]
      let tiers: [Int]
    }
    var directory = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    while directory.path != "/" && !FileManager.default.fileExists(atPath: directory.appending(path: "packages/api-contract/roadmap/layout/learn-to-sail.json").path) {
      directory = directory.deletingLastPathComponent()
    }
    let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: directory.appending(path: "packages/api-contract/roadmap/layout/learn-to-sail.json")))
    let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let id = try RoadmapFixture.plantLearnToSail(phone.runner).tree

    let picture = try await GraphPicture(GraphPicture.Steps(of: try read(id, on: phone)))
    #expect(picture.engine == .bubble)
    #expect(drawn(picture) == fixture.roadmap.steps.indices.map { (place: Int) -> String in
      let step = fixture.roadmap.steps[place]
      return "\(step.label) at \(fixture.seats[place][0]), \(fixture.seats[place][1]) in tier \(fixture.tiers[place]), \(step.color)\(place == 0 ? ", crowned" : "")"
    }.sorted())
    #expect(bows(picture) == [
      "Choose a sailing course → Name the boat parts, lit", "Leave the dock → Sail a triangle", "Name the boat parts → Read the wind, lit",
      "Name the boat parts → Rig the boat, lit", "Name the boat parts → Tie a bowline, lit", "Read the wind → Leave the dock",
      "Rig the boat → Leave the dock, lit", "Sail a triangle → Sail solo", "Tie a bowline → Sail solo",
    ])
    #expect(picture.hues.sorted() == ["gold", "olive", "sky", "terracotta"])
    #expect(picture.metrics.count == 8)
  }

  // A step marked done moves no seat: the picture after it stands on the seats and captions of the one before, with
  // the step complete, what it opened available and its links lit. A step added is seated anew.
  @Test func aStepMarkedDoneKeepsEverySeatAndAStepAddedIsSeatedAnew() async throws {
    let phone = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                        rules: ComposedServerRules.windmill(registry: SyncSchema.registry))
    let planted = try RoadmapFixture.plantLearnToSail(phone.runner)
    let before = try await GraphPicture(GraphPicture.Steps(of: try read(planted.tree, on: phone)))

    try RoadmapFixture.complete("read", of: planted, by: phone.runner)
    let marked = GraphPicture.Steps(of: try read(planted.tree, on: phone))
    #expect(marked.seated == before.steps.seated && marked != before.steps)
    // The layout is not asked again: an engine that would refuse the roadmap is never reached.
    struct Refusing: LayoutEngine {
      let name = LayoutName.bubble
      func layout(_ tree: SkillTree) throws -> [Point] { [Point(x: try Arithmetic.cos(Arithmetic.reducibleBelow), y: 0)] }
    }
    let after = try await GraphPicture(marked, after: before, by: Refusing())
    #expect(after.engine == .bubble && after.seats == before.seats)
    #expect(after.model.nodes.map { "\($0.label) \($0.tier.rawValue)" }.sorted() == [
      "Choose a sailing course 2", "Leave the dock 1", "Name the boat parts 2", "Read the wind 2", "Rig the boat 2", "Sail a triangle 0", "Sail solo 0",
      "Tie a bowline 1",
    ])
    #expect(bows(after).contains("Read the wind → Leave the dock, lit"))

    let read = try #require(planted.steps.first { $0.key == "read" }).id
    guard case .committed = try phone.runner.runAct(CreateStep(tree: planted.tree, step: RoadmapStep.Changes(label: "Reef the mainsail", color: "sky"),
                                                               prerequisites: [read])) else {
      Issue.record("Reef the mainsail was not created")
      return
    }
    let added = try await GraphPicture(GraphPicture.Steps(of: try self.read(planted.tree, on: phone)), after: after)
    #expect(added.model.nodes.count == 9 && added.seats != after.seats && added.metrics.count == 9)
    #expect(bows(added).contains("Read the wind → Reef the mainsail, lit"))
  }

  // §5: a roadmap the bubble layout refuses is seated by the fallback, and the picture says which layout drew it.
  // Steps that follow each other in a loop have no seats at all.
  @Test func aRoadmapTheLayoutRefusesIsSeatedByTheFallbackAndALoopOfStepsIsNot() async throws {
    struct Refusing: LayoutEngine {
      let name = LayoutName.bubble
      func layout(_ tree: SkillTree) throws -> [Point] { [Point(x: try Arithmetic.cos(Arithmetic.reducibleBelow), y: 0)] }
    }
    let step = { (id: String, follows: [String]) -> GraphPicture.Seated in
      GraphPicture.Seated(id: UTF16Text(id), label: UTF16Text(id), ord: UTF16Text(id), born: .unset, follows: follows.map { UTF16Text($0) }, hue: UTF16Text("sky"))
    }
    let line = GraphPicture.Steps(seated: [step("a", []), step("b", ["a"]), step("c", ["b"])], done: [true, false, false])
    let fallen = try await GraphPicture(line, by: Refusing())
    #expect(fallen.engine == .radial && fallen.seats.count == 3)
    #expect(fallen.model.nodes.map(\.tier) == [.complete, .available, .locked])
    #expect(try await GraphPicture(line).engine == .bubble)

    let loop = GraphPicture.Steps(seated: [step("a", ["b"]), step("b", ["a"])], done: [false, false])
    await #expect(throws: SkillTree.Malformed.cycle) { try await GraphPicture(loop) }
  }

  // 11.10: a step a review proposes sits in free room near the steps it links to, on a seat no other step's disc comes
  // within `clearance` of, and its caption leads the captions, placed and shown at once.
  @Test func aProposedStepSitsInFreeRoomNearItsLinksAndItsCaptionLeads() async throws {
    let step = { (id: String, label: String, follows: [String]) -> GraphPicture.Seated in
      GraphPicture.Seated(id: UTF16Text(id), label: UTF16Text(label), ord: UTF16Text(id), born: .unset, follows: follows.map { UTF16Text($0) }, hue: UTF16Text("sky"))
    }
    let union = [
      step("choose", "Choose a sailing course", []), step("parts", "Name the boat parts", ["choose"]), step("rig", "Rig the boat", ["parts"]),
      step("read", "Read the wind", ["parts"]), step("tie", "Tie a bowline", ["parts"]), step("leave", "Leave the dock", ["rig", "read"]),
      step("tri", "Sail a triangle", ["leave"]), step("solo", "Sail solo", ["tri", "instructor"]), step("instructor", "Sail with an instructor", ["tri"]),
    ]
    let proposed = UTF16Text("instructor")
    let picture = try await GraphPicture(GraphPicture.Steps(seated: union, done: union.map { _ in false }, proposed: [proposed]))
    let at = try #require(picture.placeOf[proposed])
    let seat = picture.seats[at]
    let nearest = picture.seats.indices.filter { $0 != at }.map { hypot(picture.seats[$0].x - seat.x, picture.seats[$0].y - seat.y) }.min() ?? 0
    #expect(nearest >= GraphPicture.clearance, "the nearest step stands \(nearest) away")
    let linked = ["tri", "solo"].compactMap { picture.placeOf[UTF16Text($0)] }.map { picture.seats[$0] }
    let span = linked.map { hypot($0.x - seat.x, $0.y - seat.y) }.max() ?? 0
    // Where the layout's own seat stands clear, the proposed step sits no farther from its links than that seat would.
    let laid = try await GraphPicture(GraphPicture.Steps(seated: union, done: union.map { _ in false }))
    let laidSeat = laid.seats[at]
    let laidLinked = ["tri", "solo"].compactMap { laid.placeOf[UTF16Text($0)] }.map { laid.seats[$0] }
    let laidSpan = laidLinked.map { hypot($0.x - laidSeat.x, $0.y - laidSeat.y) }.max() ?? 0
    let laidNearest = laid.seats.indices.filter { $0 != at }.map { hypot(laid.seats[$0].x - laidSeat.x, laid.seats[$0].y - laidSeat.y) }.min() ?? 0
    #expect(laidNearest < GraphPicture.clearance || span <= laidSpan + 0.001, "\(span) against the layout's \(laidSpan)")

    var placer = CaptionPlacer()
    placer.setModel(picture.model, picture.grid)
    placer.setMetrics(picture.metrics)
    placer.setContext(selected: proposed, hovered: nil)
    let viewport = Viewport(width: 402, height: 575)
    let camera = GraphCamera(framing: picture.model.bounds, in: viewport, under: Insets())
    let captions = placer.place(camera: camera.frame, viewport: viewport, now: 0).captions
    #expect(captions.first.map { "\($0.id == proposed) \($0.shown) \($0.lines)" } == "true true [\"Sail with an\", \"instructor\"]"
            || captions.first.map { "\($0.id == proposed) \($0.shown) \($0.lines)" } == "true true [\"Sail with an instructor\"]")
  }
}

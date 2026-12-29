import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore

// The one standing roadmaps (`StandingRoadmaps`) Coach's cards, its review and its tools read: made of what the room holds as
// they are first asked for, and kept until the room reads the person's roadmaps again. While a turn runs, each roadmap it
// wrote is read from the store once more over them: the room's views bring a write a moment after it lands, and one that lands
// for an earlier change would hide it from the turn's next call.
extension RoadmapCoach: @MainActor StandingSource {
  func standing() throws -> StandingRoadmaps {
    if let roadmaps { return roadmaps }

    let held = try room?.standingRoadmaps() ?? StandingRoadmaps(reading: runner)
    let read = try written.reduce(held) { standing, treeId in try standing.rereading(treeId, from: runner) }
    roadmaps = read
    return read
  }

  // A write whose roadmap cannot be read again leaves none held, so the next call reads what it needs or fails as this did.
  func wrote(in treeId: String) throws {
    written.insert(treeId)
    let before = roadmaps
    roadmaps = nil
    roadmaps = try before?.rereading(treeId, from: runner)
  }
}

extension RoadmapModel {
  // The standing roadmaps as the room last read the person's, none before it has, or once the seat it read them under has gone.
  // The room draws a step under a delete that can still be undone as gone: the store says which of those it still holds, and is
  // asked only where there is one.
  func standingRoadmaps() throws -> StandingRoadmaps? {
    guard let drawn, seat == sync.binding() else { return nil }

    let copies = try account.trees.compactMap { tree -> StandingRoadmaps.Copy? in
      let id = ID<RoadmapEntry>(RecordID(tree.id))
      guard let held = drawn.roadmaps[id] else { return nil }

      let records = held.tree.flatMap(\.records)
      let deleting = records.filter { $0.type == RoadmapStep.type && $0.isHeld && !$0.isVisible }.map { ID<RoadmapStep>($0.id) }
      let undoable: [ID<RoadmapStep>] = try deleting.isEmpty ? [] : runner.read(id.tree) { read in
        let steps = read.repository(RoadmapStep.self)
        return try deleting.filter { try steps.find($0, in: .stored) != nil }
      }
      return try StandingRoadmaps.Copy(tree: tree, listed: held.listed, records: records, overlay: held.overlaid, held: undoable.map(\.description))
    }
    return StandingRoadmaps(copies: copies, folders: account.folders, listRead: drawn.listRead)
  }
}

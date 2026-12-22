import Foundation
import Observation
import RoadmapDomain

// How the Board settles after a step is completed on it (Roadmap · iOS F.5, F.6). The row stays where it is, its ring filled,
// and the groups stand as they stood for two seconds, in which a second tap takes the mark back; the first half second takes
// none, so a double tap completes once. Another step completed starts the two seconds over for all of them. Then the rows
// leave together, and the steps they unlocked climb onto the card, washed for a moment. While VoiceOver stands on a
// completed row the rows wait for it to move on. Anything else that changes what the Board shows settles it at once, with
// no wash. A step that arrives, made, pasted or added by a proposal, is washed the same way.
@Observable @MainActor
final class BoardSettling {
  static let stays = Duration.seconds(2)
  static let ignoresTap = Duration.milliseconds(500)
  // How long a wash holds before it fades.
  static let washes = Duration.milliseconds(600)

  let wait: RoadmapModel.Wait
  // The groups as they stood before the first of the steps completed; none while the Board is settled.
  private(set) var stood: [RoadmapModel.Group]?
  // The steps completed that still stand in their places, each with the steps it unlocked.
  private(set) var completed: [String: [String]] = [:]
  // The steps washed in the room's accent.
  private(set) var washed: Set<String> = []
  // The completed row VoiceOver stands on.
  @ObservationIgnored var heard: String? {
    didSet { if overdue { leave() } }
  }
  // The step completed last, while a second tap on it is still ignored.
  @ObservationIgnored private var fresh: String?
  // The two seconds have passed, and the rows wait for VoiceOver alone.
  @ObservationIgnored private var overdue = false
  @ObservationIgnored private var freshness: Task<Void, Never>?
  @ObservationIgnored private var stay: Task<Void, Never>?
  @ObservationIgnored private var fade: Task<Void, Never>?

  init(wait: @escaping RoadmapModel.Wait) {
    self.wait = wait
  }

  // The groups the Board shows while it waits: each as it stood, with its steps as the roadmap now holds them, but for one
  // whose group has changed, which is drawn as it stood. A step gone meanwhile is gone.
  func groups(in open: RoadmapModel.OpenRoadmap) -> [RoadmapModel.Group]? {
    stood?.map { (group: RoadmapModel.Group) -> RoadmapModel.Group in
      let rows = group.rows.compactMap { (row: RoadmapModel.Row) -> RoadmapModel.Row? in
        open.step(row.id).map { $0.card.column == group.id ? $0 : row }
      }
      return RoadmapModel.Group(id: group.id, rows: rows, count: group.count)
    }
  }

  func completed(_ step: String, among groups: [RoadmapModel.Group], unlocks: [String]) {
    if stood == nil { stood = groups }
    completed[step] = unlocks
    (fresh, overdue) = (step, false)

    freshness?.cancel()
    freshness = after(Self.ignoresTap) { $0.fresh = nil }
    stay?.cancel()
    stay = after(Self.stays) {
      $0.overdue = true
      $0.leave()
    }
  }

  // Whether a tap on the step's filled ring takes its mark back.
  func takesBack(_ step: String) -> Bool { completed[step] != nil && fresh != step }

  func tookBack(_ step: String) {
    completed[step] = nil
    if completed.isEmpty { settle() }
  }

  // The rows leave together, unless VoiceOver stands on one of them.
  private func leave() {
    if let heard, completed[heard] != nil { return }
    let unlocked = completed.values.flatMap { $0 }
    settle()
    wash(unlocked)
  }

  func settle() {
    guard stood != nil else { return }
    freshness?.cancel()
    stay?.cancel()
    (stood, completed, fresh, overdue) = (nil, [:], nil, false)
  }

  func wash(_ steps: [String]) {
    guard !steps.isEmpty else { return }
    washed = Set(steps)
    fade?.cancel()
    fade = after(Self.washes) { $0.washed = [] }
  }

  private func after(_ time: Duration, _ act: @escaping @MainActor (BoardSettling) -> Void) -> Task<Void, Never> {
    Task { [weak self, wait] in
      guard (try? await wait(time)) != nil, !Task.isCancelled, let self else { return }
      act(self)
    }
  }
}

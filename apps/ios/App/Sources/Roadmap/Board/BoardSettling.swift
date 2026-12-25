import Foundation
import Observation
import RoadmapDomain
import SyncObservation

// How the Board settles after a step is completed on it (Roadmap · iOS F.5, F.6). The Board stands as it was drawn, whole,
// for two seconds, the row in its place with its ring filled, and a second tap takes the mark back; the first half second
// takes none, so a double tap completes once. Another step completed starts the two seconds over for all of them. Then the
// rows leave together, and the steps they unlocked climb onto the card, washed for a moment. A mark taken back holds the
// Board until the phone's copy reads its step undone, two seconds at most, so its row never shows Done in between. While
// VoiceOver stands on a completed row the rows wait for it, and leave two seconds after it moves on. Anything else that
// changes what the Board shows settles it at once, with no wash. A step that arrives, made, pasted or added by a proposal,
// is washed the same way.
@Observable @MainActor
final class BoardSettling {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  static let stays = Duration.seconds(2)
  static let ignoresTap = Duration.milliseconds(500)
  // How long a wash holds before it fades.
  static let washes = Duration.milliseconds(600)

  let wait: RoadmapModel.Wait
  // The Board as it was drawn before the first of the steps completed; none while it is settled.
  private(set) var stood: BoardReading.Shown?
  // The steps completed that still stand in their places, each with the steps it unlocked.
  private(set) var completed: [String: [String]] = [:]
  // The steps washed in the room's accent.
  private(set) var washed: Set<String> = []
  // The row VoiceOver stands on, on any part of it.
  @ObservationIgnored var heard: String? {
    didSet { if overdue { stay() } }
  }
  // The steps whose marks were taken back, which the phone's copy may still read as Done.
  @ObservationIgnored private var undone: Set<String> = []
  // The step completed last, while a second tap on it is still ignored.
  @ObservationIgnored private var fresh: String?
  // The two seconds have passed, and the rows wait for VoiceOver alone.
  @ObservationIgnored private var overdue = false
  @ObservationIgnored private var freshness: Task<Void, Never>?
  @ObservationIgnored private var staying: Task<Void, Never>?
  @ObservationIgnored private var fade: Task<Void, Never>?

  init(wait: @escaping RoadmapModel.Wait) {
    self.wait = wait
  }

  // The Board as it stands while it waits; none once it is settled. A step gone from the roadmap meanwhile is gone.
  func shown(in open: RoadmapModel.OpenRoadmap) -> BoardReading.Shown? {
    guard let stood else { return nil }
    let groups = stood.groups.map { (group: RoadmapModel.Group) -> RoadmapModel.Group in
      RoadmapModel.Group(id: group.id, rows: group.rows.filter { open.step($0.id) != nil }, count: group.count)
    }
    return BoardReading.Shown(open: stood.open, groups: groups, finding: stood.finding)
  }

  func completed(_ step: String, on shown: BoardReading.Shown, unlocks: [String]) {
    if stood == nil { stood = shown }
    completed[step] = unlocks
    undone.remove(step)

    fresh = step
    freshness?.cancel()
    freshness = after(Self.ignoresTap) { $0.fresh = nil }
    stay()
  }

  // Whether a tap on the step's filled ring takes its mark back.
  func takesBack(_ step: String) -> Bool { completed[step] != nil && fresh != step }

  func tookBack(_ step: String) {
    completed[step] = nil
    undone.insert(step)
    stay()
  }

  // The room read the open roadmap. Once it reads every mark taken back as gone, and no completed step waits, the Board it
  // holds and the one read are the same.
  func read(_ open: RoadmapModel.OpenRoadmap) {
    guard !undone.isEmpty else { return }
    undone = undone.filter { open.step($0)?.card.column == .done }
    if undone.isEmpty && completed.isEmpty { settle() }
  }

  // The Board stands two seconds from now.
  private func stay() {
    overdue = false
    staying?.cancel()
    staying = after(Self.stays) { $0.leave() }
  }

  // The rows leave together, unless VoiceOver stands on one of them.
  private func leave() {
    overdue = true
    if let heard, completed[heard] != nil { return }
    let unlocked = completed.values.flatMap { $0 }
    settle()
    wash(unlocked)
  }

  func settle() {
    guard stood != nil else { return }
    freshness?.cancel()
    staying?.cancel()
    (stood, completed, undone, fresh, overdue) = (nil, [:], [], nil, false)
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

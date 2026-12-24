import DomainKit
import SyncCore

// A proposal as its card reads it: each change a block of field lines, in the card's order — a new name, movements that
// only moved, changed movements, removals, additions — and how many movements it leaves as they were. Moves are read
// against the routine, or the workout's plan, while the proposal waits; once it settled, they no longer hold the order it
// replaced.
public struct ProposalDiff: Equatable, Sendable {
  public enum Kind: String, Sendable { case renamed, moved, changed, removed, added }

  // One line of a block, as values: *Load  82.5 kg → 90 kg*. The app writes its words. A rep target that is none is the set's
  // maximum, a load that is none last time's, a rest that is none the app's default, and a target without sets none at all;
  // `each` where the load is each dumbbell's.
  public enum Field: Equatable, Sendable {
    case name(Sides<String>)
    case order(Sides<Int>)
    case sets(Sides<Int>)
    case reps(Sides<Int?>)
    case load(Sides<Double?>, each: Bool)
    case target(Sides<[SetTarget]>, each: Bool)
    case set(Int, Sides<SetTarget>, each: Bool)
    case rest(Sides<Int?>)
  }

  // What stands on the two sides of a line: a new line has no before, a gone line no after.
  public enum Sides<Value: Equatable & Sendable>: Equatable, Sendable {
    case changed(from: Value, to: Value), same(Value), new(Value), gone(Value)

    public init(from before: Value, to after: Value) { self = before == after ? .same(after) : .changed(from: before, to: after) }

    init?(before: Value?, after: Value?) {
      switch (before, after) {
      case (let before?, let after?): self.init(from: before, to: after)
      case (nil, let after?): self = .new(after)
      case (let before?, nil): self = .gone(before)
      case (nil, nil): return nil
      }
    }

    public var before: Value? {
      switch self {
      case .changed(let before, _), .same(let before), .gone(let before): before
      case .new: nil
      }
    }
    public var after: Value? {
      switch self {
      case .changed(_, let after), .same(let after), .new(let after): after
      case .gone: nil
      }
    }

    // The sides read another way, and compared as they then read: a line whose loads round to one text did not change.
    public func map<Reading>(_ read: (Value) -> Reading) -> Sides<Reading> {
      switch self {
      case .changed(let before, let after): Sides<Reading>(from: read(before), to: read(after))
      case .same(let value): .same(read(value))
      case .new(let value): .new(read(value))
      case .gone(let value): .gone(read(value))
      }
    }
  }

  public struct Block: Equatable, Sendable {
    public let kind: Kind
    public let exerciseId: ID<Exercise>?
    public let fields: [Field]
  }

  public let blocks: [Block]
  public let unchanged: Int

  public init(_ proposal: Proposal, routine: Routine?, each: Set<ID<Exercise>> = []) {
    guard proposal.intent != "remove" else { self.init([], base: nil, names: nil, each: each); return }
    let pending = proposal.state == "pending"
    let names = Sides(before: proposal.baseName ?? (pending ? routine?.name : nil), after: proposal.proposedName)
    self.init(proposal.changes, base: pending ? routine?.entries : nil, names: names, each: each)
  }

  public init(_ proposal: WorkoutProposal, plan: SessionPlan?, each: Set<ID<Exercise>> = []) {
    self.init(proposal.changes, base: proposal.state == "pending" ? plan?.entries : nil, names: nil, each: each)
  }

  init(_ changes: [RoutineChange], base: [RoutineEntry]?, names: Sides<String>?, each: Set<ID<Exercise>>) {
    let moves = base.map { Self.moves(changes, base: $0) } ?? [:]
    var blocks: [Block] = []
    if let names, case .changed = names { blocks.append(Block(kind: .renamed, exerciseId: nil, fields: [.name(names)])) }
    var unchanged = 0
    for (index, change) in changes.enumerated() {
      let order = moves[index].map { [Field.order(Sides(from: $0.from, to: $0.to))] } ?? []
      let fields = Self.fields(before: change.before, after: change.after, each: each.contains(change.exerciseId))
      switch change.kind {
      case "kept" where order.isEmpty: unchanged += 1
      case "kept": blocks.append(Block(kind: .moved, exerciseId: change.exerciseId, fields: order))
      case "retargeted": blocks.append(Block(kind: .changed, exerciseId: change.exerciseId, fields: order + fields))
      case "removed": blocks.append(Block(kind: .removed, exerciseId: change.exerciseId, fields: fields))
      default: blocks.append(Block(kind: .added, exerciseId: change.exerciseId, fields: fields))
      }
    }
    let rank: [Kind] = [.renamed, .moved, .changed, .removed, .added]
    self.blocks = blocks.enumerated().sorted { a, b in
      let left = rank.firstIndex(of: a.element.kind)!, right = rank.firstIndex(of: b.element.kind)!
      return left != right ? left < right : a.offset < b.offset
    }.map(\.element)
    self.unchanged = unchanged
  }

  // A movement's targets, before and after, as lines: *Sets*, *Reps* and *Load* while every set is the same, one line per
  // set once they differ, *Target* when one side is open, and *Rest* when it changed. A side that is absent — an added or
  // a removed movement — leaves every line new or gone, its rest unsaid.
  public static func fields(before: EntryTargets?, after: EntryTargets?, each: Bool = false) -> [Field] {
    guard let targets = Sides(before: before, after: after) else { return [] }
    let sets = targets.map { $0.sets ?? [] }
    let sides = [sets.before, sets.after].compactMap(\.self)
    var lines: [Field] = []

    if sides.contains(where: \.isEmpty) {
      if sets != .same([]) { lines.append(.target(sets, each: each)) }
    } else if sides.allSatisfy(SetTarget.straight) {
      lines.append(.sets(sets.map(\.count)))
      lines.append(.reps(sets.map { $0[0].reps }))
      if sides.contains(where: { $0[0].weightKg != nil }) { lines.append(.load(sets.map { $0[0].weightKg }, each: each)) }
    } else {
      for index in 0..<sides.map(\.count).max()! {
        let set = { (sets: [SetTarget]?) in sets.flatMap { index < $0.count ? $0[index] : nil } }
        lines += Sides(before: set(sets.before), after: set(sets.after)).map { [.set(index + 1, $0, each: each)] } ?? []
      }
    }

    let rest = targets.map(\.restSeconds)
    if case .changed = rest { lines.append(.rest(rest)) }
    return lines
  }

  // The movements a pending proposal moves, by change index, each with its place in the base and in the proposal. A
  // movement whose place is the same in both never moved. Of the rest, one that crosses such a movement moved; of those
  // left, the longest run that keeps the base's order stands — of equal runs, the one whose places come first — and every
  // other one moved.
  static func moves(_ changes: [RoutineChange], base: [RoutineEntry]) -> [Int: (from: Int, to: Int)] {
    var unmatched = Array(base.indices)
    var retained: [(change: Int, from: Int, to: Int)] = []
    for (to, (index, change)) in changes.enumerated().filter({ $0.element.kind != "removed" }).enumerated() {
      guard ["kept", "retargeted"].contains(change.kind),
            let at = unmatched.firstIndex(where: { base[$0].exerciseId == change.exerciseId }) else { continue }
      retained.append((index, unmatched.remove(at: at), to))
    }
    let placed = retained.filter { $0.from == $0.to }, left = retained.filter { $0.from != $0.to }
    let kept = left.filter { line in placed.allSatisfy { (line.to < $0.to) == (line.from < $0.from) } }
    var longest = Array(repeating: 1, count: kept.count)
    for i in kept.indices.reversed() {
      for j in kept.indices where j > i && kept[j].from > kept[i].from { longest[i] = max(longest[i], longest[j] + 1) }
    }
    var standing = Set<Int>(), previous = -1, length = longest.max() ?? 0
    var start = 0
    while length > 0 {
      let next = kept.indices.filter { $0 >= start && kept[$0].from > previous && longest[$0] == length }.min { kept[$0].from < kept[$1].from }!
      standing.insert(kept[next].change); previous = kept[next].from; start = next + 1; length -= 1
    }
    var moves: [Int: (from: Int, to: Int)] = [:]
    for line in left where !standing.contains(line.change) { moves[line.change] = (line.from + 1, line.to + 1) }
    return moves
  }
}

// A line in the shared vectors' English. The app words a line itself, so its compiler does not see this one.
extension ProposalDiff.Field {
  package func english(in units: GymUnits) -> (label: String, sides: ProposalDiff.Sides<String>) {
    let ordinal = { (place: Int) in
      "\(place)" + ((11...13).contains(place % 100) ? "th" : [1: "st", 2: "nd", 3: "rd"][place % 10] ?? "th")
    }
    let reps = { (reps: Int?) in reps.map(String.init) ?? "Max" }
    let load = { (kg: Double, each: Bool) in Readout.weight(kg, units: units) + " " + units.rawValue + (each ? " each" : "") }
    let set = { (set: SetTarget, each: Bool) in
      set.weightKg.map { reps(set.reps) + " × " + load($0, each) } ?? reps(set.reps) + (set.reps == 1 ? " rep" : " reps")
    }

    switch self {
    case .name(let names): return ("Name", names)
    case .order(let places): return ("Order", places.map(ordinal))
    case .sets(let counts): return ("Sets", counts.map(String.init))
    case .reps(let targets): return ("Reps", targets.map(reps))
    case .load(let loads, let each): return ("Load", loads.map { $0.map { load($0, each) } ?? "Last time" })
    case .target(let targets, let each):
      return ("Target", targets.map { sets in
        guard let first = sets.first else { return "None" }
        guard SetTarget.straight(sets) else { return sets.map { set($0, each) }.joined(separator: ", ") }
        return "\(sets.count) × " + reps(first.reps) + (first.weightKg.map { " at " + load($0, each) } ?? "")
      })
    case .set(let number, let targets, let each): return ("Set \(number)", targets.map { set($0, each) })
    case .rest(let rests):
      return ("Rest", rests.map { seconds in
        guard let seconds else { return "Default" }
        return seconds >= 120 && seconds % 60 == 0 ? "\(seconds / 60) min" : "\(seconds) s"
      })
    }
  }
}

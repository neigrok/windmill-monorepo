import Foundation

// Where every row stands, each drawn at a height that eases toward its content's; nothing else decides a height.
nonisolated struct RowStack: Equatable, Sendable {
  struct Row: Equatable, Sendable {
    let id: String
    fileprivate(set) var content: CGFloat
    fileprivate(set) var isMeasured: Bool
    fileprivate(set) var growth: RowGrowth?

    var height: CGFloat { growth?.height ?? content }
  }

  struct Place: Equatable, Sendable {
    let y: CGFloat
    let height: CGFloat
  }

  static let estimate: CGFloat = 88

  let margin: CGFloat
  // Pixels in a point, which every height on the move is drawn in.
  let scale: CGFloat
  private(set) var rows: [Row] = []
  // Room a removed row still holds at the end while it closes.
  private var closing: RowGrowth?

  init(margin: CGFloat, scale: CGFloat) {
    self.margin = margin
    self.scale = scale
  }

  var isMoving: Bool { closing != nil || rows.contains { $0.growth != nil } }

  var height: CGFloat { rows.reduce(2 * margin) { $0 + $1.height } + (closing?.height ?? 0) }

  // Every row's place, in order.
  var places: [Place] {
    var y = margin
    return rows.map { row in
      defer { y += row.height }
      return Place(y: y, height: row.height)
    }
  }

  func rowIndex(_ id: String) -> Int? { rows.firstIndex { $0.id == id } }

  // Takes the rows as they are now, in order. Eased, a new row opens from nothing and a removed one closes at the end.
  mutating func arrange(_ ids: [String], eased: Bool) {
    let held = Dictionary(uniqueKeysWithValues: rows.map { ($0.id, $0) })
    let kept = Set(ids)
    let removed = rows.filter { !kept.contains($0.id) }.reduce(0) { $0 + $1.height }

    rows = ids.map { id in
      held[id] ?? Row(id: id, content: Self.estimate, isMeasured: false, growth: eased ? RowGrowth(from: 0, to: Self.estimate, scale: scale) : nil)
    }

    guard eased, removed > 0 else { return }
    closing = RowGrowth(from: (closing?.height ?? 0) + removed, to: 0, scale: scale)
  }

  // A row's content takes this height now. Eased, the row grows or shrinks to it from where it is drawn.
  mutating func measured(_ id: String, height: CGFloat, eased: Bool) {
    guard let index = rowIndex(id) else { return }
    let drawn = rows[index].height
    let changed = abs(rows[index].content - height) > 0.25 || !rows[index].isMeasured

    rows[index].content = height
    rows[index].isMeasured = true

    guard eased else {
      rows[index].growth = nil
      return
    }

    guard changed else { return }
    if rows[index].growth == nil { rows[index].growth = RowGrowth(from: drawn, to: height, scale: scale) } else { rows[index].growth?.retarget(height) }
  }

  // A row whose content changed out of sight keeps the height it had as its estimate, until it is measured again.
  mutating func outdate(_ id: String) {
    guard let index = rowIndex(id) else { return }
    rows[index].isMeasured = false
    rows[index].growth = nil
  }

  mutating func advance(by frame: TimeInterval) {
    for index in rows.indices {
      rows[index].growth?.advance(by: frame)
      if rows[index].growth?.isFinished == true { rows[index].growth = nil }
    }

    closing?.advance(by: frame)
    if closing?.isFinished == true { closing = nil }
  }

  // Every row takes its whole height at once.
  mutating func land() {
    for index in rows.indices { rows[index].growth = nil }
    closing = nil
  }
}

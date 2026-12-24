import Foundation

// Where every row stands, each drawn at a height that eases toward its content's; nothing else decides a height. A row knows where it
// begins, set again from the row that changed down, so the rows of a stretch are found without asking them all.
nonisolated struct RowStack: Equatable, Sendable {
  struct Row: Equatable, Sendable {
    let id: String
    fileprivate(set) var y: CGFloat = 0
    fileprivate(set) var content: CGFloat
    fileprivate(set) var isMeasured: Bool
    fileprivate(set) var growth: RowGrowth?

    var height: CGFloat { growth?.height ?? content }
    var end: CGFloat { y + height }
  }

  // What a block of an answer takes on average, its gap included: a taller guess leaves rows by the reader unmeasured.
  static let estimate: CGFloat = 56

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

  var height: CGFloat { (rows.last?.end ?? margin) + margin + (closing?.height ?? 0) }

  // The rows that stand anywhere between these heights.
  func rows(from top: CGFloat, to bottom: CGFloat) -> Range<Int> {
    let first = firstRow { $0.end > top }
    return first..<max(first, firstRow { $0.y >= bottom })
  }

  // The rows whose height a reader of this stretch could notice: all they see, and those that end within a screen of it. One that ends
  // further down moves nothing near them, however much it grows.
  func rowsInReach(from top: CGFloat, to bottom: CGFloat) -> Range<Int> {
    let screen = bottom - top
    let first = firstRow { $0.end > top - screen }
    return first..<max(first, firstRow { $0.y >= bottom }, firstRow { $0.end >= bottom + screen })
  }

  // Found by halving, for what holds of a row and of all under it.
  private func firstRow(where holds: (Row) -> Bool) -> Int {
    var stretch = rows.startIndex..<rows.endIndex
    while !stretch.isEmpty {
      let middle = stretch.lowerBound + stretch.count / 2
      stretch = holds(rows[middle]) ? stretch.lowerBound..<middle : middle + 1..<stretch.upperBound
    }
    return stretch.lowerBound
  }

  private mutating func place(from first: Int) {
    var y = first == 0 ? margin : rows[first - 1].end
    for index in first..<rows.count {
      rows[index].y = y
      y = rows[index].end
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
    place(from: 0)

    guard eased, removed > 0 else { return }
    closing = RowGrowth(from: (closing?.height ?? 0) + removed, to: 0, scale: scale)
  }

  // A row's content takes this height now. Eased, the row grows or shrinks to it from where it is drawn.
  mutating func measured(_ id: String, height: CGFloat, eased: Bool) {
    guard let index = rowIndex(id) else { return }
    defer { place(from: index) }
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
    place(from: index)
  }

  mutating func advance(by frame: TimeInterval) {
    if let first = rows.firstIndex(where: { $0.growth != nil }) {
      for index in first..<rows.count {
        rows[index].growth?.advance(by: frame)
        if rows[index].growth?.isFinished == true { rows[index].growth = nil }
      }
      place(from: first)
    }

    closing?.advance(by: frame)
    if closing?.isFinished == true { closing = nil }
  }

  // Every row takes its whole height at once.
  mutating func land() {
    for index in rows.indices { rows[index].growth = nil }
    place(from: 0)
    closing = nil
  }
}

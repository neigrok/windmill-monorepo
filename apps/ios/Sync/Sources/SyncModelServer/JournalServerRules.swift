import SyncCore

// Journal's binding (engine.md Appendix A.3): the engine writes a page's text and ratings itself, and the product judges
// the day alone.
public struct JournalServerRules: ServerRules {
  static let dayMs: Int64 = 86_400_000

  public init() {}

  public var revisionsKept: RevisionsKept {
    .budget(latestPerField: 10, latestPerScope: 500, bytesPerScope: 8_388_608, ageMs: 90 * Self.dayMs)
  }

  public func check(_ changes: [RecordChange], in context: inout RuleContext) throws(Refusal) -> [PlannedDelta] {
    let days = context.deltas.filter { $0.key.type == "page" }.map(\.key.id.description)
    guard days.allSatisfy(Self.isCalendarDay) else { throw Refusal(.invalid) }
    return []
  }

  public static func isCalendarDay(_ day: String) -> Bool {
    let parts = day.split(separator: "-").compactMap { Int($0) }
    guard parts.count == 3 else { return false }

    let year = parts[0]
    let month = parts[1]
    let date = parts[2]
    let isLeap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
    let lengths = [31, isLeap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    return year >= 1 && (1...12).contains(month) && date >= 1 && date <= lengths[month - 1]
  }
}

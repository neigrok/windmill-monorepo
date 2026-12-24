import SyncCore

// A superseded text head, kept under its rev (§2.2, §6.11 step 4).
public struct Revision: Sendable, Hashable, Comparable {
  public let key: RecordKey
  public let field: String
  public let rev: Int64
  public let text: String
  public let archivedAt: Int64

  public init(key: RecordKey, field: String, rev: Int64, text: String, archivedAt: Int64) {
    self.key = key
    self.field = field
    self.rev = rev
    self.text = text
    self.archivedAt = archivedAt
  }

  init(json: JSON) throws {
    let object = try json.asObject()
    try object.expectKeys(required: ["t", "id", "field", "rev", "text", "archivedAt"])
    self.init(
      key: RecordKey(try object.member("t").asString(), try RecordID(json: object.member("id"))),
      field: try object.member("field").asString(), rev: try object.member("rev").asInteger(),
      text: try object.member("text").asString(), archivedAt: try object.member("archivedAt").asInteger())
  }

  var json: JSON {
    [
      "t": .string(key.type), "id": key.id.json, "field": .string(field), "rev": JSON(rev), "text": .string(text),
      "archivedAt": JSON(archivedAt),
    ]
  }

  public static func == (lhs: Revision, rhs: Revision) -> Bool { lhs.json == rhs.json }
  public func hash(into hasher: inout Hasher) { hasher.combine(json) }

  public static func < (lhs: Revision, rhs: Revision) -> Bool {
    if lhs.key != rhs.key { return lhs.key < rhs.key }
    if !lhs.field.utf8.elementsEqual(rhs.field.utf8) { return lhs.field.utf8.lexicographicallyPrecedes(rhs.field.utf8) }
    return lhs.rev < rhs.rev
  }
}

// Appendix A G6: the replaced texts a product keeps. Only an admission that replaces a text drops any.
public enum RevisionsKept: Sendable, Hashable {
  case latestPerField(Int)
  case budget(latestPerField: Int, latestPerScope: Int, bytesPerScope: Int, ageMs: Int64)

  // `held` as the admission leaves it, `replaced` among it.
  public func kept(of held: [Revision], replaced: [Revision], serverNow: Int64) -> [Revision] {
    guard !replaced.isEmpty else { return held }

    let touched = Set(replaced.map(FieldAddress.init))
    var counts: [FieldAddress: Int] = [:]
    let isPastField = { (revision: Revision, latest: Int) -> Bool in
      let field = FieldAddress(revision)
      guard touched.contains(field) else { return false }
      counts[field, default: 0] += 1
      return counts[field, default: 0] > latest
    }

    switch self {
    case .latestPerField(let latest):
      return held.sorted { $0.rev > $1.rev }.filter { !isPastField($0, latest) }
    case .budget(let latestPerField, let latestPerScope, let bytesPerScope, let ageMs):
      var count = 0
      var bytes = 0
      return held.sorted(by: Self.isNewer).filter { revision in
        guard !isPastField(revision, latestPerField) else { return false }

        count += 1
        bytes += revision.text.utf8.count
        return count <= latestPerScope && bytes <= bytesPerScope && revision.archivedAt >= serverNow - ageMs
      }
    }
  }

  // Of texts replaced at one time the highest rev is the newest, then the first by type, id and field.
  static func isNewer(_ one: Revision, _ other: Revision) -> Bool {
    if one.archivedAt != other.archivedAt { return one.archivedAt > other.archivedAt }
    if one.rev != other.rev { return one.rev > other.rev }
    return one < other
  }

  struct FieldAddress: Hashable {
    let key: RecordKey
    let field: [UInt8]

    init(_ revision: Revision) {
      key = revision.key
      field = Array(revision.field.utf8)
    }
  }
}

import Foundation
import SyncAPI
import SyncCore
import SyncReplica

// The golden corpora of engine.md §11.1: their places, the role of each file, and its vectors; and a vector's row as a
// product reads it.

public enum CorpusRole: String, Sendable, CaseIterable {
  case all, server, client
}

public struct CorpusFile: Sendable, Hashable, CustomStringConvertible {
  public let path: String
  public let role: CorpusRole

  public var directory: String {
    path.contains("/") ? String(path.prefix { $0 != "/" }) : "."
  }

  public var description: String { "\(path) (\(role.rawValue))" }
}

public struct CorpusVector: Sendable, CustomStringConvertible {
  public let file: String
  public let name: String
  public let input: JSON
  public let expect: JSON

  public var description: String { "\(file) · \(name)" }
}

public enum CorpusError: Error, CustomStringConvertible {
  case notFound
  case unclassified(String)
  case malformed(file: String, reason: String)

  public var description: String {
    switch self {
    case .notFound: "no packages/api-contract above this file; set WINDMILL_API_CONTRACT"
    case .unclassified(let path): "\(path) has no role in Corpus.roles"
    case .malformed(let file, let reason): "\(file): \(reason)"
    }
  }
}

// The engine's corpus, `sync/corpus`, and each product's beside its registry, `<product>/sync/corpus`, whose files are named
// under the product: `gym/admit.json`.
public enum Corpus {
  static let products = ["gym", "journal", "roadmap"]

  // The corpora's role tables: a directory entry ends in "/"; a file's own entry wins over its directory's.
  public static let roles: [(entry: String, role: CorpusRole)] = [
    ("constants.json", .all), ("stamp/", .all), ("hlc/tick.json", .all), ("hlc/observe.json", .all), ("jcs/", .all),
    ("join/", .all), ("derive/", .all), ("registry/", .all), ("identity/seeded.json", .all), ("digest/", .all), ("text/", .all),
    ("protocol/", .all),
    ("identity/table.json", .server), ("admit/", .server), ("text/merge.json", .server), ("envelope/", .server),
    ("push/serve.json", .server), ("push/response-bound.json", .server), ("pull/serve.json", .server), ("pull/hello.json", .server),
    ("live/death.json", .server), ("machine/scope.json", .server),
    ("gym/admit.json", .server), ("roadmap/admit.json", .server),
    ("journal/admit.json", .server), ("journal/hello.json", .server), ("journal/revisions.json", .server),
    ("hlc/offset.json", .client), ("hlc/jump.json", .client), ("fracindex/", .client), ("view/", .client), ("commit/", .client),
    ("hold/", .client), ("refusal/", .client), ("write/", .client), ("refs/", .client), ("lineage/", .client), ("undo/", .client),
    ("pull/pages.json", .client), ("machine/intent.json", .client), ("machine/replica.json", .client),
    ("journal/client.json", .client), ("roadmap/client.json", .client),
  ]

  // The engine's client files written in the client-step language (corpus/README.md "Client steps").
  public static let clientStepFiles = [
    "commit/acts.json", "commit/deltas.json", "commit/grouping.json", "commit/guards.json", "commit/ids.json", "commit/retire.json",
    "commit/throws.json", "commit/supersede.json", "hold/release.json", "hold/undo.json", "refusal/base-unknown.json", "refusal/fold.json",
    "refusal/restamp.json", "refusal/transport.json", "write/map.json", "write/references.json", "write/scoped-predictions.json",
    "undo/journal.json", "undo/restore.json", "lineage/signin.json", "lineage/signout.json", "lineage/start.json", "pull/pages.json",
    "view/declared.json",
  ]

  public static func role(of path: String) -> CorpusRole? {
    roles.first { $0.entry == path }?.role ?? roles.first { $0.entry.hasSuffix("/") && path.hasPrefix($0.entry) }?.role
  }

  // `packages/api-contract`, above this file or where the environment names it.
  public static func contract() throws -> URL {
    if let override = ProcessInfo.processInfo.environment["WINDMILL_API_CONTRACT"] {
      return URL(fileURLWithPath: override, isDirectory: true)
    }
    var directory = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    while directory.path != "/" {
      let candidate = directory.appendingPathComponent("packages/api-contract", isDirectory: true)
      if FileManager.default.fileExists(atPath: candidate.path) { return candidate }
      directory = directory.deletingLastPathComponent()
    }
    throw CorpusError.notFound
  }

  // A product's registry file, or the probe's.
  public static func registryFile(_ name: String) throws -> JSON {
    let path = products.contains(name) ? "\(name)/sync/\(name).registry.json" : "sync/\(name).registry.json"
    let file = try contract().appendingPathComponent(path)
    return try JSON(parsing: [UInt8](Data(contentsOf: file)))
  }

  // The test-only product the engine's corpus is written against.
  public static func probeRegistry() throws -> Registry {
    try Registry(json: registryFile("probe"))
  }

  public static func paths() throws -> [String] {
    let engine = try paths(in: "sync/corpus")
    let owned = try products.flatMap { product in try paths(in: "\(product)/sync/corpus").map { "\(product)/\($0)" } }
    return (engine + owned).sorted()
  }

  static func paths(in directory: String) throws -> [String] {
    let root = try contract().appendingPathComponent(directory, isDirectory: true).standardizedFileURL
    guard let walk = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { throw CorpusError.notFound }
    return walk.compactMap { $0 as? URL }
      .filter { ["json", "jsonl"].contains($0.pathExtension) }
      .map { String($0.standardizedFileURL.path.dropFirst(root.path.count + 1)) }
  }

  public static func files() throws -> [CorpusFile] {
    try paths().map { path in
      guard let role = role(of: path) else { throw CorpusError.unclassified(path) }
      return CorpusFile(path: path, role: role)
    }
  }

  // A `.json` file is its vectors; `constants.json` and each `.jsonl` transcript are one vector each.
  public static func vectors(in file: CorpusFile) throws -> [CorpusVector] {
    let product = products.first { file.path.hasPrefix("\($0)/") }
    let path = product.map { "\($0)/sync/corpus/\(file.path.dropFirst($0.count + 1))" } ?? "sync/corpus/\(file.path)"
    let bytes = [UInt8](try Data(contentsOf: try contract().appendingPathComponent(path)))
    if file.path.hasSuffix(".jsonl") {
      let lines = try bytes.split(separator: UInt8(ascii: "\n")).map { try JSON(parsing: Array($0)) }
      return [CorpusVector(file: file.path, name: "transcript", input: .array(lines), expect: .null)]
    }
    let document = try JSON(parsing: bytes)
    guard case .array(let entries) = document else {
      return [CorpusVector(file: file.path, name: "the whole file", input: .null, expect: document)]
    }
    return try entries.map { entry in
      let vector = try entry.asObject()
      try vector.expectKeys(required: ["name", "input", "expect"])
      return CorpusVector(file: file.path, name: try vector.member("name").asString(), input: try vector.member("input"),
                          expect: try vector.member("expect"))
    }
  }
}

// A confirmed row no outbox entry touches, as the engine's readers hand it to a product (§7.6): visible by the
// registry's rule, nothing pending or held. A product's tests build a vector's records with it.
extension Record {
  public init(confirmed row: Row, registry: Registry) {
    self.init(
      type: row.key.type, id: row.key.id, life: row.lattice.life, born: row.lattice.born, values: row.lattice.fields.mapValues(\.value),
      stamps: row.lattice.fields.mapValues(\.stamp), texts: row.texts.mapValues { TextValue(text: $0.text, merged: $0.merged, pending: false) },
      serials: row.serials, seq: row.seq, rc: row.rc, ru: row.ru, isVisible: Visibility.of(row, registry: registry), isPending: false,
      isHeld: false)
  }
}

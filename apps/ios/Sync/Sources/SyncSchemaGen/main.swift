import Foundation
import SyncCore

// `swift run SyncSchemaGen` regenerates every schema target (Sources/SyncSchema, Sources/RoadmapSchema) from its
// contract's composition.json; `--check` refuses stale sources.

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments == [] || arguments == ["--check"] else {
  print("usage: swift run SyncSchemaGen [--check]")
  exit(2)
}
let checking = arguments == ["--check"]
let package = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
let files = FileManager.default

do {
  var root = package
  while !files.fileExists(atPath: root.appendingPathComponent(SchemaTarget.shared.contract).path) {
    guard root.path != "/" else { throw GenerationError(description: "no \(SchemaTarget.shared.contract) above \(package.path)") }
    root.deleteLastPathComponent()
  }

  var staleTargets: [String] = []
  for schema in SchemaTarget.all {
    let target = package.appendingPathComponent("Sources/\(schema.name)")
    let contract = root.appendingPathComponent(schema.contract)
    let composition = try Composition(json: JSON(parsing: [UInt8](Data(contentsOf: contract.appendingPathComponent("composition.json")))))
    let registries = try composition.registries.map { name in
      RegistryFile(name: name, json: try JSON(parsing: [UInt8](Data(contentsOf: contract.appendingPathComponent(name)))))
    }
    let generated = try SchemaSources.files(from: registries, composition: composition, target: schema)

    let present = files.fileExists(atPath: target.path) ? try files.contentsOfDirectory(atPath: target.path) : []
    let existing = try Dictionary(uniqueKeysWithValues: present.filter { $0.hasSuffix(".swift") }
      .map { name in (name, [UInt8](try Data(contentsOf: target.appendingPathComponent(name)))) })
    let stale = SchemaSources.stale(generated, existing: existing)

    if checking {
      if !stale.isEmpty { staleTargets.append("Sources/\(schema.name) (\(stale.joined(separator: ", ")))") }
      continue
    }
    try files.createDirectory(at: target, withIntermediateDirectories: true)
    for file in generated where stale.contains(file.name) {
      try file.text.write(to: target.appendingPathComponent(file.name), atomically: true, encoding: .utf8)
    }
    for name in stale where !generated.contains(where: { $0.name == name }) {
      try files.removeItem(at: target.appendingPathComponent(name))
    }
    print(stale.isEmpty ? "Sources/\(schema.name) is current" : "wrote Sources/\(schema.name): \(stale.joined(separator: ", "))")
  }

  if checking {
    guard staleTargets.isEmpty else {
      print("\(staleTargets.joined(separator: "; ")) stale: run swift run SyncSchemaGen")
      exit(1)
    }
    print(SchemaTarget.all.map { "Sources/\($0.name)" }.joined(separator: " and ") + " are current")
  }
} catch {
  print("SyncSchemaGen: \(error)")
  exit(1)
}

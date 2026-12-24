import Foundation
import SyncCore

// `swift run SyncSchemaGen` regenerates Sources/SyncSchema from the products' registries; `--check` refuses stale sources.

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments == [] || arguments == ["--check"] else {
  print("usage: swift run SyncSchemaGen [--check]")
  exit(2)
}
let package = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
let files = FileManager.default

do {
  let contract = "packages/api-contract"
  var root = package
  while !files.fileExists(atPath: root.appendingPathComponent(contract).path) {
    guard root.path != "/" else { throw GenerationError(description: "no \(contract) above \(package.path)") }
    root.deleteLastPathComponent()
  }

  let registries = try ["gym", "journal", "roadmap"].map { product in
    let path = "\(contract)/\(product)/sync/\(product).registry.json"
    return RegistryFile(path: path, json: try JSON(parsing: [UInt8](Data(contentsOf: root.appendingPathComponent(path)))))
  }
  let generated = try SchemaSources.files(from: registries)

  let target = package.appendingPathComponent("Sources/SyncSchema")
  let present = files.fileExists(atPath: target.path) ? try files.contentsOfDirectory(atPath: target.path) : []
  let sources = present.filter { $0.hasSuffix(".swift") }
  let existing = try Dictionary(uniqueKeysWithValues: sources.map { name in
    (name, [UInt8](try Data(contentsOf: target.appendingPathComponent(name))))
  })
  let stale = SchemaSources.stale(generated, existing: existing)

  if stale.isEmpty {
    print("Sources/SyncSchema is current")
    exit(0)
  }

  if arguments == ["--check"] {
    print("Sources/SyncSchema is stale (\(stale.joined(separator: ", "))): run swift run SyncSchemaGen")
    exit(1)
  }

  try files.createDirectory(at: target, withIntermediateDirectories: true)
  for file in generated where stale.contains(file.name) {
    try file.text.write(to: target.appendingPathComponent(file.name), atomically: true, encoding: .utf8)
  }
  for name in stale where !generated.contains(where: { $0.name == name }) {
    try files.removeItem(at: target.appendingPathComponent(name))
  }
  print("wrote Sources/SyncSchema: \(stale.joined(separator: ", "))")
} catch {
  print("SyncSchemaGen: \(error)")
  exit(1)
}

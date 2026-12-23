import Foundation
import SyncCore

// `swift run CatalogGen` rewrites every source of `GeneratedSources` from its contract file; `--check` refuses a stale one.

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments == [] || arguments == ["--check"] else {
  print("usage: swift run CatalogGen [--check]")
  exit(2)
}
let checking = arguments == ["--check"]
let files = FileManager.default

do {
  let anchor = GeneratedSources.all[0].contractFile
  var root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
  while !files.fileExists(atPath: root.appendingPathComponent(anchor).path) {
    guard root.path != "/" else { throw GenerationError(description: "no \(anchor) above \(#filePath)") }
    root.deleteLastPathComponent()
  }
  var stale = false
  for source in GeneratedSources.all {
    let contract = try JSON(parsing: [UInt8](Data(contentsOf: root.appendingPathComponent(source.contractFile))))
    let generated = try source.text(from: contract)
    let target = root.appendingPathComponent(source.generatedFile)
    let existing = files.fileExists(atPath: target.path) ? [UInt8](try Data(contentsOf: target)) : []
    let current = existing == Array(generated.utf8)
    if checking {
      print(current ? "\(source.generatedFile) is current" : "\(source.generatedFile) is stale: run swift run CatalogGen")
      stale = stale || !current
      continue
    }
    if !current { try generated.write(to: target, atomically: true, encoding: .utf8) }
    print(current ? "\(source.generatedFile) is current" : "wrote \(source.generatedFile)")
  }
  exit(stale ? 1 : 0)
} catch {
  print("CatalogGen: \(error)")
  exit(1)
}

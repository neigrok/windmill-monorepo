import SyncCore

// A checked-in Swift source written from one contract file, both paths from the repository's root; main.swift does the I/O.
protocol GeneratedSource: Sendable {
  var contractFile: String { get }
  var generatedFile: String { get }

  func text(from contract: JSON) throws -> String
}

extension GeneratedSource {
  static func unwrap<T>(_ body: @autoclosure () throws -> T, _ what: String) throws -> T {
    do { return try body() } catch { throw GenerationError(description: "\(what): \(error)") }
  }
}

enum GeneratedSources {
  static let all: [any GeneratedSource] = CatalogSource.all + [MovementsSource()]
}

struct GenerationError: Error, CustomStringConvertible {
  let description: String
}

// A JSON value as a Swift literal of SyncCore's JSON, as SyncSchemaGen writes a registry.
enum SwiftLiteral {
  static let width = 120

  // On the line it starts on when it fits the width with the comma after it, otherwise one member per line.
  static func render(_ json: JSON, indent: Int, column: Int) -> String {
    let inline = self.inline(json)
    guard column + inline.count + 1 > width, let members = members(of: json) else { return inline }
    let pad = String(repeating: " ", count: indent + 2)
    let lines = members.map { member in
      let label = member.key.map { "\(string($0)): " } ?? ""
      return pad + label + render(member.value, indent: indent + 2, column: pad.count + label.count) + ","
    }
    return "[\n" + lines.joined(separator: "\n") + "\n" + String(repeating: " ", count: indent) + "]"
  }

  static func inline(_ json: JSON) -> String {
    switch json {
    case .null: return ".null"
    case .bool(let flag): return flag ? "true" : "false"
    case .number(let number): return self.number(number)
    case .string(let text): return string(text)
    case .array(let items): return "[" + items.map(inline).joined(separator: ", ") + "]"
    case .object(let object):
      guard !object.isEmpty else { return "[:]" }
      return "[" + object.members.map { "\(string($0.key)): \(inline($0.value))" }.joined(separator: ", ") + "]"
    }
  }

  static func members(of json: JSON) -> [(key: String?, value: JSON)]? {
    switch json {
    case .array(let items) where !items.isEmpty: items.map { (key: nil, value: $0) }
    case .object(let object) where !object.isEmpty: object.members.map { (key: $0.key, value: $0.value) }
    default: nil
    }
  }

  // A safe integer is an integer literal; any other number a float literal, which Swift rounds to the same double.
  static func number(_ number: JSON.Number) -> String {
    let text = number.description
    if number.value.rounded() == number.value && number.value.magnitude <= Double(JSON.maxSafeInteger) { return text }
    return text.contains { $0 == "." || $0 == "e" } ? text : text + ".0"
  }

  // A string literal holding exactly the text's scalars: printable ASCII as itself, every other scalar escaped.
  static func string(_ text: String) -> String {
    var literal = "\""
    for scalar in text.unicodeScalars {
      switch scalar {
      case "\"": literal += "\\\""
      case "\\": literal += "\\\\"
      case " "..."~": literal.unicodeScalars.append(scalar)
      default: literal += "\\u{\(String(scalar.value, radix: 16, uppercase: true))}"
      }
    }
    return literal + "\""
  }
}

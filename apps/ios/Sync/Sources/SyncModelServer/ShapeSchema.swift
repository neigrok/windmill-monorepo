import SyncCore

// A JSON Schema as the server's admission reads one (backend/platform/adapters/json/JsonSchema.h): `$ref` into the
// schema's `$defs`, anyOf, type, enum, a string's length in UTF-8 bytes and its pattern, a number's bounds and multipleOf,
// an array's items, their count and uniqueItems, an object's required members, its properties and whether it is closed.
// Every other keyword is ignored. A pattern matches anywhere in the text, as ECMAScript's does, `$` at its end alone.
public struct ShapeSchema: Sendable {
  static let definitions = "#/$defs/"

  public let json: JSON

  public init(_ json: JSON) {
    self.json = json
  }

  public func admits(_ value: JSON) -> Bool {
    admits(value, as: json)
  }

  func admits(_ value: JSON, as schema: JSON) -> Bool {
    guard case .object(let rules) = schema else { return true }
    if case .string(let ref)? = rules["$ref"] {
      guard ref.hasPrefix(Self.definitions), let target = json["$defs"]?[String(ref.dropFirst(Self.definitions.count))],
            case .object = target, admits(value, as: target) else { return false }
    }
    if case .array(let branches)? = rules["anyOf"], !branches.contains(where: { admits(value, as: $0) }) { return false }
    if let type = rules["type"], !Self.typed(value, type) { return false }
    if case .array(let allowed)? = rules["enum"], !allowed.contains(value) { return false }
    switch value {
    case .string(let text):
      let bytes = Double(text.utf8.count)
      if let least = Self.number(rules["minLength"]), bytes < least { return false }
      if let most = Self.number(rules["maxLength"]), bytes > most { return false }
      guard case .string(let pattern)? = rules["pattern"] else { return true }
      guard let regex = try? Regex(pattern).matchingSemantics(.unicodeScalar) else { return false }
      return text.contains(regex)
    case .number(let number):
      if let least = Self.number(rules["minimum"]), number.value < least { return false }
      if let most = Self.number(rules["maximum"]), number.value > most { return false }
      guard let step = Self.number(rules["multipleOf"]), step > 0 else { return true }
      let quotient = number.value / step
      return (quotient - quotient.rounded()).magnitude <= 1e-9
    case .array(let items):
      if let least = Self.number(rules["minItems"]), Double(items.count) < least { return false }
      if let most = Self.number(rules["maxItems"]), Double(items.count) > most { return false }
      if rules["uniqueItems"] == true, Set(items).count != items.count { return false }
      guard let item = rules["items"] else { return true }
      return items.allSatisfy { admits($0, as: item) }
    case .object(let members):
      let properties = rules["properties"]
      if case .array(let required)? = rules["required"] {
        for case .string(let name) in required where members[name] == nil { return false }
      }
      return members.members.allSatisfy { member in
        guard let property = properties?[member.key] else { return rules["additionalProperties"] != false }
        return admits(member.value, as: property)
      }
    case .null, .bool:
      return true
    }
  }

  // `type` as one name or a list of names, any of which the value takes: `number` is any number, `integer` one with no
  // fraction. A `type` that is neither admits every value.
  static func typed(_ value: JSON, _ type: JSON) -> Bool {
    switch type {
    case .string(let name): return named(value, name)
    case .array(let names): return names.contains { if case .string(let name) = $0 { named(value, name) } else { false } }
    default: return true
    }
  }

  static func named(_ value: JSON, _ name: String) -> Bool {
    switch (name, value) {
    case ("integer", .number(let number)): number.value.rounded(.down) == number.value
    case ("number", .number), ("string", .string), ("boolean", .bool), ("null", .null), ("array", .array), ("object", .object): true
    default: false
    }
  }

  static func number(_ json: JSON?) -> Double? {
    guard case .number(let number)? = json else { return nil }
    return number.value
  }
}

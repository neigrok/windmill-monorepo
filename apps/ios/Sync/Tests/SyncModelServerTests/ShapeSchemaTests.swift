import SyncCore
import Testing

@testable import SyncModelServer

// The JSON Schema subset admission reads, keyword by keyword, as backend/platform/adapters/json/JsonSchema.h reads it: each
// schema with a value it admits and one it refuses.
struct ShapeSchemaTests {
  @Test(arguments: [
    ("a definition by $ref", ["$defs": ["id": ["type": "string"]], "$ref": "#/$defs/id"], "a", 1),
    ("a $ref naming no definition admits nothing", ["$ref": "#/$defs/absent"], nil, "a"),
    ("anyOf", ["anyOf": [["type": "string"], ["type": "integer"]]], 3, true),
    ("a type of several names", ["type": ["string", "null"]], .null, 1),
    ("an integer has no fraction", ["type": "integer"], 2, 2.5),
    ("a number", ["type": "number"], 2.5, "2.5"),
    ("enum", ["enum": [true]], true, false),
    ("a string's bytes", ["minLength": 2, "maxLength": 2], "é", "a"),
    ("a pattern matches anywhere", ["pattern": "b"], "abc", "ac"),
    ("an anchored pattern's end is the text's", ["pattern": "^[a-z]{1,3}$"], "abc", "abc\n"),
    ("bounds", ["minimum": 1, "maximum": 9_007_199_254_740_991], 9_007_199_254_740_991, 0),
    ("multipleOf", ["multipleOf": 0.25], 1.75, 1.8),
    ("an array's count", ["minItems": 1, "maxItems": 1], [1], [1, 2]),
    ("uniqueItems", ["uniqueItems": true], [1, 2], [1, 1]),
    ("items", ["items": ["type": "integer"]], [1, 2], [1, "2"]),
    ("required", ["required": ["a"]], ["a": .null], ["b": 1]),
    ("a closed object", ["properties": ["a": [:]], "additionalProperties": false], ["a": 1], ["a": 1, "b": 2]),
    ("a property's own shape", ["properties": ["a": ["type": "string"]]], ["a": "x", "b": 2], ["a": 1]),
  ] as [(String, JSON, JSON?, JSON)])
  func aKeywordAdmitsWhatItsShapeHoldsAndNothingElse(_ named: String, schema: JSON, admitted: JSON?, refused: JSON) {
    let shapes = ShapeSchema(schema)
    #expect([admitted.map(shapes.admits), shapes.admits(refused)] == [admitted.map { _ in true }, false], "\(named)")
  }
}

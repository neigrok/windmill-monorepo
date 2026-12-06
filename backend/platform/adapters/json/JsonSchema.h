#pragma once

#include <json/json.h>

#include <map>
#include <optional>
#include <regex>
#include <string>

namespace wm {

// A JSON Schema, read once. It reads `$ref` into the schema's `$defs`, anyOf, type, enum, byte lengths, pattern, bounds,
// multipleOf, items and their counts, uniqueItems, required, properties and a closed object, and ignores every other
// keyword. Each pattern is compiled as the schema is read, never per value checked.
class JsonSchema {
public:
  // Throws std::invalid_argument for a schema whose `$ref`s and anyOf branches come back to a definition without
  // reading into the value, since its check would never end; and std::regex_error for a pattern that does not compile.
  explicit JsonSchema(Json::Value schema);

  // The first way `value` breaks the schema, named by its JSON path; nullopt when it takes the shape.
  std::optional<std::string> violation(const Json::Value& value) const;

private:
  std::optional<std::string> violation(const Json::Value& schema, const Json::Value& value, const std::string& path) const;

  Json::Value root_;
  std::map<std::string, std::regex> patterns_;
};

}

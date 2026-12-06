#pragma once

#include <json/json.h>

#include <optional>
#include <string>

namespace wm {

// The first way `value` breaks `schema`, named by its JSON path; nullopt when it takes the shape. It reads `$ref` into the
// schema's `$defs`, anyOf, type, enum, byte lengths, pattern, bounds, multipleOf, items and their counts, uniqueItems,
// required, properties and a closed object, and ignores every other keyword.
std::optional<std::string> schemaViolation(const Json::Value& schema, const Json::Value& value);

}

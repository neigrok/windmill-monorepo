#include "platform/adapters/json/JsonSchema.h"

#include "platform/adapters/json/JsonText.h"

#include <algorithm>
#include <cmath>
#include <functional>
#include <iterator>
#include <set>
#include <stdexcept>
#include <vector>

namespace wm {

namespace {

constexpr std::string_view kDefinitions = "#/$defs/";

std::string typeOf(const Json::Value& value) {
  if (value.isNull()) return "null";
  if (value.isBool()) return "boolean";
  if (value.isString()) return "string";
  if (value.isArray()) return "array";
  if (value.isObject()) return "object";
  if (value.isIntegral()) return "integer";
  return "number";
}

bool typeAdmits(const std::string& declared, const Json::Value& value) {
  if (declared == "number") return value.isNumeric();
  if (declared == "integer") return value.isNumeric() && std::floor(value.asDouble()) == value.asDouble();
  return typeOf(value) == declared;
}

bool typeAllowed(const Json::Value& type, const Json::Value& value) {
  if (type.isString()) return typeAdmits(type.asString(), value);
  if (!type.isArray()) return true;
  for (const Json::Value& one : type)
    if (one.isString() && typeAdmits(one.asString(), value)) return true;
  return false;
}

std::string at(const std::string& path) { return path.empty() ? "the input" : path; }

std::string join(const std::string& path, const std::string& key) { return path.empty() ? key : path + "." + key; }

// `schema` and every schema a check of it reads beneath it, through anyOf, items and properties; never through `$ref`.
void eachSchema(const Json::Value& schema, const std::function<void(const Json::Value&)>& visit) {
  if (!schema.isObject()) return;
  visit(schema);
  if (schema["anyOf"].isArray())
    for (const Json::Value& branch : schema["anyOf"]) eachSchema(branch, visit);
  if (schema.isMember("items")) eachSchema(schema["items"], visit);
  if (schema["properties"].isObject())
    for (const Json::Value& property : schema["properties"]) eachSchema(property, visit);
}

// The definitions a check of `schema` reads the value itself through: its `$ref` and its anyOf branches'.
std::vector<std::string> sameValueReferences(const Json::Value& schema) {
  std::vector<std::string> names;
  if (!schema.isObject()) return names;
  if (schema["$ref"].isString() && schema["$ref"].asString().starts_with(kDefinitions))
    names.push_back(schema["$ref"].asString().substr(kDefinitions.size()));
  if (schema["anyOf"].isArray())
    for (const Json::Value& branch : schema["anyOf"]) std::ranges::copy(sameValueReferences(branch), std::back_inserter(names));
  return names;
}

// Throws once a chain of same-value references from `name` comes back to a definition on `path`.
void refuseLoopsFrom(const Json::Value& definitions, const std::string& name, std::vector<std::string>& path,
                     std::set<std::string>& settled) {
  if (std::ranges::find(path, name) != path.end())
    throw std::invalid_argument(std::string(kDefinitions) + name + " refers back to itself");
  if (settled.contains(name) || !definitions.isMember(name)) return;
  path.push_back(name);
  for (const std::string& next : sameValueReferences(definitions[name])) refuseLoopsFrom(definitions, next, path, settled);
  path.pop_back();
  settled.insert(name);
}

}

JsonSchema::JsonSchema(Json::Value schema) : root_(std::move(schema)) {
  const Json::Value& root = root_;
  const Json::Value& definitions = root["$defs"];
  const auto compile = [this](const Json::Value& one) {
    if (one["pattern"].isString()) patterns_.try_emplace(one["pattern"].asString(), one["pattern"].asString());
  };
  eachSchema(root, compile);
  if (!definitions.isObject()) return;
  std::set<std::string> settled;
  for (const std::string& name : definitions.getMemberNames()) {
    eachSchema(definitions[name], compile);
    std::vector<std::string> path;
    refuseLoopsFrom(definitions, name, path, settled);
  }
}

std::optional<std::string> JsonSchema::violation(const Json::Value& value) const { return violation(root_, value, ""); }

std::optional<std::string> JsonSchema::violation(const Json::Value& schema, const Json::Value& value, const std::string& path) const {
  if (!schema.isObject()) return std::nullopt;
  if (schema["$ref"].isString()) {
    const std::string ref = schema["$ref"].asString();
    const Json::Value& target = ref.starts_with(kDefinitions) ? root_["$defs"][ref.substr(kDefinitions.size())] : Json::Value::nullSingleton();
    if (!target.isObject()) return at(path) + " names no definition " + ref;
    if (const auto bad = violation(target, value, path)) return bad;
  }
  if (schema["anyOf"].isArray()) {
    bool matched = false;
    for (const Json::Value& branch : schema["anyOf"]) matched = matched || !violation(branch, value, path);
    if (!matched) return at(path) + " takes none of its " + std::to_string(schema["anyOf"].size()) + " shapes";
  }
  if (schema.isMember("type") && !typeAllowed(schema["type"], value))
    return at(path) + " must be " + dump(schema["type"]) + ", not " + typeOf(value);
  if (schema["enum"].isArray()) {
    bool listed = false;
    for (const Json::Value& allowed : schema["enum"]) listed = listed || allowed == value;
    if (!listed) return at(path) + " must be one of " + dump(schema["enum"]);
  }
  if (value.isString()) {
    const std::size_t length = value.asString().size();
    if (schema["minLength"].isNumeric() && length < schema["minLength"].asUInt64())
      return at(path) + " is shorter than " + dump(schema["minLength"]);
    if (schema["maxLength"].isNumeric() && length > schema["maxLength"].asUInt64())
      return at(path) + " is longer than " + dump(schema["maxLength"]);
    if (schema["pattern"].isString() && !std::regex_search(value.asString(), patterns_.at(schema["pattern"].asString())))
      return at(path) + " does not match " + schema["pattern"].asString();
  }
  if (value.isNumeric()) {
    const double number = value.asDouble();
    if (schema["minimum"].isNumeric() && number < schema["minimum"].asDouble())
      return at(path) + " is below " + dump(schema["minimum"]);
    if (schema["maximum"].isNumeric() && number > schema["maximum"].asDouble())
      return at(path) + " is above " + dump(schema["maximum"]);
    if (schema["multipleOf"].isNumeric() && schema["multipleOf"].asDouble() > 0) {
      const double quotient = number / schema["multipleOf"].asDouble();
      if (std::fabs(quotient - std::round(quotient)) > 1e-9) return at(path) + " is not a multiple of " + dump(schema["multipleOf"]);
    }
  }
  if (value.isArray()) {
    if (schema["minItems"].isNumeric() && value.size() < schema["minItems"].asUInt64())
      return at(path) + " holds fewer than " + dump(schema["minItems"]) + " items";
    if (schema["maxItems"].isNumeric() && value.size() > schema["maxItems"].asUInt64())
      return at(path) + " holds more than " + dump(schema["maxItems"]) + " items";
    if (schema["uniqueItems"].isBool() && schema["uniqueItems"].asBool()) {
      std::set<std::string> seen;
      for (const Json::Value& item : value)
        if (!seen.insert(dump(item)).second) return at(path) + " repeats an item";
    }
    if (schema.isMember("items"))
      for (Json::ArrayIndex index = 0; index < value.size(); ++index)
        if (const auto bad = violation(schema["items"], value[index], path + "[" + std::to_string(index) + "]")) return bad;
  }
  if (value.isObject()) {
    const Json::Value& properties = schema["properties"];
    const bool closed = schema["additionalProperties"].isBool() && !schema["additionalProperties"].asBool();
    for (const Json::Value& required : schema["required"])
      if (required.isString() && !value.isMember(required.asString()))
        return at(path) + " is missing " + required.asString();
    for (const std::string& key : value.getMemberNames()) {
      if (!properties.isMember(key)) {
        if (closed) return at(path) + " does not take " + key;
        continue;
      }
      if (const auto bad = violation(properties[key], value[key], join(path, key))) return bad;
    }
  }
  return std::nullopt;
}

}

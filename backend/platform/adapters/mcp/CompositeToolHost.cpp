#include "platform/adapters/mcp/CompositeToolHost.h"
#include "platform/application/WriteObservation.h"

#include <algorithm>
#include <optional>
#include <stdexcept>
#include <utility>

namespace wm {

namespace {

// The properties an object schema declares, comma-joined — what a refusal offers instead of the key
// it rejected.
std::string declaredKeys(const Json::Value& schema) {
  std::string out;
  for (const std::string& property : schema["properties"].getMemberNames()) {
    if (!out.empty()) out += ", ";
    out += property;
  }
  return out.empty() ? "no arguments" : out;
}

// Every object the schema closes is checked against its `properties`, every array's items are
// walked, and the offending key is named by its JSON path (`nodes[3].deleted`) rather than dropped.
// An object the schema leaves open, and a value of a shape the schema does not describe, pass
// through untouched — the tool answers those itself, naming the type.
std::optional<std::string> undeclaredKey(const Json::Value& schema, const Json::Value& value,
                                         const std::string& path) {
  if (value.isObject()) {
    const Json::Value& properties = schema["properties"];
    const bool closed = schema["additionalProperties"].isBool() && !schema["additionalProperties"].asBool();
    for (const std::string& key : value.getMemberNames()) {
      const std::string here = path.empty() ? key : path + "." + key;
      if (!properties.isMember(key)) {
        if (!closed) continue;
        return "unknown argument \"" + here + "\". " + (path.empty() ? std::string("This tool") : path) +
               " takes: " + declaredKeys(schema) + ".";
      }
      if (std::optional<std::string> bad = undeclaredKey(properties[key], value[key], here)) return bad;
    }
    return std::nullopt;
  }
  if (value.isArray() && schema.isMember("items")) {
    for (Json::ArrayIndex i = 0; i < value.size(); ++i) {
      if (std::optional<std::string> bad =
              undeclaredKey(schema["items"], value[i], path + "[" + std::to_string(i) + "]"))
        return bad;
    }
  }
  return std::nullopt;
}

std::string toolReferences(const std::string& source, const std::map<std::string, std::string>& names) {
  std::string out;
  for (std::size_t begin = 0; begin < source.size();) {
    const unsigned char first = static_cast<unsigned char>(source[begin]);
    if (!std::isalnum(first) && first != '_') {
      out += source[begin++];
      continue;
    }
    std::size_t end = begin + 1;
    while (end < source.size() && (std::isalnum(static_cast<unsigned char>(source[end])) || source[end] == '_')) ++end;
    const std::string word = source.substr(begin, end - begin);
    const auto replacement = names.find(word);
    const bool explicitTool = word.find('_') != std::string::npos ||
        (begin > 0 && source[begin - 1] == '`') || (end < source.size() && source[end] == '(');
    out += replacement == names.end() || !explicitTool ? word : replacement->second;
    begin = end;
  }
  return out;
}

void describeCanonicalTools(Json::Value& schema, const std::map<std::string, std::string>& names) {
  if (!schema.isObject()) return;
  if (schema.isMember("description") && schema["description"].isString()) schema["description"] = toolReferences(schema["description"].asString(), names);
  for (const char* key : {"inputSchema", "outputSchema", "items", "additionalProperties", "propertyNames",
                          "contains", "not", "if", "then", "else"})
    if (schema.isMember(key)) describeCanonicalTools(schema[key], names);
  for (const char* key : {"properties", "patternProperties", "$defs", "definitions", "dependentSchemas"}) {
    if (!schema.isMember(key) || !schema[key].isObject()) continue;
    for (const std::string& child : schema[key].getMemberNames()) describeCanonicalTools(schema[key][child], names);
  }
  for (const char* key : {"allOf", "anyOf", "oneOf", "prefixItems"}) {
    if (!schema.isMember(key) || !schema[key].isArray()) continue;
    for (Json::Value& child : schema[key]) describeCanonicalTools(child, names);
  }
}

}

CompositeToolHost::CompositeToolHost(const std::vector<ToolModule>& modules) {
  std::map<std::string, std::vector<std::size_t>> localNames;
  for (const ToolModule& module : modules) {
    for (ToolDeclaration& declaration : module.host.declareTools()) {
      const std::string local = declaration.name();
      const std::string canonical = declaration.product + "_" + local;
      if (!byName_.emplace(canonical, tools_.size()).second)
        throw std::invalid_argument("two products declare the canonical MCP tool \"" + canonical + "\"");
      localNames[local].push_back(tools_.size());
      if (std::find(products_.begin(), products_.end(), declaration.product) == products_.end())
        products_.push_back(declaration.product);
      tools_.push_back(Registered{std::move(declaration), &module.host, canonical});
    }
  }
  for (const auto& [name, matches] : localNames) {
    if (byName_.count(name))
      throw std::invalid_argument("the MCP compatibility alias \"" + name + "\" collides with a canonical tool name");
    if (matches.size() != 1) continue;
    byName_.emplace(name, matches.front());
  }

  for (const ToolModule& module : modules) {
    const auto references = referencesFor(module.host);
    if (!module.instructions.empty()) {
      if (!instructions_.empty()) instructions_ += "\n\n";
      instructions_ += toolReferences(module.instructions, references);
    }
    for (ToolRetirement retirement : module.host.retiredTools()) {
      const std::string local = retirement.name;
      std::string product;
      for (const Registered& tool : tools_) {
        if (tool.host != &module.host) continue;
        if (product.empty()) product = tool.declaration.product;
        if (product != tool.declaration.product)
          throw std::invalid_argument("a module with retired MCP tools must own exactly one product");
      }
      if (product.empty()) throw std::invalid_argument("a module with retired MCP tools must declare its product");
      if (!retirement.replacement.empty()) {
        const auto replacement = byName_.find(product + "_" + retirement.replacement);
        if (replacement == byName_.end() || tools_[replacement->second].host != &module.host ||
            tools_[replacement->second].publicName != product + "_" + retirement.replacement)
          throw std::invalid_argument("the retired MCP tool \"" + local + "\" names \"" + retirement.replacement +
                                     "\" as its replacement, and its product does not declare that tool");
      }
      for (const std::string& name : {local, product + "_" + local}) {
        if (byName_.count(name) || localNames.count(name))
          throw std::invalid_argument("the MCP tool \"" + name + "\" is both declared and retired");
        ToolRetirement alias = retirement;
        alias.name = name;
        if (name != local) {
          if (!alias.replacement.empty()) alias.replacement = product + "_" + alias.replacement;
          alias.sentence = toolReferences(alias.sentence, references);
        }
        if (!retired_.emplace(name, std::move(alias)).second)
          throw std::invalid_argument("two modules retire the MCP tool \"" + name + "\"");
      }
    }
  }
}

std::vector<ToolRetirement> CompositeToolHost::retiredTools() const {
  std::vector<ToolRetirement> all;
  all.reserve(retired_.size());
  for (const auto& entry : retired_) all.push_back(entry.second);
  return all;
}

std::map<std::string, std::string> CompositeToolHost::referencesFor(const ToolHost& host) const {
  std::map<std::string, std::string> references;
  for (const Registered& tool : tools_)
    if (byName_.count(tool.declaration.name())) references.emplace(tool.declaration.name(), tool.publicName);
  for (const Registered& tool : tools_)
    if (tool.host == &host) references[tool.declaration.name()] = tool.publicName;
  return references;
}

std::vector<ToolDeclaration> CompositeToolHost::declareTools() const {
  std::vector<ToolDeclaration> all;
  all.reserve(tools_.size());
  for (const Registered& tool : tools_) {
    ToolDeclaration publicTool = tool.declaration;
    publicTool.descriptor["title"] = tool.declaration.title();
    publicTool.descriptor["name"] = tool.publicName;
    describeCanonicalTools(publicTool.descriptor, referencesFor(*tool.host));
    all.push_back(std::move(publicTool));
  }
  return all;
}

ToolResult CompositeToolHost::callTool(const std::string& name, const Json::Value& arguments,
                                       const ToolCaller& caller) {
  const auto entry = byName_.find(name);
  if (entry == byName_.end()) {
    // Not scope-gated: the caller already knows the name, and the sentence names what took over.
    const auto retired = retired_.find(name);
    if (retired != retired_.end()) return ToolResult::failure(name + ": " + retired->second.sentence);
    return ToolResult::failure(name + ": " + noSuchToolSentence());
  }

  const Registered& tool = tools_[entry->second];
  const ToolDeclaration& declared = tool.declaration;
  const auto run = [&] {
    if (!caller.scope.allows(declared.product, declared.access))
      return ToolResult::failure(name + ": " + notGrantedSentence(declared.product, declared.access), "not-granted");
    Json::Value stripped;
    const Json::Value& taken = withoutReadBack(declared, arguments, stripped);
    if (std::optional<std::string> unknown = undeclaredKey(declared.descriptor["inputSchema"], taken, ""))
      return ToolResult::failure(name + ": " + *unknown, "invalid-arguments");
    return tool.host->callTool(declared.name(), taken, caller);
  };
  if (declared.access == Access::read) return run();
  WriteObservation observation("mcp." + tool.publicName, declared.product, "mcp");
  observation.ownInfo();
  WriteContext context(observation);
  try {
    ToolResult result = run();
    observation.finish(toolWriteOutcome(result));
    return result;
  } catch (const std::exception& error) {
    observation.fail(error);
    throw;
  } catch (...) {
    observation.failUnknown();
    throw;
  }
}

ServerInfo windmillServerInfo(const CompositeToolHost& tools, const std::string& build) {
  std::string connected;
  for (const std::string& product : tools.products()) {
    if (!connected.empty()) connected += ", ";
    connected += product;
  }

  std::string instructions =
      "Windmill is one account for self-growth products. Connected: " +
      (connected.empty() ? std::string("none") : connected) +
      ". Use the user's goals and known context; read relevant app state and ask only for missing "
      "information that materially affects the result. Keep explanations concise and friendly. "
      "tools/list reflects this connection's grants.";
  const std::string stamp = build.substr(0, 7);
  if (!tools.instructions().empty()) instructions += "\n\n" + tools.instructions();

  return {"windmill", stamp.empty() ? "0.1.0" : "0.1.0+" + stamp, std::move(instructions)};
}

}

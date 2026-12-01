#include "platform/domain/sync/Registry.h"

#include "platform/domain/Ids.h"
#include "platform/domain/sync/FractionalIndex.h"
#include "platform/domain/sync/Jcs.h"

#include <algorithm>
#include <cmath>
#include <initializer_list>
#include <iterator>
#include <set>
#include <span>
#include <utility>

namespace wm::sync {

namespace {

const Pattern& productNames() {
  static const Pattern pattern{"^[a-z][a-z0-9]*$"};
  return pattern;
}

const Pattern& memberNames() {
  static const Pattern pattern{"^[a-z][A-Za-z0-9]*$"};
  return pattern;
}

bool isNumber(const Json::Value& value) {
  return value.isNumeric() && !value.isBool() && std::isfinite(value.asDouble());
}

bool isEpochMs(const Json::Value& value) {
  return isSafeInteger(value) && value.asDouble() >= 0;
}

// D-9: a string measured as itself, any other value as its JCS, in the unit its bounds state.
bool withinBounds(const std::optional<Bounds>& bounds, const Json::Value& value) {
  if (!bounds || (!bounds->min && !bounds->max)) return true;
  const std::string measured = value.isString() ? value.asString() : jcs(value);
  const auto length = static_cast<std::int64_t>(lengthIn(bounds->unit, measured));
  return (!bounds->min || length >= *bounds->min) && (!bounds->max || length <= *bounds->max);
}

// One object of the document, read key by key under its path: a key the schema does not allow, a
// missing key and a value of the wrong kind each fail naming the path that holds them.
class Reader {
public:
  Reader(const Json::Value& object, std::string path, std::initializer_list<const char*> allowed)
      : object_(object), path_(std::move(path)) {
    if (!object_.isObject()) fail("is not an object");
    for (const std::string& key : object_.getMemberNames()) {
      const bool known = std::any_of(allowed.begin(), allowed.end(), [&key](const char* name) { return key == name; });
      if (!known) fail("holds the unknown key \"" + key + "\"");
    }
  }

  // The same object, reported under a more telling path once its name is known.
  Reader under(std::string path) const {
    Reader named = *this;
    named.path_ = std::move(path);
    return named;
  }

  [[noreturn]] void fail(const std::string& message) const { throw RegistryError(path_ + " " + message); }
  const std::string& path() const { return path_; }
  std::string at(const std::string& key) const { return path_ + "." + key; }
  bool has(const char* key) const { return object_.isMember(key); }

  const Json::Value& value(const char* key) const {
    if (!has(key)) fail("lacks \"" + std::string(key) + "\"");
    return object_[key];
  }

  std::string string(const char* key) const {
    const Json::Value& text = value(key);
    if (!text.isString()) fail("has a \"" + std::string(key) + "\" that is not a string");
    return text.asString();
  }

  std::optional<std::string> optionalString(const char* key) const {
    if (!has(key)) return std::nullopt;
    return string(key);
  }

  // A regular expression the registry declares, compiled here so a bad one names its path.
  Pattern pattern(const char* key) const {
    const std::string source = string(key);
    try {
      return Pattern{source};
    } catch (const std::invalid_argument& error) {
      throw RegistryError(at(key) + ": " + error.what());
    }
  }

  std::string name(const char* key, const Pattern& pattern) const {
    std::string text = string(key);
    if (!pattern.matches(text)) fail("has a \"" + std::string(key) + "\" that does not match " + pattern.source());
    return text;
  }

  bool boolean(const char* key) const {
    const Json::Value& flag = value(key);
    if (!flag.isBool()) fail("has a \"" + std::string(key) + "\" that is not a boolean");
    return flag.asBool();
  }

  bool optionalBoolean(const char* key) const { return has(key) && boolean(key); }

  // A key the schema allows only as `true`.
  bool trueOrAbsent(const char* key) const {
    if (!has(key)) return false;
    if (!boolean(key)) fail("has a \"" + std::string(key) + "\" that is not true");
    return true;
  }

  std::int64_t integer(const char* key, std::int64_t atLeast) const {
    const Json::Value& number = value(key);
    if (!number.isInt64() || number.asInt64() < atLeast)
      fail("has a \"" + std::string(key) + "\" that is not an integer of at least " + std::to_string(atLeast));
    return number.asInt64();
  }

  std::optional<std::int64_t> optionalInteger(const char* key, std::int64_t atLeast) const {
    if (!has(key)) return std::nullopt;
    return integer(key, atLeast);
  }

  std::optional<double> optionalNumber(const char* key) const {
    if (!has(key)) return std::nullopt;
    const Json::Value& number = value(key);
    if (!number.isNumeric()) fail("has a \"" + std::string(key) + "\" that is not a number");
    return number.asDouble();
  }

  // An array of distinct strings, each matching `pattern` when one is given.
  std::vector<std::string> names(const char* key, const Pattern* pattern, bool nonEmpty) const {
    const Json::Value& array = value(key);
    if (!array.isArray() || (nonEmpty && array.empty())) fail("has a \"" + std::string(key) + "\" that is not a non-empty array");
    std::vector<std::string> out;
    for (const Json::Value& item : array) {
      if (!item.isString() || (pattern && !pattern->matches(item.asString())))
        fail("has a \"" + std::string(key) + "\" item that is not a valid name");
      if (std::find(out.begin(), out.end(), item.asString()) != out.end())
        fail("has a \"" + std::string(key) + "\" that repeats " + item.asString());
      out.push_back(item.asString());
    }
    return out;
  }

  template <typename Choice>
  Choice oneOf(const char* key, std::initializer_list<std::pair<const char*, Choice>> choices) const {
    const std::string text = string(key);
    for (const auto& [spelling, choice] : choices) {
      if (text == spelling) return choice;
    }
    fail("has a \"" + std::string(key) + "\" outside its enumeration: " + text);
  }

private:
  const Json::Value& object_;
  std::string path_;
};

// D-9: `min` and `max` in the `unit` they state; a bound without its unit fails.
std::optional<Bounds> boundsOf(const Reader& reader) {
  const std::optional<std::int64_t> min = reader.optionalInteger("min", 0);
  const std::optional<std::int64_t> max = reader.optionalInteger("max", 1);
  if (!reader.has("unit")) {
    if (min || max) reader.fail("has a bound without a \"unit\"");
    return std::nullopt;
  }
  return Bounds{.unit = reader.oneOf<Unit>("unit", {{"chars", Unit::chars}, {"bytes", Unit::bytes}}), .min = min, .max = max};
}

Domain domainOf(const Json::Value& json, const std::string& path) {
  if (!json.isObject() || !json["type"].isString()) throw RegistryError(path + " is not a domain with a \"type\"");
  const std::string type = json["type"].asString();

  if (type == "string") {
    const Reader reader(json, path, {"type", "nullable", "enum", "pattern", "unit", "min", "max"});
    Domain domain{.type = Domain::Type::string, .nullable = reader.optionalBoolean("nullable"), .bounds = boundsOf(reader)};
    if (reader.has("enum")) domain.oneOf = reader.names("enum", nullptr, true);
    if (reader.has("pattern")) domain.pattern = reader.pattern("pattern");
    return domain;
  }
  if (type == "number") {
    const Reader reader(json, path, {"type", "nullable", "integer", "min", "max", "quantum"});
    Domain domain{.type = Domain::Type::number,
                  .nullable = reader.optionalBoolean("nullable"),
                  .integer = reader.optionalBoolean("integer"),
                  .min = reader.optionalNumber("min"),
                  .max = reader.optionalNumber("max")};
    if (const std::optional<double> step = reader.optionalNumber("quantum")) {
      try {
        domain.quantum = Quantum{*step};
      } catch (const RegistryError& error) {
        throw RegistryError(reader.at("quantum") + ": " + error.what());
      }
    }
    return domain;
  }
  if (type == "array") {
    const Reader reader(json, path, {"type", "nullable", "items", "maxItems"});
    return Domain{.type = Domain::Type::array,
                  .nullable = reader.optionalBoolean("nullable"),
                  .items = std::make_shared<const Domain>(domainOf(reader.value("items"), reader.at("items"))),
                  .maxItems = reader.optionalInteger("maxItems", 0)};
  }
  if (type == "object") {
    const Reader reader(json, path, {"type", "nullable", "properties", "required", "retired"});
    Domain domain{.type = Domain::Type::object, .nullable = reader.optionalBoolean("nullable")};
    const Json::Value& properties = reader.value("properties");
    if (!properties.isObject()) reader.fail("has \"properties\" that are not an object");
    for (const std::string& name : properties.getMemberNames()) {
      if (!memberNames().matches(name)) reader.fail("names the property \"" + name + "\" against " + memberNames().source());
      domain.properties.push_back(Domain::Property{name, domainOf(properties[name], reader.at("properties." + name))});
    }
    if (reader.has("required")) domain.required = reader.names("required", &memberNames(), false);
    for (const std::string& name : domain.required) {
      const bool declared = std::any_of(domain.properties.begin(), domain.properties.end(),
                                        [&name](const Domain::Property& property) { return property.name == name; });
      if (!declared) reader.fail("requires the undeclared property \"" + name + "\"");
    }
    // §2.4: the property names the domain once declared; admission ignores them, and none is declared again.
    if (reader.has("retired")) {
      for (const std::string& name : reader.names("retired", &memberNames(), true)) {
        const bool declared = std::any_of(domain.properties.begin(), domain.properties.end(),
                                          [&name](const Domain::Property& property) { return property.name == name; });
        if (declared) reader.fail("both declares and retires the property \"" + name + "\"");
      }
    }
    return domain;
  }

  const Reader reader(json, path, {"type", "nullable"});
  return Domain{.type = reader.oneOf<Domain::Type>("type", {{"boolean", Domain::Type::boolean},
                                                           {"fracKey", Domain::Type::fracKey},
                                                           {"stamp", Domain::Type::stamp},
                                                           {"id", Domain::Type::id},
                                                           {"json", Domain::Type::json}}),
                .nullable = reader.optionalBoolean("nullable")};
}

// A literal property path: a nonempty array of property names, outermost first.
std::vector<std::string> propertyPath(const Reader& reader, const char* key) {
  const Json::Value& parts = reader.value(key);
  if (!parts.isArray() || parts.empty()) reader.fail("has a \"" + std::string(key) + "\" that is not a nonempty property path");
  std::vector<std::string> path;
  for (const Json::Value& part : parts) {
    if (!part.isString() || !memberNames().matches(part.asString())) reader.fail("has a \"" + std::string(key) + "\" part that is not a property name");
    path.push_back(part.asString());
  }
  return path;
}

// E-8: a field's or command's `refPaths`, each leaf's own shape; how leaves fit the registry is checked
// once every type is known.
std::vector<RefPath> refPathsOf(const Reader& reader, bool proposes) {
  const Json::Value& list = reader.value("refPaths");
  if (!list.isArray() || list.empty()) reader.fail("has \"refPaths\" that are not a nonempty array");
  std::vector<RefPath> leaves;
  for (Json::ArrayIndex i = 0; i < list.size(); ++i) {
    const Reader entry(list[i], reader.at("refPaths[" + std::to_string(i) + "]"), {"path", "type", "scope", "nullable", "role"});
    RefPath leaf{.path = propertyPath(entry, "path"), .type = entry.name("type", memberNames()), .nullable = entry.trueOrAbsent("nullable")};
    if (entry.has("role")) {
      if (!proposes) entry.fail("proposes a creation outside a command's arguments");
      leaf.creation = entry.oneOf<bool>("role", {{"creation", true}});
    }
    const Reader scope(entry.value("scope"), entry.at("scope"), {"kind", "value", "path"});
    leaf.scope.kind = scope.oneOf<RefScope::Kind>("kind", {{"origin", RefScope::Kind::origin},
                                                             {"fixed", RefScope::Kind::fixed},
                                                             {"treeFrom", RefScope::Kind::treeFrom}});
    if (leaf.scope.kind == RefScope::Kind::origin && (scope.has("value") || scope.has("path"))) scope.fail("holds more than an origin kind");
    if (leaf.scope.kind == RefScope::Kind::fixed) {
      if (scope.has("path")) scope.fail("holds a path beside a fixed value");
      leaf.scope.value = scope.string("value");
    }
    if (leaf.scope.kind == RefScope::Kind::treeFrom) {
      if (scope.has("value")) scope.fail("holds a value beside a treeFrom path");
      leaf.scope.path = propertyPath(scope, "path");
    }
    leaves.push_back(std::move(leaf));
  }
  return leaves;
}

// The domain a property path reaches through object domains: nullptr once a json domain, or no domain,
// leaves the shape open; std::nullopt when the path runs into any other shape. A typed leaf's domain
// holds a string.
bool holdsStringLeaf(const Domain* domain, std::span<const std::string> path) {
  const Domain* current = domain;
  for (const std::string& part : path) {
    if (!current || current->type == Domain::Type::json) return true;
    if (current->type != Domain::Type::object) return false;
    const auto property = std::find_if(current->properties.begin(), current->properties.end(),
                                       [&part](const Domain::Property& candidate) { return candidate.name == part; });
    if (property == current->properties.end()) return false;
    current = &property->domain;
  }
  return !current || current->type == Domain::Type::string || current->type == Domain::Type::id || current->type == Domain::Type::json;
}

// A leaf's place in the value, outermost first: `absent`, `outerNull` (null on the way, which names nothing),
// `null`, `value` (with `found`), or `malformed` (something other than an object where the path continues).
enum class LeafState { absent, outerNull, null, value, malformed };

LeafState findLeaf(const Json::Value& root, const std::vector<std::string>& path, const Json::Value** found) {
  const Json::Value* node = &root;
  for (const std::string& step : path) {
    if (node->isNull()) return LeafState::outerNull;
    if (!node->isObject()) return LeafState::malformed;
    if (!node->isMember(step)) return LeafState::absent;
    node = &(*node)[step];
  }
  if (node->isNull()) return LeafState::null;
  *found = node;
  return LeafState::value;
}

std::string joined(const std::vector<std::string>& path) {
  std::string text;
  for (const std::string& part : path) text += (text.empty() ? "" : ".") + part;
  return text;
}

RegistryScope scopeOf(const Reader& reader) {
  const std::string text = reader.string("scope");
  if (text == "tree") return RegistryScope{ScopeKind::tree, ""};
  if (text == "overlay") return RegistryScope{ScopeKind::overlay, ""};
  const std::string prefix = "product:";
  if (text.starts_with(prefix) && productNames().matches(text.substr(prefix.size())))
    return RegistryScope{ScopeKind::product, text.substr(prefix.size())};
  reader.fail("has the scope \"" + text + "\", which is not product:<name>, tree or overlay");
}

Origins originsOf(const Reader& reader) {
  Origins origins;
  for (const std::string& origin : reader.names("origins", nullptr, true)) {
    if (origin == "replica") origins.replica = true;
    else if (origin == "server") origins.server = true;
    else reader.fail("has the unknown origin \"" + origin + "\"");
  }
  return origins;
}

FieldDef fieldOf(const std::string& name, const Json::Value& json, const std::string& path) {
  const Reader reader(json, path, {"kind", "writer", "ref", "parent", "unit", "min", "max", "domain", "default", "serialNext", "rank", "opens", "refPaths"});
  FieldDef field{
      .name = name,
      .kind = reader.oneOf<FieldKind>("kind", {{"lww", FieldKind::lww},
                                               {"ranked", FieldKind::ranked},
                                               {"fww", FieldKind::fww},
                                               {"const", FieldKind::const_},
                                               {"time", FieldKind::time},
                                               {"serial", FieldKind::serial},
                                               {"text", FieldKind::text}}),
      .writer = reader.oneOf<Writer>("writer", {{"client", Writer::client}, {"server", Writer::server}}),
      .parent = reader.trueOrAbsent("parent"),
      .bounds = boundsOf(reader),
  };
  if (reader.has("ref")) field.ref = reader.name("ref", memberNames());
  if (reader.has("domain")) field.domain = domainOf(reader.value("domain"), reader.at("domain"));
  if (reader.has("serialNext")) field.serialNext = reader.names("serialNext", &memberNames(), false);
  if (reader.has("opens")) field.opens = reader.names("opens", nullptr, true);
  if (reader.has("refPaths")) field.refPaths = refPathsOf(reader, false);
  if (reader.has("rank")) {
    const Json::Value& rank = reader.value("rank");
    if (!rank.isObject() || rank.empty()) reader.fail("has a \"rank\" that is not a non-empty object");
    for (const std::string& value : rank.getMemberNames()) {
      if (!rank[value].isInt64()) reader.fail("ranks \"" + value + "\" with a value that is not an integer");
      field.rank[value] = rank[value].asInt64();
    }
  }

  if (field.kind == FieldKind::ranked && field.rank.empty()) reader.fail("is ranked without a \"rank\"");
  if (field.kind == FieldKind::ranked && field.domain) {
    std::set<std::string> ranked;
    for (const auto& [value, rank] : field.rank) ranked.insert(value);
    const std::set<std::string> domainValues(field.domain->oneOf.begin(), field.domain->oneOf.end());
    if (field.domain->type != Domain::Type::string || ranked != domainValues)
      reader.fail("ranks values other than its domain's");
  }
  if (field.kind == FieldKind::serial && (!reader.has("serialNext") || field.writer != Writer::server))
    reader.fail("is serial without \"serialNext\" and the server as its writer");
  if (field.kind == FieldKind::text && !(field.bounds && field.bounds->max)) reader.fail("is text without a \"unit\" and a \"max\"");
  if (field.parent && !field.ref) reader.fail("is a parent without a \"ref\"");
  if (reader.has("default") && !field.isLattice()) reader.fail("has a default without being a lattice field");
  if (!field.opens.empty() && field.writer != Writer::server) reader.fail("opens a tree without the server as its writer");
  if (!field.refPaths.empty()) {
    if (field.ref) reader.fail("holds both a scalar ref and refPaths");
    if (field.kind != FieldKind::lww && field.kind != FieldKind::fww && field.kind != FieldKind::const_) reader.fail("has refPaths without being lww, fww or const");
    for (const RefPath& leaf : field.refPaths) {
      if (!holdsStringLeaf(field.domain ? &*field.domain : nullptr, leaf.path)) reader.fail("has a refPath that is no object path to a string");
    }
  }
  for (const std::string& value : field.opens) {
    const bool inDomain = !field.domain || field.domain->oneOf.empty() ||
                          std::find(field.domain->oneOf.begin(), field.domain->oneOf.end(), value) != field.domain->oneOf.end();
    if (!inDomain) reader.fail("opens a tree on \"" + value + "\", which its domain does not hold");
  }
  return field;
}

// §2.4's rules that tie one type's parts together, once each part has its own shape.
void checkType(const Reader& reader, const TypeDef& type) {
  const bool mintedOrDerived = type.identity == Identity::minted || type.identity == Identity::derived;
  if (mintedOrDerived && !(type.idSpace && (type.idPattern || type.idDomain) && reader.has("revivable") && type.deadRows && type.mint))
    reader.fail("is minted or derived without \"idSpace\", an ID definition, \"revivable\", \"deadRows\" and \"mint\"");
  if (type.mint && type.idPattern) {
    for (const char c : type.mint->alphabet) {
      if (!type.idPattern->matches(type.mint->prefix + std::string(static_cast<std::size_t>(type.mint->length), c)))
        reader.fail("mints ids its idPattern refuses");
    }
  }
  if (mintedOrDerived && !type.life) reader.fail("is minted or derived without life");
  if (type.identity == Identity::derived && !type.deriveFallback) reader.fail("is derived without \"derive\"");
  if (type.identity == Identity::singleton && (!type.singletonId || !type.idPattern || type.life))
    reader.fail("is a singleton without \"singletonId\" and \"idPattern\", or with life");
  if (type.singletonId && type.idPattern && !type.idPattern->matches(*type.singletonId))
    reader.fail("has a singletonId its idPattern refuses");
  if (type.identity == Identity::keyed && type.life && !type.deadRows) reader.fail("is keyed with life without \"deadRows\"");
  if (type.wholePut && (type.identity != Identity::keyed || !type.life)) reader.fail("is wholePut without being keyed with life");
  const int definitions = static_cast<int>(type.idPattern.has_value()) + static_cast<int>(type.idDomain.has_value()) + static_cast<int>(reader.has("key"));
  if (definitions != 1) reader.fail("requires exactly one idPattern, idDomain or key");
  if (reader.has("key") && type.identity != Identity::keyed) reader.fail("has a key without being keyed");
  if (type.singletonId && type.identity != Identity::singleton) reader.fail("has singletonId without being a singleton");
  if (type.idDomain) {
    if ((type.identity != Identity::derived && type.identity != Identity::keyed) || (type.idSpace && type.idSpace != IdSpace::scope))
      reader.fail("has idDomain without scope-local derived or keyed identity");
    if (type.deriveFallback && !type.isScalarId(*type.deriveFallback)) reader.fail("has a derive fallback outside idDomain");
    if (type.mint) {
      try {
        jcs(type.mint->prefix);
        jcs(type.mint->alphabet);
      } catch (const JsonError&) {
        reader.fail("has a mint outside Unicode");
      }
      if (type.mint->prefix.find('\0') != std::string::npos || type.mint->alphabet.find('\0') != std::string::npos ||
          lengthIn(Unit::chars, type.mint->alphabet) < 2 ||
          static_cast<std::uint64_t>(type.mint->length) + lengthIn(Unit::chars, type.mint->prefix) > static_cast<std::uint64_t>(*type.idDomain->bounds->max))
        reader.fail("mints ids outside idDomain");
    }
  }
  if (type.seeded && type.identity != Identity::minted) reader.fail("seeds ids without being minted");
  if (type.revivable && !mintedOrDerived) reader.fail("is revivable without being minted or derived");
  if (type.revivable && type.deadRows != DeadRows::keep) reader.fail("is revivable without keeping its dead rows");
  if (type.governsTree && (type.identity != Identity::minted || type.revivable || type.scope.kind != ScopeKind::product ||
                           type.idSpace != IdSpace::global))
    reader.fail("governs a tree without being a terminal minted type of a product scope in the global id space");
  if (!type.origins.replica) reader.fail("has origins without replica");
  if (type.headline && (!type.primary || type.scope.kind != ScopeKind::product)) reader.fail("is a headline type without being a primary type of a product scope");
  if (!type.visibleWhen.empty() && type.life) reader.fail("declares visibleWhen with life");
  for (const std::string& fieldName : type.visibleWhen) {
    if (!type.field(fieldName)) reader.fail("makes the unknown field \"" + fieldName + "\" visibleWhen");
  }
  const auto parents = std::count_if(type.fields.begin(), type.fields.end(), [](const auto& entry) { return entry.second.parent; });
  if (parents > 1) reader.fail("has more than one parent field");
  for (const auto& [fieldName, field] : type.fields) {
    if (type.wholePut && field.kind == FieldKind::text) reader.fail("is wholePut with the text field \"" + fieldName + "\"");
    if (type.wholePut && field.writer == Writer::client && field.kind != FieldKind::lww)
      reader.fail("is wholePut with the client field \"" + fieldName + "\", which is not lww");
    if (!field.opens.empty() && (type.scope.kind != ScopeKind::tree || type.identity != Identity::singleton))
      reader.fail("opens a tree from \"" + fieldName + "\", which is not a field of a tree singleton");
    for (const std::string& next : field.serialNext) {
      if (!type.field(next)) reader.fail("numbers \"" + fieldName + "\" after the unknown field \"" + next + "\"");
    }
  }
}

TypeDef typeOf(const Json::Value& json, const std::string& elementPath) {
  const Reader element(json, elementPath,
                       {"type", "scope", "identity", "idSpace", "idPattern", "idDomain", "key", "singletonId", "derive", "mint", "seeded",
                        "life", "wholePut", "revivable", "deadRows", "governs", "origins", "fields", "retired", "cap", "visibleWhen", "primary",
                        "headline"});
  const std::string name = element.name("type", memberNames());
  const Reader reader = element.under("registry.types." + name);
  TypeDef type{
      .name = name,
      .scope = scopeOf(reader),
      .identity = reader.oneOf<Identity>("identity", {{"minted", Identity::minted},
                                                      {"derived", Identity::derived},
                                                      {"keyed", Identity::keyed},
                                                      {"singleton", Identity::singleton}}),
      .singletonId = reader.optionalString("singletonId"),
      .life = reader.boolean("life"),
      .wholePut = reader.trueOrAbsent("wholePut"),
      .revivable = reader.optionalBoolean("revivable"),
      .origins = originsOf(reader),
      .cap = reader.optionalInteger("cap", 1),
      .primary = reader.trueOrAbsent("primary"),
      .headline = reader.trueOrAbsent("headline"),
  };
  if (reader.has("idSpace")) type.idSpace = reader.oneOf<IdSpace>("idSpace", {{"scope", IdSpace::scope}, {"global", IdSpace::global}});
  if (reader.has("idPattern")) type.idPattern = reader.pattern("idPattern");
  if (reader.has("idDomain")) {
    const Reader domain(reader.value("idDomain"), reader.at("idDomain"), {"type", "unit", "min", "max"});
    if (domain.string("type") != "string" || domain.string("unit") != "chars" || domain.integer("min", 1) != 1 ||
        !isSafeInteger(domain.value("max")) || domain.integer("max", 1) < 1)
      domain.fail("is not a nonempty bounded string in chars");
    type.idDomain = domainOf(reader.value("idDomain"), reader.at("idDomain"));
  }
  if (reader.has("deadRows")) type.deadRows = reader.oneOf<DeadRows>("deadRows", {{"keep", DeadRows::keep}, {"spent", DeadRows::spent}});
  if (reader.has("governs")) type.governsTree = reader.oneOf<bool>("governs", {{"tree", true}});
  if (reader.has("visibleWhen")) type.visibleWhen = reader.names("visibleWhen", &memberNames(), true);
  if (reader.has("key")) {
    const Reader key(reader.value("key"), reader.at("key"), {"ref", "tuple"});
    if (key.has("ref") == key.has("tuple")) key.fail("is neither {ref} nor {tuple}");
    if (key.has("ref")) type.keyRef = key.name("ref", memberNames());
    if (key.has("tuple")) {
      const Json::Value& tuple = key.value("tuple");
      if (!tuple.isArray() || tuple.size() < 2) key.fail("has a tuple of fewer than two parts");
      for (Json::ArrayIndex i = 0; i < tuple.size(); ++i) {
        const Reader part(tuple[i], key.at("tuple[" + std::to_string(i) + "]"), {"name", "ref"});
        type.keyTuple.push_back(KeyPart{part.name("name", memberNames()), part.name("ref", memberNames())});
      }
    }
  }
  if (reader.has("derive")) {
    const Reader derive(reader.value("derive"), reader.at("derive"), {"fallback"});
    static const Pattern slug{"^[a-z0-9]+(-[a-z0-9]+)*$"};
    type.deriveFallback = derive.name("fallback", slug);
  }
  if (reader.has("mint")) {
    const Reader mint(reader.value("mint"), reader.at("mint"), {"prefix", "alphabet", "length"});
    type.mint = MintRecipe{mint.string("prefix"), mint.string("alphabet"), mint.integer("length", 1)};
    if (type.mint->alphabet.size() < 2) mint.fail("has an alphabet of fewer than two characters");
  }
  if (reader.has("seeded")) {
    const Reader seeded(reader.value("seeded"), reader.at("seeded"), {"seedMax", "ordinalMax"});
    type.seeded = Seeding{seeded.integer("seedMax", 1), seeded.integer("ordinalMax", 1)};
  }
  const Json::Value& fields = reader.value("fields");
  if (!fields.isObject()) reader.fail("has \"fields\" that are not an object");
  for (const std::string& fieldName : fields.getMemberNames()) {
    if (!memberNames().matches(fieldName)) reader.fail("names the field \"" + fieldName + "\" against " + memberNames().source());
    type.fields.emplace(fieldName, fieldOf(fieldName, fields[fieldName], reader.at("fields." + fieldName)));
  }
  // §2.4: the field and text names the type once declared; admission ignores them, and none is declared again.
  if (reader.has("retired")) {
    for (const std::string& name : reader.names("retired", &memberNames(), true))
      if (type.fields.count(name) != 0) reader.fail("both declares and retires the field \"" + name + "\"");
  }

  checkType(reader, type);
  return type;
}

CommandDef commandOf(const Json::Value& json, const std::string& elementPath) {
  const Reader element(json, elementPath, {"name", "scope", "origins", "serverInternal", "beforePull", "args", "predicts", "scopedEffects", "engine", "inverse", "refPaths"});
  static const Pattern commandNames{"^[a-z][a-z0-9]*\\.[a-z][A-Za-z0-9]*$"};
  const std::string name = element.name("name", commandNames);
  const Reader reader = element.under("registry.commands." + name);
  CommandDef command{
      .name = name,
      .scope = scopeOf(reader),
      .origins = originsOf(reader),
      .serverInternal = reader.boolean("serverInternal"),
      .beforePull = reader.optionalBoolean("beforePull"),
      .scopedEffects = reader.optionalBoolean("scopedEffects"),
  };
  if (reader.has("scopedEffects") && !command.scopedEffects) reader.fail("scopedEffects is true or absent");
  if (reader.has("engine")) command.engine = reader.oneOf<EngineCommand>("engine", {{"capture", EngineCommand::capture}, {"restore", EngineCommand::restore}});
  command.inverse = reader.optionalBoolean("inverse");
  if (reader.has("inverse") && !command.inverse) reader.fail("inverse is true or absent");
  if (reader.has("predicts")) command.predicts = reader.names("predicts", &memberNames(), false);
  const Json::Value& args = reader.value("args");
  if (!args.isObject()) reader.fail("has \"args\" that are not an object");
  static const Pattern refType{"^ref<([a-z][A-Za-z0-9]*)>$"};
  for (const std::string& argName : args.getMemberNames()) {
    if (!memberNames().matches(argName)) reader.fail("names the argument \"" + argName + "\" against " + memberNames().source());
    const Reader arg(args[argName], reader.at("args." + argName), {"type", "optional", "domain"});
    ArgDef def{.name = argName, .optional = arg.optionalBoolean("optional")};
    const std::string type = arg.string("type");
    if (refType.matches(type)) {
      def.type = ArgType::ref;
      def.ref = type.substr(4, type.size() - 5);
    } else {
      def.type = arg.oneOf<ArgType>("type", {{"json", ArgType::json}, {"time", ArgType::time}, {"instant", ArgType::instant}});
    }
    if (arg.has("domain")) def.domain = domainOf(arg.value("domain"), arg.at("domain"));
    command.args.emplace(argName, std::move(def));
  }
  if (reader.has("refPaths")) command.refPaths = refPathsOf(reader, true);
  for (const RefPath& leaf : command.refPaths) {
    const auto arg = command.args.find(leaf.path.front());
    if (arg == command.args.end() || arg->second.type != ArgType::json) reader.fail("has a refPath into no json argument");
    if (!holdsStringLeaf(arg->second.domain ? &*arg->second.domain : nullptr, std::span(leaf.path).subspan(1)))
      reader.fail("has a refPath that is no object path to a string");
  }
  if (command.serverInternal && command.origins.replica) reader.fail("is server-internal with a replica origin");
  if (command.beforePull && !command.serverInternal) reader.fail("runs before pulls without being server-internal");
  if (command.engine && (!command.scopedEffects || !command.args.empty())) reader.fail("an engine command requires scopedEffects and empty args");
  if (command.engine == EngineCommand::restore && (command.predicts.empty() || !command.refPaths.empty()))
    reader.fail("a restore command predicts the types it restores and has fixed arguments");
  if (command.inverse) {
    const auto input = command.args.find("input");
    if (!command.scopedEffects || command.engine || command.args.size() != 1 || input == command.args.end() || input->second.type != ArgType::json || input->second.optional)
      reader.fail("an inverse command is a scopedEffects product command declaring only its required json input");
  }
  return command;
}

ProductDef productOf(const std::string& name, const Json::Value& json, const std::string& path) {
  const Reader reader(json, path, {"surfaces", "device", "codes"});
  ProductDef product{.name = name};
  if (reader.has("surfaces")) {
    product.surfaces = reader.names("surfaces", nullptr, false);
    for (const std::string& surface : product.surfaces) {
      if (surface != "web" && surface != "ios" && surface != "android") reader.fail("names the unknown surface \"" + surface + "\"");
    }
  }
  if (reader.has("device")) {
    const Json::Value& device = reader.value("device");
    if (!device.isObject()) reader.fail("has a \"device\" that is not an object");
    for (const std::string& rowName : device.getMemberNames()) {
      if (!memberNames().matches(rowName)) reader.fail("names the device row \"" + rowName + "\" against " + memberNames().source());
      const Reader row(device[rowName], reader.at("device." + rowName), {"keyPattern", "localOnly", "value"});
      DeviceRowDef def{.name = rowName, .keyPattern = row.pattern("keyPattern"), .localOnly = row.optionalBoolean("localOnly")};
      if (row.has("value")) def.value = domainOf(row.value("value"), row.at("value"));
      product.device.emplace(rowName, std::move(def));
    }
  }
  if (reader.has("codes")) {
    static const Pattern codeNames{"^[a-z][a-z0-9]*(-[a-z0-9]+)*$"};
    product.codes = reader.names("codes", &codeNames, false);
    for (const std::string& declared : product.codes) {
      if (code::isEngine(declared)) reader.fail("declares the engine code \"" + declared + "\"");
    }
  }
  return product;
}

}

bool code::isEngine(std::string_view name) {
  static const std::string* const engine[] = {&notFound, &scopeDead, &forbidden, &invalid, &tooLarge, &clockSkew, &idTaken, &idSpent,
                                              &unknownRecord, &recordDead, &parentDead, &stale, &cap, &baseUnknown, &requestConflict,
                                              &requestRunning, &internal, &targetMerged};
  return std::any_of(std::begin(engine), std::end(engine), [name](const std::string* known) { return *known == name; });
}

std::size_t lengthIn(Unit unit, std::string_view text) {
  if (unit == Unit::bytes) return text.size();
  return static_cast<std::size_t>(std::count_if(text.begin(), text.end(), [](char c) { return (static_cast<unsigned char>(c) & 0xC0) != 0x80; }));
}

Quantum::Quantum(double step) : step_(step), stepsPerUnit_(0) {
  if (!std::isfinite(step) || step <= 0) throw RegistryError("a quantum is a positive number");
  if (step == std::floor(step)) return;
  const double steps = std::round(1 / step);
  if (!std::isfinite(steps) || steps < 2 || 1 / steps != step) throw RegistryError("a quantum is an integer or 1/k for an integer k");
  stepsPerUnit_ = steps;
  double decimalScale = 1;
  for (int places = 0; places <= 22; ++places, decimalScale *= 10) {
    if (steps == decimalScale) { decimalPlaces_ = places; break; }
  }
}

double Quantum::round(double value) const {
  if (std::isfinite(value) && decimalPlaces_) {
    const std::string text = jcs(Json::Value(value));
    const auto exponentAt = text.find('e');
    const auto point = text.find('.');
    const auto mantissaEnd = exponentAt == std::string::npos ? text.size() : exponentAt;
    const int fraction = point == std::string::npos ? 0 : static_cast<int>(mantissaEnd - point - 1);
    const int exponent = exponentAt == std::string::npos ? 0 : std::stoi(text.substr(exponentAt + 1));
    if (fraction - exponent <= *decimalPlaces_) return value == 0 ? 0.0 : value;
  }
  const double scaled = value * stepsPerUnit_;
  if (stepsPerUnit_ > 0 && std::isfinite(value) && !std::isfinite(scaled)) return value == 0 ? 0.0 : value;
  const double rounded = stepsPerUnit_ > 0 ? std::round(scaled) / stepsPerUnit_ : std::round(value / step_) * step_;
  return rounded == 0 ? 0.0 : rounded;
}

bool Domain::admits(const Json::Value& value) const {
  if (value.isNull()) return nullable;
  switch (type) {
    case Type::string: {
      if (!value.isString()) return false;
      const std::string text = value.asString();
      if (!oneOf.empty() && std::find(oneOf.begin(), oneOf.end(), text) == oneOf.end()) return false;
      if (!withinBounds(bounds, value)) return false;
      return !pattern || pattern->matches(text);
    }
    case Type::number: {
      if (!isNumber(value)) return false;
      if (integer && !isSafeInteger(value)) return false;
      const double number = value.asDouble();
      return (!min || number >= *min) && (!max || number <= *max) && (!quantum || quantum->holds(number));
    }
    case Type::boolean: return value.isBool();
    case Type::fracKey: return value.isString() && isOrderKey(value.asString());
    case Type::stamp: return value.isString() && parseHlc(value.asString()).has_value();
    case Type::id: return value.isString();
    case Type::json: return true;
    case Type::array: {
      if (!value.isArray()) return false;
      if (maxItems && static_cast<std::int64_t>(value.size()) > *maxItems) return false;
      return std::all_of(value.begin(), value.end(), [this](const Json::Value& item) { return items->admits(item); });
    }
    case Type::object: {
      if (!value.isObject()) return false;
      auto declared = [this](const std::string& key) -> const Domain* {
        for (const Property& property : properties) {
          if (property.name == key) return &property.domain;
        }
        return nullptr;
      };
      for (const std::string& key : value.getMemberNames()) {
        if (!declared(key)) return false;
      }
      for (const std::string& key : required) {
        if (!value.isMember(key)) return false;
      }
      for (const std::string& key : value.getMemberNames()) {
        if (!declared(key)->admits(value[key])) return false;
      }
      return true;
    }
  }
  return false;
}

bool FieldDef::isLattice() const {
  return kind != FieldKind::serial && kind != FieldKind::text;
}

const FieldDef* TypeDef::field(std::string_view fieldName) const {
  const auto found = fields.find(std::string(fieldName));
  return found == fields.end() ? nullptr : &found->second;
}

Registry::Registry(const Json::Value& document) {
  const Reader root(document, "registry", {"$schema", "registry", "version", "minVersion", "products", "types", "commands"});
  static const Pattern registryNames{"^[a-z][a-z0-9-]*$"};
  name_ = root.name("registry", registryNames);
  version_ = root.integer("version", 1);
  minVersion_ = root.integer("minVersion", 1);
  if (minVersion_ > version_) root.fail("has a minVersion above its version");

  const Json::Value& products = root.value("products");
  if (!products.isObject()) root.fail("has \"products\" that are not an object");
  for (const std::string& productName : products.getMemberNames()) {
    if (!productNames().matches(productName)) root.fail("names the product \"" + productName + "\" against " + productNames().source());
    products_.emplace(productName, productOf(productName, products[productName], root.at("products." + productName)));
  }

  const Json::Value& types = root.value("types");
  if (!types.isArray()) root.fail("has \"types\" that are not an array");
  for (Json::ArrayIndex i = 0; i < types.size(); ++i) {
    TypeDef type = typeOf(types[i], root.at("types[" + std::to_string(i) + "]"));
    if (this->type(type.name)) root.fail("declares the type \"" + type.name + "\" twice");
    types_.push_back(std::move(type));
  }

  const Json::Value& commands = root.value("commands");
  if (!commands.isArray()) root.fail("has \"commands\" that are not an array");
  for (Json::ArrayIndex i = 0; i < commands.size(); ++i) {
    CommandDef command = commandOf(commands[i], root.at("commands[" + std::to_string(i) + "]"));
    if (this->command(command.name)) root.fail("declares the command \"" + command.name + "\" twice");
    commands_.push_back(std::move(command));
  }

  auto requireType = [this](const std::optional<std::string>& typeName, const std::string& where) {
    if (typeName && !type(*typeName)) throw RegistryError(where + " refers to the unknown type \"" + *typeName + "\"");
  };
  auto requireProduct = [this](const RegistryScope& scope, const std::string& where) {
    if (scope.kind == ScopeKind::product && !products_.contains(scope.product))
      throw RegistryError(where + " lives in the undeclared product \"" + scope.product + "\"");
  };
  std::set<std::string> headlined;
  for (const TypeDef& type : types_) {
    const std::string where = "registry.types." + type.name;
    requireProduct(type.scope, where);
    if (type.headline && !headlined.insert(type.scope.product).second)
      throw RegistryError(where + " is a second headline type of the product \"" + type.scope.product + "\"");
    requireType(type.keyRef, where + ".key");
    for (const KeyPart& part : type.keyTuple) requireType(part.ref, where + ".key." + part.name);
    for (const auto& [fieldName, field] : type.fields) requireType(field.ref, where + ".fields." + fieldName);
  }
  for (const CommandDef& command : commands_) {
    const std::string where = "registry.commands." + command.name;
    requireProduct(command.scope, where);
    for (const auto& [argName, arg] : command.args) requireType(arg.ref, where + ".args." + argName);
    for (const std::string& predicted : command.predicts) {
      requireType(predicted, where + ".predicts");
      if (type(predicted)->wholePut) throw RegistryError(where + " predicts the wholePut type \"" + predicted + "\", which only deltas write");
      if (command.engine == EngineCommand::restore && (!(type(predicted)->scope == command.scope) || type(predicted)->governsTree))
        throw RegistryError(where + " restores \"" + predicted + "\", which is outside its scope or governs a tree");
    }
  }

  for (const TypeDef& type : types_) {
    for (const auto& [fieldName, field] : type.fields) checkRefPaths("registry.types." + type.name + ".fields." + fieldName, field.refPaths, type.scope, {});
  }
  for (const CommandDef& command : commands_) {
    std::vector<RefPath> shorthands;
    for (const auto& [argName, arg] : command.args) {
      if (arg.type == ArgType::ref) shorthands.push_back(RefPath{.path = {argName}, .type = *arg.ref});
    }
    const std::string where = "registry.commands." + command.name;
    checkRefPaths(where, command.refPaths, command.scope, shorthands);
    for (const RefPath& leaf : command.refPaths) {
      if (!leaf.creation) continue;
      const TypeDef& created = *type(leaf.type);
      const bool predicted = std::find(command.predicts.begin(), command.predicts.end(), leaf.type) != command.predicts.end();
      if ((created.identity != Identity::minted && created.identity != Identity::derived) || !predicted)
        throw RegistryError(where + "." + joined(leaf.path) + " proposes a record that is not a minted or derived type the command predicts");
    }
  }

  auto keyTypesOf = [](const TypeDef& keyed) {
    std::vector<std::string> named;
    if (keyed.keyRef) named.push_back(*keyed.keyRef);
    for (const KeyPart& part : keyed.keyTuple) named.push_back(part.ref);
    return named;
  };
  for (const TypeDef& start : types_) {
    std::vector<std::string> pending = keyTypesOf(start);
    std::set<std::string> reached;
    while (!pending.empty()) {
      const std::string next = pending.back();
      pending.pop_back();
      if (next == start.name) throw RegistryError("registry.types." + start.name + " has a key that leads back to its own type");
      if (!reached.insert(next).second) continue;
      for (const std::string& further : keyTypesOf(*type(next))) pending.push_back(further);
    }
  }

  std::map<std::string, std::string> declarers;
  for (const auto& [productName, product] : products_) {
    for (const std::string& declared : product.codes) {
      const auto [first, fresh] = declarers.emplace(declared, productName);
      if (!fresh) root.fail("declares the code \"" + declared + "\" in both " + first->second + " and " + productName);
    }
  }

  for (Json::ArrayIndex i = 0; i < types.size(); ++i) {
    for (const auto& [fieldName, field] : types_[i].fields) {
      const Json::Value& declared = types[i]["fields"][fieldName];
      if (declared.isMember("default") && !admitsValue(field, declared["default"]))
        throw RegistryError("registry.types." + types_[i].name + ".fields." + fieldName + " has a default off its field's domain");
    }
  }
}

const TypeDef* Registry::type(std::string_view typeName) const {
  const auto found = std::find_if(types_.begin(), types_.end(), [typeName](const TypeDef& type) { return type.name == typeName; });
  return found == types_.end() ? nullptr : &*found;
}

const TypeDef* Registry::governingType() const {
  const auto found = std::find_if(types_.begin(), types_.end(), [](const TypeDef& type) { return type.governsTree; });
  return found == types_.end() ? nullptr : &*found;
}

const CommandDef* Registry::command(std::string_view commandName) const {
  const auto found =
      std::find_if(commands_.begin(), commands_.end(), [commandName](const CommandDef& command) { return command.name == commandName; });
  return found == commands_.end() ? nullptr : &*found;
}

bool TypeDef::isScalarId(const Json::Value& id) const {
  if (!id.isString()) return false;
  if (!idDomain) return idPattern && idPattern->matches(id.asString());
  if (id.asString().find('\0') != std::string::npos) return false;
  try {
    // The shared JSON encoder rejects malformed UTF-8, including encoded surrogates.
    jcs(id);
  } catch (const JsonError&) {
    return false;
  }
  return idDomain->admits(id);
}

bool Registry::isIdOf(const TypeDef& type, const Json::Value& id) const {
  if (type.identity == Identity::singleton) return id.isString() && id.asString() == *type.singletonId;
  if (!type.keyTuple.empty()) {
    if (!id.isArray() || id.size() != type.keyTuple.size()) return false;
    for (Json::ArrayIndex i = 0; i < id.size(); ++i) {
      if (!isIdOf(*this->type(type.keyTuple[i].ref), id[i])) return false;
    }
    return true;
  }
  if (type.keyRef) return isIdOf(*this->type(*type.keyRef), id);
  return type.isScalarId(id);
}

bool Registry::admitsValue(const FieldDef& field, const Json::Value& value) const {
  switch (field.kind) {
    case FieldKind::ranked: return value.isString() && field.rank.contains(value.asString());
    case FieldKind::time: return isEpochMs(value);
    case FieldKind::serial: return isSafeInteger(value) && value.asDouble() >= 1;
    case FieldKind::text: return value.isString();
    default: break;
  }
  if (field.ref && !value.isNull() && !isIdOf(*type(*field.ref), value)) return false;
  if (field.ref && value.isNull() && !(field.domain && field.domain->nullable)) return false;
  if (field.domain && !field.domain->admits(value)) return false;
  if (!admitsLeaves(field.refPaths, value)) return false;
  return value.isNull() || withinBounds(field.bounds, value);
}

void Registry::checkRefPaths(const std::string& where, const std::vector<RefPath>& leaves, const RegistryScope& holder,
                             const std::vector<RefPath>& shorthands) const {
  for (const RefPath& leaf : leaves) {
    const std::string at = where + "." + joined(leaf.path);
    const TypeDef* target = type(leaf.type);
    if (!target) throw RegistryError(at + " refers to the unknown type \"" + leaf.type + "\"");
    if (!target->keyTuple.empty()) throw RegistryError(at + " names " + leaf.type + ", whose ids are tuples, never a string");
    const bool local = target->scope.kind != ScopeKind::product;
    if (leaf.scope.kind == RefScope::Kind::origin && local && holder.kind == ScopeKind::product)
      throw RegistryError(at + " names " + leaf.type + " by an origin that holds no tree");
    if (leaf.scope.kind == RefScope::Kind::fixed) {
      const std::string product = leaf.scope.value.starts_with("self/") ? leaf.scope.value.substr(5) : "";
      if (!productNames().matches(product) || !products_.contains(product)) throw RegistryError(at + " fixes a scope that is no declared product's");
      if (target->scope.kind != ScopeKind::product || target->scope.product != product) throw RegistryError(at + " fixes a scope " + leaf.type + " does not live in");
    }
    if (leaf.scope.kind == RefScope::Kind::treeFrom && !local) throw RegistryError(at + " takes a tree for " + leaf.type + ", which lives in no tree");
  }
  std::vector<const RefPath*> declared;
  for (const RefPath& leaf : shorthands) declared.push_back(&leaf);
  for (const RefPath& leaf : leaves) declared.push_back(&leaf);
  auto nests = [](const std::vector<std::string>& outer, const std::vector<std::string>& inner) {
    return outer.size() <= inner.size() && std::equal(outer.begin(), outer.end(), inner.begin());
  };
  const TypeDef* governing = governingType();
  for (const RefPath& leaf : leaves) {
    const std::string at = where + "." + joined(leaf.path);
    for (const RefPath* other : declared) {
      if (other != &leaf && (nests(other->path, leaf.path) || nests(leaf.path, other->path))) throw RegistryError(at + " is declared twice or inside another leaf");
    }
    if (leaf.scope.kind != RefScope::Kind::treeFrom) continue;
    const auto source = std::find_if(declared.begin(), declared.end(), [&leaf](const RefPath* other) { return other->path == leaf.scope.path; });
    if (source == declared.end() || !governing || (*source)->type != governing->name || (*source)->creation)
      throw RegistryError(at + " takes its tree from no ordinary leaf of the governing type");
  }
}

bool Registry::admitsLeaves(const std::vector<RefPath>& leaves, const Json::Value& root) const {
  for (const RefPath& leaf : leaves) {
    const Json::Value* value = nullptr;
    const LeafState state = findLeaf(root, leaf.path, &value);
    if (state == LeafState::malformed || (state == LeafState::null && !leaf.nullable)) return false;
    if (state != LeafState::value) continue;
    if (!value->isString() || !isIdOf(*type(leaf.type), *value)) return false;
    const Json::Value* source = nullptr;
    if (leaf.scope.kind == RefScope::Kind::treeFrom && findLeaf(root, leaf.scope.path, &source) != LeafState::value) return false;
  }
  return true;
}

bool Registry::admitsArguments(const CommandDef& command, const Json::Value& args) const {
  return admitsLeaves(command.refPaths, args);
}

bool Registry::admitsArgument(const ArgDef& arg, const Json::Value& value) const {
  if (arg.type == ArgType::time || arg.type == ArgType::instant) return isEpochMs(value);
  if (arg.type == ArgType::ref) return isIdOf(*type(*arg.ref), value);
  return !arg.domain || arg.domain->admits(value);
}

}

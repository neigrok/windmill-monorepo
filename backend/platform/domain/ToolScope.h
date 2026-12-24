#pragma once

#include <algorithm>
#include <array>
#include <iterator>
#include <optional>
#include <set>
#include <sstream>
#include <string>
#include <utility>
#include <vector>

namespace wm {

// How far a CREDENTIAL reaches, enforced by the product's service at its tools; ownership is checked there too.
// No level implies another: naming `write` grants neither `read` nor `delete`.
enum class Access { read, write, del };  // `del` because `delete` is a keyword; the wire spells it out

// Every level, in the one order they are written in.
inline constexpr std::array kAccessLevels{Access::read, Access::write, Access::del};

inline std::string toString(Access access) {
  if (access == Access::write) return "write";
  if (access == Access::del) return "delete";
  return "read";
}

inline std::optional<Access> parseAccess(const std::string& level) {
  if (level == "read") return Access::read;
  if (level == "write") return Access::write;
  if (level == "delete") return Access::del;
  return std::nullopt;
}

// A set of (product, level) pairs. The product is an opaque string: a grant naming a product no service
// serves matches no tool.
class ToolScope {
public:
  using Grant = std::pair<std::string, Access>;

  ToolScope() = default;  // grants nothing
  explicit ToolScope(std::set<Grant> grants) : grants_(std::move(grants)) {}

  bool allows(const std::string& product, Access access) const { return grants_.contains(Grant{product, access}); }

  // Each level this scope grants `product`, in the wire spelling and the order read, write, delete.
  std::vector<std::string> grantsFor(const std::string& product) const {
    std::vector<std::string> grants;
    for (const Access access : kAccessLevels)
      if (allows(product, access)) grants.push_back(product + ":" + toString(access));
    return grants;
  }

  // What a token issued with this scope opens under a grant that allows `allowed`: the levels both name. So a tool signed
  // in again for less is narrowed in every token it holds, and signed in again for more is widened in none.
  ToolScope under(const ToolScope& allowed) const {
    std::set<Grant> shared;
    std::ranges::set_intersection(grants_, allowed.grants_, std::inserter(shared, shared.end()));
    return ToolScope(std::move(shared));
  }

  bool operator==(const ToolScope&) const = default;

private:
  std::set<Grant> grants_;
};

// The words of a scope string, which spaces part.
inline std::vector<std::string> scopeWords(const std::string& scope) {
  std::vector<std::string> words;
  std::istringstream stream(scope);
  for (std::string word; stream >> word;) words.push_back(word);
  return words;
}

// Space-delimited `<product>:<level>` words. One that is malformed or names an unknown level confers nothing, and
// neither does a scope with no words, so what is stored opens what it names alone.
inline ToolScope parseToolScope(const std::string& spaceDelimited) {
  std::set<ToolScope::Grant> grants;
  for (const std::string& word : scopeWords(spaceDelimited)) {
    const std::size_t colon = word.rfind(':');
    if (colon == std::string::npos || colon == 0 || colon + 1 == word.size()) continue;
    if (std::optional<Access> level = parseAccess(word.substr(colon + 1)))
      grants.insert(ToolScope::Grant{word.substr(0, colon), *level});
  }
  return ToolScope(std::move(grants));
}

}

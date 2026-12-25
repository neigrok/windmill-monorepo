#include "platform/domain/ToolScope.h"

#include "test/testing.h"

#include <set>
#include <string>
#include <vector>

using namespace wm;

namespace {
ToolScope of(std::vector<ToolScope::Grant> grants) {
  return ToolScope(std::set<ToolScope::Grant>(grants.begin(), grants.end()));
}
}

TEST(tool_scope_parses_the_wire_spelling_into_product_level_pairs) {
  const ToolScope scope = parseToolScope("roadmap:read gym:read gym:write");
  CHECK(scope.allows("roadmap", Access::read));
  CHECK(scope.allows("gym", Access::read));
  CHECK(scope.allows("gym", Access::write));
  CHECK_FALSE(scope.allows("roadmap", Access::write));
  CHECK_FALSE(scope.allows("journal", Access::read));
}

TEST(tool_scope_never_implies_delete_from_write) {
  const ToolScope scope = parseToolScope("gym:read gym:write");
  CHECK(scope.allows("gym", Access::write));
  CHECK_FALSE(scope.allows("gym", Access::del));
}

TEST(tool_scope_never_implies_read_from_write_either) {
  const ToolScope scope = parseToolScope("gym:write");
  CHECK(scope.allows("gym", Access::write));
  CHECK_FALSE(scope.allows("gym", Access::read));
  CHECK_FALSE(scope.allows("gym", Access::del));
}

TEST(tool_scope_fails_closed_on_anything_it_cannot_read) {
  const ToolScope scope = parseToolScope("roadmap:read gym:admin journal roadmap: :write ROADMAP:READ");
  CHECK(scope.allows("roadmap", Access::read));  // the one legible token survives
  CHECK_FALSE(scope.allows("gym", Access::read));
  CHECK_FALSE(scope.allows("gym", Access::write));
  CHECK_FALSE(scope.allows("gym", Access::del));
  CHECK_FALSE(scope.allows("journal", Access::read));
  CHECK_FALSE(scope.allows("roadmap", Access::write));
  CHECK_FALSE(scope.allows("ROADMAP", Access::read));  // case-sensitive, like every other vocabulary
}

// An agent on the tree carries `roadmap:agent`, which is no level: its key opens nothing at the MCP resource.
TEST(tool_scope_grants_nothing_where_no_word_names_a_level) {
  for (const char* stored : {"", "   ", "\t", "nonsense also-nonsense", "roadmap:agent"})
    CHECK(parseToolScope(stored) == ToolScope{});

  CHECK_EQ(ToolScope{}.grantsFor("roadmap"), std::vector<std::string>{});
}

TEST(tool_scope_names_a_products_grants_in_the_order_read_write_delete) {
  const ToolScope scope = parseToolScope("gym:delete roadmap:read gym:read");
  CHECK_EQ(scope.grantsFor("gym"), (std::vector<std::string>{"gym:read", "gym:delete"}));
  CHECK_EQ(scope.grantsFor("journal"), std::vector<std::string>{});
}

TEST(tool_scope_opens_under_a_grant_what_both_name) {
  const ToolScope token = parseToolScope("roadmap:read gym:read gym:write");

  CHECK(token.under(parseToolScope("gym:read gym:delete")) == parseToolScope("gym:read"));
  CHECK(token.under(parseToolScope("roadmap:read roadmap:write gym:read gym:write gym:delete")) == token);
  CHECK(token.under(parseToolScope("roadmap:write")) == ToolScope{});
  CHECK(token.under(ToolScope{}) == ToolScope{});
}

TEST(tool_scope_levels_spell_delete_in_full_on_the_wire) {
  CHECK_EQ(toString(Access::read), std::string("read"));
  CHECK_EQ(toString(Access::write), std::string("write"));
  CHECK_EQ(toString(Access::del), std::string("delete"));
  CHECK(parseAccess("delete") == std::optional<Access>(Access::del));
  CHECK_FALSE(parseAccess("del").has_value());
}

TEST(tool_scope_of_an_explicit_set_matches_the_parsed_one) {
  CHECK(of({{"gym", Access::del}}) == parseToolScope("gym:delete"));
  CHECK_FALSE(of({{"gym", Access::del}}) == parseToolScope("gym:write"));
}

#include "platform/domain/McpResource.h"

#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <string>
#include <vector>

using namespace wm;

TEST(mcp_resource_is_named_by_its_uri_its_bare_origin_and_by_nothing_at_all) {
  const McpResource mcp = fake::mcpResource();

  std::vector<std::string> named;
  for (const std::string resource :
       {"https://api.windmill.works/mcp", "https://API.windmill.works/mcp/", "https://api.windmill.works", "",
        "https://api.windmill.works/roadmap/mcp", "https://api.windmill.works/gym/mcp", "https://evil.example/mcp",
        "https://api.windmill.works.evil.example"})
    if (mcp.namedBy(resource)) named.push_back(resource);

  CHECK_EQ(named, (std::vector<std::string>{"https://api.windmill.works/mcp", "https://API.windmill.works/mcp/",
                                            "https://api.windmill.works", ""}));
}

TEST(mcp_resource_grants_every_scope_of_the_day_by_name_where_a_request_names_nothing) {
  const McpResource mcp = fake::mcpResource();
  const std::string everyScope = "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete";

  CHECK_EQ(mcp.scopes(), (std::vector<std::string>{"roadmap:read", "roadmap:write", "roadmap:delete", "gym:read",
                                                   "gym:write", "gym:delete"}));
  CHECK_EQ(mcp.everyScope().words(), everyScope);
  CHECK_EQ(mcp.grantedScope("")->words(), everyScope);
  CHECK_EQ(mcp.grantedScope(" \t\r\n")->words(), everyScope);
}

// A word stored as it was asked would open its product the day it joins.
TEST(mcp_resource_grants_the_scopes_of_the_day_a_request_names_once_each_and_in_their_order) {
  const McpResource mcp = fake::mcpResource();
  std::string repeated;
  for (int times = 0; times < 20'000; ++times) repeated += "gym:read ";

  CHECK_EQ(mcp.grantedScope("gym:read")->words(), std::string("gym:read"));
  CHECK_EQ(mcp.grantedScope("gym:read journal:read journal:write")->words(), std::string("gym:read"));
  CHECK_EQ(mcp.grantedScope("gym:write openid roadmap:read gym:read")->words(),
           std::string("roadmap:read gym:read gym:write"));
  CHECK_EQ(mcp.grantedScope(repeated)->words(), std::string("gym:read"));
}

TEST(mcp_resource_grants_nothing_where_no_word_of_a_request_is_a_scope_of_the_day) {
  const McpResource mcp = fake::mcpResource();

  for (const std::string asked : {"openid offline_access", "journal:read", "roadmap:agent", "GYM:READ", "gym:read:delete",
                                  "\xC2\xA0"})
    CHECK_FALSE(mcp.grantedScope(asked).has_value());
  CHECK_FALSE(mcp.grantedScope(std::string(1, '\0')).has_value());
}

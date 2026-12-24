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

TEST(mcp_resource_writes_a_scope_that_names_nothing_out_as_every_scope_of_the_day) {
  const McpResource mcp = fake::mcpResource();
  const std::string everyScope = "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete";

  CHECK_EQ(mcp.scopes(), (std::vector<std::string>{"roadmap:read", "roadmap:write", "roadmap:delete", "gym:read",
                                                   "gym:write", "gym:delete"}));
  CHECK_EQ(mcp.grantedScope(""), everyScope);
  CHECK_EQ(mcp.grantedScope(" \t"), everyScope);
  CHECK_EQ(mcp.grantedScope("gym:read"), std::string("gym:read"));
  CHECK_EQ(mcp.grantedScope("roadmap:agent"), std::string("roadmap:agent"));
}

#include "platform/application/McpKeyService.h"

#include "test/platform/Fakes.h"
#include "test/testing.h"

using namespace wm;
using namespace wm::fake;

TEST(mint_returns_a_one_time_token_and_a_distinct_id_per_key) {
  FakeMcpKeyRepository repo;
  FakeTokens tokens;
  FakeClock clock;
  McpKeyService svc(repo, tokens, clock, mcpResource());

  MintedKey first = *svc.mint(UserId{"u1"}, "d-session", "Laptop");
  CHECK_EQ(first.token, std::string("s1"));
  CHECK_EQ(first.name, std::string("Laptop"));
  CHECK_EQ(first.id, std::string("key1"));
  CHECK_EQ(first.createdMs, static_cast<long long>(clock.now));

  MintedKey second = *svc.mint(UserId{"u1"}, "d-session", "Desktop");
  CHECK_EQ(second.token, std::string("s2"));
  CHECK_EQ(second.id, std::string("key2"));
  CHECK(first.token != second.token);
  CHECK(first.id != second.id);
}

TEST(mint_defaults_a_blank_name_and_caps_a_long_one) {
  FakeMcpKeyRepository repo;
  FakeTokens tokens;
  FakeClock clock;
  McpKeyService svc(repo, tokens, clock, mcpResource());

  CHECK_EQ(svc.mint(UserId{"u1"}, "d-session", "")->name, std::string("MCP key"));
  CHECK_EQ(svc.mint(UserId{"u1"}, "d-session", "   ")->name, std::string("MCP key"));  // whitespace-only is blank too

  const std::string tooLong(80, 'x');
  MintedKey capped = *svc.mint(UserId{"u1"}, "d-session", tooLong);
  CHECK_EQ(capped.name, std::string(60, 'x'));  // capped to 60 characters

  bool found = false;
  for (const McpKeyView& view : svc.list(UserId{"u1"})) {
    if (view.id != capped.id) continue;
    found = true;
    CHECK_EQ(view.name, std::string(60, 'x'));
  }
  CHECK(found);
}

TEST(use_key_returns_the_owners_key_and_refuses_garbage_and_revoked_keys) {
  FakeMcpKeyRepository repo;
  FakeTokens tokens;
  FakeClock clock;
  McpKeyService svc(repo, tokens, clock, mcpResource());

  MintedKey key = *svc.mint(UserId{"u1"}, "d-session", "Laptop");  // token s1 / digest d1
  const std::optional<ActiveKey> used = svc.useKey(key.token);
  REQUIRE(used.has_value());
  CHECK_EQ(used->user, UserId{"u1"});
  CHECK_EQ(used->id, key.id);
  CHECK_EQ(used->name, std::string("Laptop"));
  CHECK_EQ(used->scope, std::string("roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete"));

  CHECK_FALSE(svc.useKey("garbage").has_value());
  CHECK_FALSE(svc.useKey("").has_value());

  CHECK(svc.revoke(UserId{"u1"}, key.id));
  CHECK_FALSE(svc.useKey(key.token).has_value());
}

TEST(list_returns_keys_newest_first_without_the_token_and_reflects_a_touch) {
  FakeMcpKeyRepository repo;
  FakeTokens tokens;
  FakeClock clock;
  McpKeyService svc(repo, tokens, clock, mcpResource());

  MintedKey older = *svc.mint(UserId{"u1"}, "d-session", "Older");
  clock.now += 1000;
  MintedKey newer = *svc.mint(UserId{"u1"}, "d-session", "Newer");

  std::vector<McpKeyView> keys = svc.list(UserId{"u1"});
  REQUIRE_EQ(keys.size(), 2u);
  CHECK_EQ(keys[0].id, newer.id);  // newest first
  CHECK_EQ(keys[0].name, std::string("Newer"));
  CHECK_EQ(keys[1].id, older.id);
  CHECK_FALSE(keys[0].lastUsedMs.has_value());
  CHECK_FALSE(keys[1].lastUsedMs.has_value());

  clock.now += 1000;
  const long long usedAt = static_cast<long long>(clock.now);
  CHECK(svc.useKey(newer.token).has_value());

  std::vector<McpKeyView> after = svc.list(UserId{"u1"});
  REQUIRE_EQ(after.size(), 2u);
  CHECK_EQ(after[0].id, newer.id);
  REQUIRE(after[0].lastUsedMs.has_value());
  CHECK_EQ(*after[0].lastUsedMs, usedAt);
  CHECK_FALSE(after[1].lastUsedMs.has_value());
}

TEST(revoke_is_scoped_to_the_owner_and_stops_resolution) {
  FakeMcpKeyRepository repo;
  FakeTokens tokens;
  FakeClock clock;
  McpKeyService svc(repo, tokens, clock, mcpResource());

  MintedKey key = *svc.mint(UserId{"u1"}, "d-session", "Laptop");

  CHECK_FALSE(svc.revoke(UserId{"u2"}, key.id));
  CHECK_FALSE(svc.revoke(UserId{"u1"}, "key-nope"));
  CHECK(svc.useKey(key.token).has_value());

  CHECK(svc.revoke(UserId{"u1"}, key.id));
  CHECK_FALSE(svc.useKey(key.token).has_value());
  CHECK_EQ(svc.list(UserId{"u1"}).size(), 0u);
}

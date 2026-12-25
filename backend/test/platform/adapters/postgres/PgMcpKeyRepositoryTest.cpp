#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgMcpKeyRepository.h"
#include "test/PgTestPool.h"
#include "test/testing.h"

#include <cstdlib>
#include <string>

using namespace wm;

// A key is stored through a live session of an open account and through nothing else: a session signed out, expired or
// another account's, and an account closed, store no key.
TEST(pg_mcp_key_is_stored_only_through_a_live_session_of_an_open_account) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  PgAuthRepository auth{pgTestPool()};
  PgMcpKeyRepository keys{pgTestPool()};
  const UserId account{"a4400000-0000-4000-8000-000000000001"};
  const UserId other{"a4400000-0000-4000-8000-000000000002"};
  const UnixMs now = 1700000000000;
  const auto exec = [](const std::string& sql) {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec(sql);
    tx.commit();
  };
  exec("DELETE FROM users WHERE id IN ('" + account.str() + "','" + other.str() + "')");
  exec("INSERT INTO users(id,email) VALUES('" + account.str() + "','key-insert-pg@example.com'),('" + other.str() +
       "','other-key-insert-pg@example.com')");
  auth.insertSession("key-session-live", account, now + 1000000, "", now);
  auth.insertSession("key-session-ended", account, now + 1000000, "", now);
  auth.insertSession("key-session-expired", account, now + 10, "", now);
  auth.insertSession("key-session-other", other, now + 1000000, "", now);
  auth.deleteSession("key-session-ended");

  CHECK(keys.insert("key-live", account, "Laptop", "gym:read", now + 100, "key-session-live").has_value());
  CHECK_FALSE(keys.insert("key-ended", account, "Laptop", "gym:read", now + 100, "key-session-ended"));
  CHECK_FALSE(keys.insert("key-expired", account, "Laptop", "gym:read", now + 100, "key-session-expired"));
  CHECK_FALSE(keys.insert("key-foreign", account, "Laptop", "gym:read", now + 100, "key-session-other"));
  exec("UPDATE users SET deleted_at = now(), closes_at = now() + interval '30 days' WHERE id = '" + account.str() + "'");
  CHECK_FALSE(keys.insert("key-closed", account, "Laptop", "gym:read", now + 100, "key-session-live"));
  exec("UPDATE users SET deleted_at = NULL, closes_at = NULL WHERE id = '" + account.str() + "'");
  CHECK_EQ(keys.list(account).size(), std::size_t{1});
  CHECK(keys.findActiveKey("key-live", now + 100).has_value());

  exec("DELETE FROM users WHERE id IN ('" + account.str() + "','" + other.str() + "')");
}

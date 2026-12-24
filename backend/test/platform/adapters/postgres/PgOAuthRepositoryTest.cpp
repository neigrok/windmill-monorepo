#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgOAuthRepository.h"
#include "test/PgTestPool.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <chrono>
#include <cstdlib>
#include <future>
#include <memory>
#include <string>
#include <thread>

using namespace wm;

namespace {

std::int64_t wallMs() {
  return std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::system_clock::now().time_since_epoch())
      .count();
}

// No account of the consent cases below, so each begins and ends on none.
void fresh() {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM users WHERE email LIKE 'pg-oauth-consent-%'");
  txn.commit();
}

std::string scalar(const std::string& statement) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(statement);
  return rows.empty() || rows[0][0].is_null() ? "" : rows[0][0].as<std::string>();
}

// Waits until a backend waits on a lock running a statement that starts with `prefix`.
bool blockedOn(const std::string& prefix) {
  for (int tries = 0; tries < 100; ++tries) {
    const std::string waiting = scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND query LIKE '" + prefix + "%'");
    if (waiting != "0") return true;
    std::this_thread::sleep_for(std::chrono::milliseconds(20));
  }
  return false;
}

// Another account's token holding the access digest a refresh's new pair takes, so the refresh stops at its INSERT
// holding what it took before, until the holder lets go. It is Bo's, so it shares no lock of Ada's.
struct HeldDigest {
  pqxx::connection connection{std::getenv("DATABASE_URL")};
  pqxx::work held{connection};
  HeldDigest(const std::string& digest, const UserId& other) {
    held.exec("INSERT INTO oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, scope, expires_ms) "
              "VALUES ($1, $2, 'pg-oauth-consent-holder', $3::uuid, 'r', 'gym:read', 0)",
              pqxx::params{digest, digest + "-held", other.str()});
  }
};

StoredToken consent(const UserId& user, UnixMs now, const std::string& scope = "gym:read") {
  return StoredToken{"pg-oauth-consent-client", user, "https://mcp.example.com/mcp", scope, now + 60'000, 0};
}

}

// An authorization code is bound to the session its consent was given through, read in the statement that spends it: it
// exchanges, once, while that session is live, and a code whose session was signed out, expired, or was never named, as
// a code from before codes named one, is spent for nothing.
TEST(pg_oauth_code_exchanges_only_while_the_session_it_was_issued_through_is_live) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  const auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  PgAuthRepository auth{pgTestPool(), nullptr, {}, oauth};
  const UserId account{"a3300000-0000-4000-8000-000000000001"};
  const UnixMs now = 1700000000000;
  const auto rows = [](const std::string& sql, const std::string& account) {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    const pqxx::result result = tx.exec_params(sql, account);
    tx.commit();
    return result;
  };
  rows("DELETE FROM users WHERE id=$1::uuid", account.str());
  rows("INSERT INTO users(id,email) VALUES($1::uuid,'oauth-code-pg@example.com')", account.str());
  {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec("INSERT INTO oauth_clients(client_id,redirect_uris) VALUES('code-session-client',ARRAY['https://client.example/cb']) "
            "ON CONFLICT DO NOTHING");
    tx.commit();
  }
  auth.insertSession("code-session-live", account, now + 1000000, "", now);
  auth.insertSession("code-session-ended", account, now + 1000000, "", now);
  auth.insertSession("code-session-expiring", account, now + 10, "", now);
  const StoredCode code{"code-session-client", account, "https://client.example/cb", "challenge", "resource", "gym:read", now + 1000000};
  REQUIRE(oauth->insertCode("code-live", code, "code-session-live", now));
  REQUIRE(oauth->insertCode("code-ended", code, "code-session-ended", now));
  REQUIRE(oauth->insertCode("code-expired", code, "code-session-expiring", now));
  rows("INSERT INTO oauth_codes(code_hash,client_id,user_id,redirect_uri,code_challenge,resource,scope,expires_ms) "
       "VALUES('code-unbound','code-session-client',$1::uuid,'https://client.example/cb','challenge','resource','gym:read',1700001000000)",
       account.str());
  auth.deleteSession("code-session-ended");

  const std::optional<StoredCode> taken = oauth->takeCode("code-live", now + 100);
  REQUIRE(taken.has_value());
  CHECK_EQ(taken->clientId, std::string("code-session-client"));
  CHECK(taken->user == account);
  CHECK_FALSE(oauth->takeCode("code-live", now + 100));
  CHECK_FALSE(oauth->takeCode("code-ended", now + 100));
  CHECK_FALSE(oauth->takeCode("code-expired", now + 100));
  CHECK_FALSE(oauth->takeCode("code-unbound", now + 100));
  CHECK_EQ(rows("SELECT count(*) FROM oauth_codes WHERE user_id=$1::uuid", account.str())[0][0].as<int>(), 0);

  rows("DELETE FROM users WHERE id=$1::uuid", account.str());
  PgLease connection{*pgTestPool()};
  pqxx::work tx{*connection};
  tx.exec("DELETE FROM oauth_clients WHERE client_id='code-session-client'");
  tx.commit();
}

// With no roadmap service, a revocation that meets a refresh mid-way waits for it, then takes the pair it made: no pair
// outlives its consent.
TEST(pg_oauth_a_refresh_racing_a_grant_revocation_leaves_no_pair_that_serves) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  fresh();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-oauth-consent-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-oauth-consent-bo@example.com"}, "Bo");
  REQUIRE(oauth->insertToken("pg-oauth-consent-access-1", "pg-oauth-consent-refresh-1", consent(ada.id, now),
                             now + 3'600'000, now));

  HeldDigest holder{"pg-oauth-consent-access-2", bo.id};
  const RefreshedPair pair{"pg-oauth-consent-access-2", "pg-oauth-consent-refresh-2", "gym:read", now + 60'000, now + 3'600'000};
  auto refreshed = std::async(std::launch::async, [&] {
    return oauth->refresh("pg-oauth-consent-refresh-1", "pg-oauth-consent-client", pair, now);
  });
  REQUIRE(blockedOn("INSERT INTO oauth_tokens"));
  auto revoked = std::async(std::launch::async, [&] { oauth->revokeGrant(ada.id, "pg-oauth-consent-client"); });
  revoked.wait_for(std::chrono::milliseconds(500));
  holder.held.abort();
  const RefreshRotation rotation = refreshed.get();
  revoked.get();

  CHECK(rotation.outcome == RefreshOutcome::rotated);
  CHECK(!oauth->findAccessToken("pg-oauth-consent-access-2").has_value());
  CHECK_EQ(scalar("SELECT count(*) FROM oauth_tokens WHERE user_id = '" + ada.id.str() + "'"), std::string("0"));
  fresh();
}

// A refresh holds the account's row before its grant's, as a close does, so the two queue and neither fails.
TEST(pg_oauth_a_refresh_and_an_account_close_on_one_account_never_deadlock) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  fresh();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-oauth-consent-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-oauth-consent-bo@example.com"}, "Bo");
  REQUIRE(oauth->insertToken("pg-oauth-consent-access-1", "pg-oauth-consent-refresh-1", consent(ada.id, now),
                             now + 3'600'000, now));

  HeldDigest holder{"pg-oauth-consent-access-2", bo.id};
  const RefreshedPair pair{"pg-oauth-consent-access-2", "pg-oauth-consent-refresh-2", "gym:read", now + 60'000, now + 3'600'000};
  auto refreshed = std::async(std::launch::async, [&] {
    return oauth->refresh("pg-oauth-consent-refresh-1", "pg-oauth-consent-client", pair, now);
  });
  REQUIRE(blockedOn("INSERT INTO oauth_tokens"));
  std::string closeFailure;
  auto closed = std::async(std::launch::async, [&] {
    try {
      repo.closeAccount(ada.id, now, now + 86'400'000);
    } catch (const std::exception& error) {
      closeFailure = error.what();
    }
  });
  closed.wait_for(std::chrono::milliseconds(500));
  holder.held.abort();
  std::string refreshFailure;
  try {
    refreshed.get();
  } catch (const std::exception& error) {
    refreshFailure = error.what();
  }
  closed.get();

  CHECK_EQ(refreshFailure, std::string());
  CHECK_EQ(closeFailure, std::string());
  CHECK_EQ(scalar("SELECT count(*) FROM oauth_tokens WHERE user_id = '" + ada.id.str() + "'"), std::string("0"));
  fresh();
}

// Compared before anything is spent or read as reuse, a client the token was not issued to changes no row of the sign-in,
// whether the token is live or spent, and the token's own client renews right after.
TEST(pg_oauth_a_refresh_by_any_client_but_the_tokens_own_changes_no_row) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  fresh();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-oauth-consent-ada@example.com"}, "Ada");
  REQUIRE(oauth->insertToken("pg-oauth-consent-access-1", "pg-oauth-consent-refresh-1", consent(ada.id, now),
                             now + 3'600'000, now));
  const RefreshedPair second{"pg-oauth-consent-access-2", "pg-oauth-consent-refresh-2", "gym:read", now + 60'000, now + 3'600'000};
  REQUIRE(oauth->refresh("pg-oauth-consent-refresh-1", "pg-oauth-consent-client", second, now).outcome ==
          RefreshOutcome::rotated);

  const std::string signIn =
      "SELECT string_agg(line, chr(10) ORDER BY line) FROM ("
      "SELECT to_jsonb(t)::text AS line FROM oauth_tokens t WHERE user_id = '" + ada.id.str() + "' UNION ALL "
      "SELECT to_jsonb(g)::text FROM oauth_grants g WHERE user_id = '" + ada.id.str() + "') rows";
  const std::string before = scalar(signIn);
  const RefreshedPair third{"pg-oauth-consent-access-3", "pg-oauth-consent-refresh-3", "gym:read", now + 60'000, now + 3'600'000};
  for (const std::string client : {"pg-oauth-consent-another", "nobody", ""})
    for (const std::string presented : {"pg-oauth-consent-refresh-2", "pg-oauth-consent-refresh-1"}) {
      const RefreshRotation refused = oauth->refresh(presented, client, third, now + 60'000);
      CHECK(refused.outcome == RefreshOutcome::foreignClient);
      CHECK_FALSE(refused.grant.has_value());
    }

  CHECK_EQ(scalar(signIn), before);
  CHECK(oauth->refresh("pg-oauth-consent-refresh-2", "pg-oauth-consent-client", third, now + 60'000).outcome ==
        RefreshOutcome::rotated);
  fresh();
}

// A refresh keeps the audience, so a grant's rotated tokens name their server once; a token spent with no pair in its place
// names none, and neither does another account's.
TEST(pg_oauth_a_listed_grant_holds_each_resource_its_unspent_tokens_are_bound_to) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  fresh();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-oauth-consent-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-oauth-consent-bo@example.com"}, "Bo");
  const auto connect = [&](const std::string& token, const std::string& client, const UserId& user,
                           const std::string& resource, UnixMs at) {
    return oauth->insertToken("pg-oauth-consent-" + token, "pg-oauth-consent-" + token + "-refresh",
                              StoredToken{client, user, resource, "gym:read", now + 60'000, 0}, now + 3'600'000, at);
  };
  REQUIRE(connect("gym", "both", ada.id, "https://mcp.example.com/gym/mcp", now));
  REQUIRE(connect("roadmap", "both", ada.id, "https://mcp.example.com/roadmap/mcp", now));
  REQUIRE(connect("spent", "signed-out", ada.id, "https://mcp.example.com/gym/mcp", now - 1));
  REQUIRE(connect("other", "signed-out", bo.id, "https://mcp.example.com/roadmap/mcp", now));
  const RefreshedPair pair{"pg-oauth-consent-roadmap-2", "pg-oauth-consent-roadmap-2-refresh", "gym:read", now + 60'000, now + 3'600'000};
  REQUIRE(oauth->refresh("pg-oauth-consent-roadmap-refresh", "both", pair, now).outcome == RefreshOutcome::rotated);
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE oauth_tokens SET rotated_ms = 1 WHERE token_hash = 'pg-oauth-consent-spent'");
    txn.commit();
  }

  std::string listed;
  for (const GrantView& grant : oauth->listGrants(ada.id)) {
    listed += grant.clientId + ":";
    for (const std::string& resource : grant.resources) listed += " " + resource;
    listed += "\n";
  }
  CHECK_EQ(listed, std::string("both: https://mcp.example.com/gym/mcp https://mcp.example.com/roadmap/mcp\nsigned-out:\n"));
  fresh();
}

// A token is read by either digest with its own scope and its grant's, which the client's last sign-in set, and a refresh
// stores the scope it is given.
TEST(pg_oauth_a_token_is_read_with_its_grants_scope_and_refreshed_with_the_scope_it_carries_on) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  fresh();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-oauth-consent-ada@example.com"}, "Ada");
  REQUIRE(oauth->insertToken("pg-oauth-consent-access-1", "pg-oauth-consent-refresh-1",
                             consent(ada.id, now, "roadmap:read gym:read"), now + 3'600'000, now));
  REQUIRE(oauth->insertToken("pg-oauth-consent-access-2", "pg-oauth-consent-refresh-2", consent(ada.id, now, "gym:read"),
                             now + 3'600'000, now));

  const auto scopes = [](const std::optional<ActingToken>& token) {
    return token ? token->token.scope + " under " + token->grant.scope : "none";
  };
  CHECK_EQ(scopes(oauth->findAccessToken("pg-oauth-consent-access-1")), std::string("roadmap:read gym:read under gym:read"));
  CHECK_EQ(scopes(oauth->findRefreshToken("pg-oauth-consent-refresh-1")), std::string("roadmap:read gym:read under gym:read"));
  CHECK_EQ(scopes(oauth->findRefreshToken("pg-oauth-consent-access-1")), std::string("none"));

  const RefreshedPair pair{"pg-oauth-consent-access-3", "pg-oauth-consent-refresh-3", "gym:read", now + 60'000, now + 3'600'000};
  REQUIRE(oauth->refresh("pg-oauth-consent-refresh-1", "pg-oauth-consent-client", pair, now).outcome == RefreshOutcome::rotated);
  CHECK_EQ(scopes(oauth->findAccessToken("pg-oauth-consent-access-3")), std::string("gym:read under gym:read"));

  oauth->revokeGrant(ada.id, "pg-oauth-consent-client");
  CHECK_EQ(scopes(oauth->findRefreshToken("pg-oauth-consent-refresh-3")), std::string("none"));
  fresh();
}

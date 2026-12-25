#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "platform/adapters/http/AuthApi.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/adapters/postgres/PgAccountFootprint.h"
#include "platform/adapters/postgres/PgAuthRepository.h"

#include "test/DrogonLoopback.h"
#include "test/PgTestPool.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <json/json.h>
#include <pqxx/pqxx>

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <iostream>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>

// Opt-in integration test: needs a live local Postgres with the schema applied and WM_PG_TEST set; otherwise every
// case reports skip. It seeds its own rows.
using namespace wm;

namespace {
const char* kNeedsPostgres = "WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7";

const std::string kSam = "66666666-6666-4666-8666-666666666666";
const std::string kEve = "77777777-7777-4777-8777-777777777777";
const std::string kFold = "88888888-8888-4888-8888-888888888888";

void reset() {
  PgLease c{*pgTestPool()};
  pqxx::work w{*c};
  w.exec("DELETE FROM sessions WHERE user_id IN ('" + kSam + "', '" + kEve + "', '" + kFold + "')");
  w.exec("DELETE FROM magic_links WHERE email = 'sam-pgtest@example.com' OR token_hash LIKE 'pgtest-%'");
  w.exec("DELETE FROM user_identities WHERE subject LIKE 'pgtest-%'");
  w.exec("INSERT INTO users (id, email) VALUES ('" + kSam + "', 'sam-pgtest@example.com'), ('" + kEve + "', 'eve-pgtest@example.com'), ('" +
         kFold + "', 'fold-pgtest@example.com') ON CONFLICT (id) DO NOTHING");
  w.commit();
}
}

TEST(pg_auth_a_session_is_ended_by_its_id_or_with_the_others_and_only_by_its_own_account) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  reset();
  PgAuthRepository repo{pgTestPool()};
  for (const std::string digest : {"pgtest-sam-1", "pgtest-sam-2", "pgtest-sam-3"}) repo.insertSession(digest, UserId{kSam}, 9'000'000'000'000, "", 1);
  repo.insertSession("pgtest-eve-1", UserId{kEve}, 9'000'000'000'000, "", 1);

  const auto standing = [&repo] {
    std::vector<std::string> live;
    for (const std::string digest : {"pgtest-sam-1", "pgtest-sam-2", "pgtest-sam-3", "pgtest-eve-1"})
      if (repo.findSession(digest)) live.push_back(digest);
    return live;
  };

  const std::string first = repo.findSession("pgtest-sam-1")->id;
  const StoredSession byId = *repo.findSessionById(first);
  CHECK_EQ(byId.id + " " + byId.digest + " " + byId.user.str(), first + " pgtest-sam-1 " + kSam);
  std::string capitals = first;
  std::transform(capitals.begin(), capitals.end(), capitals.begin(), [](unsigned char c) { return std::toupper(c); });
  CHECK_EQ(repo.findSessionById(capitals)->id, first);

  repo.revokeSession(UserId{kEve}, first);
  CHECK_EQ(standing(), (std::vector<std::string>{"pgtest-sam-1", "pgtest-sam-2", "pgtest-sam-3", "pgtest-eve-1"}));
  repo.revokeSession(UserId{kSam}, capitals);
  repo.revokeSession(UserId{kSam}, first);
  CHECK_EQ(standing(), (std::vector<std::string>{"pgtest-sam-2", "pgtest-sam-3", "pgtest-eve-1"}));
  CHECK_FALSE(repo.findSessionById(first).has_value());

  CHECK_FALSE(repo.findSessionById("not-a-uuid").has_value());
  repo.revokeSession(UserId{kSam}, "not-a-uuid");

  repo.revokeSessionsExcept(UserId{kSam}, "pgtest-sam-2");
  CHECK_EQ(standing(), (std::vector<std::string>{"pgtest-sam-2", "pgtest-eve-1"}));
}

// Folded again, as a second link of the same caller from another tab reaches it, the account is gone: nothing changes.
TEST(pg_auth_folding_an_account_moves_its_doors_and_ends_its_sessions) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  reset();
  auto footprint = std::make_shared<PgAccountFootprint>(pgTestPool(), std::vector<OwnedTable>{{"feedback", "user_id"}});
  PgAuthRepository repo{pgTestPool(), footprint};
  for (const std::string digest : {"pgtest-fold-1", "pgtest-fold-2"}) repo.insertSession(digest, UserId{kFold}, 9'000'000'000'000, "", 1);
  repo.insertSession("pgtest-eve-1", UserId{kEve}, 9'000'000'000'000, "", 1);
  repo.bindIdentity(Provider::google, "pgtest-fold-door", UserId{kFold}, "fold-pgtest@example.com");
  for (const std::string digest : {"pgtest-fold-link-1", "pgtest-fold-link-2"})
    repo.insertLink(digest, digest + "-code", Email{"eve-pgtest@example.com"}, 1, 9'000'000'000'000, "");

  const AuthRepository::FoldOutcome folded = repo.foldAccount(UserId{kFold}, UserId{kEve}, "pgtest-fold-link-1", 2);
  const AuthRepository::FoldOutcome spent = repo.foldAccount(UserId{kFold}, UserId{kEve}, "pgtest-fold-link-1", 3);
  const AuthRepository::FoldOutcome again = repo.foldAccount(UserId{kFold}, UserId{kEve}, "pgtest-fold-link-2", 3);

  REQUIRE(std::holds_alternative<AuthRepository::Folded>(folded));
  CHECK(std::holds_alternative<AuthRepository::FoldLinkSpent>(spent));
  CHECK(std::holds_alternative<AuthRepository::FoldedAccountGone>(again));
  CHECK(!repo.findLink("pgtest-fold-link-2")->consumed);
  CHECK_FALSE(repo.findUserById(UserId{kFold}).has_value());
  CHECK_FALSE(repo.findSession("pgtest-fold-1").has_value());
  CHECK_FALSE(repo.findSession("pgtest-fold-2").has_value());
  CHECK(repo.findSession("pgtest-eve-1").has_value());
  CHECK_EQ(repo.findIdentity(Provider::google, "pgtest-fold-door"), std::optional<UserId>{UserId{kEve}});
}

TEST(pg_auth_refresh_answers_whether_the_session_row_was_updated) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  reset();
  PgAuthRepository repo{pgTestPool()};
  repo.insertSession("pgtest-refresh", UserId{kSam}, 9'000'000'000'000, "", 1);
  CHECK(repo.refreshSession("pgtest-refresh", 9'000'000'000'001, 2, ""));
  CHECK_FALSE(repo.refreshSession("pgtest-no-session", 9'000'000'000'001, 2, ""));
  REQUIRE(repo.findSession("pgtest-refresh").has_value());
  CHECK_EQ(repo.findSession("pgtest-refresh")->expiresAt, 9'000'000'000'001ULL);
}

TEST(pg_auth_a_session_keeps_the_user_agent_its_requests_send_and_never_the_address_they_come_from) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  reset();
  PgAuthRepository repo{pgTestPool()};
  fake::FakeEmail email;
  OpenSslTokenGenerator tokens;
  fake::FakeClock clock;
  fake::FakeAccountFootprint footprint;
  const auto auth =
      std::make_shared<AuthService>(repo, email, tokens, clock, footprint, "https://windmill.works");
  AuthApi api{auth, nullptr, false, SessionCookieScopes{"", ""}};
  const auto storedRow = [](const std::string& digest) {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    return parse(w.exec_params("SELECT to_jsonb(sessions)::text FROM sessions WHERE token_hash = $1", digest)[0][0]
                     .as<std::string>());
  };

  auth->requestLink("sam-pgtest@example.com", "", std::nullopt, "", [](AuthService::RequestResult) {});
  const std::string& url = email.sent.back().url;
  const std::string link = url.substr(url.find("token=") + 6);
  const drogon::HttpRequestPtr signIn = wm::test::DrogonLoopback::received("POST", "/v1/auth/verify",
      {"Host: auth", "Content-Type: application/json", "User-Agent: Firefox/128", "CF-Connecting-IP: 203.0.113.7"},
      R"({"sessionTransport":"bearer","token":")" + link + "\"}");
  Json::Value signedIn;
  api.verify(signIn, [&signedIn](const drogon::HttpResponsePtr& response) { signedIn = *response->getJsonObject(); });
  REQUIRE(signedIn["session"].isString());
  const std::string session = signedIn["session"].asString();
  const Json::Value minted = storedRow(tokens.digestOf(session));
  CHECK_EQ(minted["user_agent"].asString(), std::string("Firefox/128"));
  CHECK_EQ(dump(minted).find("203.0.113.7"), std::string::npos);

  clock.now += 60'000;
  const drogon::HttpRequestPtr revalidation = wm::test::DrogonLoopback::received("GET", "/v1/me",
      {"Host: auth", "Authorization: Bearer " + session, "User-Agent: Firefox/129", "X-Forwarded-For: 198.51.100.4"});
  api.me(revalidation, [](const drogon::HttpResponsePtr&) {});
  const Json::Value revalidated = storedRow(tokens.digestOf(session));
  CHECK_EQ(revalidated["user_agent"].asString(), std::string("Firefox/129"));
  CHECK_EQ(dump(revalidated).find("198.51.100.4"), std::string::npos);
}

namespace {
const std::string kErased = "5a5a0000-0000-4000-8000-00000000e7a5";
const std::string kErasedEmail = "erase-sam-pgtest@example.com";
const std::string kKept = "e7e00000-0000-4000-8000-00000000e7a5";
const UnixMs kClosedAt = 1'700'000'000'000;

std::string withAccounts(std::string sql) {
  for (const auto& [name, id] : {std::pair{std::string("SAM"), kErased}, std::pair{std::string("EVE"), kKept}})
    for (std::size_t at = sql.find(name); at != std::string::npos; at = sql.find(name, at)) sql.replace(at, name.size(), id);
  return sql;
}

// What erasure leaves of a closed account until a fresh run plants it again: the accounting rows it keeps on purpose.
void eraseLeftovers(PgAuthRepository& repo) {
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    w.exec("DELETE FROM ai_installation_accounts WHERE device_id = 'erase-pgtest-device'");
    w.exec(withAccounts("DELETE FROM account_closures WHERE account_id IN ('SAM', 'EVE')"));
    w.exec(withAccounts("UPDATE users SET deleted_at = to_timestamp(0), closes_at = to_timestamp(0) WHERE id IN ('SAM', 'EVE')"));
    w.commit();
  }
  repo.eraseAccount(UserId{kErased}, kClosedAt);
  repo.eraseAccount(UserId{kKept}, kClosedAt);
  PgLease c{*pgTestPool()};
  pqxx::work w{*c};
  w.exec(withAccounts("DELETE FROM owed_subscription_unbinds WHERE account_id IN ('SAM', 'EVE')"));
  w.exec("DELETE FROM owed_apple_revokes WHERE seal_key = 'erase-pgtest-key'");
  w.exec("DELETE FROM period_grants WHERE period_id = '6e7a5e00-0000-4000-8000-0000000e7a5e'");
  w.commit();
}

// Every column through which a row can belong to an account: its id under any of the names the schema gives it, any
// column with a foreign key to users, and its address.
struct AccountColumn {
  std::string table;
  std::string column;
};
std::vector<AccountColumn> accountColumns(pqxx::work& w) {
  const pqxx::result rows = w.exec(
      "SELECT c.table_name, c.column_name FROM information_schema.columns c "
      "JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name "
      "WHERE c.table_schema = 'public' AND t.table_type = 'BASE TABLE' AND ("
      "  c.column_name IN ('user_id', 'account_id', 'actor', 'email', 'email_at_link')"
      "  OR (c.table_name, c.column_name) IN ("
      "    SELECT r.relname::text, a.attname::text FROM pg_constraint k "
      "    JOIN pg_class r ON r.oid = k.conrelid "
      "    JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = ANY (k.conkey) "
      "    WHERE k.contype = 'f' AND k.confrelid = 'users'::regclass)) "
      "ORDER BY 1, 2");
  std::vector<AccountColumn> columns;
  for (const auto& row : rows) columns.push_back({row[0].template as<std::string>(), row[1].template as<std::string>()});
  return columns;
}

// A row that names the address but belongs to an open account by its user_id is that account's, not the erased one's.
int rowsOfTheErasedAccount(pqxx::work& w, const AccountColumn& at, const std::set<std::string>& ownedByUserId) {
  const std::string rows = "SELECT count(*)::int FROM " + w.quote_name(at.table) + " WHERE ";
  const std::string column = w.quote_name(at.column);
  if (at.column == "email" || at.column == "email_at_link") {
    const std::string unowned = ownedByUserId.count(at.table) ? " AND user_id IS NULL" : "";
    return w.exec_params(rows + "lower(" + column + "::text) = lower($1)" + unowned, kErasedEmail)[0][0].as<int>();
  }
  return w.exec_params(rows + column + "::text = $1", kErased)[0][0].as<int>();
}

std::set<std::string> tablesOwnedByUserId(const std::vector<AccountColumn>& columns) {
  std::set<std::string> tables;
  for (const AccountColumn& at : columns)
    if (at.column == "user_id") tables.insert(at.table);
  return tables;
}

int count(const std::string& sql) {
  PgLease c{*pgTestPool()};
  pqxx::work w{*c};
  return w.exec("SELECT count(*)::int FROM " + withAccounts(sql))[0][0].as<int>();
}
}

TEST(pg_auth_erasing_a_closed_account_leaves_no_row_the_platform_keys_to_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  int toldErased = 0;
  PgAuthRepository repo{pgTestPool(), nullptr, [&toldErased] { ++toldErased; }};
  eraseLeftovers(repo);
  toldErased = 0;
  // Kept on purpose: the AI relations keep an opaque account id with no address or content (AUTH.md); sign-in
  // credentials and closure receipts are collected at their own expiry; the unbind the erasure owes the subscription
  // service keeps the id until the service takes it (subscriptions.md §6.4). The revoke it owes Apple keeps the sealed
  // token alone, no id, so no account-shaped column finds it.
  const std::set<std::string> kept = {"ai_installation_accounts", "magic_links", "apple_tickets", "account_closures",
                                      "owed_subscription_unbinds"};
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    w.exec(withAccounts(R"SQL(
INSERT INTO users (id, email, name) VALUES ('SAM', 'erase-sam-pgtest@example.com', 'Sam'), ('EVE', 'erase-eve-pgtest@example.com', 'Eve');
INSERT INTO sessions (token_hash, user_id, expires_ms) VALUES ('erase-session', 'SAM', 9000000000000);
INSERT INTO account_closures (operation_id, account_id, proof_hash, requested_ms, closes_ms, expires_ms) VALUES ('e7a50000-0000-4000-8000-000000000001', 'SAM', repeat('a',64), 1, 2, 3);
INSERT INTO user_identities (provider, subject, user_id) VALUES ('google', 'erase-subject', 'SAM');
INSERT INTO user_identities (provider, subject, user_id, seal_key, refresh_token_sealed) VALUES ('apple', 'erase-apple-subject', 'SAM', 'erase-pgtest-key', 'erase-pgtest-box');
INSERT INTO mcp_keys (token_hash, user_id, scope, created_ms) VALUES ('erase-key', 'SAM', 'gym:read', 1);
INSERT INTO oauth_grants (user_id, client_id, scope, granted_ms) VALUES ('SAM', 'erase-client', 'gym:read', 1);
INSERT INTO oauth_codes (code_hash, client_id, user_id, redirect_uri, code_challenge, resource, scope, expires_ms) VALUES ('erase-code', 'erase-client', 'SAM', 'https://a/cb', 'c', 'r', 'gym:read', 1);
INSERT INTO oauth_tokens (token_hash, client_id, user_id, resource, scope, expires_ms) VALUES ('erase-token', 'erase-client', 'SAM', 'r', 'gym:read', 1);
INSERT INTO events (user_id, name) VALUES ('SAM', 'erase_event');
INSERT INTO feedback (user_id, message) VALUES ('SAM', 'erase note');
INSERT INTO feedback (message, email) VALUES ('erase ghost note', 'Erase-Sam-PGTest@example.com');
INSERT INTO server_errors (actor, path) VALUES ('SAM', '/erase');
INSERT INTO account_entitlements (account_id, entitlement, seq) VALUES ('SAM', '{}', 1);
INSERT INTO period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, statement_epoch, statement_seq, owed_since_ms) VALUES ('6e7a5e00-0000-4000-8000-0000000e7a5e', 'SAM', 0, 1, 1, 'erase-pgtest', 1, 0);
INSERT INTO feedback (user_id, message, email) VALUES ('EVE', 'erase eve typed sam', 'erase-sam-pgtest@example.com');
INSERT INTO ai_installation_accounts (device_id, account_id, bound_at_ms) VALUES ('erase-pgtest-device', 'SAM', 1);
INSERT INTO ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) VALUES ('SAM', 'echoes', 'on', 1, 1);
)SQL"));
    // Stamped closed by hand: a close revokes the account's credentials first, and this inventory needs the erasure to
    // take every table itself.
    w.exec_params("UPDATE users SET deleted_at = to_timestamp($2::double precision / 1000.0), "
                  "closes_at = to_timestamp($3::double precision / 1000.0) WHERE id = $1::uuid",
                  kErased, static_cast<long long>(kClosedAt - AuthPolicy::closeGraceMs), static_cast<long long>(kClosedAt));
    w.commit();
  }

  // A row in every table that can hold one, so a table the erasure misses is a table this test sees survive.
  std::map<std::string, int> seeded;
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    const std::vector<AccountColumn> columns = accountColumns(w);
    for (const AccountColumn& at : columns) seeded[at.table] += rowsOfTheErasedAccount(w, at, tablesOwnedByUserId(columns));
  }
  std::vector<std::string> unseeded;
  for (const auto& [table, rows] : seeded)
    if (rows == 0 && !kept.count(table)) unseeded.push_back(table);
  for (const std::string& table : unseeded) std::cerr << "  account-keyed table this test plants no row in: " << table << "\n";
  CHECK(unseeded.empty());

  CHECK_FALSE(repo.eraseAccount(UserId{kErased}, kClosedAt - 1));   // its grace still runs
  CHECK(repo.eraseAccount(UserId{kErased}, kClosedAt));
  CHECK_FALSE(repo.eraseAccount(UserId{kErased}, kClosedAt));       // nothing left to erase

  std::vector<std::string> survivors;
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    const std::vector<AccountColumn> columns = accountColumns(w);
    for (const AccountColumn& at : columns)
      if (!kept.count(at.table) && rowsOfTheErasedAccount(w, at, tablesOwnedByUserId(columns)) > 0)
        survivors.push_back(at.table + "." + at.column);
  }
  for (const std::string& survivor : survivors) std::cerr << "  survived the erasure: " << survivor << "\n";
  CHECK(survivors.empty());
  // What the erasure keeps, and everything of another account's.
  CHECK_EQ(count("ai_installation_accounts WHERE account_id = 'SAM' AND device_id = 'erase-pgtest-device'"), 1);
  CHECK_EQ(count("account_closures WHERE account_id = 'SAM'"), 1);
  CHECK_EQ(count("owed_subscription_unbinds WHERE account_id = 'SAM' AND attempts = 0 AND next_attempt_ms IS NULL"), 1);
  CHECK_EQ(count("owed_apple_revokes WHERE seal_key = 'erase-pgtest-key' AND refresh_token_sealed = 'erase-pgtest-box' "
                 "AND attempts = 0 AND next_attempt_ms IS NULL"), 1);
  // The account's grant outlives it without its account, owed a close in the AI service (subscriptions.md §6.4).
  CHECK_EQ(count("period_grants WHERE period_id = '6e7a5e00-0000-4000-8000-0000000e7a5e' AND account_id IS NULL "
                 "AND erased_at_ms IS NOT NULL AND owed_since_ms IS NOT NULL"), 1);
  CHECK_EQ(toldErased, 1);
  CHECK_EQ(count("users WHERE id = 'EVE'"), 1);
  CHECK_EQ(count("feedback WHERE user_id = 'EVE' AND message = 'erase eve typed sam'"), 1);

  eraseLeftovers(repo);
}

TEST(pg_auth_a_revive_that_commits_first_keeps_the_account_from_erasure) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  PgAuthRepository repo{pgTestPool()};
  eraseLeftovers(repo);
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    w.exec(withAccounts("INSERT INTO users (id, email) VALUES ('SAM', 'erase-sam-pgtest@example.com')"));
    w.commit();
  }
  repo.closeAccount(UserId{kErased}, kClosedAt - AuthPolicy::closeGraceMs, kClosedAt);

  CHECK(repo.reviveUser(UserId{kErased}, kClosedAt) == AuthRepository::Revival::refused);  // final from closes_at on
  bool listed = false;
  for (const UserId& closed : repo.finalClosedAccounts(kClosedAt, 100000)) listed = listed || closed.str() == kErased;
  CHECK(listed);
  CHECK(repo.reviveUser(UserId{kErased}, kClosedAt - 1) == AuthRepository::Revival::revived);
  REQUIRE(repo.findUserById(UserId{kErased}).has_value());
  CHECK_FALSE(repo.findUserById(UserId{kErased})->closesAt.has_value());
  CHECK_FALSE(repo.eraseAccount(UserId{kErased}, kClosedAt));
  for (const UserId& closed : repo.finalClosedAccounts(kClosedAt, 100000)) CHECK(closed.str() != kErased);

  eraseLeftovers(repo);
}

TEST(pg_auth_a_close_from_before_closes_at_existed_is_never_final_until_a_deploy_dates_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  PgAuthRepository repo{pgTestPool()};
  eraseLeftovers(repo);
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    w.exec(withAccounts("INSERT INTO users (id, email, deleted_at) VALUES ('SAM', 'erase-sam-pgtest@example.com', to_timestamp(1))"));
    w.commit();
  }
  CHECK_FALSE(repo.eraseAccount(UserId{kErased}, kClosedAt));
  for (const UserId& closed : repo.finalClosedAccounts(kClosedAt, 100000)) CHECK(closed.str() != kErased);
  CHECK(repo.reviveUser(UserId{kErased}, kClosedAt) == AuthRepository::Revival::revived);
  eraseLeftovers(repo);
}

TEST(pg_auth_two_first_sign_ins_at_one_address_both_land_on_the_one_account) {
  if (!std::getenv("WM_PG_TEST")) SKIP(kNeedsPostgres);
  PgAuthRepository repo{pgTestPool()};
  eraseLeftovers(repo);
  const User first = repo.createUser(Email{kErasedEmail}, "first");
  const User second = repo.createUser(Email{kErasedEmail}, "second");
  CHECK_EQ(second.id, first.id);
  CHECK_EQ(second.name, std::string("first"));
  {
    PgLease c{*pgTestPool()};
    pqxx::work w{*c};
    w.exec_params("DELETE FROM users WHERE id = $1::uuid", first.id.str());
    w.commit();
  }
}

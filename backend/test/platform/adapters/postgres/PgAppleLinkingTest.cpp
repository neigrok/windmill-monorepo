#include "platform/adapters/postgres/PgAuthRepository.h"
#include "test/PgTestPool.h"
#include "test/testing.h"

#include <chrono>
#include <future>
#include <string>
#include <thread>
#include <variant>
#include <vector>

using namespace wm;

namespace {
struct Fixture {
  PgAuthRepository repo{pgTestPool(), std::make_shared<PgAccountFootprint>(pgTestPool(),
      std::vector<OwnedTable>{{"feedback", "user_id"}, {"mcp_keys", "user_id"}})};
  User mine;
  User other;
  UnixMs now = 1'700'000'000'000;
  ProviderIdentity identity{Provider::apple, "pg-apple-linking", Email{"pg-apple-new@example.com"}, "Sam Gold", true, true};
  Fixture() : mine(create("pg-apple-mine@example.com")), other(create("pg-apple-other@example.com")) {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM magic_links WHERE token_hash LIKE 'pg-apple-%'");
    txn.exec("DELETE FROM apple_tickets WHERE token_hash LIKE 'pg-apple-%'");
    txn.exec("DELETE FROM user_identities WHERE subject LIKE 'pg-apple-%'");
    txn.exec("DELETE FROM owed_apple_revokes WHERE seal_key LIKE 'pg-apple-%'");
    txn.commit();
  }
  User create(const std::string& email) {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec_params("DELETE FROM feedback WHERE user_id IN (SELECT id FROM users WHERE email=$1)", email);
    txn.exec_params("DELETE FROM users WHERE email=$1", email);
    txn.commit();
    return repo.createUser(Email{email}, "Sam");
  }
  ~Fixture() {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM feedback WHERE user_id IN (SELECT id FROM users WHERE email LIKE 'pg-apple-%')");
    txn.exec("DELETE FROM users WHERE email LIKE 'pg-apple-%'");
    txn.exec("DELETE FROM magic_links WHERE token_hash LIKE 'pg-apple-%'");
    txn.exec("DELETE FROM apple_tickets WHERE token_hash LIKE 'pg-apple-%'");
    txn.exec("DELETE FROM owed_apple_revokes WHERE seal_key LIKE 'pg-apple-%'");
    txn.commit();
  }
  // The sealed refresh token `subject`'s door keeps, as `key/box`, or `-` for none.
  static std::string kept(const std::string& subject) {
    PgLease lease{*pgTestPool()};
    pqxx::read_transaction txn{*lease};
    const pqxx::result rows = txn.exec_params(
        "SELECT coalesce(seal_key || '/' || refresh_token_sealed, '-') FROM user_identities "
        "WHERE provider='apple' AND subject=$1", subject);
    return rows.empty() ? "no door" : rows[0][0].as<std::string>();
  }
  // Every revoke owed for this fixture's tokens, as `key/box attempts=n`, oldest first.
  static std::vector<std::string> owed() {
    PgLease lease{*pgTestPool()};
    pqxx::read_transaction txn{*lease};
    const pqxx::result rows = txn.exec(
        "SELECT seal_key || '/' || refresh_token_sealed || ' attempts=' || attempts FROM owed_apple_revokes "
        "WHERE seal_key LIKE 'pg-apple-%' ORDER BY id");
    std::vector<std::string> text;
    for (pqxx::result::size_type at = 0; at < rows.size(); ++at) text.push_back(rows[at][0].as<std::string>());
    return text;
  }
  void ticket(const std::string& digest = "pg-apple-ticket") {
    repo.insertAppleTicket(digest, {identity, now + AuthPolicy::appleTicketLifetimeMs});
  }
  AppleTicketResult redeem(const std::string& digest = "pg-apple-ticket", const std::optional<UserId>& target = std::nullopt,
                           const std::string& session = "pg-apple-session") {
    return repo.redeemAppleTicket(digest, now, target, "Sam Gold", session, sessionExpiry(now), "phone");
  }
  // A sign-in through `door` on `mine`, whose erasure nothing owes.
  std::optional<User> signIn(const ProviderIdentity& door, const std::string& session) {
    return std::get<std::optional<User>>(repo.signInApple(door, mine.id, session, sessionExpiry(now), "", now));
  }
};
}

TEST(pg_apple_tickets_roundtrip_verified_identity_and_expire_at_fifteen_minutes) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  auto stored = f.repo.findAppleTicket("pg-apple-ticket", f.now);
  REQUIRE(stored);
  CHECK_EQ(stored->identity.subject, f.identity.subject);
  CHECK_EQ(stored->identity.email, f.identity.email);
  CHECK_EQ(stored->identity.name, f.identity.name);
  CHECK(stored->identity.emailVerified);
  CHECK(stored->identity.relayEmail);
  CHECK_EQ(stored->expiresAt, f.now + AuthPolicy::appleTicketLifetimeMs);
  CHECK(f.repo.findAppleTicket("pg-apple-ticket", stored->expiresAt - 1));
  CHECK(!f.repo.findAppleTicket("pg-apple-ticket", stored->expiresAt));
  CHECK(!f.repo.findAppleTicket("raw-ticket-secret", f.now));
  CHECK(!f.repo.findUserByEmail(f.identity.email));
  f.now = stored->expiresAt;
  CHECK(f.redeem().outcome == AppleTicketOutcome::expired);
  CHECK(!f.repo.findSession("pg-apple-session"));
}

TEST(pg_apple_creation_spends_ticket_binds_metadata_and_mints_session_atomically) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  const auto result = f.redeem();
  REQUIRE(result.user);
  CHECK(result.outcome == AppleTicketOutcome::completed);
  CHECK(result.created);
  CHECK_EQ(result.user->name, std::string("Sam Gold"));
  CHECK_EQ(f.repo.findIdentity(Provider::apple, f.identity.subject), std::optional<UserId>{result.user->id});
  CHECK(f.repo.findSession("pg-apple-session"));
  CHECK(!f.repo.findAppleTicket("pg-apple-ticket", f.now));
  CHECK(f.redeem().outcome == AppleTicketOutcome::expired);
  const auto methods = f.repo.signInMethods(result.user->id);
  REQUIRE_EQ(methods.size(), std::size_t{1});
  CHECK_EQ(methods[0].email, f.identity.email.value);
  CHECK(methods[0].relay);
}

TEST(pg_apple_ticket_redeems_once_under_concurrent_requests) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  auto first = std::async(std::launch::async, [&] { return f.redeem("pg-apple-ticket", f.mine.id, "pg-apple-session-one"); });
  auto second = std::async(std::launch::async, [&] { return f.redeem("pg-apple-ticket", f.mine.id, "pg-apple-session-two"); });
  const auto a = first.get(), b = second.get();
  CHECK((a.outcome == AppleTicketOutcome::completed && b.outcome == AppleTicketOutcome::expired) ||
        (b.outcome == AppleTicketOutcome::completed && a.outcome == AppleTicketOutcome::expired));
  CHECK_EQ(f.repo.listSessions(f.mine.id).size(), std::size_t{1});
}

TEST(pg_apple_subject_race_rolls_back_creation_and_keeps_ticket_live) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  CHECK(f.repo.tryBindIdentity(f.identity, f.other.id));
  CHECK(f.redeem().outcome == AppleTicketOutcome::identityTaken);
  CHECK(f.redeem("pg-apple-ticket", f.mine.id).outcome == AppleTicketOutcome::identityTaken);
  CHECK(!f.repo.findUserByEmail(f.identity.email));
  CHECK(!f.repo.findSession("pg-apple-session"));
  CHECK(f.repo.findAppleTicket("pg-apple-ticket", f.now));
  CHECK_EQ(f.repo.findIdentity(Provider::apple, f.identity.subject), std::optional<UserId>{f.other.id});
  CHECK(!f.repo.tryBindIdentity(f.identity, f.mine.id));
}

TEST(pg_apple_distinct_tickets_cannot_bind_one_subject_to_different_accounts_concurrently) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket("pg-apple-one");
  f.ticket("pg-apple-two");
  auto first = std::async(std::launch::async, [&] { return f.redeem("pg-apple-one", f.mine.id, "pg-apple-session-one"); });
  auto second = std::async(std::launch::async, [&] { return f.redeem("pg-apple-two", f.other.id, "pg-apple-session-two"); });
  const auto a = first.get(), b = second.get();
  CHECK((a.outcome == AppleTicketOutcome::completed && b.outcome == AppleTicketOutcome::identityTaken) ||
        (b.outcome == AppleTicketOutcome::completed && a.outcome == AppleTicketOutcome::identityTaken));
  CHECK_EQ(f.repo.listSessions(f.mine.id).size() + f.repo.listSessions(f.other.id).size(), std::size_t{1});
}

TEST(pg_apple_takeover_deletes_an_empty_account_and_ends_its_sessions_alone) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  CHECK(f.repo.tryBindIdentity(f.identity, f.other.id));
  f.repo.insertSession("pg-apple-old", f.other.id, sessionExpiry(f.now), "", f.now);
  f.repo.insertSession("pg-apple-mine", f.mine.id, sessionExpiry(f.now), "", f.now);
  auto changed = f.identity;
  changed.email = Email{"changed@example.com"}; changed.relayEmail = false;
  const auto revoked = f.repo.takeOverIdentity(changed, f.other.id, f.mine.id, f.now);
  REQUIRE(std::holds_alternative<AuthRepository::Folded>(revoked));
  CHECK(!f.repo.findUserById(f.other.id));
  CHECK(!f.repo.findSession("pg-apple-old"));
  CHECK(f.repo.findSession("pg-apple-mine"));
  CHECK_EQ(f.repo.findIdentity(Provider::apple, f.identity.subject), std::optional<UserId>{f.mine.id});
  const auto methods = f.repo.signInMethods(f.mine.id);
  REQUIRE_EQ(methods.size(), std::size_t{1});
  CHECK_EQ(methods[0].email, f.identity.email.value);
  CHECK(methods[0].relay);
}

TEST(pg_apple_takeover_rechecks_every_footprint_and_never_deletes_data) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  for (const int state : {0, 1}) {
    Fixture f;
    CHECK(f.repo.tryBindIdentity(f.identity, f.other.id));
    f.repo.insertSession("pg-apple-old", f.other.id, sessionExpiry(f.now), "", f.now);
    {
      PgLease lease{*pgTestPool()}; pqxx::work txn{*lease};
      if (state == 0) txn.exec_params("INSERT INTO feedback(user_id,message) VALUES($1::uuid,'Feedback')", f.other.id.str());
      if (state == 1) txn.exec_params("INSERT INTO mcp_keys(token_hash,user_id,scope,created_ms) VALUES('pg-apple-key',$1::uuid,'gym:read',1)", f.other.id.str());
      txn.commit();
    }
    CHECK(std::holds_alternative<AuthRepository::FoldRefused>(
        f.repo.takeOverIdentity(f.identity, f.other.id, f.mine.id, f.now)));
    CHECK(f.repo.findUserById(f.other.id));
    CHECK(f.repo.findSession("pg-apple-old"));
    CHECK_EQ(f.repo.findIdentity(Provider::apple, f.identity.subject), std::optional<UserId>{f.other.id});
  }
}

TEST(pg_apple_unbind_is_scoped_and_preserves_account_sessions_and_other_providers) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  CHECK(f.repo.tryBindIdentity(f.identity, f.mine.id));
  auto other = f.identity; other.subject = "pg-apple-other-subject";
  CHECK(f.repo.tryBindIdentity(other, f.other.id));
  f.repo.bindIdentity(Provider::google, "pg-apple-google", f.mine.id, f.mine.email.value);
  f.repo.insertSession("pg-apple-mine", f.mine.id, sessionExpiry(f.now), "", f.now);
  CHECK(f.repo.unbindIdentity(Provider::apple, f.mine.id));
  CHECK(!f.repo.unbindIdentity(Provider::apple, f.mine.id));
  CHECK(!f.repo.findIdentity(Provider::apple, f.identity.subject));
  CHECK(f.repo.findIdentity(Provider::apple, other.subject));
  CHECK(f.repo.findIdentity(Provider::google, "pg-apple-google"));
  CHECK(f.repo.findUserById(f.mine.id));
  CHECK(f.repo.findSession("pg-apple-mine"));
}

TEST(pg_apple_ticket_checked_again_before_code_consumption_when_another_request_spent_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  f.repo.insertLink("pg-apple-code", "code-digest", f.mine.email, f.now, linkExpiry(f.now), "");
  REQUIRE(f.repo.findAppleTicket("pg-apple-ticket", f.now));
  CHECK(f.redeem().outcome == AppleTicketOutcome::completed);
  const auto result = f.repo.redeemAppleTicket("pg-apple-ticket", f.now, f.mine.id, "", "pg-apple-loser-session",
                                             sessionExpiry(f.now), "", "pg-apple-code");
  CHECK(result.outcome == AppleTicketOutcome::expired);
  const auto code = f.repo.findLink("pg-apple-code");
  REQUIRE(code);
  CHECK(!code->consumed);
  CHECK(!f.repo.findSession("pg-apple-loser-session"));
}

TEST(pg_apple_code_no_account_spends_only_code_and_a_followup_code_can_attach) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  f.repo.insertLink("pg-apple-code-no-account", "code-digest", Email{"unknown@example.com"}, f.now, linkExpiry(f.now), "");
  auto result = f.repo.redeemAppleTicket("pg-apple-ticket", f.now, std::nullopt, "", "pg-apple-no-account-session",
                                        sessionExpiry(f.now), "", "pg-apple-code-no-account");
  CHECK(result.outcome == AppleTicketOutcome::noAccount);
  CHECK(f.repo.findLink("pg-apple-code-no-account")->consumed);
  CHECK(f.repo.findAppleTicket("pg-apple-ticket", f.now));
  CHECK(!f.repo.findUserByEmail(f.identity.email));
  CHECK(!f.repo.findSession("pg-apple-no-account-session"));
  f.repo.insertLink("pg-apple-code-followup", "code-digest", f.mine.email, f.now, linkExpiry(f.now), "");
  f.repo.closeAccount(f.mine.id, f.now, closesAt(f.now));
  result = f.repo.redeemAppleTicket("pg-apple-ticket", f.now, f.mine.id, "", "pg-apple-followup-session",
                                   sessionExpiry(f.now), "", "pg-apple-code-followup");
  CHECK(result.outcome == AppleTicketOutcome::completed);
  REQUIRE(result.user);
  CHECK_EQ(result.user->id, f.mine.id);
  CHECK(!result.user->deletedAt);
  CHECK(!f.repo.findAppleTicket("pg-apple-ticket", f.now));
}

TEST(pg_apple_binding_session_failure_rolls_back_ticket_code_and_identity_together) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  f.repo.insertLink("pg-apple-code-failure", "code-digest", f.mine.email, f.now, linkExpiry(f.now), "");
  f.repo.insertSession("pg-apple-duplicate-session", f.other.id, sessionExpiry(f.now), "", f.now);
  bool failed = false;
  try {
    f.repo.redeemAppleTicket("pg-apple-ticket", f.now, f.mine.id, "", "pg-apple-duplicate-session",
                             sessionExpiry(f.now), "", "pg-apple-code-failure");
  } catch (const pqxx::unique_violation&) { failed = true; }
  CHECK(failed);
  CHECK(f.repo.findAppleTicket("pg-apple-ticket", f.now));
  CHECK(!f.repo.findLink("pg-apple-code-failure")->consumed);
  CHECK(!f.repo.findIdentity(Provider::apple, f.identity.subject));
  CHECK(f.repo.findSession("pg-apple-duplicate-session"));
}

TEST(pg_apple_distinct_create_tickets_for_one_subject_have_one_created_success_and_one_expiry) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket("pg-apple-one"); f.ticket("pg-apple-two");
  auto first = std::async(std::launch::async, [&] { return f.redeem("pg-apple-one", std::nullopt, "pg-apple-session-one"); });
  auto second = std::async(std::launch::async, [&] { return f.redeem("pg-apple-two", std::nullopt, "pg-apple-session-two"); });
  const auto a = first.get(), b = second.get();
  CHECK((a.outcome == AppleTicketOutcome::completed && a.created && b.outcome == AppleTicketOutcome::expired) ||
        (b.outcome == AppleTicketOutcome::completed && b.created && a.outcome == AppleTicketOutcome::expired));
  const auto user = f.repo.findUserByEmail(f.identity.email);
  REQUIRE(user);
  CHECK_EQ(f.repo.listSessions(user->id).size(), std::size_t{1});
  CHECK(!f.repo.findAppleTicket("pg-apple-one", f.now));
  CHECK(!f.repo.findAppleTicket("pg-apple-two", f.now));
}

TEST(pg_apple_matched_email_session_failure_rolls_back_binding_and_revival) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.repo.closeAccount(f.mine.id, f.now, closesAt(f.now));
  f.repo.insertSession("pg-apple-duplicate-session", f.other.id, sessionExpiry(f.now), "", f.now);
  bool failed = false;
  try {
    f.signIn(f.identity, "pg-apple-duplicate-session");
  } catch (const pqxx::unique_violation&) { failed = true; }
  CHECK(failed);
  CHECK(!f.repo.findIdentity(Provider::apple, f.identity.subject));
  CHECK(f.repo.findUserById(f.mine.id)->deletedAt);
  const std::optional<User> signedIn = f.signIn(f.identity, "pg-apple-matched-session");
  REQUIRE(signedIn);
  CHECK(!signedIn->deletedAt);
  CHECK(f.repo.findIdentity(Provider::apple, f.identity.subject));
  CHECK(f.repo.findSession("pg-apple-matched-session"));
}

TEST(pg_apple_create_never_reuses_an_account_that_appeared_at_the_ticket_email) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.ticket();
  const auto existing = f.repo.createUser(f.identity.email, "Existing");
  CHECK(f.redeem().outcome == AppleTicketOutcome::expired);
  CHECK_EQ(f.repo.findUserById(existing.id)->name, std::string("Existing"));
  CHECK(!f.repo.findIdentity(Provider::apple, f.identity.subject));
  CHECK(!f.repo.findSession("pg-apple-session"));
}

namespace {
void preservesFootprint(const std::string& table, const std::string& insert) {
  Fixture f;
  auto footprint = std::make_shared<PgAccountFootprint>(pgTestPool(), std::vector<OwnedTable>{{table,"user_id"}});
  PgAuthRepository repo{pgTestPool(), footprint};
  CHECK(repo.tryBindIdentity(f.identity, f.other.id));
  repo.insertSession("pg-apple-old", f.other.id, sessionExpiry(f.now), "", f.now);
  CHECK(!footprint->anyData(f.other.id));
  {
    PgLease lease{*pgTestPool()}; pqxx::work txn{*lease};
    txn.exec_params(insert, f.other.id.str());
    txn.commit();
  }
  CHECK(footprint->anyData(f.other.id));
  CHECK(std::holds_alternative<AuthRepository::FoldRefused>(repo.takeOverIdentity(f.identity, f.other.id, f.mine.id, f.now)));
  CHECK(repo.findUserById(f.other.id));
  CHECK(repo.findSession("pg-apple-old"));
  CHECK_EQ(repo.findIdentity(Provider::apple, f.identity.subject), std::optional<UserId>{f.other.id});
  PgLease lease{*pgTestPool()}; pqxx::work txn{*lease};
  CHECK_EQ(txn.exec_params("SELECT count(*) FROM " + table + " WHERE user_id=$1::uuid", f.other.id.str())[0][0].as<int>(), 1);
}
}

TEST(pg_apple_takeover_preserves_feedback_alone) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  preservesFootprint("feedback", R"(INSERT INTO feedback(user_id,message) VALUES($1::uuid,'Feedback'))");
}

TEST(pg_apple_takeover_preserves_oauth_codes_alone) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  preservesFootprint("oauth_codes", R"(INSERT INTO oauth_codes(code_hash,client_id,user_id,redirect_uri,code_challenge,resource,scope,expires_ms) VALUES('pg-apple-code','client',$1::uuid,'https://client.test','challenge','resource','gym:read',1))");
}

TEST(pg_apple_takeover_preserves_oauth_tokens_alone) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  preservesFootprint("oauth_tokens", R"(INSERT INTO oauth_tokens(token_hash,refresh_hash,client_id,user_id,resource,scope,expires_ms,refresh_expires_ms) VALUES('pg-apple-access','pg-apple-refresh','client',$1::uuid,'resource','gym:read',1,2))");
}

TEST(pg_apple_takeover_waits_for_a_first_write_then_rechecks_the_committed_footprint) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  CHECK(f.repo.tryBindIdentity(f.identity, f.other.id));
  std::future<AuthRepository::TakeOverOutcome> takeover;
  {
    PgLease lease{*pgTestPool()}; pqxx::work txn{*lease};
    txn.exec_params("SELECT id FROM users WHERE id=$1::uuid FOR KEY SHARE", f.other.id.str());
    txn.exec_params("INSERT INTO feedback(user_id,message) VALUES($1::uuid,'Feedback')", f.other.id.str());
    takeover = std::async(std::launch::async, [&] {
      return f.repo.takeOverIdentity(f.identity, f.other.id, f.mine.id, f.now);
    });
    CHECK(takeover.wait_for(std::chrono::milliseconds(100)) == std::future_status::timeout);
    txn.commit();
  }
  CHECK(std::holds_alternative<AuthRepository::FoldRefused>(takeover.get()));
  CHECK(f.repo.findUserById(f.other.id));
  CHECK_EQ(f.repo.findIdentity(Provider::apple, f.identity.subject), std::optional<UserId>{f.other.id});
}

TEST(pg_apple_a_door_keeps_the_newest_sealed_token_and_a_sign_in_that_brings_none_keeps_what_it_has) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  auto first = f.identity;
  first.appleRefreshToken = SealedSecret{"pg-apple-key", "first-box"};
  auto second = f.identity;
  second.appleRefreshToken = SealedSecret{"pg-apple-key", "second-box"};

  REQUIRE(f.signIn(first, "pg-apple-s1"));
  const std::string afterFirst = Fixture::kept(f.identity.subject);
  REQUIRE(f.signIn(second, "pg-apple-s2"));
  const std::string afterSecond = Fixture::kept(f.identity.subject);
  REQUIRE(f.signIn(f.identity, "pg-apple-s3"));
  const std::string afterNone = Fixture::kept(f.identity.subject);
  const bool boundElsewhere = f.repo.tryBindIdentity(first, f.other.id);

  CHECK_EQ(afterFirst, std::string("pg-apple-key/first-box"));
  CHECK_EQ(afterSecond, std::string("pg-apple-key/second-box"));
  CHECK_EQ(afterNone, std::string("pg-apple-key/second-box"));
  CHECK(!boundElsewhere);
  CHECK_EQ(Fixture::kept(f.identity.subject), std::string("pg-apple-key/second-box"));
  CHECK(Fixture::owed().empty());
}

TEST(pg_apple_a_ticket_carries_its_sealed_token_to_the_door_and_a_spent_ticket_keeps_none) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  f.identity.appleRefreshToken = SealedSecret{"pg-apple-key", "ticket-box"};
  f.ticket();
  const auto stored = f.repo.findAppleTicket("pg-apple-ticket", f.now);

  const auto result = f.redeem();

  REQUIRE(stored);
  CHECK_EQ(stored->identity.appleRefreshToken, f.identity.appleRefreshToken);
  REQUIRE(result.user);
  CHECK(result.outcome == AppleTicketOutcome::completed);
  CHECK_EQ(Fixture::kept(f.identity.subject), std::string("pg-apple-key/ticket-box"));
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  CHECK_EQ(txn.exec("SELECT count(*)::int FROM apple_tickets WHERE token_hash='pg-apple-ticket' AND consumed_ms IS NOT NULL "
                    "AND seal_key IS NULL AND refresh_token_sealed IS NULL")[0][0].as<int>(), 1);
}

TEST(pg_apple_spending_a_subjects_tickets_fills_a_door_holding_none_keeps_one_holding_its_own_and_leaves_others_live) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  auto older = f.identity;
  older.appleRefreshToken = SealedSecret{"pg-apple-key", "older-box"};
  auto newer = f.identity;
  newer.appleRefreshToken = SealedSecret{"pg-apple-key", "newer-box"};
  auto held = f.identity;
  held.subject = "pg-apple-held-subject";
  held.appleRefreshToken = SealedSecret{"pg-apple-key", "door-box"};
  auto heldTicket = held;
  heldTicket.appleRefreshToken = SealedSecret{"pg-apple-key", "held-ticket-box"};
  auto other = f.identity;
  other.subject = "pg-apple-other-subject";
  other.appleRefreshToken = SealedSecret{"pg-apple-key", "other-box"};
  REQUIRE(f.repo.tryBindIdentity(f.identity, f.mine.id));
  REQUIRE(f.repo.tryBindIdentity(held, f.other.id));
  f.repo.insertAppleTicket("pg-apple-older", {older, f.now + 1'000});
  f.repo.insertAppleTicket("pg-apple-newer", {newer, f.now + 2'000});
  f.repo.insertAppleTicket("pg-apple-bare", {f.identity, f.now + 3'000});
  f.repo.insertAppleTicket("pg-apple-lapsed", {older, f.now});
  f.repo.insertAppleTicket("pg-apple-held", {heldTicket, f.now + 2'000});
  f.repo.insertAppleTicket("pg-apple-other", {other, f.now + 2'000});

  f.repo.spendAppleTicketsOnDoor(f.identity.subject, f.now);
  f.repo.spendAppleTicketsOnDoor(held.subject, f.now);

  CHECK_EQ(Fixture::kept(f.identity.subject), std::string("pg-apple-key/newer-box"));
  CHECK_EQ(Fixture::kept(held.subject), std::string("pg-apple-key/door-box"));
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT token_hash || (CASE WHEN consumed_ms IS NULL THEN ' live ' ELSE ' spent ' END) || "
      "coalesce(refresh_token_sealed, '-') FROM apple_tickets WHERE token_hash LIKE 'pg-apple-%' ORDER BY token_hash");
  std::vector<std::string> tickets;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at) tickets.push_back(rows[at][0].as<std::string>());
  CHECK_EQ(tickets, (std::vector<std::string>{"pg-apple-bare spent -", "pg-apple-held spent -",
                                              "pg-apple-lapsed spent -", "pg-apple-newer spent -",
                                              "pg-apple-older spent -", "pg-apple-other live other-box"}));
}

TEST(pg_apple_a_door_deleted_holding_a_token_owes_its_revoke_once_and_a_door_moved_or_holding_none_owes_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  Fixture f;
  auto moved = f.identity;
  moved.subject = "pg-apple-moved";
  moved.appleRefreshToken = SealedSecret{"pg-apple-key", "moved-box"};
  auto bare = f.identity;
  bare.subject = "pg-apple-bare";
  f.identity.appleRefreshToken = SealedSecret{"pg-apple-key", "unbound-box"};
  CHECK(f.repo.tryBindIdentity(f.identity, f.mine.id));
  CHECK(f.repo.tryBindIdentity(moved, f.other.id));
  CHECK(f.repo.tryBindIdentity(bare, f.other.id));

  CHECK(f.repo.unbindIdentity(Provider::apple, f.mine.id));
  const std::vector<std::string> afterUnbind = Fixture::owed();
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM user_identities WHERE subject='pg-apple-bare'");
    txn.commit();
  }
  const auto revoked = f.repo.takeOverIdentity(moved, f.other.id, f.mine.id, f.now);

  CHECK_EQ(afterUnbind, (std::vector<std::string>{"pg-apple-key/unbound-box attempts=0"}));
  REQUIRE(std::holds_alternative<AuthRepository::Folded>(revoked));
  CHECK(!f.repo.findUserById(f.other.id));
  CHECK_EQ(Fixture::kept("pg-apple-moved"), std::string("pg-apple-key/moved-box"));
  CHECK_EQ(Fixture::owed(), (std::vector<std::string>{"pg-apple-key/unbound-box attempts=0"}));
}

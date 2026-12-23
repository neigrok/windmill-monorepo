#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgMcpKeyRepository.h"
#include "platform/adapters/postgres/PgRetentionStore.h"
#include "platform/application/AuthService.h"
#include "platform/application/McpKeyService.h"
#include "test/PgTestPool.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <atomic>
#include <barrier>
#include <chrono>
#include <future>
#include <fstream>
#include <iterator>
#include <thread>

using namespace wm;
using wm::fake::completed;

namespace {
struct ClosureDatabase {
  std::shared_ptr<PgOAuthRepository> oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  std::shared_ptr<PgMcpKeyRepository> keys = std::make_shared<PgMcpKeyRepository>(pgTestPool());
  PgAuthRepository auth{pgTestPool(), nullptr, {}, oauth, keys};
  UserId account{"a1100000-0000-4000-8000-000000000001"};
  UserId other{"a1100000-0000-4000-8000-000000000002"};
  UnixMs now = 1700000000000;
  AccountClosure operation{"a2200000-0000-4000-8000-000000000001", std::string(64, 'a'), now};
  // The pair a refresh that is refused would have stored.
  RefreshedPair next{"next-access", "next-refresh", 0, 0};

  ClosureDatabase() {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec("DROP TRIGGER IF EXISTS closure_test_fault ON users");
    tx.exec("DROP FUNCTION IF EXISTS closure_test_fault()");
    tx.exec_params("DELETE FROM account_closures WHERE account_id IN ($1::uuid,$2::uuid)", account.str(), other.str());
    tx.exec_params("DELETE FROM users WHERE id IN ($1::uuid,$2::uuid)", account.str(), other.str());
    tx.exec("DELETE FROM magic_links WHERE email='closure-pg@example.com'");
    tx.exec_params("INSERT INTO users(id,email) VALUES($1::uuid,'closure-pg@example.com'),($2::uuid,'other-closure-pg@example.com')",
        account.str(), other.str());
    tx.exec("INSERT INTO oauth_clients(client_id,redirect_uris) VALUES('closure-test-client',ARRAY['https://client.example/callback']) ON CONFLICT DO NOTHING");
    tx.commit();
    auth.insertSession("closure-session", account, now + 1000000, "", now);
    auth.insertSession("closure-other", other, now + 1000000, "", now);
    oauth->insertCode("closure-code", {"closure-test-client", account, "https://client.example/callback", "challenge", "resource", "", now + 1000000}, "closure-session", now);
    oauth->insertToken("closure-token", "closure-refresh", {"closure-test-client", account, "resource", "", now + 1000000}, now + 2000000, now);
    keys->insert("closure-key", account, "Laptop", now, "closure-session");
  }

  ~ClosureDatabase() {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec("DROP TRIGGER IF EXISTS closure_test_fault ON users");
    tx.exec("DROP FUNCTION IF EXISTS closure_test_fault()");
    tx.exec_params("DELETE FROM account_closures WHERE account_id IN ($1::uuid,$2::uuid)", account.str(), other.str());
    tx.exec_params("DELETE FROM users WHERE id IN ($1::uuid,$2::uuid)", account.str(), other.str());
    tx.exec("DELETE FROM magic_links WHERE email='closure-pg@example.com'");
    tx.exec("DELETE FROM oauth_clients WHERE client_id='closure-test-client'");
    tx.commit();
  }

  struct At : Clock {
    UnixMs ms;
    explicit At(UnixMs ms) : ms(ms) {}
    std::uint64_t nowMs() override { return ms; }
  };

  AccountCloseResult close(PgAuthRepository& repository, const AccountClosure& closure, const std::string& session, UnixMs at) {
    At clock{at};
    return repository.closeWithReceipt(account, closure, session, clock);
  }

  // Whether `waiters` statements of this database wait for a lock within 10 s.
  bool lockWaitersReach(long long waiters) {
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(10);
    while (std::chrono::steady_clock::now() < deadline) {
      {
        PgLease connection{*pgTestPool()};
        pqxx::work tx{*connection};
        if (tx.exec("SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND datname = current_database()")[0][0]
                .as<long long>() >= waiters) return true;
      }
      std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    return false;
  }

  ClosureReceipt expected() const {
    return {ClosureOutcome::closed, now + AuthPolicy::closeGraceMs, now + AuthPolicy::closeReceiptLifetimeMs};
  }

  std::vector<long long> rows() {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    const auto rows = tx.exec_params(
        "SELECT (SELECT count(*) FROM sessions WHERE user_id=$1::uuid),"
        "(SELECT count(*) FROM oauth_tokens WHERE user_id=$1::uuid),"
        "(SELECT count(*) FROM oauth_codes WHERE user_id=$1::uuid),"
        "(SELECT count(*) FROM oauth_grants WHERE user_id=$1::uuid),"
        "(SELECT count(*) FROM mcp_keys WHERE user_id=$1::uuid),"
        "(SELECT count(*) FROM account_closures WHERE account_id=$1::uuid)", account.str());
    std::vector<long long> result;
    for (const auto& field : rows[0]) result.push_back(field.as<long long>());
    return result;
  }
};
}

TEST(pg_account_closure_is_atomic_and_a_new_repository_recovers_the_same_result) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  const auto first = h.close(h.auth, h.operation, "closure-session", h.now);
  CHECK_EQ(first.receipt, h.expected());
  CHECK_EQ(first.revoked.sessions, (std::vector<std::string>{"closure-session"}));
  CHECK_EQ(first.revoked.keys, std::size_t{1});
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 1}));
  CHECK_EQ(h.auth.findUserById(h.account)->closesAt, std::optional<UnixMs>{h.expected().closesAt});
  CHECK(h.auth.findSession("closure-other").has_value());
  PgAuthRepository restarted{pgTestPool(), nullptr, {}, h.oauth, h.keys};
  CHECK_EQ(restarted.closureReceipt(h.account, h.operation, h.now + 10000), h.expected());
  const auto retry = h.close(restarted, h.operation, "closure-session", h.now + 10000);
  CHECK_EQ(retry.receipt, h.expected());
  CHECK(retry.revoked.sessions.empty());
  CHECK_EQ(retry.revoked.keys, std::size_t{0});
  auto conflicting = h.operation;
  conflicting.proofDigest = std::string(64, 'b');
  CHECK_EQ(h.close(restarted, conflicting, "closure-session", h.now).receipt, ClosureReceipt{});
  CHECK_EQ(restarted.closureReceipt(h.other, h.operation, h.now), ClosureReceipt{});
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 1}));
}

TEST(pg_account_closure_failure_rolls_back_receipt_credentials_and_account_together) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec("CREATE FUNCTION closure_test_fault() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'private injected closure fault'; END $$");
    tx.exec("CREATE TRIGGER closure_test_fault BEFORE UPDATE OF deleted_at ON users FOR EACH ROW EXECUTE FUNCTION closure_test_fault()");
    tx.commit();
  }
  bool failed = false;
  try { h.close(h.auth, h.operation, "closure-session", h.now); }
  catch (const pqxx::sql_error&) { failed = true; }
  CHECK(failed);
  CHECK_EQ(h.rows(), (std::vector<long long>{1, 1, 1, 1, 1, 0}));
  CHECK_FALSE(h.auth.findUserById(h.account)->deletedAt.has_value());
  CHECK_EQ(h.auth.closureReceipt(h.account, h.operation, h.now), ClosureReceipt{});
  {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec("DROP TRIGGER closure_test_fault ON users");
    tx.commit();
  }
  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", h.now).receipt, h.expected());
}

TEST(pg_account_closure_serializes_pre_authenticated_operations_without_extending_grace) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  h.auth.insertSession("closure-second", h.account, h.now + 1000000, "", h.now);
  auto otherOperation = h.operation;
  otherOperation.operationId = "a2200000-0000-4000-8000-000000000002";
  std::barrier start{3};
  auto first = std::async(std::launch::async, [&] {
    start.arrive_and_wait();
    return h.close(h.auth, h.operation, "closure-session", h.now);
  });
  auto second = std::async(std::launch::async, [&] {
    start.arrive_and_wait();
    return h.close(h.auth, otherOperation, "closure-second", h.now + 1000);
  });
  start.arrive_and_wait();
  const auto one = first.get();
  const auto two = second.get();
  const bool firstWon = one.receipt.outcome == ClosureOutcome::closed;
  CHECK_EQ(firstWon ? two.receipt : one.receipt, (ClosureReceipt{ClosureOutcome::unauthorized}));
  const auto winner = firstWon ? one.receipt : two.receipt;
  CHECK_EQ(h.auth.findUserById(h.account)->closesAt, std::optional<UnixMs>{winner.closesAt});
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 1}));
  CHECK_EQ(h.auth.closeAccount(h.account, h.now + 2000, closesAt(h.now + 2000)).closesAt, winner.closesAt);
  CHECK_EQ(h.auth.findUserById(h.account)->closesAt, std::optional<UnixMs>{winner.closesAt});
}

TEST(pg_account_closure_legacy_first_preserves_deadline_and_refuses_a_second_operation) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  const auto first = h.auth.closeAccount(h.account, h.now, closesAt(h.now));
  CHECK_EQ(first.closesAt, closesAt(h.now));
  CHECK_EQ(first.revoked.sessions, (std::vector<std::string>{"closure-session"}));
  CHECK_EQ(first.revoked.keys, std::size_t{1});
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 0}));
  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", h.now + 1000).receipt,
      (ClosureReceipt{ClosureOutcome::unauthorized}));
  CHECK_EQ(h.auth.closeAccount(h.account, h.now + 2000, closesAt(h.now + 2000)).closesAt, closesAt(h.now));
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 0}));
}

TEST(pg_account_closure_historical_receipt_does_not_reclose_a_restored_account_and_survives_erasure) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", h.now).receipt, h.expected());
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  h.auth.insertSession("closure-restored", h.account, h.now + 1000000, "", h.now + 1000);
  CHECK_EQ(h.close(h.auth, h.operation, "closure-restored", h.now + 1000).receipt, h.expected());
  CHECK_FALSE(h.auth.findUserById(h.account)->deletedAt.has_value());
  CHECK(h.auth.findSession("closure-restored").has_value());
  auto next = h.operation;
  next.operationId = "a2200000-0000-4000-8000-000000000003";
  next.requestedAt = h.now + 2000;
  const auto closedAgain = h.close(h.auth, next, "closure-restored", h.now + 2000);
  CHECK_EQ(closedAgain.receipt, (ClosureReceipt{ClosureOutcome::closed, closesAt(h.now + 2000), h.now + 2000 + AuthPolicy::closeReceiptLifetimeMs}));
  CHECK_EQ(h.auth.closureReceipt(h.account, h.operation, h.now + 3000), h.expected());
  CHECK(h.auth.eraseAccount(h.account, closedAgain.receipt.closesAt));
  CHECK_FALSE(h.auth.findUserById(h.account).has_value());
  CHECK_EQ(h.auth.closureReceipt(h.account, h.operation, closedAgain.receipt.closesAt), h.expected());
  CHECK_EQ(h.auth.closureReceipt(h.account, next, closedAgain.receipt.closesAt), closedAgain.receipt);
}

TEST(pg_account_closure_expiry_and_retention_never_admit_an_old_operation_again) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", h.now).receipt, h.expected());
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  const auto expiredAt = h.expected().expiresAt;
  h.auth.insertSession("closure-restored", h.account, expiredAt + 1000000, "", expiredAt);
  CHECK_EQ(h.auth.closureReceipt(h.account, h.operation, expiredAt - 1), h.expected());
  CHECK_EQ(h.auth.closureReceipt(h.account, h.operation, expiredAt), ClosureReceipt{});
  CHECK_EQ(h.close(h.auth, h.operation, "closure-restored", expiredAt).receipt, ClosureReceipt{});
  PgRetentionStore retention{pgTestPool()};
  const auto report = retention.purge(RetentionWindows{0, 0, 0, 10000}, expiredAt);
  CHECK_EQ(report.accountClosures, 1);
  CHECK_EQ(h.close(h.auth, h.operation, "closure-restored", expiredAt + 1).receipt, ClosureReceipt{});
  CHECK_FALSE(h.auth.findUserById(h.account)->deletedAt.has_value());
  CHECK(h.auth.findSession("closure-restored").has_value());
  CHECK_EQ(h.rows(), (std::vector<long long>{1, 0, 0, 0, 0, 0}));
}

TEST(pg_account_closure_rejects_consumed_oauth_code_and_refresh_even_after_restoration) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  const auto code = h.oauth->takeCode("closure-code", h.now);
  REQUIRE(code.has_value());
  const RefreshedPair late{"late-refresh", "late-refresh-refresh", h.now + 1000000, h.now + 2000000};
  const StoredToken exchange{code->clientId, code->user, code->resource, code->scope,
                            h.now + 1000000, code->accountGeneration};
  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", h.now).receipt, h.expected());
  CHECK_FALSE(h.oauth->insertCode("revoked-consent", *code, "closure-session", h.now));
  CHECK_FALSE(h.oauth->insertToken("late-code", "late-code-refresh", exchange, h.now + 2000000, h.now));
  CHECK_EQ(h.oauth->refresh("closure-refresh", "closure-test-client", late, h.now).outcome, RefreshOutcome::unknown);
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  CHECK_FALSE(h.oauth->insertToken("late-code", "late-code-refresh", exchange, h.now + 2000000, h.now + 1000));
  CHECK_EQ(h.oauth->refresh("closure-refresh", "closure-test-client", late, h.now + 1000).outcome,
           RefreshOutcome::unknown);
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 1}));
  CHECK_FALSE(h.oauth->findAccessToken("late-code"));
  CHECK_FALSE(h.oauth->findAccessToken("late-refresh"));
  CHECK_EQ(h.oauth->refresh("late-code-refresh", "closure-test-client", h.next, h.now + 1000).outcome,
           RefreshOutcome::unknown);
  CHECK_FALSE(h.oauth->insertCode("revoked-consent", *code, "closure-session", h.now + 1000));
  h.auth.insertSession("restored-consent", h.account, h.now + 1000000, "", h.now + 1000);
  CHECK(h.oauth->insertCode("new-consent", *code, "restored-consent", h.now + 1000));
  const auto newCode = h.oauth->takeCode("new-consent", h.now);
  REQUIRE(newCode.has_value());
  CHECK_EQ(newCode->accountGeneration, code->accountGeneration + 1);
  const StoredToken newExchange{newCode->clientId, newCode->user, newCode->resource, newCode->scope,
                               h.now + 1000000, newCode->accountGeneration};
  CHECK(h.oauth->insertToken("new-token", "new-refresh", newExchange, h.now + 2000000, h.now + 1000));
  const auto token = h.oauth->findAccessToken("new-token");
  REQUIRE(token.has_value());
  CHECK_EQ(token->token.accountGeneration, newCode->accountGeneration);
  CHECK_EQ(h.rows(), (std::vector<long long>{1, 1, 0, 1, 0, 1}));
}

TEST(pg_account_closure_and_concurrent_oauth_insert_leave_no_usable_late_token) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  const auto code = h.oauth->takeCode("closure-code", h.now);
  REQUIRE(code.has_value());
  const StoredToken exchange{code->clientId, code->user, code->resource, code->scope,
                            h.now + 1000000, code->accountGeneration};
  std::barrier start{3};
  auto close = std::async(std::launch::async, [&] {
    start.arrive_and_wait();
    return h.close(h.auth, h.operation, "closure-session", h.now);
  });
  auto mint = std::async(std::launch::async, [&] {
    start.arrive_and_wait();
    return h.oauth->insertToken("concurrent-token", "concurrent-refresh", exchange, h.now + 2000000, h.now);
  });
  start.arrive_and_wait();
  CHECK_EQ(close.get().receipt, h.expected());
  mint.get();
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 1}));
  CHECK_FALSE(h.oauth->findAccessToken("concurrent-token"));
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  CHECK_FALSE(h.oauth->findAccessToken("concurrent-token"));
  CHECK_EQ(h.oauth->refresh("concurrent-refresh", "closure-test-client", h.next, h.now + 1000).outcome,
           RefreshOutcome::unknown);
}

TEST(pg_account_closure_legacy_close_leaves_no_token_usable_after_restoration) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  CHECK(h.oauth->insertToken("legacy-late", "legacy-refresh",
      {"closure-test-client", h.account, "resource", "", h.now + 1000000}, h.now + 2000000, h.now));
  const auto consumed = h.oauth->takeCode("closure-code", h.now);
  REQUIRE(consumed.has_value());
  CHECK_EQ(h.auth.closeAccount(h.account, h.now, closesAt(h.now)).closesAt, closesAt(h.now));
  CHECK_FALSE(h.oauth->findAccessToken("legacy-late"));
  CHECK_EQ(h.oauth->refresh("legacy-refresh", "closure-test-client", h.next, h.now).outcome,
           RefreshOutcome::unknown);
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  CHECK_FALSE(h.oauth->findAccessToken("legacy-late"));
  CHECK_EQ(h.oauth->refresh("legacy-refresh", "closure-test-client", h.next, h.now + 1000).outcome,
           RefreshOutcome::unknown);
  // A code consumed before the close carries the generation the close moved past, so its exchange mints nothing.
  const StoredToken exchange{consumed->clientId, consumed->user, consumed->resource, consumed->scope,
                            h.now + 1000000, consumed->accountGeneration};
  CHECK_FALSE(h.oauth->insertToken("legacy-consumed", "legacy-consumed-refresh", exchange, h.now + 2000000, h.now + 1000));
  CHECK_FALSE(h.oauth->findAccessToken("legacy-consumed"));
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 0}));
}

TEST(pg_account_closure_schema_fences_existing_closed_accounts_idempotently) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  h.auth.revokeAllSessions(h.account);
  std::ifstream file{WM_SCHEMA_SQL};
  REQUIRE(file.is_open());
  const std::string schema{std::istreambuf_iterator<char>{file}, std::istreambuf_iterator<char>{}};
  {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec_params("UPDATE users SET deleted_at=to_timestamp($2::double precision / 1000.0), "
                   "closes_at=to_timestamp($3::double precision / 1000.0), oauth_generation=0 WHERE id=$1::uuid",
                   h.account.str(), h.now, closesAt(h.now));
    tx.exec(schema);
    const auto first = tx.exec_params("SELECT oauth_generation FROM users WHERE id IN ($1::uuid,$2::uuid) ORDER BY id",
                                     h.account.str(), h.other.str());
    CHECK_EQ(first[0][0].as<int>(), 1);
    CHECK_EQ(first[1][0].as<int>(), 0);
    tx.exec_params("UPDATE users SET oauth_generation=7 WHERE id=$1::uuid", h.other.str());
    tx.exec(schema);
    const auto second = tx.exec_params("SELECT oauth_generation FROM users WHERE id IN ($1::uuid,$2::uuid) ORDER BY id",
                                      h.account.str(), h.other.str());
    CHECK_EQ(second[0][0].as<int>(), 1);
    CHECK_EQ(second[1][0].as<int>(), 7);
    tx.commit();
  }
  CHECK_FALSE(h.oauth->findAccessToken("closure-token"));
  CHECK_EQ(h.oauth->refresh("closure-refresh", "closure-test-client", h.next, h.now).outcome,
           RefreshOutcome::unknown);
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  CHECK_FALSE(h.oauth->findAccessToken("closure-token"));
  CHECK_EQ(h.oauth->refresh("closure-refresh", "closure-test-client", h.next, h.now + 1000).outcome,
           RefreshOutcome::unknown);
  // The code's session went with every session of the account, so the code is spent for nothing, and a token at its
  // generation commits nothing either.
  CHECK_FALSE(h.oauth->takeCode("closure-code", h.now + 1000));
  CHECK_FALSE(h.oauth->insertToken("pre-migration-exchange", "pre-migration-refresh",
      {"closure-test-client", h.account, "resource", "", h.now + 1000000, 0}, h.now + 2000000, h.now + 1000));
}

TEST(pg_account_closure_held_at_the_lock_past_the_window_never_commits_after_a_stale_answer) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  struct Moving : Clock {
    std::atomic<UnixMs> ms{0};
    std::uint64_t nowMs() override { return ms.load(); }
  } clock;
  clock.ms = h.now;
  PgLease blocker{*pgTestPool()};
  pqxx::work hold{*blocker};
  hold.exec_params("SELECT 1 FROM users WHERE id = $1::uuid FOR UPDATE", h.account.str());
  auto held = std::async(std::launch::async, [&] {
    return h.auth.closeWithReceipt(h.account, h.operation, "closure-session", clock);
  });
  REQUIRE(h.lockWaitersReach(1));
  clock.ms = h.now + AuthPolicy::closeRequestWindowMs;
  CHECK_EQ(h.auth.closureReceipt(h.account, h.operation, clock.ms), ClosureReceipt{});
  hold.commit();
  CHECK_EQ(held.get().receipt, ClosureReceipt{});
  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", clock.ms).receipt, ClosureReceipt{});
  CHECK_EQ(h.rows(), (std::vector<long long>{1, 1, 1, 1, 1, 0}));
  CHECK_FALSE(h.auth.findUserById(h.account)->deletedAt.has_value());
}

namespace {
// The account service and the key service over this database, as main.cpp composes them, with the mail a sign-in
// link is read back from.
struct AccountDoors {
  ClosureDatabase& h;
  ClosureDatabase::At clock{h.now};
  OpenSslTokenGenerator tokens;
  fake::FakeEmail email;
  fake::FakeAccountFootprint footprint;
  fake::FakeSessionRevocations revocations;
  AuthService auth{h.auth, email, tokens, clock, footprint, revocations, "https://windmill.example.com"};
  McpKeyService keys{*h.keys, tokens, clock};

  // A person signing in by the link their mail carries; within the grace it brings a closed account back.
  AuthService::SignedIn signIn() {
    auth.requestLink("closure-pg@example.com", "", std::nullopt, "", [](AuthService::RequestResult) {});
    const std::string& url = email.sent.back().url;
    return *completed(auth.completeLink(url.substr(url.find("token=") + 6))).signedIn;
  }
};
}

TEST(pg_account_closure_takes_every_api_key_and_a_sign_in_within_the_grace_brings_none_back) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  AccountDoors doors{h};
  const MintedKey old = *doors.keys.mint(h.account, "closure-session", "Laptop");
  REQUIRE(doors.keys.resolveKey(old.token).has_value());

  const auto closed = doors.auth.closeAccount(h.account);
  CHECK_EQ(closed.closesAt, closesAt(h.now));
  CHECK_EQ(closed.revoked.keys, std::size_t{2});
  CHECK_EQ(doors.revocations.digests, (std::vector<std::string>{"closure-session"}));
  CHECK_FALSE(doors.keys.resolveKey(old.token).has_value());
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 0}));

  doors.clock.ms += 1000;
  const auto restored = doors.signIn();
  CHECK_EQ(restored.user.id, h.account);
  CHECK_FALSE(h.auth.findUserById(h.account)->deletedAt.has_value());
  CHECK_FALSE(doors.keys.resolveKey(old.token).has_value());
  CHECK(doors.keys.list(h.account).empty());
  const MintedKey fresh = *doors.keys.mint(h.account, doors.tokens.digestOf(restored.sessionSecret), "Desktop");
  const auto caller = doors.keys.resolveKey(fresh.token);
  REQUIRE(caller.has_value());
  CHECK_EQ(caller->user, h.account);
}

// Two sign-ins at once at an account within its grace: the one that waits on the other's revive opens the account that
// one left standing, and answers that it made none.
TEST(pg_account_closure_a_sign_in_queued_behind_another_s_revive_opens_the_account_it_left_standing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  AccountDoors doors{h};
  h.auth.closeAccount(h.account, h.now, closesAt(h.now));

  PgLease blocker{*pgTestPool()};
  pqxx::work first{*blocker};
  first.exec_params("UPDATE users SET deleted_at = NULL, closes_at = NULL WHERE id = $1::uuid", h.account.str());
  auto second = std::async(std::launch::async, [&] {
    return completed(doors.auth.completeProvider(
        ProviderIdentity{Provider::google, "closure-google", Email{"closure-pg@example.com"}, "Sam", true, false}));
  });
  REQUIRE(h.lockWaitersReach(1));
  first.commit();

  const std::optional<AuthService::ProviderSignIn> opened = second.get();
  REQUIRE(opened.has_value());
  CHECK_EQ(opened->signedIn.user.id, h.account);
  CHECK_FALSE(opened->created);
  CHECK_FALSE(opened->signedIn.user.deletedAt.has_value());
}

TEST(pg_account_closure_receipt_replayed_after_a_sign_in_leaves_the_new_api_key_working) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  AccountDoors doors{h};
  const auto closing = doors.signIn();
  const MintedKey old = *doors.keys.mint(h.account, doors.tokens.digestOf(closing.sessionSecret), "Laptop");
  const std::string proof(64, 'c');
  const std::string operation = "a2200000-0000-4000-8000-000000000004";
  const UnixMs requestedAt = doors.clock.ms;
  const auto closed = doors.auth.closeAccount(h.account, operation, proof, requestedAt,
                                              doors.tokens.digestOf(closing.sessionSecret));
  REQUIRE_EQ(closed.receipt.outcome, ClosureOutcome::closed);
  CHECK_EQ(closed.revoked.keys, std::size_t{2});
  CHECK_FALSE(doors.keys.resolveKey(old.token).has_value());

  doors.clock.ms += 1000;
  const auto restored = doors.signIn();
  CHECK_FALSE(doors.keys.resolveKey(old.token).has_value());
  const MintedKey fresh = *doors.keys.mint(h.account, doors.tokens.digestOf(restored.sessionSecret), "Desktop");
  const auto replay = doors.auth.closeAccount(h.account, operation, proof, requestedAt,
                                              doors.tokens.digestOf(restored.sessionSecret));
  CHECK_EQ(replay.receipt, closed.receipt);
  CHECK(replay.revoked.sessions.empty());
  CHECK_EQ(replay.revoked.keys, std::size_t{0});
  CHECK_FALSE(h.auth.findUserById(h.account)->deletedAt.has_value());
  const auto caller = doors.keys.resolveKey(fresh.token);
  REQUIRE(caller.has_value());
  CHECK_EQ(caller->user, h.account);
  CHECK_EQ(doors.keys.list(h.account).size(), std::size_t{1});
}

TEST(pg_account_closure_refused_for_its_clock_its_session_or_its_proof_takes_no_api_key) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  auto ahead = h.operation;
  ahead.requestedAt = h.now + AuthPolicy::closeRequestWindowMs;
  CHECK_EQ(h.close(h.auth, ahead, "closure-session", h.now).receipt, (ClosureReceipt{ClosureOutcome::clockAhead}));
  auto stale = h.operation;
  stale.requestedAt = h.now - AuthPolicy::closeRequestWindowMs;
  CHECK_EQ(h.close(h.auth, stale, "closure-session", h.now).receipt, (ClosureReceipt{ClosureOutcome::unavailable}));
  CHECK_EQ(h.close(h.auth, h.operation, "closure-other", h.now).receipt, (ClosureReceipt{ClosureOutcome::unauthorized}));
  CHECK_EQ(h.rows(), (std::vector<long long>{1, 1, 1, 1, 1, 0}));
  CHECK(h.keys->findActiveKey("closure-key", h.now).has_value());

  CHECK_EQ(h.close(h.auth, h.operation, "closure-session", h.now).receipt, h.expected());
  CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
  h.auth.insertSession("closure-restored", h.account, h.now + 1000000, "", h.now + 1000);
  REQUIRE(h.keys->insert("closure-restored-key", h.account, "Desktop", h.now + 1000, "closure-restored"));
  auto conflicting = h.operation;
  conflicting.proofDigest = std::string(64, 'b');
  CHECK_EQ(h.close(h.auth, conflicting, "closure-restored", h.now + 1000).receipt, ClosureReceipt{});
  CHECK(h.keys->findActiveKey("closure-restored-key", h.now + 1000).has_value());
  CHECK_EQ(h.rows(), (std::vector<long long>{1, 0, 0, 0, 1, 1}));
}

// A key mint authenticated before a close and queued behind it at the account's row, the close held at the account's
// keys after it locked the account: the mint finds the account closed once the close commits, and stores nothing.
TEST(pg_account_closure_a_key_mint_queued_behind_a_close_stores_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  for (const bool receipted : {false, true}) {
    ClosureDatabase h;
    h.auth.insertSession("closure-second", h.account, h.now + 1000000, "", h.now);
    PgLease blocker{*pgTestPool()};
    pqxx::work hold{*blocker};
    hold.exec("SELECT 1 FROM mcp_keys WHERE token_hash = 'closure-key' FOR UPDATE");
    auto close = std::async(std::launch::async, [&] {
      if (receipted) return h.close(h.auth, h.operation, "closure-session", h.now).receipt.closesAt;
      return h.auth.closeAccount(h.account, h.now, closesAt(h.now)).closesAt;
    });
    REQUIRE(h.lockWaitersReach(1));
    auto mint = std::async(std::launch::async, [&] {
      return h.keys->insert("closure-raced-key", h.account, "Racer", h.now, "closure-second");
    });
    REQUIRE(h.lockWaitersReach(2));
    hold.commit();
    CHECK_EQ(close.get(), closesAt(h.now));
    CHECK_FALSE(mint.get().has_value());
    CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, receipted ? 1 : 0}));
    CHECK(h.auth.reviveUser(h.account, h.now + 1000) == AuthRepository::Revival::revived);
    CHECK_FALSE(h.keys->findActiveKey("closure-raced-key", h.now + 1000).has_value());
  }
}

// A close and a key mint started together, many times over: whichever commits first, the closed account holds no key.
TEST(pg_account_closure_and_a_key_mint_started_together_leave_the_account_no_key) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  for (const bool receipted : {false, true}) {
    for (int run = 0; run < 20; ++run) {
      ClosureDatabase h;
      h.auth.insertSession("closure-second", h.account, h.now + 1000000, "", h.now);
      std::barrier start{3};
      auto close = std::async(std::launch::async, [&] {
        start.arrive_and_wait();
        if (receipted) return h.close(h.auth, h.operation, "closure-session", h.now).receipt.closesAt;
        return h.auth.closeAccount(h.account, h.now, closesAt(h.now)).closesAt;
      });
      auto mint = std::async(std::launch::async, [&] {
        start.arrive_and_wait();
        return h.keys->insert("closure-raced-key", h.account, "Racer", h.now, "closure-second");
      });
      start.arrive_and_wait();
      CHECK_EQ(close.get(), closesAt(h.now));
      mint.get();
      CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, receipted ? 1 : 0}));
    }
  }
}

// A legacy close queued behind a receipted close at the account's row waits for it, keeps its deadline and finds
// nothing left to revoke.
TEST(pg_account_closure_a_legacy_close_queued_behind_a_receipted_one_keeps_its_deadline) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  ClosureDatabase h;
  h.auth.insertSession("closure-second", h.account, h.now + 1000000, "", h.now);
  PgLease blocker{*pgTestPool()};
  pqxx::work hold{*blocker};
  hold.exec_params("SELECT 1 FROM users WHERE id = $1::uuid FOR SHARE", h.account.str());
  auto receipted = std::async(std::launch::async, [&] { return h.close(h.auth, h.operation, "closure-session", h.now); });
  REQUIRE(h.lockWaitersReach(1));
  auto legacy = std::async(std::launch::async, [&] {
    return h.auth.closeAccount(h.account, h.now + 60000, closesAt(h.now + 60000));
  });
  REQUIRE(h.lockWaitersReach(2));
  hold.commit();
  CHECK_EQ(receipted.get().receipt, h.expected());
  const auto queued = legacy.get();
  CHECK_EQ(queued.closesAt, h.expected().closesAt);
  CHECK(queued.revoked.sessions.empty());
  CHECK_EQ(queued.revoked.keys, std::size_t{0});
  CHECK_EQ(h.auth.findUserById(h.account)->closesAt, std::optional<UnixMs>{h.expected().closesAt});
  CHECK_EQ(h.rows(), (std::vector<long long>{0, 0, 0, 0, 0, 1}));
}

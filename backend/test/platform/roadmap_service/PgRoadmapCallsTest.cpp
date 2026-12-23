#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/application/AuthService.h"
#include "platform/domain/Overloaded.h"
#include "platform/roadmap_service/PgRoadmapCalls.h"
#include "platform/roadmap_service/PgRoadmapOwing.h"
#include "platform/roadmap_service/RoadmapCallAttempts.h"
#include "platform/roadmap_service/RoadmapCallSweep.h"

#include "test/PgTestPool.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <deque>
#include <functional>
#include <future>
#include <latch>
#include <map>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <variant>
#include <vector>

// The calls the platform owes the roadmap service under WM_PG_TEST (RUNNING.md §7): owed by the changes that owe them,
// one PUT an account, every credential's end marked and owed and deleted once acknowledged, nothing owed with no service,
// a refresh that cannot revive a revoked session or grant, an erasure that waits for the service's and holds no sweep
// back, erasures in a lane of their own, a restart that finishes what was owed before it, a kind this image does not
// call, both link doors, whose footprint the service must answer under the accounts' locks and fence, the release of that
// fence each link owes under its own order before it asks and again at every end but its drop, the sign-ins late to a
// final close whose erasure is owed, the order every owed name carries, and the plant a forked sign-in owes with its
// session, made once by the sign-in or the sweep and dropped by its account's erasure.
using namespace wm;
using namespace wm::roadmap_service;

namespace {

std::int64_t wallMs() {
  return std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::system_clock::now().time_since_epoch())
      .count();
}

struct WallClock : Clock {
  std::uint64_t now = static_cast<std::uint64_t>(wallMs());
  std::uint64_t nowMs() override { return now; }
};

// The service in a queue of answers, keeping each call's kind, target and body; `meanwhile` runs inside the first call.
struct FakeDoors : RoadmapDoors {
  std::deque<DoorAnswer> answers;
  std::vector<std::string> asked;
  std::vector<std::string> bodies;
  std::function<void()> meanwhile;
  DoorAnswer call(const OwedRoadmapCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)) + " " + owed.target);
    bodies.push_back(owed.body);
    if (meanwhile) std::exchange(meanwhile, {})();
    DoorAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
  DoorAnswer describe(const std::string&) override { return DoorAnswer::answered(404); }
};

// The service's footprint, answering as `answer` does each time it is asked, and keeping which door each ask took and
// the order each fence carried. A fence asked while `wentFirst` is set plays what reached the service before it, once,
// and answers superseded.
struct PlayedFootprint : ServiceFootprint {
  std::function<bool()> answer;
  std::function<void()> wentFirst;
  std::vector<std::string> asked;
  bool anyData(const UserId&) override {
    asked.push_back("footprint");
    return answer();
  }
  LockedFootprint fenceUnlessHolding(const UserId&, FenceOrder order) override {
    asked.push_back("fence " + std::to_string(order.value));
    if (wentFirst) {
      std::exchange(wentFirst, {})();
      return LockedFootprint::superseded;
    }
    return answer() ? LockedFootprint::holds : LockedFootprint::empty;
  }
};

struct NoAcknowledgements : RoadmapAcknowledgements {
  void accountErased(const UserId&, UnixMs) override {}
  void credentialRevoked(const std::string&) override {}
};

// Nothing owed and no account of these cases, so each begins and ends on a clean table: only these cases owe calls. The
// orders of the names and fences they owe start again at 1.
void fresh() {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM owed_roadmap_calls");
  txn.exec("SELECT setval('roadmap_name_orders', 1, false)");
  txn.exec("SELECT setval('roadmap_fence_orders', 1, false)");
  txn.exec("DELETE FROM user_identities WHERE subject LIKE 'pg-roadmap-calls-%'");
  txn.exec("DELETE FROM users WHERE email LIKE 'pg-roadmap-calls-%'");
  txn.exec("DELETE FROM magic_links WHERE token_hash LIKE 'pg-roadmap-calls-%' OR email LIKE 'pg-roadmap-calls-%'");
  txn.exec("DELETE FROM apple_tickets WHERE token_hash LIKE 'pg-roadmap-calls-%'");
  txn.exec("DELETE FROM trees WHERE id LIKE 'pg-roadmap-calls-%'");
  txn.commit();
}

// The owing a configured roadmap service is given.
std::shared_ptr<PgRoadmapOwing> owing() {
  return std::make_shared<PgRoadmapOwing>(std::make_shared<PgRoadmapCalls>(pgTestPool()));
}

void owe(const std::function<void(PgRoadmapCalls&, pqxx::work&)>& calls) {
  PgRoadmapCalls owed{pgTestPool()};
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  calls(owed, txn);
  txn.commit();
}

std::string scalar(const std::string& statement) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(statement);
  return rows.empty() || rows[0][0].is_null() ? "" : rows[0][0].as<std::string>();
}

// Waits until `backends` of them wait on a lock, each running a statement that starts with `prefix`.
bool blockedOn(const std::string& prefix, int backends = 1) {
  for (int tries = 0; tries < 100; ++tries) {
    const std::string waiting = scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND query LIKE '" + prefix + "%'");
    if (std::stoi(waiting) >= backends) return true;
    std::this_thread::sleep_for(std::chrono::milliseconds(20));
  }
  return false;
}

// Every owed call, as kind, whose target, its body where it has one and its attempts, in the order they were owed.
std::vector<std::string> owedAsText(const std::map<std::string, std::string>& names) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  std::vector<std::string> text;
  for (const auto& row : txn.exec("SELECT kind, target, body, attempts FROM owed_roadmap_calls ORDER BY id")) {
    const std::string target = row["target"].as<std::string>();
    const auto named = names.find(target);
    const std::string body = row["body"].as<std::string>();
    text.push_back(row["kind"].as<std::string>() + " " + (named == names.end() ? target : named->second) +
                   (body.empty() ? "" : " " + body) + " attempts=" + row["attempts"].as<std::string>());
  }
  return text;
}

// The rows of `table` the account holds, each as whether it is revoked.
std::vector<std::string> marks(const std::string& table, const UserId& account) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  std::vector<std::string> text;
  for (const auto& row : txn.exec("SELECT revoked_ms IS NOT NULL AS revoked FROM " + table +
                                      " WHERE user_id = $1::uuid ORDER BY id",
                                  pqxx::params{account.str()}))
    text.push_back(row["revoked"].as<bool>() ? "revoked" : "usable");
  return text;
}

std::string sessionId(PgAuthRepository& repo, const std::string& digest) { return repo.findSession(digest)->id; }

// How the release a link owed moved before its drop committed, as `outlasted <ms>`, `overtaken by <order>`, `answered`
// or `erasure owed`.
std::string movedText(const AuthRepository::ReleaseMoved& moved) {
  return std::visit(overloaded{
                        [](const AuthRepository::HoldOutlasted& outlasted) {
                          return "outlasted " + std::to_string(outlasted.holdMs);
                        },
                        [](const AuthRepository::OvertakenByLink& overtaken) {
                          return "overtaken by " + std::to_string(overtaken.order.value);
                        },
                        [](const AuthRepository::ReleaseAnswered&) { return std::string("answered"); },
                        [](const AuthRepository::ErasureOwed&) { return std::string("erasure owed"); },
                    },
                    moved);
}

// How a link's drop ended, as `folded`, `refused`, `gone`, `spent` or how its release moved.
template <typename Outcome>
std::string outcomeText(const Outcome& outcome) {
  return std::visit(overloaded{
                        [](const AuthRepository::Folded&) { return std::string("folded"); },
                        [](const AuthRepository::FoldRefused&) { return std::string("refused"); },
                        [](const AuthRepository::FoldedAccountGone&) { return std::string("gone"); },
                        [](const AuthRepository::FoldLinkSpent&) { return std::string("spent"); },
                        [](const AuthRepository::ReleaseMoved& moved) { return movedText(moved); },
                    },
                    outcome);
}

}

// Each name owed draws its order anew, so a later name outranks an earlier one at the service whichever lands last: over a
// name still owed, and in a new row once the last name was acknowledged.
TEST(pg_roadmap_calls_a_sign_up_and_each_rename_owe_one_put_and_the_latest_name_wins) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  PgRoadmapCalls calls{pgTestPool()};
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Someone Else");

  const std::vector<OwedRoadmapCall> due = calls.due(Lane::prompt, wallMs() + 1, 10);
  REQUIRE_EQ(due.size(), std::size_t{1});
  const std::optional<OwedRoadmapCall> claimed = calls.update(due[0].claimed(wallMs()));
  REQUIRE(claimed.has_value());
  repo.updateName(ada.id, "Ada Lovelace");
  const bool finishedTheOldName = calls.remove(*claimed);

  CHECK(!finishedTheOldName);
  CHECK(calls.due(Lane::prompt, wallMs() + 1, 10).empty());
  CHECK_EQ(calls.due(Lane::prompt, *claimed->nextAtMs, 10).size(), std::size_t{1});
  CHECK_EQ(claimed->body, std::string(R"({"name":"Ada","order":1})"));
  CHECK_EQ(owedAsText({{ada.id.str(), "ada"}}),
           (std::vector<std::string>{R"(put-account ada {"name":"Ada Lovelace","order":2} attempts=0)"}));

  const std::vector<OwedRoadmapCall> renamed = calls.due(Lane::prompt, *claimed->nextAtMs, 10);
  REQUIRE_EQ(renamed.size(), std::size_t{1});
  REQUIRE(calls.remove(renamed[0]));
  repo.updateName(ada.id, "Ada King");

  CHECK_EQ(owedAsText({{ada.id.str(), "ada"}}),
           (std::vector<std::string>{R"(put-account ada {"name":"Ada King","order":3} attempts=0)"}));
  fresh();
}

TEST(pg_roadmap_calls_every_credential_end_marks_it_owes_its_revoke_and_deletes_it_only_once_acknowledged) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const auto gated = owing();
  auto keys = std::make_shared<PgMcpKeyRepository>(pgTestPool(), gated);
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool(), gated);
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth, keys, gated};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");

  for (const std::string digest : {"pg-roadmap-calls-out", "pg-roadmap-calls-one", "pg-roadmap-calls-other",
                                   "pg-roadmap-calls-kept"})
    repo.insertSession(digest, ada.id, now + 3'600'000, "", now);
  const std::optional<std::string> key = keys->insert("pg-roadmap-calls-key", ada.id, "Big key", now, "pg-roadmap-calls-kept");
  REQUIRE(key.has_value());
  REQUIRE(oauth->insertToken("pg-roadmap-calls-access", "pg-roadmap-calls-refresh",
                             StoredToken{"pg-roadmap-calls-client", ada.id, "https://mcp.example.com/mcp", "", now + 60'000, 0},
                             now + 3'600'000, now));
  const std::map<std::string, std::string> names{
      {ada.id.str(), "ada"},
      {sessionId(repo, "pg-roadmap-calls-out"), "out"},
      {sessionId(repo, "pg-roadmap-calls-one"), "one"},
      {sessionId(repo, "pg-roadmap-calls-other"), "other"},
      {sessionId(repo, "pg-roadmap-calls-kept"), "kept"},
      {*key, "key"},
      {*oauth->findAccessToken("pg-roadmap-calls-access")->grantId, "grant"}};

  repo.deleteSession("pg-roadmap-calls-out");
  repo.revokeSession(ada.id, sessionId(repo, "pg-roadmap-calls-one"));
  const std::vector<std::string> others = repo.revokeSessionsExcept(ada.id, "pg-roadmap-calls-kept");
  CHECK(keys->revoke(ada.id, *key));
  oauth->revokeGrant(ada.id, "pg-roadmap-calls-client");
  const std::vector<std::string> rest = repo.revokeAllSessions(ada.id);

  CHECK_EQ(others, (std::vector<std::string>{"pg-roadmap-calls-other"}));
  CHECK_EQ(rest, (std::vector<std::string>{"pg-roadmap-calls-kept"}));
  CHECK(!repo.findSession("pg-roadmap-calls-kept"));
  CHECK(!repo.refreshSession("pg-roadmap-calls-kept", now + 7'200'000, now, ""));
  CHECK(repo.listSessions(ada.id).empty());
  CHECK(!keys->findActiveKey("pg-roadmap-calls-key", now));
  CHECK(keys->list(ada.id).empty());
  CHECK(!keys->revoke(ada.id, *key));
  CHECK(oauth->listGrants(ada.id).empty());
  CHECK(!oauth->findAccessToken("pg-roadmap-calls-access"));
  CHECK_EQ(marks("sessions", ada.id), (std::vector<std::string>{"revoked", "revoked", "revoked", "revoked"}));
  CHECK_EQ(marks("mcp_keys", ada.id), (std::vector<std::string>{"revoked"}));
  CHECK_EQ(marks("oauth_grants", ada.id), (std::vector<std::string>{"revoked"}));
  CHECK_EQ(owedAsText(names), (std::vector<std::string>{
                                  R"(put-account ada {"name":"Ada","order":1} attempts=0)", "revoke-credential out attempts=0",
                                  "revoke-credential one attempts=0", "revoke-credential other attempts=0",
                                  "revoke-credential key attempts=0", "revoke-credential grant attempts=0",
                                  "revoke-credential kept attempts=0"}));

  for (const auto& [id, name] : names) repo.credentialRevoked(id);

  CHECK(marks("sessions", ada.id).empty());
  CHECK(marks("mcp_keys", ada.id).empty());
  CHECK(marks("oauth_grants", ada.id).empty());
  CHECK(repo.findUserById(ada.id).has_value());
  fresh();
}

TEST(pg_roadmap_calls_with_no_roadmap_service_every_credential_goes_at_once_and_nothing_is_owed) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertSession("pg-roadmap-calls-out", ada.id, now + 3'600'000, "", now);
  repo.insertSession("pg-roadmap-calls-kept", ada.id, now + 3'600'000, "", now);

  repo.updateName(ada.id, "Ada Lovelace");
  repo.deleteSession("pg-roadmap-calls-out");
  const std::vector<std::string> rest = repo.revokeAllSessions(ada.id);

  CHECK_EQ(rest, (std::vector<std::string>{"pg-roadmap-calls-kept"}));
  CHECK(marks("sessions", ada.id).empty());
  CHECK(owedAsText({}).empty());
  fresh();
}

TEST(pg_roadmap_calls_a_refresh_that_read_the_session_before_its_revocation_leaves_it_revoked) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertSession("pg-roadmap-calls-raced", ada.id, now + 60'000, "", now);
  repo.insertSession("pg-roadmap-calls-expired", ada.id, now - 1, "", now - 60'000);

  const std::optional<StoredSession> read = repo.findSession("pg-roadmap-calls-raced");
  repo.deleteSession("pg-roadmap-calls-raced");
  const bool revived = repo.refreshSession("pg-roadmap-calls-raced", now + 3'600'000, now, "Late Agent");
  const bool expiredRevived = repo.refreshSession("pg-roadmap-calls-expired", now + 3'600'000, now, "Late Agent");

  REQUIRE(read.has_value());
  CHECK(!revived);
  CHECK(!expiredRevived);
  CHECK(!repo.findSession("pg-roadmap-calls-raced"));
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result raced = txn.exec(
      "SELECT expires_ms, user_agent, revoked_ms IS NOT NULL AS revoked FROM sessions WHERE token_hash = "
      "'pg-roadmap-calls-raced'");
  REQUIRE_EQ(raced.size(), pqxx::result::size_type{1});
  CHECK_EQ(raced[0]["expires_ms"].as<long long>(), static_cast<long long>(now + 60'000));
  CHECK_EQ(raced[0]["user_agent"].as<std::string>(), std::string());
  CHECK(raced[0]["revoked"].as<bool>());
  txn.commit();
  fresh();
}

TEST(pg_roadmap_calls_a_final_close_owes_its_erasure_in_place_of_its_name_and_plants_and_is_erased_only_once_acknowledged) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-roadmap-calls-bo@example.com"}, "Bo");
  owe([&](PgRoadmapCalls& calls, pqxx::work& txn) {
    calls.owePlant(txn, ada.id, "t_0000000000000001", now);
    calls.owePlant(txn, ada.id, "t_0000000000000002", now);
    calls.owePlant(txn, bo.id, "t_0000000000000001", now);
  });
  repo.closeAccount(ada.id, now - 120'000, now - 60'000);
  repo.closeAccount(bo.id, now - 120'000, now + 60'000);

  const AuthRepository::AccountEnd adaEnd = repo.endAccount(ada.id, now);
  const AuthRepository::AccountEnd boEnd = repo.endAccount(bo.id, now);

  CHECK(adaEnd == AuthRepository::AccountEnd::owed);
  CHECK(boEnd == AuthRepository::AccountEnd::notFinal);
  CHECK(repo.findUserById(ada.id).has_value());
  CHECK_EQ(owedAsText({{ada.id.str(), "ada"}, {bo.id.str(), "bo"}, {bo.id.str() + "/t_0000000000000001", "bo/t1"}}),
           (std::vector<std::string>{R"(put-account bo {"name":"Bo","order":2} attempts=0)",
                                     R"(plant-signup-fork bo/t1 {"account":")" + bo.id.str() +
                                         R"(","source":"t_0000000000000001"} attempts=0)",
                                     "erase-account ada attempts=0"}));

  repo.accountErased(ada.id, now);

  CHECK(!repo.findUserById(ada.id).has_value());
  CHECK(repo.findUserById(bo.id).has_value());
  fresh();
}

TEST(pg_roadmap_calls_a_new_sweep_over_the_same_database_finishes_the_calls_owed_before_a_restart) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertSession("pg-roadmap-calls-out", ada.id, now + 3'600'000, "", now);
  const std::string out = sessionId(repo, "pg-roadmap-calls-out");
  repo.deleteSession("pg-roadmap-calls-out");
  const std::map<std::string, std::string> names{{ada.id.str(), "ada"}, {out, "out"}};

  WallClock clock;
  {
    PgRoadmapCalls calls{pgTestPool()};
    FakeDoors doors;
    doors.answers = {DoorAnswer::answered(503), DoorAnswer::unanswered("unreachable")};
    RoadmapCallAttempts attempts{calls, doors, repo, clock};
    RoadmapCallSweep sweep{calls, attempts, clock};
    sweep.pass(Lane::prompt);
    CHECK_EQ(doors.asked, (std::vector<std::string>{"put-account " + ada.id.str(), "revoke-credential " + out}));
  }
  CHECK_EQ(owedAsText(names), (std::vector<std::string>{R"(put-account ada {"name":"Ada","order":1} attempts=1)",
                                                        "revoke-credential out attempts=1"}));
  CHECK_EQ(marks("sessions", ada.id), (std::vector<std::string>{"revoked"}));

  clock.now += 1'000;
  PgRoadmapCalls restartedCalls{pgTestPool()};
  FakeDoors restartedDoors;
  restartedDoors.answers = {DoorAnswer::answered(204), DoorAnswer::answered(204)};
  RoadmapCallAttempts restartedAttempts{restartedCalls, restartedDoors, repo, clock};
  RoadmapCallSweep restarted{restartedCalls, restartedAttempts, clock};
  restarted.pass(Lane::prompt);

  CHECK_EQ(restartedDoors.asked, (std::vector<std::string>{"put-account " + ada.id.str(), "revoke-credential " + out}));
  CHECK(owedAsText(names).empty());
  CHECK(marks("sessions", ada.id).empty());
  fresh();
}

// Each forked session owes one plant an account and source, held by its sign-in for the lease; with no service, none.
TEST(pg_roadmap_calls_a_forked_sign_in_owes_one_plant_an_account_and_source_with_its_session) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  PgAuthRepository unserved{pgTestPool()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-roadmap-calls-bo@example.com"}, "Bo");
  const User cy = unserved.createUser(Email{"pg-roadmap-calls-cy@example.com"}, "Cy");

  repo.insertForkedSession("pg-roadmap-calls-ada-first", ada.id, now + 3'600'000, "", now, "t_0000000000000001");
  repo.insertForkedSession("pg-roadmap-calls-ada-again", ada.id, now + 3'600'000, "", now, "t_0000000000000001");
  repo.insertForkedSession("pg-roadmap-calls-ada-other", ada.id, now + 3'600'000, "", now, "t_0000000000000002");
  unserved.insertForkedSession("pg-roadmap-calls-cy-forked", cy.id, now + 3'600'000, "", now, "t_0000000000000001");

  repo.insertLink("pg-roadmap-calls-bo-link", "pg-roadmap-calls-bo-code", bo.email, now, now + 600'000,
                  "t_0000000000000001");
  const ProviderIdentity door{Provider::apple, "pg-roadmap-calls-bo-door", bo.email, "Bo", true, false};
  repo.insertAppleTicket("pg-roadmap-calls-bo-ticket", {door, now + 600'000});
  const AppleTicketResult redeemed = repo.redeemAppleTicket("pg-roadmap-calls-bo-ticket", now, bo.id, "Bo",
                                                            "pg-roadmap-calls-bo-session", now + 3'600'000, "phone",
                                                            "pg-roadmap-calls-bo-link");

  CHECK(redeemed.outcome == AppleTicketOutcome::completed);
  CHECK_EQ(scalar("SELECT string_agg(token_hash, ',' ORDER BY token_hash) FROM sessions WHERE token_hash LIKE "
                  "'pg-roadmap-calls-%'"),
           std::string("pg-roadmap-calls-ada-again,pg-roadmap-calls-ada-first,pg-roadmap-calls-ada-other,"
                       "pg-roadmap-calls-bo-session,pg-roadmap-calls-cy-forked"));
  CHECK_EQ(owedAsText({{ada.id.str(), "ada"},
                       {bo.id.str(), "bo"},
                       {ada.id.str() + "/t_0000000000000001", "ada/t1"},
                       {ada.id.str() + "/t_0000000000000002", "ada/t2"},
                       {bo.id.str() + "/t_0000000000000001", "bo/t1"}}),
           (std::vector<std::string>{
               R"(put-account ada {"name":"Ada","order":1} attempts=0)", R"(put-account bo {"name":"Bo","order":2} attempts=0)",
               R"(plant-signup-fork ada/t1 {"account":")" + ada.id.str() + R"(","source":"t_0000000000000001"} attempts=0)",
               R"(plant-signup-fork ada/t2 {"account":")" + ada.id.str() + R"(","source":"t_0000000000000002"} attempts=0)",
               R"(plant-signup-fork bo/t1 {"account":")" + bo.id.str() + R"(","source":"t_0000000000000001"} attempts=0)"}));
  CHECK_EQ(scalar("SELECT string_agg(DISTINCT (next_at_ms - " + std::to_string(now) + ")::text, ',') FROM "
                  "owed_roadmap_calls WHERE kind = 'plant-signup-fork'"),
           std::string("15000"));
  fresh();
}

// The sign-in's attempt answered 503, the sweep's timed out, and a restarted sweep plants it, sending one body each time.
TEST(pg_roadmap_calls_a_plant_cut_short_is_finished_by_a_new_sweep_after_a_restart_with_the_same_body) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertForkedSession("pg-roadmap-calls-ada-forked", ada.id, now + 3'600'000, "", now, "t_0000000000000001");
  const std::string body = R"({"account":")" + ada.id.str() + R"(","source":"t_0000000000000001"})";
  const std::map<std::string, std::string> names{{ada.id.str(), "ada"},
                                                 {ada.id.str() + "/t_0000000000000001", "ada/t1"}};

  WallClock clock;
  {
    PgRoadmapCalls calls{pgTestPool()};
    FakeDoors doors;
    doors.answers = {DoorAnswer::answered(503), DoorAnswer::unanswered("timeout")};
    RoadmapCallAttempts attempts{calls, doors, repo, clock};
    RoadmapCallSweep sweep{calls, attempts, clock};

    const std::optional<DoorAnswer> signedIn = attempts.attemptUnclaimedPlant(ada.id, "t_0000000000000001");
    clock.now += 1'000;
    sweep.pass(Lane::plants);

    CHECK_EQ(signedIn.has_value() ? signedIn->word() : "-", std::string("503"));
    CHECK_EQ(doors.asked, std::vector<std::string>(2, "plant-signup-fork " + ada.id.str() + "/t_0000000000000001"));
    CHECK_EQ(doors.bodies, std::vector<std::string>(2, body));
  }
  CHECK_EQ(owedAsText(names), (std::vector<std::string>{R"(put-account ada {"name":"Ada","order":1} attempts=0)",
                                                        "plant-signup-fork ada/t1 " + body + " attempts=2"}));
  CHECK_EQ(scalar("SELECT last_outcome FROM owed_roadmap_calls WHERE kind = 'plant-signup-fork'"), std::string("timeout"));

  clock.now += 2'000;
  PgRoadmapCalls restartedCalls{pgTestPool()};
  FakeDoors restartedDoors;
  restartedDoors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})")};
  RoadmapCallAttempts restartedAttempts{restartedCalls, restartedDoors, repo, clock};
  RoadmapCallSweep restarted{restartedCalls, restartedAttempts, clock};
  restarted.pass(Lane::plants);

  CHECK_EQ(restartedDoors.asked, (std::vector<std::string>{"plant-signup-fork " + ada.id.str() + "/t_0000000000000001"}));
  CHECK_EQ(restartedDoors.bodies, (std::vector<std::string>{body}));
  CHECK_EQ(owedAsText(names), (std::vector<std::string>{R"(put-account ada {"name":"Ada","order":1} attempts=0)"}));
  fresh();
}

// A claim refuses a plant another caller holds: the sign-in's at version 0, which a re-owe keeps; the sweep's at its read.
TEST(pg_roadmap_calls_one_owed_plant_is_made_by_one_caller_whichever_claims_it_first) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertForkedSession("pg-roadmap-calls-ada-first", ada.id, now + 3'600'000, "", now, "t_0000000000000001");
  PgRoadmapCalls calls{pgTestPool()};
  WallClock clock;
  FakeDoors doors;
  RoadmapCallAttempts attempts{calls, doors, repo, clock};
  RoadmapCallSweep sweep{calls, attempts, clock};
  const std::string first = "plant-signup-fork " + ada.id.str() + "/t_0000000000000001";
  const std::string second = "plant-signup-fork " + ada.id.str() + "/t_0000000000000002";
  const std::string third = "plant-signup-fork " + ada.id.str() + "/t_0000000000000003";
  const std::string heldFirst = "SELECT version || ' ' || attempts FROM owed_roadmap_calls WHERE target = '" +
                                ada.id.str() + "/t_0000000000000001'";

  sweep.pass(Lane::plants);
  clock.now = now + 15'000;
  std::optional<DoorAnswer> signedInWhileTheSweepWaited;
  std::string heldWhileTheSweepWaited;
  doors.answers = {DoorAnswer::answered(503), DoorAnswer::answered(503)};
  doors.meanwhile = [&] {
    repo.insertForkedSession("pg-roadmap-calls-ada-again", ada.id, now + 3'600'000, "", clock.now, "t_0000000000000001");
    signedInWhileTheSweepWaited = attempts.attemptUnclaimedPlant(ada.id, "t_0000000000000001");
    heldWhileTheSweepWaited = scalar(heldFirst);
  };
  sweep.pass(Lane::plants);

  CHECK(!signedInWhileTheSweepWaited.has_value());
  CHECK_EQ(heldWhileTheSweepWaited, std::string("1 0"));
  CHECK_EQ(doors.asked, (std::vector<std::string>{first}));
  CHECK_EQ(scalar(heldFirst), std::string("2 1"));

  doors.asked.clear();
  repo.insertForkedSession("pg-roadmap-calls-ada-second", ada.id, now + 3'600'000, "", clock.now, "t_0000000000000002");
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000009"})")};
  doors.meanwhile = [&] { sweep.pass(Lane::plants); };
  const std::optional<DoorAnswer> signedIn = attempts.attemptUnclaimedPlant(ada.id, "t_0000000000000002");

  CHECK_EQ(signedIn.has_value() ? signedIn->word() : "-", std::string("200"));
  CHECK_EQ(doors.asked, (std::vector<std::string>{second}));

  doors.asked.clear();
  repo.insertForkedSession("pg-roadmap-calls-ada-third", ada.id, now + 3'600'000, "", clock.now, "t_0000000000000003");
  std::optional<OwedRoadmapCall> readBySweep;
  for (const OwedRoadmapCall& due : calls.due(Lane::plants, clock.now + 15'000, 10))
    if (due.target == ada.id.str() + "/t_0000000000000003") readBySweep = due;
  REQUIRE(readBySweep.has_value());
  doors.answers = {DoorAnswer::answered(200, R"({"tree":"t_0000000000000008"})")};
  std::optional<DoorAnswer> sweepAnswer;
  doors.meanwhile = [&] { sweepAnswer = attempts.attempt(*readBySweep); };
  const std::optional<DoorAnswer> signInAnswer = attempts.attemptUnclaimedPlant(ada.id, "t_0000000000000003");

  CHECK_EQ(signInAnswer.has_value() ? signInAnswer->word() : "-", std::string("200"));
  CHECK(!sweepAnswer.has_value());
  CHECK_EQ(doors.asked, (std::vector<std::string>{third}));
  CHECK_EQ(owedAsText({{ada.id.str(), "ada"}, {ada.id.str() + "/t_0000000000000001", "ada/t1"}}),
           (std::vector<std::string>{R"(put-account ada {"name":"Ada","order":1} attempts=0)",
                                     R"(plant-signup-fork ada/t1 {"account":")" + ada.id.str() +
                                         R"(","source":"t_0000000000000001"} attempts=1)"}));
  fresh();
}

namespace {
// Two accounts of these cases, the one a link drops (`dropped`) holding a session and an Apple door, and a link that
// names the one it keeps.
struct Link {
  std::shared_ptr<PlayedFootprint> service = std::make_shared<PlayedFootprint>();
  std::shared_ptr<PgAccountFootprint> footprint =
      std::make_shared<PgAccountFootprint>(pgTestPool(), std::vector<OwnedTable>{{"trees", "owner_id"}}, service);
  PgAuthRepository repo{pgTestPool(), footprint, {}, nullptr, nullptr, owing()};
  User kept = repo.createUser(Email{"pg-roadmap-calls-kept@example.com"}, "Kept");
  User dropped = repo.createUser(Email{"pg-roadmap-calls-dropped@example.com"}, "Dropped");
  ProviderIdentity identity{Provider::apple, "pg-roadmap-calls-door", Email{"pg-roadmap-calls-door@example.com"}, "Sam",
                            true, true};
  std::string digest = "pg-roadmap-calls-link";

  Link() {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM owed_roadmap_calls");
    txn.commit();
    repo.tryBindIdentity(identity, dropped.id);
    repo.insertSession("pg-roadmap-calls-dropped", dropped.id, wallMs() + 3'600'000, "", wallMs());
    repo.insertLink(digest, "pg-roadmap-calls-link-code", kept.email, wallMs(), wallMs() + 900'000, "");
  }
  ~Link() { fresh(); }

  bool linkSpent() { return repo.findLink(digest)->consumed; }
};

// The release of the fence, as when it comes due after `now`, or `none`.
std::string releaseDue(UnixMs now) {
  return scalar("SELECT coalesce((SELECT (next_at_ms - " + std::to_string(now) +
                ")::text FROM owed_roadmap_calls WHERE kind = 'release-fence'), 'none')");
}
}

TEST(pg_roadmap_calls_a_link_fails_while_the_service_gives_no_footprint_and_owes_the_dropped_account_erasure_once_empty) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  const std::string session = sessionId(link.repo, "pg-roadmap-calls-dropped");

  link.service->answer = []() -> bool {
    throw FootprintUnanswered("the roadmap service did not answer the fence: timeout");
  };
  std::string failure;
  try {
    link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs());
  } catch (const FootprintUnanswered& unanswered) {
    failure = unanswered.what();
  }
  link.service->answer = [] { return true; };
  const auto refused = link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs());

  CHECK_EQ(failure, std::string("the roadmap service did not answer the fence: timeout"));
  CHECK_EQ(outcomeText(refused), std::string("refused"));
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK(link.repo.findSession("pg-roadmap-calls-dropped").has_value());
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}}),
           (std::vector<std::string>{R"(release-fence dropped {"order":2} attempts=0)"}));
  CHECK_EQ(releaseDue(0), std::string("0"));

  link.service->answer = [] { return false; };
  const auto linked = link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs());

  REQUIRE(std::holds_alternative<AuthRepository::Folded>(linked));
  CHECK_EQ(std::get<AuthRepository::Folded>(linked).revokedSessions, (std::vector<std::string>{"pg-roadmap-calls-dropped"}));
  CHECK(!link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}, {session, "session"}}),
           (std::vector<std::string>{"revoke-credential session attempts=0", "erase-account dropped attempts=0"}));
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"fence 1", "fence 2", "fence 3"}));
}

// A second link of the account owes its release over the first's under a greater order, so the first, finding its
// release overtaken once its fence answers, rolls back and owes its own order again, which lowers nothing; the second
// waits on the first's locks and folds.
TEST(pg_roadmap_calls_a_later_link_of_one_account_overtakes_an_earlier_ones_release_and_folds_after_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  std::promise<void> asked;
  std::promise<void> answer;
  std::shared_future<void> answered = answer.get_future().share();
  link.service->answer = [&, first = true]() mutable {
    if (std::exchange(first, false)) {
      asked.set_value();
      answered.wait();
    }
    return false;
  };

  auto first = std::async(std::launch::async, [&] {
    return link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs());
  });
  asked.get_future().wait();
  auto second = std::async(std::launch::async, [&] {
    return link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs());
  });
  const bool secondWaitsOnTheFirst = blockedOn("SELECT 1 FROM users WHERE id");
  const std::string releaseWhileWaiting = scalar("SELECT body FROM owed_roadmap_calls WHERE kind = 'release-fence'");
  answer.set_value();
  const auto firstLinked = first.get();
  const auto secondLinked = second.get();

  CHECK(secondWaitsOnTheFirst);
  CHECK_EQ(releaseWhileWaiting, std::string(R"({"order":2})"));
  CHECK_EQ(outcomeText(firstLinked), std::string("overtaken by 2"));
  REQUIRE_EQ(outcomeText(secondLinked), std::string("folded"));
  CHECK_EQ(std::get<AuthRepository::Folded>(secondLinked).revokedSessions,
           (std::vector<std::string>{"pg-roadmap-calls-dropped"}));
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"fence 1", "fence 2"}));
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}}).back(), std::string("erase-account dropped attempts=0"));
}

// A later link's release holds the row again, one already due among them, and a release owed again never lowers the
// order its row holds: a later link's stays, owed as that link left it, and the earlier one answers it wrote nothing.
TEST(pg_roadmap_calls_a_later_links_release_holds_one_already_due_and_none_owed_again_lowers_its_order) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgRoadmapCalls calls{pgTestPool()};
  const UserId account{"00000000-0000-4000-8000-000000000001"};
  const std::string row = "SELECT body || ' due=' || next_at_ms || ' version=' || version FROM owed_roadmap_calls";

  const OwedRoadmapCall earlier = calls.oweHeldRelease(account, 0).value();
  const bool earlierOwedNow = calls.oweReleaseNow(account, earlier.fenceOrder());
  const std::string dueAtOnce = scalar(row);

  const OwedRoadmapCall later = calls.oweHeldRelease(account, 1'000).value();
  const std::string heldAgain = scalar(row);

  const bool earlierOwedAgain = calls.oweReleaseNow(account, earlier.fenceOrder());
  const std::string afterTheEarlier = scalar(row);
  const bool laterOwedNow = calls.oweReleaseNow(account, later.fenceOrder());
  const std::string afterTheLater = scalar(row);

  CHECK_EQ(earlier.body + " " + later.body, std::string(R"({"order":1} {"order":2})"));
  CHECK_EQ(dueAtOnce, std::string(R"({"order":1} due=0 version=1)"));
  CHECK_EQ(heldAgain, std::string(R"({"order":2} due=31000 version=2)"));
  CHECK_EQ(afterTheEarlier, std::string(R"({"order":2} due=31000 version=2)"));
  CHECK_EQ(afterTheLater, std::string(R"({"order":2} due=0 version=3)"));
  CHECK(earlierOwedNow);
  CHECK(!earlierOwedAgain);
  CHECK(laterOwedNow);
  fresh();
}

// An owing of an account's release draws its order once the owing in flight has committed, so above it, whichever drew
// first: no two links of an account share an order.
TEST(pg_roadmap_calls_an_owed_release_draws_its_order_once_the_owing_in_flight_committed) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgRoadmapCalls calls{pgTestPool()};
  const UserId account{"00000000-0000-4000-8000-000000000001"};

  PgLease lease{*pgTestPool()};
  pqxx::work inFlight{*lease};
  inFlight.exec("SELECT pg_advisory_xact_lock(hashtext('release-fence'), hashtext($1))", pqxx::params{account.str()});
  auto owing = std::async(std::launch::async, [&] { return calls.oweHeldRelease(account, 0); });
  const bool waitsOnTheOneInFlight = blockedOn("SELECT pg_advisory_xact_lock(hashtext(");

  const FenceOrder drawn{inFlight.exec("SELECT nextval('roadmap_fence_orders')")[0][0].as<std::int64_t>()};
  inFlight.exec("INSERT INTO owed_roadmap_calls (kind, target, body, next_at_ms) VALUES ('release-fence', $1, $2, 0)",
                pqxx::params{account.str(), OwedRoadmapCall::fenceBody(drawn)});
  inFlight.commit();
  const OwedRoadmapCall owed = owing.get().value();

  CHECK(waitsOnTheOneInFlight);
  CHECK_EQ(drawn.value, 1);
  CHECK_EQ(owed.body, std::string(R"({"order":2})"));
  CHECK_EQ(scalar("SELECT body || ' version=' || version FROM owed_roadmap_calls"),
           std::string(R"({"order":2} version=1)"));
  fresh();
}

// An erasure owed in flight holds the account's release lock, so a link's release owed meanwhile waits for it and then
// writes nothing: no release is ever owed beside an owed erasure.
TEST(pg_roadmap_calls_a_release_owed_while_an_erasure_is_owed_in_flight_waits_for_it_and_owes_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgRoadmapCalls calls{pgTestPool()};
  const UserId account{"00000000-0000-4000-8000-000000000001"};

  PgLease lease{*pgTestPool()};
  pqxx::work erasing{*lease};
  calls.oweErasure(erasing, account);
  auto owing = std::async(std::launch::async, [&] { return calls.oweHeldRelease(account, 0); });
  const bool waitsOnTheErasure = blockedOn("SELECT pg_advisory_xact_lock(hashtext(");
  erasing.commit();
  const std::optional<OwedRoadmapCall> owed = owing.get();

  CHECK(waitsOnTheErasure);
  CHECK(!owed.has_value());
  CHECK_EQ(owedAsText({{account.str(), "account"}}), (std::vector<std::string>{"erase-account account attempts=0"}));
  fresh();
}

// A release owed again at a link's end waits for the erasure in flight as a held one does, and then writes nothing.
TEST(pg_roadmap_calls_a_release_owed_again_while_an_erasure_is_owed_in_flight_waits_for_it_and_owes_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgRoadmapCalls calls{pgTestPool()};
  const UserId account{"00000000-0000-4000-8000-000000000001"};

  PgLease lease{*pgTestPool()};
  pqxx::work erasing{*lease};
  calls.oweErasure(erasing, account);
  auto owing = std::async(std::launch::async, [&] { return calls.oweReleaseNow(account, FenceOrder{1}); });
  const bool waitsOnTheErasure = blockedOn("SELECT pg_advisory_xact_lock(hashtext(");
  erasing.commit();
  const bool owed = owing.get();

  CHECK(waitsOnTheErasure);
  CHECK(!owed);
  CHECK_EQ(owedAsText({{account.str(), "account"}}), (std::vector<std::string>{"erase-account account attempts=0"}));
  fresh();
}

// A fold waits for the later link's owing in flight before it touches the release's row, which that owing is about to
// take over: holding the row while it waited would deadlock the two.
TEST(pg_roadmap_calls_a_fold_beside_a_later_links_owing_in_flight_holds_no_row_it_needs_and_finds_it_overtaken) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgRoadmapCalls calls{pgTestPool()};
  const UserId account{"00000000-0000-4000-8000-000000000001"};
  const OwedRoadmapCall held = calls.oweHeldRelease(account, 0).value();

  PgLease lease{*pgTestPool()};
  pqxx::work laterLink{*lease};
  laterLink.exec("SELECT pg_advisory_xact_lock(hashtext('release-fence'), hashtext($1))", pqxx::params{account.str()});
  auto folding = std::async(std::launch::async, [&] {
    PgLease foldLease{*pgTestPool()};
    pqxx::work fold{*foldLease};
    return owing()->accountDropped(fold, account, RoadmapOwing::FenceRelease{held.id, held.version, held.fenceOrder()});
  });
  const bool waitsOnTheLaterLink = blockedOn("SELECT pg_advisory_xact_lock(hashtext(");

  laterLink.exec("UPDATE owed_roadmap_calls SET body = $1, version = version + 1 WHERE id = $2",
                 pqxx::params{OwedRoadmapCall::fenceBody(FenceOrder{2}), held.id});
  laterLink.commit();
  const std::optional<AuthRepository::ReleaseMoved> moved = folding.get();

  CHECK(waitsOnTheLaterLink);
  REQUIRE(moved.has_value());
  CHECK_EQ(movedText(*moved), std::string("overtaken by 2"));
  CHECK_EQ(owedAsText({{account.str(), "account"}}),
           (std::vector<std::string>{R"(release-fence account {"order":2} attempts=0)"}));
  fresh();
}

// A refusal under the locks leaves the link unspent, so the same link folds once the account is found empty. Each link
// fences and releases under one order of its own, and a later link draws a greater one.
TEST(pg_roadmap_calls_the_email_links_fold_asks_the_services_footprint_under_the_accounts_locks) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  const std::string session = sessionId(link.repo, "pg-roadmap-calls-dropped");

  link.service->answer = [] { return true; };
  const auto refused = link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());
  const bool spentByTheRefusal = link.linkSpent();

  PgRoadmapCalls calls{pgTestPool()};
  FakeDoors doors;
  doors.answers = {DoorAnswer::answered(204)};
  WallClock clock;
  RoadmapCallAttempts attempts{calls, doors, link.repo, clock};
  RoadmapCallSweep{calls, attempts, clock}.pass(Lane::prompt);

  link.service->answer = [] { return false; };
  const auto folded = link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());

  CHECK_EQ(outcomeText(refused), std::string("refused"));
  CHECK(!spentByTheRefusal);
  CHECK_EQ(doors.asked, (std::vector<std::string>{"release-fence " + link.dropped.id.str()}));
  CHECK_EQ(doors.bodies, (std::vector<std::string>{R"({"order":1})"}));
  REQUIRE(std::holds_alternative<AuthRepository::Folded>(folded));
  CHECK_EQ(std::get<AuthRepository::Folded>(folded).revokedSessions, (std::vector<std::string>{"pg-roadmap-calls-dropped"}));
  CHECK(link.linkSpent());
  CHECK(!link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(link.repo.findIdentity(Provider::apple, "pg-roadmap-calls-door"), std::optional<UserId>{link.kept.id});
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}, {session, "session"}}),
           (std::vector<std::string>{"revoke-credential session attempts=0", "erase-account dropped attempts=0"}));
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"fence 1", "fence 2"}));
}

// The link door asks the footprint before it writes anything and the fence only under its locks, with the release of the
// fence owed and committed before it asks, due after the hold; the fold that drops the account owes its erasure in place
// of that release.
TEST(pg_roadmap_calls_a_link_asks_the_footprint_unlocked_and_fences_under_its_locks_its_release_owed_first) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  const std::string session = sessionId(link.repo, "pg-roadmap-calls-dropped");
  fake::FakeEmail email;
  OpenSslTokenGenerator tokens;
  WallClock clock;
  fake::FakeSessionRevocations revocations;
  AuthService auth{link.repo, email, tokens, clock, *link.footprint, revocations, "https://windmill.works"};
  link.repo.insertLink(tokens.digestOf("pg-roadmap-calls-secret"), "pg-roadmap-calls-secret-code", link.kept.email,
                       clock.now, clock.now + 900'000, "");

  std::vector<std::string> releaseWhenAsked;
  link.service->answer = [&] {
    releaseWhenAsked.push_back(releaseDue(clock.now));
    return false;
  };
  const AuthService::LinkResult linked = auth.linkAccount(link.dropped.id, "pg-roadmap-calls-secret");

  CHECK(linked.outcome == AuthService::LinkOutcome::linked);
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"footprint", "fence 1"}));
  CHECK_EQ(releaseWhenAsked, (std::vector<std::string>{"none", "30000"}));
  CHECK(link.repo.findLink(tokens.digestOf("pg-roadmap-calls-secret"))->consumed);
  CHECK(!link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}, {session, "session"}}),
           (std::vector<std::string>{"revoke-credential session attempts=0", "erase-account dropped attempts=0"}));
}

// A sweep that claims the release between the fence and the fold's commit, once the hold is outlasted, may already have
// released the fence, so the fold rolls back: the link answers that it is busy because it outlasted the hold, keeps its
// link unspent and folds nothing, and the release is owed again at once under the same order.
TEST(pg_roadmap_calls_a_release_a_sweep_claimed_since_rolls_the_link_back_unspent_and_is_owed_again_at_once) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  fake::FakeEmail email;
  OpenSslTokenGenerator tokens;
  WallClock clock;
  fake::FakeSessionRevocations revocations;
  AuthService auth{link.repo, email, tokens, clock, *link.footprint, revocations, "https://windmill.works"};
  link.repo.insertLink(tokens.digestOf("pg-roadmap-calls-secret"), "pg-roadmap-calls-secret-code", link.kept.email,
                       clock.now, clock.now + 900'000, "");
  PgRoadmapCalls calls{pgTestPool()};

  bool claimedBySweep = false;
  link.service->answer = [&, asked = 0]() mutable {
    if (++asked == 1) return false;
    const std::vector<OwedRoadmapCall> due = calls.due(Lane::prompt, wallMs() + OwedRoadmapCall::kFenceHoldMs + 1, 10);
    claimedBySweep = due.size() == 1 && calls.update(due[0].claimed(wallMs())).has_value();
    return false;
  };
  const AuthService::LinkResult busy = auth.linkAccount(link.dropped.id, "pg-roadmap-calls-secret");

  CHECK(claimedBySweep);
  CHECK(busy.outcome == AuthService::LinkOutcome::busy);
  REQUIRE(busy.releaseMoved.has_value());
  CHECK_EQ(movedText(*busy.releaseMoved), std::string("outlasted 30000"));
  CHECK(!link.repo.findLink(tokens.digestOf("pg-roadmap-calls-secret"))->consumed);
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK(link.repo.findSession("pg-roadmap-calls-dropped").has_value());
  CHECK_EQ(link.repo.findIdentity(Provider::apple, "pg-roadmap-calls-door"), std::optional<UserId>{link.dropped.id});
  CHECK(revocations.digests.empty());
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}}),
           (std::vector<std::string>{R"(release-fence dropped {"order":1} attempts=0)"}));
  CHECK_EQ(releaseDue(0), std::string("0"));
}

// A fence that gave no answer may have fenced, and a sweep may have finished the release meanwhile: the release is owed
// again at once, its row made again.
TEST(pg_roadmap_calls_a_fence_that_gave_no_answer_owes_its_release_at_once_even_where_its_row_went) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  PgRoadmapCalls calls{pgTestPool()};

  bool finishedBySweep = false;
  link.service->answer = [&]() -> bool {
    const std::vector<OwedRoadmapCall> due = calls.due(Lane::prompt, wallMs() + OwedRoadmapCall::kFenceHoldMs + 1, 10);
    finishedBySweep = due.size() == 1 && calls.remove(due[0]);
    throw FootprintUnanswered("the roadmap service did not answer the fence: timeout");
  };
  std::string failure;
  try {
    link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());
  } catch (const FootprintUnanswered& unanswered) {
    failure = unanswered.what();
  }

  CHECK(finishedBySweep);
  CHECK_EQ(failure, std::string("the roadmap service did not answer the fence: timeout"));
  CHECK(!link.linkSpent());
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}}),
           (std::vector<std::string>{R"(release-fence dropped {"order":1} attempts=0)"}));
  CHECK_EQ(releaseDue(0), std::string("0"));
}

// A link fences at once whatever release of its account is owed, waiting on a backoff or on its way: its own release
// takes the row over under a greater order, so the release a sweep is calling lands below the fence and the sweep's
// finish of it removes nothing.
TEST(pg_roadmap_calls_a_link_fences_at_once_over_a_release_of_its_account_waiting_or_on_its_way) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  const std::string session = sessionId(link.repo, "pg-roadmap-calls-dropped");
  const std::map<std::string, std::string> names{{link.dropped.id.str(), "dropped"}, {session, "session"}};
  PgRoadmapCalls calls{pgTestPool()};
  FakeDoors doors;
  WallClock clock;
  RoadmapCallAttempts attempts{calls, doors, link.repo, clock};
  RoadmapCallSweep sweep{calls, attempts, clock};

  link.service->answer = [] { return true; };
  const auto firstRefused = link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());
  doors.answers = {DoorAnswer::answered(503)};
  sweep.pass(Lane::prompt);
  const std::vector<std::string> waiting = owedAsText(names);

  const auto secondRefused = link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());
  const std::vector<std::string> overTheWaiting = owedAsText(names);

  link.service->answer = [] { return false; };
  std::string thirdLinked;
  doors.answers = {DoorAnswer::answered(204)};
  doors.meanwhile = [&] {
    thirdLinked = outcomeText(link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs()));
  };
  sweep.pass(Lane::prompt);

  CHECK_EQ(outcomeText(firstRefused) + " " + outcomeText(secondRefused) + " " + thirdLinked,
           std::string("refused refused folded"));
  CHECK_EQ(waiting, (std::vector<std::string>{R"(release-fence dropped {"order":1} attempts=1)"}));
  CHECK_EQ(overTheWaiting, (std::vector<std::string>{R"(release-fence dropped {"order":2} attempts=0)"}));
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"fence 1", "fence 2", "fence 3"}));
  CHECK_EQ(doors.bodies, (std::vector<std::string>{R"({"order":1})", R"({"order":2})"}));
  CHECK(link.linkSpent());
  CHECK_EQ(owedAsText(names),
           (std::vector<std::string>{"revoke-credential session attempts=0", "erase-account dropped attempts=0"}));
}

// A fence the service answers superseded never stood, so the takeover or the fold rolls back, worded from how its
// release moved, read from the row: a later link took it over, a later link's release was answered (an earlier link's
// ending owing its own again since), or a sweep took this link's once its hold ran out. Where nobody moved the row, the
// service keeps an order the fence sequence has not reached: a failure.
TEST(pg_roadmap_calls_a_fence_the_service_answers_superseded_rolls_the_link_back_worded_from_how_its_release_moved) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  PgRoadmapCalls calls{pgTestPool()};
  const std::map<std::string, std::string> names{{link.dropped.id.str(), "dropped"}};
  const std::string held = "SELECT (next_at_ms > 0)::text FROM owed_roadmap_calls WHERE kind = 'release-fence'";
  link.service->answer = [] { return false; };
  const auto fold = [&] {
    return outcomeText(link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs()));
  };

  link.service->wentFirst = [&] { calls.oweHeldRelease(link.dropped.id, wallMs()); };
  const std::string overtaken =
      outcomeText(link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs()));
  const std::vector<std::string> laterLinksRelease = owedAsText(names);
  const std::string laterLinksHold = scalar(held);

  link.service->wentFirst = [&] {
    const OwedRoadmapCall later = calls.oweHeldRelease(link.dropped.id, wallMs()).value();
    calls.oweReleaseNow(link.dropped.id, later.fenceOrder());
    const std::vector<OwedRoadmapCall> due = calls.due(Lane::prompt, wallMs() + 1, 10);
    REQUIRE_EQ(due.size(), std::size_t{1});
    REQUIRE(calls.remove(due[0]));
    calls.oweReleaseNow(link.dropped.id, FenceOrder{1});
  };
  const std::string answered = fold();

  link.service->wentFirst = [&] {
    const std::vector<OwedRoadmapCall> due = calls.due(Lane::prompt, wallMs() + OwedRoadmapCall::kFenceHoldMs + 1, 10);
    REQUIRE_EQ(due.size(), std::size_t{1});
    REQUIRE(calls.update(due[0].claimed(wallMs())).has_value());
  };
  const std::string outlasted = fold();

  link.service->wentFirst = [] {};
  std::string unmoved;
  try {
    fold();
  } catch (const std::runtime_error& failure) {
    unmoved = failure.what();
  }

  CHECK_EQ(overtaken + ", " + answered + ", " + outlasted, std::string("overtaken by 2, answered, outlasted 30000"));
  CHECK_EQ(laterLinksRelease, (std::vector<std::string>{R"(release-fence dropped {"order":2} attempts=0)"}));
  CHECK_EQ(laterLinksHold, std::string("true"));
  CHECK_EQ(unmoved, std::string("the roadmap service keeps a fence of the account at order 6 or above, though no link "
                                "here owed its release since: roadmap_fence_orders is behind the service's orders "
                                "(RUNNING.md, restoring a database)"));
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"fence 1", "fence 3", "fence 5", "fence 6"}));
  CHECK(!link.linkSpent());
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(link.repo.findIdentity(Provider::apple, "pg-roadmap-calls-door"), std::optional<UserId>{link.dropped.id});
  CHECK_EQ(owedAsText(names), (std::vector<std::string>{R"(release-fence dropped {"order":6} attempts=0)"}));
  CHECK_EQ(releaseDue(0), std::string("0"));
}

// A link whose release moved before it held the account's row ends there and asks the service no fence: a later link
// took its release over, or the account's final close owed its erasure in the release's place; and while that erasure
// is owed a link owes no release at all, so it ends as one whose account is being erased even where the service answered
// the erasure before it held the row and the row still stands.
TEST(pg_roadmap_calls_a_link_whose_release_moved_before_it_held_the_row_asks_no_fence) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  PgRoadmapCalls calls{pgTestPool()};
  link.service->answer = [] { return false; };
  const auto fold = [&] {
    return outcomeText(link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs()));
  };
  const auto takeOver = [&] {
    return outcomeText(link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs()));
  };
  const auto whileHeld = [&](const std::function<std::string()>& drop,
                             const std::function<void(pqxx::work&)>& meanwhile) {
    PgLease lease{*pgTestPool()};
    pqxx::work holding{*lease};
    holding.exec("SELECT 1 FROM users WHERE id = $1::uuid FOR UPDATE", pqxx::params{link.dropped.id.str()});
    auto dropping = std::async(std::launch::async, drop);
    const bool waits = blockedOn("SELECT 1 FROM users WHERE id");
    meanwhile(holding);
    holding.commit();
    return std::string(waits ? "" : "never waited, ") + dropping.get();
  };

  const std::string overtaken = whileHeld(fold, [&](pqxx::work&) { calls.oweHeldRelease(link.dropped.id, wallMs()); });
  const std::vector<std::string> laterLinksRelease = owedAsText({{link.dropped.id.str(), "dropped"}});

  const std::string erasing =
      whileHeld(takeOver, [&](pqxx::work& holding) { calls.oweErasure(holding, link.dropped.id); });
  const std::string stillErasing = fold();
  const std::vector<std::string> erasureOwed = owedAsText({{link.dropped.id.str(), "dropped"}});

  const std::string answeredSince = whileHeld(
      fold, [](pqxx::work& holding) { holding.exec("DELETE FROM owed_roadmap_calls WHERE kind = 'erase-account'"); });

  CHECK_EQ(overtaken + ", " + erasing + ", " + stillErasing + ", " + answeredSince,
           std::string("overtaken by 2, erasure owed, erasure owed, erasure owed"));
  CHECK_EQ(laterLinksRelease, (std::vector<std::string>{R"(release-fence dropped {"order":2} attempts=0)"}));
  CHECK(link.service->asked.empty());
  CHECK(!link.linkSpent());
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(link.repo.findIdentity(Provider::apple, "pg-roadmap-calls-door"), std::optional<UserId>{link.dropped.id});
  CHECK_EQ(erasureOwed, (std::vector<std::string>{"erase-account dropped attempts=0"}));
  CHECK(owedAsText({}).empty());
}

namespace {
// An account of these cases whose close is final from `finalAt` on, and the three sign-ins that revive it a millisecond
// before, each answering how its revive ended: `revived`, `refused` or `erasure owed`.
struct Closing {
  PgAuthRepository repo;
  UnixMs finalAt = wallMs();
  User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");

  explicit Closing(const std::shared_ptr<RoadmapOwing>& owing)
      : repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing} {
    const ProviderIdentity ticketed{Provider::apple, "pg-roadmap-calls-ticketed", Email{"pg-roadmap-calls-new@example.com"},
                                    "Ada", true, true};
    repo.insertAppleTicket("pg-roadmap-calls-ticket", {ticketed, finalAt + 900'000});
    repo.insertLink("pg-roadmap-calls-link", "pg-roadmap-calls-code", ada.email, finalAt - 1'000, finalAt + 900'000, "");
    close();
  }
  ~Closing() { fresh(); }

  void close() { repo.closeAccount(ada.id, finalAt - 60'000, finalAt); }

  std::string byEmail() {
    switch (repo.reviveUser(ada.id, finalAt - 1)) {
      case AuthRepository::Revival::revived: return "revived";
      case AuthRepository::Revival::refused: return "refused";
      case AuthRepository::Revival::erasureOwed: return "erasure owed";
    }
    return "";
  }
  std::string byAppleDoor() {
    const ProviderIdentity door{Provider::apple, "pg-roadmap-calls-door", Email{"pg-roadmap-calls-door@example.com"}, "Ada",
                                true, true};
    return std::visit(overloaded{
                          [](const std::optional<User>& opened) { return std::string(opened ? "revived" : "refused"); },
                          [](const AuthRepository::ErasureOwed&) { return std::string("erasure owed"); },
                      },
                      repo.signInApple(door, ada.id, "pg-roadmap-calls-door-session", finalAt + 3'600'000, "", finalAt - 1));
  }
  std::string byAppleTicket() {
    const AppleTicketResult redeemed =
        repo.redeemAppleTicket("pg-roadmap-calls-ticket", finalAt - 1, ada.id, "Ada", "pg-roadmap-calls-ticket-session",
                               finalAt + 3'600'000, "", "pg-roadmap-calls-link");
    if (redeemed.outcome == AppleTicketOutcome::erasureOwed) return "erasure owed";
    return redeemed.outcome == AppleTicketOutcome::completed ? "revived" : "refused";
  }

  // The account as its sign-ins left it, or `gone`.
  std::string account() {
    const std::string held = scalar(
        "SELECT CASE WHEN deleted_at IS NULL THEN 'standing' ELSE 'closed' END "
        "|| ' sessions=' || (SELECT count(*) FROM sessions WHERE user_id = users.id) "
        "|| ' doors=' || (SELECT count(*) FROM user_identities WHERE user_id = users.id) "
        "FROM users WHERE id = '" + ada.id.str() + "'");
    return held.empty() ? "gone" : held;
  }
};
}

// The sweep read the close final and holds the account's row, about to owe the erasure; each sign-in whose clock read the
// close as not yet final waits on that row and, once it holds it, finds the erasure owed. Nothing it came with is spent.
TEST(pg_roadmap_calls_every_sign_in_waiting_on_a_final_close_in_flight_finds_its_erasure_owed_and_revives_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Closing closing{owing()};

  PgLease lease{*pgTestPool()};
  pqxx::work holding{*lease};
  holding.exec("SELECT pg_advisory_xact_lock(hashtext('release-fence'), hashtext($1))", pqxx::params{closing.ada.id.str()});
  auto ending = std::async(std::launch::async, [&] { return closing.repo.endAccount(closing.ada.id, closing.finalAt); });
  const bool closeHoldsTheRow = blockedOn("SELECT pg_advisory_xact_lock(hashtext(");

  auto byEmail = std::async(std::launch::async, [&] { return closing.byEmail(); });
  auto byAppleDoor = std::async(std::launch::async, [&] { return closing.byAppleDoor(); });
  auto byAppleTicket = std::async(std::launch::async, [&] { return closing.byAppleTicket(); });
  const bool emailWaits = blockedOn("UPDATE users SET deleted_at = NULL");
  const bool applesWait = blockedOn("SELECT id FROM users WHERE id=", 2);
  holding.commit();

  CHECK(closeHoldsTheRow && emailWaits && applesWait);
  CHECK(ending.get() == AuthRepository::AccountEnd::owed);
  CHECK_EQ(byEmail.get() + ", " + byAppleDoor.get() + ", " + byAppleTicket.get(),
           std::string("erasure owed, erasure owed, erasure owed"));
  CHECK_EQ(closing.account(), std::string("closed sessions=0 doors=0"));
  CHECK(closing.repo.findAppleTicket("pg-roadmap-calls-ticket", closing.finalAt).has_value());
  CHECK(!closing.repo.findLink("pg-roadmap-calls-link")->consumed);
  CHECK_EQ(owedAsText({{closing.ada.id.str(), "ada"}}), (std::vector<std::string>{"erase-account ada attempts=0"}));
}

// The other order: a revive that holds the account's row first is what the sweep waits on, and the close it then reads is
// cleared, so it owes nothing and the account stands.
TEST(pg_roadmap_calls_a_final_close_waiting_on_a_revive_in_flight_finds_the_account_standing_and_owes_no_erasure) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Closing closing{owing()};

  PgLease lease{*pgTestPool()};
  pqxx::work holding{*lease};
  holding.exec("LOCK TABLE owed_roadmap_calls IN ACCESS EXCLUSIVE MODE");
  auto reviving = std::async(std::launch::async, [&] { return closing.byEmail(); });
  const bool reviveHoldsTheRow = blockedOn("SELECT EXISTS (SELECT 1 FROM owed_roadmap_calls");

  auto ending = std::async(std::launch::async, [&] { return closing.repo.endAccount(closing.ada.id, closing.finalAt); });
  const bool closeWaits = blockedOn("SELECT email::text FROM users WHERE id");
  holding.commit();

  CHECK(reviveHoldsTheRow && closeWaits);
  CHECK_EQ(reviving.get(), std::string("revived"));
  CHECK(ending.get() == AuthRepository::AccountEnd::notFinal);
  CHECK_EQ(closing.account(), std::string("standing sessions=0 doors=0"));
  CHECK_EQ(owedAsText({{closing.ada.id.str(), "ada"}}),
           (std::vector<std::string>{R"(put-account ada {"name":"Ada","order":1} attempts=0)"}));
}

// A final close and two sign-ins late to it at once, round after round: whichever holds the account's row first decides
// for all of them, and none waits for another that waits for it. The close reads the account's replicas before its row,
// so the sign-ins set off a little later in some rounds than in others, for each order to come up.
TEST(pg_roadmap_calls_a_final_close_and_the_sign_ins_late_to_it_at_once_never_deadlock_nor_part_on_who_came_first) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Closing closing{owing()};
  const auto closeAgain = [&] {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM sessions WHERE user_id = $1::uuid", pqxx::params{closing.ada.id.str()});
    txn.exec("DELETE FROM owed_roadmap_calls");
    txn.exec("UPDATE users SET deleted_at = now(), closes_at = to_timestamp($2::double precision / 1000.0) "
             "WHERE id = $1::uuid",
             pqxx::params{closing.ada.id.str(), static_cast<long long>(closing.finalAt)});
    txn.commit();
  };
  const auto end = [&] {
    switch (closing.repo.endAccount(closing.ada.id, closing.finalAt)) {
      case AuthRepository::AccountEnd::notFinal: return std::string("not final");
      case AuthRepository::AccountEnd::erased: return std::string("erased");
      case AuthRepository::AccountEnd::owed: return std::string("owed");
    }
    return std::string();
  };

  std::map<std::string, int> ends;
  for (int round = 0; round < 300; ++round) {
    closeAgain();
    std::latch together{3};
    const auto atOnce = [&](const std::function<std::string()>& act, std::chrono::microseconds behind) {
      return std::async(std::launch::async, [&together, act, behind]() -> std::string {
        together.arrive_and_wait();
        std::this_thread::sleep_for(behind);
        try {
          return act();
        } catch (const std::exception& failure) {
          return std::string("failed: ") + failure.what();
        }
      });
    };

    const std::chrono::microseconds behind{round % 6 * 100};
    auto ending = atOnce(end, std::chrono::microseconds{0});
    auto byEmail = atOnce([&] { return closing.byEmail(); }, behind);
    auto byAppleDoor = atOnce([&] { return closing.byAppleDoor(); }, behind);
    const std::string ended = ending.get();
    const std::string revivals = byEmail.get() + ", " + byAppleDoor.get();
    const std::string erasures = scalar("SELECT count(*) FROM owed_roadmap_calls WHERE kind = 'erase-account'");
    ++ends[ended + "; " + revivals + "; " + closing.account() + " erasures=" + erasures];
  }

  // The email's revive finds nothing to clear where the Apple door's came first.
  for (const std::string expected :
       {"owed; erasure owed, erasure owed; closed sessions=0 doors=0 erasures=1",
        "owed; erasure owed, erasure owed; closed sessions=0 doors=1 erasures=1",
        "not final; revived, revived; standing sessions=1 doors=1 erasures=0",
        "not final; refused, revived; standing sessions=1 doors=1 erasures=0"})
    ends.erase(expected);
  for (const auto& [unexpected, rounds] : ends) std::printf("  %d rounds ended %s\n", rounds, unexpected.c_str());
  CHECK(ends.empty());
}

// Once the erasure is owed, every door that meets the account answers as it does past the close, whatever the clock it
// reads: the account is erasing, and what the person came with still signs them in once it is gone.
TEST(pg_roadmap_calls_a_sign_in_or_a_link_late_to_a_final_close_is_told_the_account_is_erasing_and_spends_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  fake::FakeEmail email;
  OpenSslTokenGenerator tokens;
  WallClock clock;
  fake::FakeSessionRevocations revocations;
  AuthService auth{link.repo, email, tokens, clock, *link.footprint, revocations, "https://windmill.works"};
  link.service->answer = [] { return false; };
  const UnixMs finalAt = clock.now + 1;
  // Newer than the fixture's own link, so its code is the address's live one.
  link.repo.insertLink(tokens.digestOf("pg-roadmap-calls-secret"), tokens.digestOf("123456"), link.kept.email,
                       clock.now + 1'000, clock.now + 900'000, "");
  link.repo.closeAccount(link.kept.id, finalAt - 60'000, finalAt);
  REQUIRE(link.repo.endAccount(link.kept.id, finalAt) == AuthRepository::AccountEnd::owed);

  const auto byLink = auth.completeLink("pg-roadmap-calls-secret");
  const auto byCode = auth.completeCode(link.kept.email.value, "123456");
  const auto byGoogle = auth.completeProvider(
      ProviderIdentity{Provider::google, "pg-roadmap-calls-google", link.kept.email, "Kept", true, false});
  const auto byApple =
      auth.beginApple(ProviderIdentity{Provider::apple, "pg-roadmap-calls-apple", link.kept.email, "Kept", true, false});
  const AuthService::LinkResult linked = auth.linkAccount(link.dropped.id, "pg-roadmap-calls-secret");

  CHECK(std::holds_alternative<AuthService::AccountErasing>(byLink));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(byCode));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(byGoogle));
  CHECK(std::holds_alternative<AuthService::AccountErasing>(byApple));
  CHECK(linked.outcome == AuthService::LinkOutcome::erasing);
  CHECK(!link.repo.findLink(tokens.digestOf("pg-roadmap-calls-secret"))->consumed);
  CHECK(link.repo.findUserById(link.kept.id)->deletedAt.has_value());
  CHECK(link.repo.signInMethods(link.kept.id).empty());
  CHECK(link.repo.findSession("pg-roadmap-calls-dropped").has_value());
  CHECK_EQ(owedAsText({{link.kept.id.str(), "kept"}}), (std::vector<std::string>{"erase-account kept attempts=0"}));

  link.repo.accountErased(link.kept.id, finalAt);
  const auto after = fake::completed(auth.completeLink("pg-roadmap-calls-secret"));

  REQUIRE(after.signedIn.has_value());
  CHECK(after.signedIn->user.id != link.kept.id);
}

// Unconfigured, a sign-in late to a close revives as it always did, waiting on nothing of the owed calls: it ends while
// another transaction holds their table and the account's release lock. A final close erases at once.
TEST(pg_roadmap_calls_with_no_roadmap_service_a_revive_takes_no_lock_of_the_owed_calls_and_a_final_close_erases) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Closing closing{std::make_shared<OwingNothing>()};

  PgLease lease{*pgTestPool()};
  pqxx::work holding{*lease};
  holding.exec("LOCK TABLE owed_roadmap_calls IN ACCESS EXCLUSIVE MODE");
  holding.exec("SELECT pg_advisory_xact_lock(hashtext('release-fence'), hashtext($1))", pqxx::params{closing.ada.id.str()});
  const std::string byEmail = closing.byEmail();
  closing.close();
  const std::string byAppleDoor = closing.byAppleDoor();
  closing.close();
  const std::string byAppleTicket = closing.byAppleTicket();
  holding.commit();

  closing.close();
  const AuthRepository::AccountEnd end = closing.repo.endAccount(closing.ada.id, closing.finalAt);
  const std::string late = closing.byEmail();

  CHECK_EQ(byEmail + ", " + byAppleDoor + ", " + byAppleTicket + ", " + late,
           std::string("revived, revived, revived, refused"));
  CHECK(end == AuthRepository::AccountEnd::erased);
  CHECK_EQ(closing.account(), std::string("gone"));
  CHECK(owedAsText({}).empty());
}

// No release is owed beside an owed erasure: a fold that finds its account dropped by another link's fold owes no
// release of its own, and answers that its account is gone.
TEST(pg_roadmap_calls_a_fold_finding_its_account_folded_by_another_link_owes_no_release_beside_the_erasure) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  const std::string session = sessionId(link.repo, "pg-roadmap-calls-dropped");
  link.repo.insertLink("pg-roadmap-calls-other-link", "pg-roadmap-calls-other-code", link.kept.email, wallMs(),
                       wallMs() + 900'000, "");

  link.service->answer = [] { return false; };
  const auto folded = link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());
  const auto gone = link.repo.foldAccount(link.dropped.id, link.kept.id, "pg-roadmap-calls-other-link", wallMs());

  CHECK_EQ(outcomeText(folded) + " " + outcomeText(gone), std::string("folded gone"));
  CHECK_EQ(link.service->asked, (std::vector<std::string>{"fence 1"}));
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}, {session, "session"}}),
           (std::vector<std::string>{"revoke-credential session attempts=0", "erase-account dropped attempts=0"}));
}

// A link the platform's own probes refuse asks the service nothing: an account holding data here is never fenced there.
TEST(pg_roadmap_calls_a_link_refused_by_the_platforms_own_footprint_asks_no_fence) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("INSERT INTO trees (id, owner_id) VALUES ('pg-roadmap-calls-tree', $1::uuid)",
             pqxx::params{link.dropped.id.str()});
    txn.commit();
  }
  link.service->answer = [] { return false; };

  const auto refused = link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id, wallMs());

  CHECK_EQ(outcomeText(refused), std::string("refused"));
  CHECK(link.service->asked.empty());
}

namespace {
// A service that answers every call 503, telling which kinds it was asked.
struct UnavailableDoors : RoadmapDoors {
  std::vector<std::string> asked;
  DoorAnswer call(const OwedRoadmapCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)));
    return DoorAnswer::answered(503);
  }
  DoorAnswer describe(const std::string&) override { return DoorAnswer::answered(503); }
};
}

TEST(pg_roadmap_calls_a_refresh_racing_a_grant_revocation_leaves_no_pair_that_serves) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const auto gated = owing();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool(), gated);
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth, nullptr, gated};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-roadmap-calls-bo@example.com"}, "Bo");
  const StoredToken grant{"pg-roadmap-calls-client", ada.id, "https://mcp.example.com/mcp", "", now + 60'000, 0};
  REQUIRE(oauth->insertToken("pg-roadmap-calls-access-1", "pg-roadmap-calls-refresh-1", grant, now + 3'600'000, now));
  const std::string grantId = *oauth->findAccessToken("pg-roadmap-calls-access-1")->grantId;

  // Another transaction holds the primary key the refreshed pair takes, so the refresh stops at its INSERT holding the
  // grant's lock. The holder's row is Bo's, so it shares no lock of Ada's.
  pqxx::connection holder{std::getenv("DATABASE_URL")};
  pqxx::work held{holder};
  held.exec("INSERT INTO oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, expires_ms) VALUES "
            "('pg-roadmap-calls-access-2', 'pg-roadmap-calls-holder', 'pg-roadmap-calls-client', $1::uuid, 'r', 0)",
            pqxx::params{bo.id.str()});
  const RefreshedPair pair{"pg-roadmap-calls-access-2", "pg-roadmap-calls-refresh-2", now + 60'000, now + 3'600'000};
  auto refreshed = std::async(std::launch::async, [&] {
    return oauth->refresh("pg-roadmap-calls-refresh-1", "pg-roadmap-calls-client", pair, now);
  });
  REQUIRE(blockedOn("INSERT INTO oauth_tokens"));
  auto revoked = std::async(std::launch::async, [&] { oauth->revokeGrant(ada.id, "pg-roadmap-calls-client"); });
  const bool revocationWaited = blockedOn("SELECT id::text, revoked_ms");
  held.abort();
  const RefreshRotation rotation = refreshed.get();
  revoked.get();

  const RefreshedPair later{"pg-roadmap-calls-access-3", "pg-roadmap-calls-refresh-3", now + 60'000, now + 3'600'000};
  CHECK(revocationWaited);
  CHECK(rotation.outcome == RefreshOutcome::rotated);
  CHECK(!oauth->findAccessToken("pg-roadmap-calls-access-2").has_value());
  CHECK(oauth->refresh("pg-roadmap-calls-refresh-2", "pg-roadmap-calls-client", later, now + 1'000).outcome ==
        RefreshOutcome::unknown);
  CHECK(!oauth->findAccessToken("pg-roadmap-calls-access-3").has_value());

  repo.credentialRevoked(grantId);

  CHECK(!oauth->findAccessToken("pg-roadmap-calls-access-2").has_value());
  CHECK(oauth->refresh("pg-roadmap-calls-refresh-2", "pg-roadmap-calls-client", later, now + 2'000).outcome ==
        RefreshOutcome::unknown);
  CHECK_EQ(scalar("SELECT count(*) FROM oauth_tokens WHERE user_id = '" + ada.id.str() + "'"), std::string("0"));
  fresh();
}

// A refresh whose UPDATE waits on a mark's row lock reads the row again once the mark commits, and leaves it marked; a
// mark that waits on a refresh's lock marks the refreshed row.
TEST(pg_roadmap_calls_a_refresh_and_a_mark_racing_on_the_row_lock_leave_the_session_marked_either_way) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertSession("pg-roadmap-calls-marked-first", ada.id, now + 60'000, "", now);
  repo.insertSession("pg-roadmap-calls-refreshed-first", ada.id, now + 60'000, "", now);

  pqxx::connection marker{std::getenv("DATABASE_URL")};
  pqxx::work marking{marker};
  marking.exec("UPDATE sessions SET revoked_ms = 1 WHERE token_hash = 'pg-roadmap-calls-marked-first'");
  auto lateRefresh = std::async(std::launch::async, [&] {
    return repo.refreshSession("pg-roadmap-calls-marked-first", now + 3'600'000, now, "Late Agent");
  });
  REQUIRE(blockedOn("UPDATE sessions SET expires_ms"));
  marking.commit();
  const bool revived = lateRefresh.get();

  pqxx::connection refresher{std::getenv("DATABASE_URL")};
  pqxx::work refreshing{refresher};
  refreshing.exec("UPDATE sessions SET expires_ms = expires_ms + 1 WHERE token_hash = 'pg-roadmap-calls-refreshed-first'");
  auto lateMark = std::async(std::launch::async, [&] { repo.deleteSession("pg-roadmap-calls-refreshed-first"); });
  REQUIRE(blockedOn("SELECT id::text, token_hash FROM sessions"));
  refreshing.commit();
  lateMark.get();

  CHECK(!revived);
  CHECK_EQ(scalar("SELECT expires_ms - " + std::to_string(now) +
                  " FROM sessions WHERE token_hash = 'pg-roadmap-calls-marked-first'"),
           std::string("60000"));
  CHECK_EQ(scalar("SELECT string_agg((revoked_ms IS NOT NULL)::text, ',' ORDER BY token_hash) FROM sessions "
                  "WHERE token_hash LIKE 'pg-roadmap-calls-%'"),
           std::string("true,true"));
  fresh();
}

// Erasures parked on a 400 keep their accounts' rows until the operator acts; the hourly sweep reaches past them to a
// later close. Shown with a limit of 2 for the sweep's 100.
TEST(pg_roadmap_calls_the_hourly_sweep_reaches_a_final_close_behind_erasures_already_owed) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, owing()};
  const UnixMs now = wallMs();
  std::vector<User> closed;
  for (const std::string name : {"first", "second", "third"}) {
    closed.push_back(repo.createUser(Email{"pg-roadmap-calls-" + name + "@example.com"}, name));
    repo.closeAccount(closed.back().id, 978'307'200'000 + static_cast<UnixMs>(closed.size()),
                      978'307'200'000 + static_cast<UnixMs>(closed.size()));
  }
  CHECK(repo.endAccount(closed[0].id, now) == AuthRepository::AccountEnd::owed);
  CHECK(repo.endAccount(closed[1].id, now) == AuthRepository::AccountEnd::owed);
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE owed_roadmap_calls SET next_at_ms = NULL, last_outcome = '400' WHERE kind = 'erase-account'");
    txn.commit();
  }

  const std::vector<UserId> reached = repo.finalClosedAccounts(now, 2);

  CHECK_EQ(reached, (std::vector<UserId>{closed[2].id}));
  fresh();
}

TEST(pg_roadmap_calls_a_sign_outs_revocation_is_not_queued_behind_erasures_owed_before_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  owe([](PgRoadmapCalls& calls, pqxx::work& txn) {
    for (int erased = 0; erased < 20; ++erased)
      calls.oweErasure(txn, UserId{"00000000-0000-4000-8000-0000000000" + std::to_string(10 + erased)});
    calls.oweRevokes(txn, {"00000000-0000-4000-8000-000000000001"});
  });
  PgRoadmapCalls calls{pgTestPool()};
  UnavailableDoors prompt;
  UnavailableDoors erasures;
  NoAcknowledgements acknowledgements;
  WallClock clock;
  RoadmapCallAttempts promptAttempts{calls, prompt, acknowledgements, clock};
  RoadmapCallAttempts erasureAttempts{calls, erasures, acknowledgements, clock};
  RoadmapCallSweep promptSweep{calls, promptAttempts, clock};
  RoadmapCallSweep erasureSweep{calls, erasureAttempts, clock};

  promptSweep.pass(Lane::prompt);
  erasureSweep.pass(Lane::erasures);

  CHECK_EQ(prompt.asked, (std::vector<std::string>{"revoke-credential"}));
  CHECK_EQ(erasures.asked, std::vector<std::string>(20, "erase-account"));
  fresh();
}

// With the switch off, every path that ends a session, key or grant, both closes, the link's fold, the Apple takeover
// and the final erasure delete at once, mark nothing and owe nothing.
TEST(pg_roadmap_calls_with_the_switch_off_every_deletion_path_deletes_at_once_and_owes_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  auto keys = std::make_shared<PgMcpKeyRepository>(pgTestPool());
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  auto footprint = std::make_shared<PgAccountFootprint>(pgTestPool(), std::vector<OwnedTable>{{"trees", "owner_id"}});
  PgAuthRepository repo{pgTestPool(), footprint, {}, oauth, keys};
  const UnixMs now = wallMs();

  std::vector<User> accounts;
  for (const std::string name : {"ada", "bo", "cy", "dee", "eve", "kept"}) {
    accounts.push_back(repo.createUser(Email{"pg-roadmap-calls-" + name + "@example.com"}, name));
    const User& account = accounts.back();
    for (const std::string session : {"a", "b", "c", "d"})
      repo.insertSession("pg-roadmap-calls-" + name + "-" + session, account.id, now + 3'600'000, "", now);
    REQUIRE(keys->insert("pg-roadmap-calls-" + name + "-key", account.id, "Big key", now,
                         "pg-roadmap-calls-" + name + "-a"));
    REQUIRE(oauth->insertToken("pg-roadmap-calls-" + name + "-access", "pg-roadmap-calls-" + name + "-refresh",
                               StoredToken{"pg-roadmap-calls-client", account.id, "https://mcp.example.com/mcp", "",
                                           now + 60'000, 0},
                               now + 3'600'000, now));
  }
  const User& ada = accounts[0];
  repo.updateName(ada.id, "Ada Lovelace");
  repo.deleteSession("pg-roadmap-calls-ada-a");
  repo.revokeSession(ada.id, repo.findSession("pg-roadmap-calls-ada-b")->id);
  repo.revokeSessionsExcept(ada.id, "pg-roadmap-calls-ada-d");
  repo.revokeAllSessions(ada.id);
  CHECK(keys->revoke(ada.id, keys->list(ada.id)[0].id));
  oauth->revokeGrant(ada.id, "pg-roadmap-calls-client");

  repo.closeAccount(accounts[1].id, now - 120'000, now - 60'000);
  CHECK(repo.endAccount(accounts[1].id, now) == AuthRepository::AccountEnd::erased);
  repo.insertLink("pg-roadmap-calls-link", "pg-roadmap-calls-link-code", accounts[5].email, now, now + 900'000, "");
  REQUIRE(std::holds_alternative<AuthRepository::Folded>(
      repo.foldAccount(accounts[2].id, accounts[5].id, "pg-roadmap-calls-link", now)));
  const ProviderIdentity door{Provider::apple, "pg-roadmap-calls-door", Email{"pg-roadmap-calls-door@example.com"},
                              "Sam", true, true};
  REQUIRE(repo.tryBindIdentity(door, accounts[3].id));
  REQUIRE(std::holds_alternative<AuthRepository::Folded>(repo.takeOverIdentity(door, accounts[3].id, accounts[5].id, now)));
  repo.closeAccount(accounts[4].id, now, now + 60'000);

  const std::string owned = "user_id IN (SELECT id FROM users WHERE email LIKE 'pg-roadmap-calls-%')";
  CHECK_EQ(scalar("SELECT count(*) FROM owed_roadmap_calls"), std::string("0"));
  CHECK_EQ(scalar("SELECT (SELECT count(*) FROM sessions WHERE revoked_ms IS NOT NULL) + "
                  "(SELECT count(*) FROM mcp_keys WHERE revoked_ms IS NOT NULL) + "
                  "(SELECT count(*) FROM oauth_grants WHERE revoked_ms IS NOT NULL)"),
           std::string("0"));
  CHECK_EQ(scalar("SELECT string_agg(name, ',' ORDER BY name) FROM users WHERE email LIKE 'pg-roadmap-calls-%'"),
           std::string("Ada Lovelace,eve,kept"));
  CHECK_EQ(scalar("SELECT (SELECT count(*) FROM sessions WHERE " + owned + ") || ' ' || (SELECT count(*) FROM "
                  "mcp_keys WHERE " + owned + ") || ' ' || (SELECT count(*) FROM oauth_grants WHERE " + owned + ")"),
           std::string("4 1 1"));
  fresh();
}

namespace {
// The kind check this case lifts, put back however the case ends, so a database it ran on keeps it for every later run.
struct KindCheckRestored {
  ~KindCheckRestored() {
    try {
      owe([](PgRoadmapCalls&, pqxx::work& txn) {
        txn.exec("DELETE FROM owed_roadmap_calls WHERE kind NOT IN ('put-account', 'erase-account', 'revoke-credential', "
                 "'plant-signup-fork', 'release-fence')");
        txn.exec("ALTER TABLE owed_roadmap_calls DROP CONSTRAINT IF EXISTS owed_roadmap_calls_kind_check");
        txn.exec("ALTER TABLE owed_roadmap_calls ADD CONSTRAINT owed_roadmap_calls_kind_check "
                 "CHECK (kind IN ('put-account', 'erase-account', 'revoke-credential', 'plant-signup-fork', "
                 "'release-fence'))");
      });
    } catch (const std::exception& error) {
      std::fprintf(stderr, "owed_roadmap_calls_kind_check not restored: %s\n", error.what());
    }
  }
};
}

// A kind a later image owes, left by a rollback the deploy allows, is reported and left alone: every other call goes.
TEST(pg_roadmap_calls_a_kind_this_image_does_not_call_holds_back_no_other_call) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const KindCheckRestored restored;
  owe([](PgRoadmapCalls& calls, pqxx::work& txn) {
    txn.exec("ALTER TABLE owed_roadmap_calls DROP CONSTRAINT IF EXISTS owed_roadmap_calls_kind_check");
    txn.exec("INSERT INTO owed_roadmap_calls (kind, target, next_at_ms) VALUES ('later-kind', 'later', 0)");
    calls.oweRevokes(txn, {"00000000-0000-4000-8000-000000000001"});
  });
  PgRoadmapCalls calls{pgTestPool()};
  UnavailableDoors doors;
  NoAcknowledgements acknowledgements;
  WallClock clock;
  RoadmapCallAttempts attempts{calls, doors, acknowledgements, clock};
  RoadmapCallSweep sweep{calls, attempts, clock};

  sweep.pass(Lane::prompt);
  sweep.pass(Lane::erasures);

  CHECK_EQ(doors.asked, (std::vector<std::string>{"revoke-credential"}));
  CHECK_EQ(calls.otherKindsDue(wallMs()), (std::vector<std::string>{"later-kind"}));
  CHECK_EQ(scalar("SELECT attempts FROM owed_roadmap_calls WHERE kind = 'later-kind'"), std::string("0"));
  fresh();
}

// Each reader of a session refuses a marked one: a code exchanged through it, a code or key minted through it, a close
// made through it, and either replica recorded on it.
TEST(pg_roadmap_calls_every_reader_of_a_marked_session_refuses_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const auto gated = owing();
  auto keys = std::make_shared<PgMcpKeyRepository>(pgTestPool(), gated);
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool(), gated);
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth, keys, gated};
  WallClock clock;
  const UnixMs now = clock.now;
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.insertSession("pg-roadmap-calls-ended", ada.id, now + 3'600'000, "", now);
  const std::string ended = sessionId(repo, "pg-roadmap-calls-ended");
  const StoredCode code{"pg-roadmap-calls-client", ada.id, "https://client.example.com/cb", "challenge",
                        "https://mcp.example.com/mcp", "", now + 60'000, 0};
  REQUIRE(oauth->insertCode("pg-roadmap-calls-code-before", code, "pg-roadmap-calls-ended", now));

  repo.deleteSession("pg-roadmap-calls-ended");

  CHECK(!oauth->takeCode("pg-roadmap-calls-code-before", now).has_value());
  CHECK(!oauth->insertCode("pg-roadmap-calls-code-after", code, "pg-roadmap-calls-ended", now));
  CHECK(!keys->insert("pg-roadmap-calls-key", ada.id, "Big key", now, "pg-roadmap-calls-ended").has_value());
  CHECK(!repo.recordRoadmapReplica(ended, "rp_0123456789abcdef0123456789abcdef", now));
  CHECK(repo.recordSyncReplica("pg-roadmap-calls-ended", ada.id, "rp_0123456789abcdef0123456789abcdef") ==
        SessionReplicas::Recorded::absent);
  const AccountCloseResult closed = repo.closeWithReceipt(
      ada.id, AccountClosure{"00000000-0000-4000-8000-0000000000aa", std::string(64, 'a'), now},
      "pg-roadmap-calls-ended", clock);
  CHECK(closed.receipt.outcome == ClosureOutcome::unauthorized);
  fresh();
}

// Two sweeps that read one due call at one version: the versioned claim lets one call it, and the lease keeps it from
// coming due to the other.
TEST(pg_roadmap_calls_two_sweeps_reading_one_due_call_claim_it_once) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  owe([](PgRoadmapCalls& calls, pqxx::work& txn) { calls.oweRevokes(txn, {"00000000-0000-4000-8000-000000000001"}); });
  PgRoadmapCalls first{pgTestPool()};
  PgRoadmapCalls second{pgTestPool()};
  const std::int64_t now = wallMs();

  const std::vector<OwedRoadmapCall> readByFirst = first.due(Lane::prompt, now, 10);
  const std::vector<OwedRoadmapCall> readBySecond = second.due(Lane::prompt, now, 10);
  const std::optional<OwedRoadmapCall> claimedByFirst = first.update(readByFirst.at(0).claimed(now));
  const std::optional<OwedRoadmapCall> claimedBySecond = second.update(readBySecond.at(0).claimed(now));

  CHECK(claimedByFirst.has_value());
  CHECK(!claimedBySecond.has_value());
  CHECK(second.due(Lane::prompt, now + 1, 10).empty());
  fresh();
}

// A code exchange that meets a revocation committing on the grant's row waits for it, and then gives the consent anew
// without the tokens the revocation refused.
TEST(pg_roadmap_calls_a_consent_given_again_as_its_revocation_commits_serves_none_of_the_revoked_tokens) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const auto gated = owing();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool(), gated);
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth, nullptr, gated};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  const StoredToken grant{"pg-roadmap-calls-client", ada.id, "https://mcp.example.com/mcp", "", now + 60'000, 0};
  REQUIRE(oauth->insertToken("pg-roadmap-calls-access-1", "pg-roadmap-calls-refresh-1", grant, now + 3'600'000, now));

  pqxx::connection revoker{std::getenv("DATABASE_URL")};
  pqxx::work revoking{revoker};
  revoking.exec("SELECT 1 FROM oauth_grants WHERE user_id = $1::uuid FOR UPDATE", pqxx::params{ada.id.str()});
  auto exchanged = std::async(std::launch::async, [&] {
    return oauth->insertToken("pg-roadmap-calls-access-2", "pg-roadmap-calls-refresh-2", grant, now + 3'600'000, now + 1);
  });
  REQUIRE(blockedOn("SELECT revoked_ms IS NULL AS live FROM oauth_grants"));
  revoking.exec("UPDATE oauth_grants SET revoked_ms = 1 WHERE user_id = $1::uuid", pqxx::params{ada.id.str()});
  revoking.commit();

  CHECK(exchanged.get());
  CHECK(!oauth->findAccessToken("pg-roadmap-calls-access-1").has_value());
  CHECK(oauth->findAccessToken("pg-roadmap-calls-access-2").has_value());
  fresh();
}

// The revocation of a consent given again since is acknowledged late: the consent given again keeps its own id, so the
// acknowledgement takes only the revoked one's tokens and the new pair still serves and refreshes.
TEST(pg_roadmap_calls_a_late_acknowledgement_of_a_revoked_grant_leaves_the_consent_given_again) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const auto gated = owing();
  auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool(), gated);
  PgAuthRepository repo{pgTestPool(), nullptr, {}, oauth, nullptr, gated};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  const StoredToken consent{"pg-roadmap-calls-client", ada.id, "https://mcp.example.com/mcp", "", now + 60'000, 0};
  REQUIRE(oauth->insertToken("pg-roadmap-calls-access-1", "pg-roadmap-calls-refresh-1", consent, now + 3'600'000, now));
  const std::string revokedGrant = *oauth->findAccessToken("pg-roadmap-calls-access-1")->grantId;

  oauth->revokeGrant(ada.id, "pg-roadmap-calls-client");
  REQUIRE(oauth->insertToken("pg-roadmap-calls-access-2", "pg-roadmap-calls-refresh-2", consent, now + 3'600'000,
                             now + 1'000));
  const std::string givenAgain = *oauth->findAccessToken("pg-roadmap-calls-access-2")->grantId;
  repo.credentialRevoked(revokedGrant);

  const RefreshedPair later{"pg-roadmap-calls-access-3", "pg-roadmap-calls-refresh-3", now + 60'000, now + 3'600'000};
  CHECK(givenAgain != revokedGrant);
  CHECK(!oauth->findAccessToken("pg-roadmap-calls-access-1").has_value());
  CHECK(oauth->findAccessToken("pg-roadmap-calls-access-2").has_value());
  CHECK(oauth->refresh("pg-roadmap-calls-refresh-2", "pg-roadmap-calls-client", later, now + 2'000).outcome ==
        RefreshOutcome::rotated);
  fresh();
}

// A fold holds the surviving account against a change of its row only, so a sign-in to it, whose session shares the row,
// goes on while the fold waits on the service's footprint.
TEST(pg_roadmap_calls_a_link_asking_the_footprint_holds_no_sign_in_of_the_surviving_account) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  std::promise<void> asked;
  std::promise<void> answer;
  std::shared_future<void> answered = answer.get_future().share();
  link.service->answer = [&] {
    asked.set_value();
    answered.wait();
    return false;
  };

  auto folded = std::async(std::launch::async, [&] {
    return link.repo.foldAccount(link.dropped.id, link.kept.id, link.digest, wallMs());
  });
  const bool footprintAsked = asked.get_future().wait_for(std::chrono::seconds(5)) == std::future_status::ready;
  auto signedIn = std::async(std::launch::async, [&] {
    link.repo.insertSession("pg-roadmap-calls-kept", link.kept.id, wallMs() + 3'600'000, "", wallMs());
  });
  const bool signInWaited = signedIn.wait_for(std::chrono::milliseconds(500)) == std::future_status::timeout;
  answer.set_value();
  const AuthRepository::FoldOutcome fold = folded.get();
  signedIn.get();

  CHECK(footprintAsked);
  CHECK(!signInWaited);
  CHECK(std::holds_alternative<AuthRepository::Folded>(fold));
  CHECK(link.repo.findSession("pg-roadmap-calls-kept").has_value());
}

namespace {
// Every writer of one consent at once for `seconds`: two exchanges, two refreshes along their chains, a revocation
// (acknowledged where `acknowledged`) and a reader. Answers every failure's text; none is expected.
std::vector<std::string> everyWriterOfOneConsent(bool acknowledged, double seconds, const UserId& ada,
                                                 PgOAuthRepository& oauth, PgAuthRepository& repo) {
  std::mutex guard;
  std::vector<std::string> failures;
  std::vector<std::string> refreshTokens;
  std::atomic<int> counter{0};
  std::atomic<bool> running{true};
  const auto record = [&](const std::string& what) {
    std::lock_guard lock{guard};
    failures.push_back(what);
  };
  const auto fresh = [&](const std::string& role) { return "pg-roadmap-calls-" + role + "-" + std::to_string(counter++); };
  const auto consent = [&](UnixMs now) {
    return StoredToken{"pg-roadmap-calls-client", ada, "https://mcp.example.com/mcp", "", now + 60'000, 0};
  };

  const auto exchanger = [&] {
    while (running) {
      const std::string access = fresh("access");
      const std::string refresh = fresh("refresh");
      try {
        const UnixMs now = wallMs();
        if (oauth.insertToken(access, refresh, consent(now), now + 3'600'000, now)) {
          std::lock_guard lock{guard};
          refreshTokens.push_back(refresh);
        }
      } catch (const std::exception& error) {
        record(std::string("exchange: ") + error.what());
      }
    }
  };
  const auto refresher = [&] {
    while (running) {
      std::string presented;
      {
        std::lock_guard lock{guard};
        if (!refreshTokens.empty()) {
          presented = refreshTokens.back();
          refreshTokens.pop_back();
        }
      }
      if (presented.empty()) {
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
        continue;
      }
      try {
        const UnixMs now = wallMs();
        const RefreshedPair pair{fresh("access"), fresh("refresh"), now + 60'000, now + 3'600'000};
        if (oauth.refresh(presented, "pg-roadmap-calls-client", pair, now).outcome == RefreshOutcome::rotated) {
          std::lock_guard lock{guard};
          refreshTokens.push_back(pair.refreshDigest);
        }
      } catch (const std::exception& error) {
        record(std::string("refresh: ") + error.what());
      }
    }
  };
  const auto revoker = [&] {
    while (running) {
      try {
        oauth.revokeGrant(ada, "pg-roadmap-calls-client");
        if (acknowledged) {
          const std::string marked = scalar("SELECT id::text FROM oauth_grants WHERE user_id = '" + ada.str() +
                                            "' AND revoked_ms IS NOT NULL");
          if (!marked.empty()) repo.credentialRevoked(marked);
        }
      } catch (const std::exception& error) {
        record(std::string("revoke: ") + error.what());
      }
      std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
  };
  const auto reader = [&] {
    while (running) {
      try {
        oauth.findAccessToken("pg-roadmap-calls-access-" + std::to_string(std::max(0, counter.load() - 3)));
        oauth.touchGrantUsed(ada, "pg-roadmap-calls-client", static_cast<UnixMs>(wallMs()), 0);
      } catch (const std::exception& error) {
        record(std::string("read: ") + error.what());
      }
    }
  };

  std::vector<std::thread> threads;
  threads.emplace_back(exchanger);
  threads.emplace_back(exchanger);
  threads.emplace_back(refresher);
  threads.emplace_back(refresher);
  threads.emplace_back(revoker);
  threads.emplace_back(reader);
  std::this_thread::sleep_for(std::chrono::milliseconds(static_cast<int>(seconds * 1000)));
  running = false;
  for (std::thread& thread : threads) thread.join();
  return failures;
}

// The tokens of the account that serve with no consent row behind them.
std::string pairsWithoutTheirGrant(const UserId& account) {
  return scalar("SELECT count(*) FROM oauth_tokens t WHERE t.user_id = '" + account.str() +
                "' AND t.rotated_ms IS NULL AND NOT EXISTS (SELECT 1 FROM oauth_grants g "
                "WHERE g.user_id = t.user_id AND g.client_id = t.client_id)");
}
}

TEST(pg_roadmap_calls_every_writer_of_one_consent_at_once_neither_deadlocks_nor_leaves_a_pair_without_its_grant) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const std::shared_ptr<RoadmapOwing> nothing = std::make_shared<OwingNothing>();
  auto offOAuth = std::make_shared<PgOAuthRepository>(pgTestPool(), nothing);
  PgAuthRepository offRepo{pgTestPool(), nullptr, {}, offOAuth, nullptr, nothing};
  const User ada = offRepo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");

  const std::vector<std::string> offFailures = everyWriterOfOneConsent(false, 2.0, ada.id, *offOAuth, offRepo);
  const std::string offOrphans = pairsWithoutTheirGrant(ada.id);

  const std::shared_ptr<RoadmapOwing> gated = owing();
  auto onOAuth = std::make_shared<PgOAuthRepository>(pgTestPool(), gated);
  PgAuthRepository onRepo{pgTestPool(), nullptr, {}, onOAuth, nullptr, gated};
  const std::vector<std::string> onFailures = everyWriterOfOneConsent(true, 2.0, ada.id, *onOAuth, onRepo);
  const std::string onOrphans = pairsWithoutTheirGrant(ada.id);

  CHECK_EQ(offFailures, std::vector<std::string>{});
  CHECK_EQ(offOrphans, std::string("0"));
  CHECK_EQ(onFailures, std::vector<std::string>{});
  CHECK_EQ(onOrphans, std::string("0"));
  fresh();
}

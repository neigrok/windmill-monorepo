#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/roadmap_service/PgCredentialEnds.h"
#include "platform/roadmap_service/PgRoadmapCalls.h"
#include "platform/roadmap_service/RoadmapCallSweep.h"

#include "test/PgTestPool.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <chrono>
#include <cstdlib>
#include <deque>
#include <functional>
#include <future>
#include <map>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

// The calls the platform owes the roadmap service under WM_PG_TEST (RUNNING.md §7): owed by the changes that owe them,
// one PUT an account, every credential's end marked and owed and deleted once acknowledged, nothing owed with no service,
// a refresh that cannot revive a revoked session, an erasure that waits for the service's, a restart that finishes what
// was owed before it, and a link whose footprint the service must answer.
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

struct FakeDoors : RoadmapDoors {
  std::deque<DoorAnswer> answers;
  std::vector<std::string> asked;
  DoorAnswer call(const OwedRoadmapCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)) + " " + owed.target);
    DoorAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
};

// The service's footprint, answering as `answer` does each time it is asked.
struct PlayedFootprint : RoadmapFootprints {
  std::function<bool()> answer;
  int asked = 0;
  bool holds(const UserId&) override {
    ++asked;
    return answer();
  }
};

// Nothing owed and no account of these cases, so each begins and ends on a clean table: only these cases owe calls.
void fresh() {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM owed_roadmap_calls");
  txn.exec("DELETE FROM user_identities WHERE subject LIKE 'pg-roadmap-calls-%'");
  txn.exec("DELETE FROM users WHERE email LIKE 'pg-roadmap-calls-%'");
  txn.commit();
}

std::shared_ptr<PgCredentialEnds> ends(bool owed) { return std::make_shared<PgCredentialEnds>(pgTestPool(), owed); }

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

}

TEST(pg_roadmap_calls_a_sign_up_and_each_rename_owe_one_put_and_the_latest_name_wins) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, ends(true)};
  PgRoadmapCalls calls{pgTestPool()};
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Someone Else");

  const std::vector<OwedRoadmapCall> due = calls.due(wallMs() + 1, 10);
  REQUIRE_EQ(due.size(), std::size_t{1});
  const std::optional<OwedRoadmapCall> claimed = calls.update(due[0].claimed(wallMs()));
  REQUIRE(claimed.has_value());
  repo.updateName(ada.id, "Ada Lovelace");
  const bool finishedTheOldName = calls.remove(*claimed);

  CHECK(!finishedTheOldName);
  CHECK(calls.due(wallMs() + 1, 10).empty());
  CHECK_EQ(calls.due(*claimed->nextAtMs, 10).size(), std::size_t{1});
  CHECK_EQ(owedAsText({{ada.id.str(), "ada"}}),
           (std::vector<std::string>{R"(put-account ada {"name":"Ada Lovelace"} attempts=0)"}));
  fresh();
}

TEST(pg_roadmap_calls_every_credential_end_marks_it_owes_its_revoke_and_deletes_it_only_once_acknowledged) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  const auto gated = ends(true);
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
                                  R"(put-account ada {"name":"Ada"} attempts=0)", "revoke-credential out attempts=0",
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
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, ends(false)};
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
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, ends(true)};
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

TEST(pg_roadmap_calls_a_final_close_is_erased_only_once_the_service_acknowledged_its_erasure) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, ends(true)};
  const UnixMs now = wallMs();
  const User ada = repo.createUser(Email{"pg-roadmap-calls-ada@example.com"}, "Ada");
  const User bo = repo.createUser(Email{"pg-roadmap-calls-bo@example.com"}, "Bo");
  repo.closeAccount(ada.id, now - 120'000, now - 60'000);
  repo.closeAccount(bo.id, now - 120'000, now + 60'000);

  const AuthRepository::AccountEnd adaEnd = repo.endAccount(ada.id, now);
  const AuthRepository::AccountEnd boEnd = repo.endAccount(bo.id, now);

  CHECK(adaEnd == AuthRepository::AccountEnd::owed);
  CHECK(boEnd == AuthRepository::AccountEnd::notFinal);
  CHECK(repo.findUserById(ada.id).has_value());
  CHECK_EQ(owedAsText({{ada.id.str(), "ada"}, {bo.id.str(), "bo"}}),
           (std::vector<std::string>{R"(put-account ada {"name":"Ada"} attempts=0)",
                                     R"(put-account bo {"name":"Bo"} attempts=0)", "erase-account ada attempts=0"}));

  repo.accountErased(ada.id, now);

  CHECK(!repo.findUserById(ada.id).has_value());
  CHECK(repo.findUserById(bo.id).has_value());
  fresh();
}

TEST(pg_roadmap_calls_a_new_sweep_over_the_same_database_finishes_the_calls_owed_before_a_restart) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  PgAuthRepository repo{pgTestPool(), nullptr, {}, nullptr, nullptr, ends(true)};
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
    RoadmapCallSweep sweep{calls, doors, repo, clock};
    sweep.pass();
    CHECK_EQ(doors.asked, (std::vector<std::string>{"put-account " + ada.id.str(), "revoke-credential " + out}));
  }
  CHECK_EQ(owedAsText(names), (std::vector<std::string>{R"(put-account ada {"name":"Ada"} attempts=1)",
                                                        "revoke-credential out attempts=1"}));
  CHECK_EQ(marks("sessions", ada.id), (std::vector<std::string>{"revoked"}));

  clock.now += 1'000;
  PgRoadmapCalls restartedCalls{pgTestPool()};
  FakeDoors restartedDoors;
  restartedDoors.answers = {DoorAnswer::answered(204), DoorAnswer::answered(204)};
  RoadmapCallSweep restarted{restartedCalls, restartedDoors, repo, clock};
  restarted.pass();

  CHECK_EQ(restartedDoors.asked, (std::vector<std::string>{"put-account " + ada.id.str(), "revoke-credential " + out}));
  CHECK(owedAsText(names).empty());
  CHECK(marks("sessions", ada.id).empty());
  fresh();
}

namespace {
// Two accounts of these cases, the one whose Apple door a link moves (`dropped`) holding a session.
struct Link {
  std::shared_ptr<PlayedFootprint> service = std::make_shared<PlayedFootprint>();
  PgAuthRepository repo{pgTestPool(),
                        std::make_shared<PgAccountFootprint>(pgTestPool(), std::vector<OwnedTable>{{"trees", "owner_id"}},
                                                             service.get()),
                        {},
                        nullptr,
                        nullptr,
                        ends(true)};
  User kept = repo.createUser(Email{"pg-roadmap-calls-kept@example.com"}, "Kept");
  User dropped = repo.createUser(Email{"pg-roadmap-calls-dropped@example.com"}, "Dropped");
  ProviderIdentity identity{Provider::apple, "pg-roadmap-calls-door", Email{"pg-roadmap-calls-door@example.com"}, "Sam",
                            true, true};

  Link() {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM owed_roadmap_calls");
    txn.commit();
    repo.tryBindIdentity(identity, dropped.id);
    repo.insertSession("pg-roadmap-calls-dropped", dropped.id, wallMs() + 3'600'000, "", wallMs());
  }
  ~Link() { fresh(); }
};
}

TEST(pg_roadmap_calls_a_link_fails_while_the_service_gives_no_footprint_and_owes_the_dropped_account_erasure_once_empty) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  fresh();
  Link link;
  const std::string session = sessionId(link.repo, "pg-roadmap-calls-dropped");

  link.service->answer = []() -> bool {
    throw std::runtime_error("the roadmap service's footprint door answered timeout, not 200");
  };
  std::string failure;
  try {
    link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id);
  } catch (const std::runtime_error& error) {
    failure = error.what();
  }
  link.service->answer = [] { return true; };
  const auto refused = link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id);

  CHECK_EQ(failure, std::string("the roadmap service's footprint door answered timeout, not 200"));
  CHECK(!refused.has_value());
  CHECK(link.repo.findUserById(link.dropped.id).has_value());
  CHECK(link.repo.findSession("pg-roadmap-calls-dropped").has_value());
  CHECK(owedAsText({}).empty());

  link.service->answer = [] { return false; };
  const auto linked = link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id);

  CHECK_EQ(linked, (std::optional<std::vector<std::string>>{{"pg-roadmap-calls-dropped"}}));
  CHECK(!link.repo.findUserById(link.dropped.id).has_value());
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}, {session, "session"}}),
           (std::vector<std::string>{"revoke-credential session attempts=0", "erase-account dropped attempts=0"}));
  CHECK_EQ(link.service->asked, 3);
}

TEST(pg_roadmap_calls_two_links_of_one_account_never_interleave_across_the_services_footprint) {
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
    return link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id);
  });
  asked.get_future().wait();
  auto second = std::async(std::launch::async, [&] {
    return link.repo.takeOverIdentity(link.identity, link.dropped.id, link.kept.id);
  });
  const bool secondWaited = second.wait_for(std::chrono::milliseconds(500)) == std::future_status::timeout;
  answer.set_value();
  const auto firstLinked = first.get();
  const auto secondLinked = second.get();

  CHECK(secondWaited);
  CHECK_EQ(firstLinked, (std::optional<std::vector<std::string>>{{"pg-roadmap-calls-dropped"}}));
  CHECK(!secondLinked.has_value());
  CHECK_EQ(link.service->asked, 1);
  CHECK_EQ(owedAsText({{link.dropped.id.str(), "dropped"}}).back(), std::string("erase-account dropped attempts=0"));
}

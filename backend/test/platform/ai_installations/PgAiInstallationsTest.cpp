#include "platform/ai_installations/PgAiInstallations.h"
#include "platform/adapters/crypto/OpenSslTokenGenerator.h"
#include "test/PgTestPool.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <algorithm>
#include <array>
#include <barrier>
#include <thread>

using namespace wm;

TEST(pg_ai_installations_keep_opaque_credentials_rate_limits_and_replays_across_restart) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    txn.exec("DELETE FROM ai_installation_network_admissions; DELETE FROM ai_installation_network_limits; "
             "DELETE FROM ai_installations; DELETE FROM ai_installation_accounts");
    txn.commit();
  }
  fake::FakeClock clock;
  clock.now = 1'792'281'600'000;
  OpenSslTokenGenerator tokens;
  PgAiInstallations rows{pgTestPool()};
  AiInstallations installations{rows, tokens, clock, std::string(32, 'k'), {2, 2}};
  const auto first = installations.issue("192.0.2.1");
  const auto second = installations.issue("192.0.2.1");
  REQUIRE(first.principal);
  REQUIRE(second.principal);
  CHECK_EQ(installations.issue("192.0.2.1").code, AiInstallationCode::RateLimited);
  CHECK_EQ(installations.admitPass(*first.principal, "192.0.2.1"), AiInstallationCode::Ok);
  CHECK_EQ(installations.admitPass(*second.principal, "192.0.2.1"), AiInstallationCode::Ok);
  PgAiInstallations restartedRows{pgTestPool()};
  AiInstallations restarted{restartedRows, tokens, clock, std::string(32, 'k'), {2, 2}};
  const auto recovered = restarted.authenticate(first.credential);
  REQUIRE(recovered);
  CHECK_EQ(recovered->id(), first.principal->id());
  CHECK_EQ(restarted.admitPass(*recovered, "192.0.2.1"), AiInstallationCode::RateLimited);
  CHECK_EQ(restarted.admitPass(*recovered, "192.0.2.2"), AiInstallationCode::Ok);
  // An admission the network already counted under its request is a replay, and counts nothing more.
  const long long now = static_cast<long long>(clock.now);
  const AiInstallationNetwork elsewhere{std::string(64, 'a'), now + 3'600'000, 2};
  CHECK_EQ(restartedRows.admit(recovered->id(), "request-one", elsewhere, now), AiInstallationCode::Ok);
  CHECK_EQ(restartedRows.admit(recovered->id(), "request-one", elsewhere, now), AiInstallationCode::Replay);
  CHECK_FALSE(restarted.authenticate(std::string(43, 'x')));
  {
    PgLease connection{*pgTestPool()};
    pqxx::read_transaction txn{*connection};
    const auto stored = txn.exec("SELECT token_digest FROM ai_installations ORDER BY token_digest");
    CHECK_EQ(stored.size(), std::size_t{2});
    for (const auto row : stored) {
      CHECK_EQ(row[0].as<std::string>().size(), std::size_t{64});
      CHECK_FALSE(row[0].as<std::string>() == first.credential);
      CHECK_FALSE(row[0].as<std::string>() == second.credential);
    }
    const auto networks = txn.exec("SELECT network_digest, count FROM ai_installation_network_limits ORDER BY count DESC, network_digest");
    CHECK_EQ(networks.size(), std::size_t{4});
    for (const auto row : networks) CHECK_EQ(row[0].as<std::string>().size(), std::size_t{64});
    CHECK_EQ(networks[0][1].as<int>(), 2);
    CHECK_EQ(networks[1][1].as<int>(), 2);
    CHECK_EQ(networks[2][1].as<int>(), 1);
    CHECK_EQ(networks[3][1].as<int>(), 1);
    CHECK_EQ(txn.exec("SELECT count(*) FROM ai_installation_network_admissions")[0][0].as<int>(), 4);
  }
  clock.now += 86'400'000;
  restarted.prune();
  {
    PgLease connection{*pgTestPool()};
    pqxx::read_transaction txn{*connection};
    CHECK_EQ(txn.exec("SELECT count(*) FROM ai_installation_network_limits")[0][0].as<int>(), 0);
    CHECK_EQ(txn.exec("SELECT count(*) FROM ai_installation_network_admissions")[0][0].as<int>(), 0);
    CHECK_EQ(txn.exec("SELECT count(*) FROM ai_installations")[0][0].as<int>(), 2);
  }
  CHECK_EQ(restarted.issue("192.0.2.1").code, AiInstallationCode::Ok);
}

TEST(pg_ai_installation_network_issuance_and_passes_are_atomic_under_races) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    txn.exec("DELETE FROM ai_installation_network_admissions; "
             "DELETE FROM ai_installation_network_limits; DELETE FROM ai_installations");
    txn.commit();
  }
  fake::FakeClock clock;
  clock.now = 1'792'281'600'000;
  OpenSslTokenGenerator tokens;
  PgAiInstallations rows{pgTestPool()};
  AiInstallations installations{rows, tokens, clock, std::string(32, 'k'), {3, 2}};
  std::array<AiInstallationIssue, 12> issues;
  std::array<std::exception_ptr, 12> failures;
  std::barrier start{12};
  std::vector<std::thread> calls;
  for (int index = 0; index < 12; ++index) calls.emplace_back([&, index] {
    start.arrive_and_wait();
    try { issues[index] = installations.issue("192.0.2.44"); }
    catch (...) { failures[index] = std::current_exception(); }
  });
  for (auto& call : calls) call.join();
  int accepted = 0;
  std::optional<AiInstallationPrincipal> principal;
  for (int index = 0; index < 12; ++index) {
    CHECK_FALSE(failures[index]);
    if (issues[index].principal) { ++accepted; principal = issues[index].principal; }
    else CHECK_EQ(issues[index].code, AiInstallationCode::RateLimited);
  }
  CHECK_EQ(accepted, 3);
  REQUIRE(principal);
  calls.clear();
  std::array<AiInstallationCode, 12> admissions;
  std::barrier passes{12};
  for (int index = 0; index < 12; ++index) calls.emplace_back([&, index] {
    passes.arrive_and_wait();
    try { admissions[index] = installations.admitPass(*principal, "192.0.2.44"); }
    catch (...) { failures[index] = std::current_exception(); }
  });
  for (auto& call : calls) call.join();
  int admitted = 0;
  for (int index = 0; index < 12; ++index) {
    CHECK_FALSE(failures[index]);
    if (admissions[index] == AiInstallationCode::Ok) ++admitted;
    else CHECK_EQ(admissions[index], AiInstallationCode::RateLimited);
  }
  CHECK_EQ(admitted, 2);
}

// A network's passes are counted in ai_installation_network_limits alone: with every admission row gone the limit still
// refuses, and with the limit's row gone a pass is admitted again.
TEST(pg_ai_installation_passes_count_against_their_network_without_admission_rows) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  const auto wipe = [](const char* table) {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    txn.exec(std::string("DELETE FROM ") + table);
    txn.commit();
  };
  for (const char* table : {"ai_installation_network_admissions", "ai_installation_network_limits", "ai_installations"})
    wipe(table);
  fake::FakeClock clock;
  clock.now = 1'792'281'600'000;
  OpenSslTokenGenerator tokens;
  PgAiInstallations rows{pgTestPool()};
  AiInstallations installations{rows, tokens, clock, std::string(32, 'k'), {10, 1}};
  const auto issued = installations.issue("192.0.2.7");
  REQUIRE(issued.principal);
  CHECK_EQ(installations.admitPass(*issued.principal, "192.0.2.7"), AiInstallationCode::Ok);
  CHECK_EQ(installations.admitPass(*issued.principal, "192.0.2.7"), AiInstallationCode::RateLimited);
  wipe("ai_installation_network_admissions");
  CHECK_EQ(installations.admitPass(*issued.principal, "192.0.2.7"), AiInstallationCode::RateLimited);
  wipe("ai_installation_network_limits");
  CHECK_EQ(installations.admitPass(*issued.principal, "192.0.2.7"), AiInstallationCode::Ok);
}

// An installation is bound to one account for good: its credential still authenticates, its anonymous passes stop, and a
// deleted account keeps its binding.
TEST(pg_ai_installation_binds_one_account_for_good_across_restart_races_and_account_deletion) {
  if (!std::getenv("WM_PG_TEST")) SKIP("needs WM_PG_TEST");
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    txn.exec("DELETE FROM ai_installation_network_admissions; DELETE FROM ai_installation_network_limits; "
             "DELETE FROM ai_installations; DELETE FROM ai_installation_accounts");
    txn.commit();
  }
  fake::FakeClock clock;
  clock.now = 1'792'281'600'000;
  OpenSslTokenGenerator tokens;
  PgAiInstallations rows{pgTestPool()};
  AiInstallations installations{rows, tokens, clock, std::string(32, 'k')};
  const auto issued = installations.issue("192.0.2.1");
  REQUIRE(issued.principal);
  const std::array<UserId, 3> people{UserId{"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee"},
                                     UserId{"dddddddd-dddd-4ddd-8ddd-dddddddddddd"},
                                     UserId{"cccccccc-cccc-4ccc-8ccc-cccccccccccc"}};
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    for (const UserId& person : people)
      txn.exec("INSERT INTO users (id, email, name) VALUES ($1::uuid, $2, 'Test') ON CONFLICT (id) DO NOTHING",
               pqxx::params{person.str(), person.str() + "@installation.example.test"});
    txn.commit();
  }
  std::array<AiInstallationCode, 9> binds;
  std::array<std::exception_ptr, 9> failures;
  std::barrier start{9};
  std::vector<std::thread> calls;
  for (int index = 0; index < 9; ++index) calls.emplace_back([&, index] {
    start.arrive_and_wait();
    try { binds[index] = installations.bind(*issued.principal, people[index % 3]); }
    catch (...) { failures[index] = std::current_exception(); }
  });
  for (auto& call : calls) call.join();
  for (const auto& failure : failures) CHECK_FALSE(failure);
  CHECK_EQ(std::count(binds.begin(), binds.end(), AiInstallationCode::Ok), 1);
  const auto winner = std::find(binds.begin(), binds.end(), AiInstallationCode::Ok);
  REQUIRE(winner != binds.end());
  const UserId account = people[(winner - binds.begin()) % 3];
  const UserId other = people[((winner - binds.begin()) + 1) % 3];
  for (int index = 0; index < 9; ++index)
    if (binds.begin() + index != winner)
      CHECK_EQ(binds[index], people[index % 3] == account ? AiInstallationCode::Replay : AiInstallationCode::DeviceBound);
  {
    PgLease connection{*pgTestPool()};
    pqxx::work txn{*connection};
    for (const UserId& person : people) txn.exec("DELETE FROM users WHERE id = $1::uuid", pqxx::params{person.str()});
    txn.commit();
  }
  PgAiInstallations restartedRows{pgTestPool()};
  AiInstallations restarted{restartedRows, tokens, clock, std::string(32, 'k')};
  const auto recovered = restarted.authenticate(issued.credential);
  REQUIRE(recovered);
  CHECK_EQ(recovered->boundAccount(), std::optional<std::string>{account.str()});
  CHECK_EQ(restarted.admitPass(*recovered, "192.0.2.1"), AiInstallationCode::DeviceBound);
  AiInstallations disabled{restartedRows, tokens, clock};
  const auto retained = disabled.authenticate(issued.credential);
  REQUIRE(retained);
  CHECK_EQ(retained->boundAccount(), std::optional<std::string>{account.str()});
  CHECK_EQ(disabled.bind(*retained, account), AiInstallationCode::Replay);
  CHECK_EQ(disabled.bind(*retained, other), AiInstallationCode::DeviceBound);
  CHECK_EQ(disabled.admitPass(*retained, "192.0.2.1"), AiInstallationCode::Unavailable);
  CHECK_EQ(disabled.issue("192.0.2.1").code, AiInstallationCode::Unavailable);
  PgLease connection{*pgTestPool()};
  pqxx::read_transaction txn{*connection};
  CHECK_EQ(txn.exec("SELECT device_id || ' ' || account_id || ' ' || bound_at_ms FROM ai_installation_accounts")[0][0].as<std::string>(),
           issued.principal->id() + " " + account.str() + " " + std::to_string(clock.now));
  CHECK_EQ(txn.exec("SELECT count(*) FROM ai_installation_network_limits")[0][0].as<int>(), 1);
}

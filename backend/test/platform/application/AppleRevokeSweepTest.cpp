#include "platform/application/AppleRevokeSweep.h"

#include "platform/adapters/oidc/AppleOAuthClient.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgOwedAppleRevokes.h"
#include "platform/adapters/postgres/PgRetentionStore.h"
#include "platform/application/WriteObservation.h"
#include "test/PgTestPool.h"
#include "test/platform/adapters/oidc/PlayedApple.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <chrono>
#include <cstdlib>
#include <deque>
#include <map>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

// The sweep over fakes of the store and Apple, then the store under WM_PG_TEST (RUNNING.md §7), and an erasure taken
// while a played Apple is down, whose revoke lands once it is back.
using namespace wm;
using namespace wm::test;

namespace {
constexpr std::int64_t kMinute = 60'000;
constexpr std::int64_t kDay = 24 * 60 * kMinute;

struct FakeClock : Clock {
  std::uint64_t now = 1'800'000'000'000;
  std::uint64_t nowMs() override { return now; }
  std::int64_t at() const { return static_cast<std::int64_t>(now); }
};

// The owed revokes held in memory, due as Postgres answers them: those with no next attempt or one at or before now.
struct FakeOwed : OwedAppleRevokes {
  std::map<std::int64_t, OwedAppleRevoke> rows;
  bool keepFails = false;

  std::vector<OwedAppleRevoke> due(std::int64_t nowMs, int limit) override {
    std::vector<OwedAppleRevoke> found;
    for (const auto& [id, revoke] : rows)
      if (revoke.owed.dueAt(nowMs) && static_cast<int>(found.size()) < limit) found.push_back(revoke);
    return found;
  }
  void keep(const OwedAppleRevoke& owed) override {
    if (keepFails) throw std::runtime_error("the store is down");
    rows.at(owed.id) = owed;
  }
  void settle(std::int64_t id) override { rows.erase(id); }
};

// Apple, answering each revoke with the next answer queued, and remembering which sealed box it was handed.
struct FakeApple : AppleRevoker {
  std::deque<AppleRevokeAnswer> answers;
  std::vector<std::string> asked;
  AppleRevokeAnswer revoke(const SealedSecret& refreshToken) override {
    asked.push_back(refreshToken.box);
    AppleRevokeAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
};

// The reports filed, each as its operation, outcome and tags, and the request it was filed under.
struct Reports : FailureReporter {
  std::mutex mutex;
  std::vector<std::string> issues;
  std::vector<std::string> requestIds;
  void report(const std::string& kind, const std::string& where, const std::string& detail) override {
    std::lock_guard lock{mutex};
    issues.push_back(kind + " " + where + " " + detail.substr(0, detail.find(" request_id=")));
  }
  void reportWrite(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                   const std::string& requestId, const std::string&) override {
    std::lock_guard lock{mutex};
    issues.push_back(operation + " " + outcome);
    requestIds.push_back(requestId);
  }
  void reportFailure(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                     const std::string& requestId, const std::map<std::string, std::string>& tags) override {
    std::lock_guard lock{mutex};
    std::string told = operation + " " + outcome;
    for (const auto& [name, value] : tags) told += " " + name + "=" + value;
    issues.push_back(told);
    requestIds.push_back(requestId);
  }
};

// Every `auth.apple.revoke` line, as outcome/level and its code, while it lives, with the reports filed meanwhile.
class RevokeLines {
public:
  RevokeLines() : reports_(std::make_shared<Reports>()) {
    installWriteReporter(reports_);
    installWriteSink([this](const WriteCompletion& line) {
      if (line.operation != "auth.apple.revoke") return;
      const char* level = line.severity == WriteSeverity::error  ? "error"
                          : line.severity == WriteSeverity::warn ? "warn"
                          : line.severity == WriteSeverity::info ? "info"
                                                                 : "debug";
      std::lock_guard lock{mutex_};
      lines_.push_back(line.outcome + "/" + level + (line.code.empty() ? "" : " code=" + line.code));
      requestIds_.push_back(line.requestId);
    });
  }
  ~RevokeLines() {
    installWriteSink({});
    installWriteReporter(nullptr);
  }

  std::vector<std::string> taken() {
    std::lock_guard lock{mutex_};
    return std::exchange(lines_, {});
  }
  std::vector<std::string> requestIds() {
    std::lock_guard lock{mutex_};
    return requestIds_;
  }
  Reports& reports() { return *reports_; }

private:
  std::mutex mutex_;
  std::vector<std::string> lines_;
  std::vector<std::string> requestIds_;
  std::shared_ptr<Reports> reports_;
};

OwedAppleRevoke owedSince(std::int64_t id, std::int64_t sinceMs) {
  return OwedAppleRevoke{id, SealedSecret{"630dcd2966c43366", "box-" + std::to_string(id)}, Owed{sinceMs}};
}
}

TEST(apple_revoke_sweep_settles_what_apple_took_or_never_knew_and_a_short_outage_is_lines_alone_until_five_minutes) {
  RevokeLines lines;
  FakeClock clock;
  FakeOwed owed;
  FakeApple apple;
  owed.rows.emplace(1, owedSince(1, clock.at()));
  owed.rows.emplace(2, owedSince(2, clock.at()));
  owed.rows.emplace(3, owedSince(3, clock.at()));
  apple.answers = {{AppleRevokeOutcome::settled, "revoked"},
                   {AppleRevokeOutcome::settled, "invalid_grant"},
                   {AppleRevokeOutcome::owed, "unreachable"},
                   {AppleRevokeOutcome::owed, "503"}};
  AppleRevokeSweep sweep{owed, apple, clock};

  sweep.pass();
  const std::int64_t firstAttempt = clock.at();
  clock.now += 6 * kMinute;
  sweep.pass();

  CHECK_EQ(apple.asked, (std::vector<std::string>{"box-1", "box-2", "box-3", "box-3"}));
  REQUIRE_EQ(owed.rows.size(), std::size_t{1});
  CHECK_EQ(owed.rows.at(3).owed, (Owed{firstAttempt, 2, clock.at() + 2 * kMinute, clock.at()}));
  CHECK_EQ(owed.rows.at(3).refreshToken, (SealedSecret{"630dcd2966c43366", "box-3"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"ok/info code=revoked", "ok/info code=invalid_grant",
                                                    "owed/warn code=unreachable", "owed/warn code=503"}));
  CHECK_EQ(lines.reports().issues, (std::vector<std::string>{"auth.apple.revoke owed attempt=2 code=503"}));
  CHECK_EQ(lines.reports().requestIds, (std::vector<std::string>{lines.requestIds().at(3)}));
}

TEST(apple_revoke_sweep_reports_an_unsealable_revoke_once_and_keeps_it_owed_while_an_outage_reports_hourly) {
  RevokeLines lines;
  FakeClock clock;
  FakeOwed owed;
  FakeApple apple;
  owed.rows.emplace(1, owedSince(1, clock.at() - 10 * kMinute));
  owed.rows.emplace(2, owedSince(2, clock.at() - 10 * kMinute));
  apple.answers = {{AppleRevokeOutcome::unsealable, "unsealable"},
                   {AppleRevokeOutcome::owed, "503"},
                   {AppleRevokeOutcome::unsealable, "unsealable"},
                   {AppleRevokeOutcome::owed, "503"}};
  AppleRevokeSweep sweep{owed, apple, clock};

  sweep.pass();
  clock.now += 2 * 60 * kMinute;
  sweep.pass();

  CHECK_EQ(apple.asked, (std::vector<std::string>{"box-1", "box-2", "box-1", "box-2"}));
  REQUIRE_EQ(owed.rows.size(), std::size_t{2});
  CHECK_EQ(owed.rows.at(1).owed.attempts, 2);
  CHECK_EQ(owed.rows.at(1).refreshToken, (SealedSecret{"630dcd2966c43366", "box-1"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owed/warn code=unsealable", "owed/warn code=503",
                                                    "owed/warn code=unsealable", "owed/warn code=503"}));
  CHECK_EQ(lines.reports().issues, (std::vector<std::string>{"auth.apple.revoke owed attempt=1 code=unsealable",
                                                             "auth.apple.revoke owed attempt=1 code=503",
                                                             "auth.apple.revoke owed attempt=2 code=503"}));
}

TEST(apple_revoke_sweep_a_store_that_cannot_keep_an_attempt_fails_its_line_and_ends_the_pass) {
  RevokeLines lines;
  FakeClock clock;
  FakeOwed owed;
  FakeApple apple;
  owed.rows.emplace(1, owedSince(1, clock.at()));
  owed.rows.emplace(2, owedSince(2, clock.at()));
  owed.keepFails = true;
  apple.answers = {{AppleRevokeOutcome::owed, "timeout"}, {AppleRevokeOutcome::owed, "timeout"}};
  AppleRevokeSweep sweep{owed, apple, clock};

  sweep.pass();

  CHECK_EQ(apple.asked, (std::vector<std::string>{"box-1"}));
  CHECK_EQ(owed.rows.at(1).owed.attempts, 0);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"failed/error"}));
  CHECK_EQ(lines.reports().issues, (std::vector<std::string>{"auth.apple.revoke failed"}));
}

namespace {
const std::string kAda = "a991e000-0000-4000-8000-00000000a77e";
const std::string kAdaEmail = "apple-revoke-ada-pgtest@example.com";

// No owed revoke and no fixture account: the sweep reads every owed revoke, so a case starts from none.
void freshOwed() {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM users WHERE id = '" + kAda + "'");
  txn.exec("DELETE FROM owed_subscription_unbinds WHERE account_id = '" + kAda + "'");
  txn.exec("DELETE FROM owed_apple_revokes");
  txn.commit();
}

std::vector<std::string> owedAsText() {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT refresh_token_sealed, attempts, coalesce(next_attempt_ms::text, '-'), coalesce(reported_at_ms::text, '-') "
      "FROM owed_apple_revokes ORDER BY id");
  std::vector<std::string> text;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at)
    text.push_back(rows[at][0].as<std::string>() + " attempts=" + rows[at][1].as<std::string>() +
                   " next=" + rows[at][2].as<std::string>() + " reported=" + rows[at][3].as<std::string>());
  return text;
}

std::int64_t wallMs() {
  return static_cast<std::int64_t>(
      std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::system_clock::now().time_since_epoch()).count());
}
}

TEST(pg_apple_revoke_the_store_hands_out_what_is_due_oldest_first_and_keeps_and_settles_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshOwed();
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("INSERT INTO users (id, email) VALUES ('" + kAda + "', '" + kAdaEmail + "')");
    txn.exec("INSERT INTO user_identities (provider, subject, user_id, seal_key, refresh_token_sealed) VALUES "
             "('apple', 'apple-revoke-first', '" + kAda + "', 'k', 'first-box'), "
             "('apple', 'apple-revoke-second', '" + kAda + "', 'k', 'second-box'), "
             "('apple', 'apple-revoke-bare', '" + kAda + "', NULL, NULL), "
             "('google', 'apple-revoke-google', '" + kAda + "', NULL, NULL)");
    txn.exec("DELETE FROM user_identities WHERE subject = 'apple-revoke-first'");
    txn.commit();
  }
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM users WHERE id = '" + kAda + "'");
    txn.commit();
  }
  PgOwedAppleRevokes store{pgTestPool()};
  const std::int64_t after = wallMs();

  const std::vector<OwedAppleRevoke> due = store.due(after, 10);
  REQUIRE_EQ(due.size(), std::size_t{2});
  store.keep(OwedAppleRevoke{due[0].id, due[0].refreshToken, due[0].owed.afterAttempt(1'000, OwedPace{})});
  store.settle(due[1].id);

  CHECK_EQ(due[0].refreshToken, (SealedSecret{"k", "first-box"}));
  CHECK_EQ(due[1].refreshToken, (SealedSecret{"k", "second-box"}));
  CHECK(due[0].owed.sinceMs <= due[1].owed.sinceMs);
  // The database rounds its stamp to the millisecond, the wall clock truncates: the stamp may lead by one.
  CHECK(due[0].owed.sinceMs > after - 60'000 && due[1].owed.sinceMs <= after + 1);
  CHECK_EQ(due[0].owed.attempts, 0);
  CHECK_EQ(owedAsText(), (std::vector<std::string>{"first-box attempts=1 next=61000 reported=-"}));
  CHECK(store.due(60'999, 10).empty());
  CHECK_EQ(store.due(61'000, 10).size(), std::size_t{1});
  freshOwed();
}

TEST(pg_apple_revoke_retention_gives_up_a_revoke_owed_thirty_days_whatever_the_keys) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshOwed();
  const std::int64_t now = wallMs();
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("INSERT INTO owed_apple_revokes (seal_key, refresh_token_sealed, owed_since_ms) VALUES "
             "('k', 'thirty-days-box', $1), ('k', 'younger-box', $2)",
             pqxx::params{now - 30 * kDay, now - 30 * kDay + kMinute});
    txn.commit();
  }
  PgRetentionStore store{pgTestPool()};

  const RetentionReport report = store.purge(RetentionWindows{}, now);

  CHECK_EQ(report.appleRevokes, 1);
  CHECK_EQ(owedAsText(), (std::vector<std::string>{"younger-box attempts=0 next=- reported=-"}));
  freshOwed();
}

TEST(pg_apple_revoke_an_erasure_completes_while_apple_is_down_and_its_revoke_lands_once_apple_is_back) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshOwed();
  RevokeLines lines;
  PlayedApple apple;
  const AppleSettings settings{"com.example.windmill", "TEAM123456", "KEY1234567", playedAppleKeyPem(),
                               "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8", apple.origin()};
  const std::shared_ptr<AppleOAuthClient> client = AppleOAuthClient::configure(settings);
  PgOwedAppleRevokes store{pgTestPool()};
  FakeClock clock;
  clock.now = static_cast<std::uint64_t>(wallMs());
  AppleRevokeSweep sweep{store, *client, clock};
  int committed = 0;
  PgAuthRepository repo{pgTestPool(), nullptr, {AccountErasure{{}, [&](const std::vector<std::string>&) { ++committed; }}}};
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("INSERT INTO users (id, email) VALUES ('" + kAda + "', '" + kAdaEmail + "')");
    txn.commit();
  }
  ProviderIdentity door{Provider::apple, "apple-revoke-erased", Email{kAdaEmail}, "", true, false};
  door.appleRefreshToken = SecretSeal{settings.tokenSealKey}.seal("played-refresh-token");
  REQUIRE(repo.tryBindIdentity(door, UserId{kAda}));
  const UnixMs closesAt = clock.at();
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec_params("UPDATE users SET deleted_at = to_timestamp($2::double precision / 1000.0), "
                    "closes_at = to_timestamp($3::double precision / 1000.0) WHERE id = $1::uuid",
                    kAda, static_cast<long long>(closesAt - AuthPolicy::closeGraceMs), static_cast<long long>(closesAt));
    txn.commit();
  }

  const bool erased = repo.eraseAccount(UserId{kAda}, closesAt);
  sweep.pass();
  const std::vector<std::string> whileDown = lines.taken();
  const std::vector<std::string> owedWhileDown = owedAsText();
  apple.answer({PlayedApple::reply(200, "")});
  clock.now += kMinute;
  sweep.pass();

  CHECK(erased);
  CHECK_EQ(committed, 1);
  CHECK(!repo.findUserById(UserId{kAda}));
  CHECK(!repo.findIdentity(Provider::apple, "apple-revoke-erased"));
  CHECK_EQ(whileDown, (std::vector<std::string>{"owed/warn code=unreachable"}));
  REQUIRE_EQ(owedWhileDown.size(), std::size_t{1});
  CHECK(owedWhileDown[0].find(" attempts=1 next=" + std::to_string(closesAt + kMinute) + " reported=-") !=
        std::string::npos);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"ok/info code=revoked"}));
  CHECK(owedAsText().empty());
  CHECK(lines.reports().issues.empty());
  const std::vector<std::string> requests = apple.requests();
  REQUIRE_EQ(requests.size(), std::size_t{1});
  CHECK_EQ(PlayedApple::path(requests[0]), std::string("/auth/revoke"));
  CHECK_EQ(PlayedApple::form(requests[0])["token"], std::string("played-refresh-token"));
  CHECK_EQ(PlayedApple::form(requests[0])["token_type_hint"], std::string("refresh_token"));
  freshOwed();
}

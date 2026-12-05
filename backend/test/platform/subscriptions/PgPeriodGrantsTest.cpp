#include "platform/subscriptions/PgPeriodGrants.h"

#include "platform/adapters/postgres/PgAiBudgetRepository.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgSweepMutex.h"
#include "platform/ai_service/AiGrantsClient.h"
#include "platform/application/WriteObservation.h"
#include "platform/subscriptions/FeedFollower.h"
#include "platform/subscriptions/GrantRecorder.h"
#include "platform/subscriptions/GrantSweep.h"
#include "platform/subscriptions/PeriodFunding.h"
#include "platform/subscriptions/PgEntitlementCopy.h"
#include "test/PgTestPool.h"
#include "test/platform/subscriptions/FeedFixture.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <fstream>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

// Opt-in integration cases: a live Postgres built by db/schema.sql and WM_PG_TEST set (RUNNING.md §7); otherwise each
// reports skip. The follower reads the golden pages of packages/api-contract/subscriptions/feed.json, or pages made of
// their entries, into the copy, the backend's AI ledger and period_grants, and the grant sweep brings the AI service's
// ledger to what period_grants holds: a model of it (ai-service.md §5.5), or, where WM_AI_GRANTS_URL names the internal
// listener of a running windmill-ai, the service's own through the backend's client of its grants door.
using namespace wm;
using namespace wm::subscriptions;
using namespace wm::subscriptions::test;

namespace {
constexpr const char* kAccount = "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61";
constexpr long long kStart = 1796292000000;
constexpr long long kEnd = 1798970400000;
constexpr long long kDay = 86'400'000;
constexpr const char* kBought = "e2b8f0a4-7c19-4d6e-a3f5-91c0d7b42e86";
constexpr const char* kSecond = "6a1d2c3b-4e5f-4a6b-8c7d-9e0f1a2b3c4d";

// No grants anywhere and a copy that never read the feed, beside the three accounts the fixture ledger names.
void freshLedger() {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM period_grants");
  txn.exec("DELETE FROM account_entitlements");
  txn.exec("UPDATE subscription_feed_cursor SET epoch = NULL, seq = 0");
  txn.exec("DELETE FROM ai_budget_alerts; DELETE FROM ai_budget_reservations; DELETE FROM ai_budget_balances; "
           "DELETE FROM ai_budget_grants; DELETE FROM ai_budget_device_accounts");
  txn.exec("INSERT INTO users (id, email) VALUES "
           "('3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61', 'grant-3f6c2a1e@example.com'), "
           "('9387ec65-ab17-4b8c-b145-fd0d622966db', 'grant-9387ec65@example.com'), "
           "('c806aea4-76c0-4868-acbc-3aa7db2b8dd0', 'grant-c806aea4@example.com') ON CONFLICT (id) DO NOTHING");
  txn.exec("UPDATE users SET deleted_at = NULL, closes_at = NULL WHERE id IN ('3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61', "
           "'9387ec65-ab17-4b8c-b145-fd0d622966db', 'c806aea4-76c0-4868-acbc-3aa7db2b8dd0')");
  txn.commit();
}

// Every row of period_grants, as its period, account, stretch, refund, statement, what is owed (attempts, or -) and
// what the service was last brought to.
std::string rowsAsText() {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT left(period_id::text, 8), coalesce(left(account_id::text, 8), '-'), period_start_ms, period_end_ms, "
      "coalesce(refunded_at_ms::text, '-'), left(statement_epoch, 8) || '/' || statement_seq, "
      "CASE WHEN owed_since_ms IS NULL THEN '-' ELSE attempts::text END, coalesce(answer, '-') "
      "FROM period_grants ORDER BY period_start_ms, period_id");
  std::string text;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at)
    text += rows[at][0].as<std::string>() + " account=" + rows[at][1].as<std::string>() + " " +
            rows[at][2].as<std::string>() + "-" + rows[at][3].as<std::string>() + " refunded=" +
            rows[at][4].as<std::string>() + " statement=" + rows[at][5].as<std::string>() + " owed=" +
            rows[at][6].as<std::string>() + " answer=" + rows[at][7].as<std::string>() + "\n";
  return text;
}

// The backend's own subscription grants, as its period, stretch, amount and close.
std::string backendGrantsAsText() {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT left(id, 8), period_start_ms, period_end_ms, amount_nanos, coalesce(closed_at_ms::text, '-') "
      "FROM ai_budget_grants ORDER BY period_start_ms, id");
  std::string text;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at)
    text += rows[at][0].as<std::string>() + " " + rows[at][1].as<std::string>() + "-" + rows[at][2].as<std::string>() +
            " amount=" + rows[at][3].as<std::string>() + " closed=" + rows[at][4].as<std::string>() + "\n";
  return text;
}

// The entry the fixture ledger recorded at `seq`.
Json::Value ledgerEntry(Seq seq) {
  for (const char* name : {"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble",
                           "older_period_refunded", "account_erased"}) {
    const Json::Value page = contractExample("feed.json", name)["body"];
    for (const Json::Value& entry : page["entries"])
      if (entry["seq"].asUInt64() == seq) return entry;
  }
  throw std::runtime_error("the fixture ledger records nothing at that seq");
}

// The fixture ledger's paid recording at seq 3 renumbered as `seq`, of `type`, for `periodId` over [start, end) refunded
// at `refundedAt`.
Json::Value entryOf(Seq seq, const char* type, const char* periodId, long long start, long long end,
                    Json::Value refundedAt = Json::Value()) {
  Json::Value entry = ledgerEntry(3);
  entry["seq"] = Json::UInt64(seq);
  entry["type"] = type;
  entry["period"]["id"] = periodId;
  entry["period"]["start"] = Json::Int64(start);
  entry["period"]["end"] = Json::Int64(end);
  entry["period"]["refundedAt"] = std::move(refundedAt);
  return entry;
}

// A page of the fixture ledger's epoch holding `entries`, the newest event the ledger holds being its last.
Json::Value pageOf(const std::vector<Json::Value>& entries) {
  Json::Value body = contractExample("feed.json", "caught_up")["body"];
  for (const Json::Value& entry : entries) body["entries"].append(entry);
  body["latestSeq"] = entries.back()["seq"];
  return body;
}

struct FakeClock : Clock {
  std::uint64_t now = static_cast<std::uint64_t>(kStart + kDay);
  std::uint64_t nowMs() override { return now; }
};

// The AI service's ledger behind its grants door, as a case reads it and restores it from a backup: each grant under
// its reference, as the account, the start its Fund requested (none for a grant stored before the service kept it),
// the period it is funded for and its close.
struct AiLedger : AiGrantDoor {
  struct Grant {
    std::string account;
    std::optional<std::int64_t> requestedStart;
    std::int64_t start = 0;
    std::int64_t end = 0;
    std::optional<std::int64_t> closedAt;
  };
  // A backup of the ledger: restoring it brings the ledger back to what it held when the backup was taken.
  struct Backup {
    std::function<void()> restore;
  };

  virtual std::map<std::string, Grant> grants() = 0;
  virtual Backup backup() = 0;
  void stop() override {}

  std::string asText() {
    std::string text;
    for (const auto& [reference, grant] : grants())
      text += reference.substr(0, 8) + " " + std::to_string(grant.start) + "-" + std::to_string(grant.end) + " closed=" +
              (grant.closedAt ? std::to_string(*grant.closedAt) : std::string("-")) + "\n";
    return text;
  }
};

// The AI service's ledger as ai-service.md §5.5 decides grants, its answers and rows pinned by the sequences of
// packages/api-contract/ai/grants/allocation.json. Fund stores a new reference's period as sent, beside any grant the
// account holds, overlapping or not; under a reference it holds, it replays the same account and period, and a grant
// with no requested start the same account and end from a start no later than its own, which it takes; any other is a
// conflict. Close keeps the earliest close and Reopen clears it; neither looks at another grant.
struct ModelAiLedger : AiLedger {
  std::map<std::string, Grant> held;

  GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t start, std::int64_t end) override {
    const auto grant = held.find(reference);
    if (grant == held.end()) {
      held.emplace(reference, Grant{account.str(), start, start, end, std::nullopt});
      return {GrantAnswer::Outcome::ok, "ok"};
    }
    Grant& stored = grant->second;
    const bool samePeriod = stored.requestedStart ? stored.start == start : start <= stored.start;
    if (stored.account != account.str() || stored.end != end || !samePeriod)
      return {GrantAnswer::Outcome::conflict, "conflict"};
    stored.requestedStart = stored.start = start;
    return {GrantAnswer::Outcome::replay, "replay"};
  }
  GrantAnswer close(const std::string& reference, std::int64_t closedAt) override {
    const auto grant = held.find(reference);
    if (grant == held.end()) return {GrantAnswer::Outcome::notFound, "not_found"};
    grant->second.closedAt = std::min(grant->second.closedAt.value_or(closedAt), closedAt);
    return {GrantAnswer::Outcome::ok, "ok"};
  }
  GrantAnswer reopen(const std::string& reference) override {
    const auto grant = held.find(reference);
    if (grant == held.end()) return {GrantAnswer::Outcome::notFound, "not_found"};
    grant->second.closedAt = std::nullopt;
    return {GrantAnswer::Outcome::ok, "ok"};
  }

  std::map<std::string, Grant> grants() override { return held; }
  Backup backup() override { return {[this, taken = held] { held = taken; }}; }
};

// The ledger of a running windmill-ai: its grants door through the backend's own client, and its grants read from its
// database and restored there as a backup of it would be. Made holding no grant, as the model is, and refused on a
// database that has served any AI call: only a service started for these cases is emptied.
struct ServiceAiLedger : AiLedger {
  ServiceAiLedger(const AiGrantsAddress& address, std::shared_ptr<PgPool> database)
      : door(address), database(std::move(database)) {
    PgLease lease{*this->database};
    pqxx::work txn{*lease};
    if (txn.exec("SELECT EXISTS (SELECT 1 FROM ai_calls)")[0][0].as<bool>())
      throw std::runtime_error("WM_AI_DATABASE_URL names a database that has served AI calls; the period grants cases "
                               "empty its grants, so they run only against a windmill-ai of their own");
    txn.exec("DELETE FROM ai_grants; DELETE FROM ai_budgets WHERE kind = 'grant'");
    txn.commit();
  }
  AiGrantsClient door;
  std::shared_ptr<PgPool> database;

  GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t start, std::int64_t end) override {
    return door.fund(reference, account, start, end);
  }
  GrantAnswer close(const std::string& reference, std::int64_t closedAt) override {
    return door.close(reference, closedAt);
  }
  GrantAnswer reopen(const std::string& reference) override { return door.reopen(reference); }

  std::map<std::string, Grant> grants() override {
    PgLease lease{*database};
    pqxx::read_transaction txn{*lease};
    const pqxx::result rows = txn.exec("SELECT reference, account_id, requested_start, period_start, period_end, closed_at "
                                       "FROM ai_grants WHERE source = 'subscription'");
    std::map<std::string, Grant> held;
    for (pqxx::result::size_type at = 0; at < rows.size(); ++at)
      held.emplace(rows[at][0].as<std::string>(),
                   Grant{rows[at][1].as<std::string>(), rows[at][2].as<std::optional<std::int64_t>>(),
                         rows[at][3].as<std::int64_t>(), rows[at][4].as<std::int64_t>(),
                         rows[at][5].as<std::optional<std::int64_t>>()});
    return held;
  }
  // The grants and the budgets they fund, as rows; restoring puts them back whole, ids included, in place of the rest.
  Backup backup() override {
    PgLease lease{*database};
    pqxx::read_transaction txn{*lease};
    const pqxx::result taken = txn.exec(
        "SELECT (SELECT coalesce(json_agg(b), '[]') FROM ai_budgets b WHERE kind = 'grant')::text, "
        "(SELECT coalesce(json_agg(g), '[]') FROM ai_grants g)::text");
    return {[this, budgets = taken[0][0].as<std::string>(), grants = taken[0][1].as<std::string>()] {
      PgLease lease{*database};
      pqxx::work txn{*lease};
      txn.exec("DELETE FROM ai_grants; DELETE FROM ai_budgets WHERE kind = 'grant'");
      txn.exec("INSERT INTO ai_budgets SELECT * FROM json_populate_recordset(NULL::ai_budgets, $1::json)",
               pqxx::params{budgets});
      txn.exec("INSERT INTO ai_grants SELECT * FROM json_populate_recordset(NULL::ai_grants, $1::json)",
               pqxx::params{grants});
      txn.commit();
    }};
  }
};

// The model, or, where WM_AI_GRANTS_URL names a windmill-ai's internal listener, that service's ledger, reached under
// WM_AI_FUNDING_SECRET and read in WM_AI_DATABASE_URL through one pool for the binary.
std::unique_ptr<AiLedger> aiLedger() {
  const char* url = std::getenv("WM_AI_GRANTS_URL");
  if (!url) return std::make_unique<ModelAiLedger>();
  const char* secret = std::getenv("WM_AI_FUNDING_SECRET");
  const char* database = std::getenv("WM_AI_DATABASE_URL");
  if (!secret || !database)
    throw std::runtime_error("WM_AI_GRANTS_URL needs WM_AI_FUNDING_SECRET and WM_AI_DATABASE_URL");
  static const std::shared_ptr<PgPool> pool = std::make_shared<PgPool>(database);
  return std::make_unique<ServiceAiLedger>(AiGrantsAddress{url, secret}, pool);
}

// The door the sweep calls, the AI service's ledger behind it: `down` is a service that does not answer; `during` runs
// once after the service took a call of `duringStep` and before its answer returns, as a page or an erasure committing
// meanwhile; `loseStep` loses that step's next answer; `holdStep` holds that step's next call on its way, answered
// `timeout`, until `land()` brings it to the service.
struct InFlightDoor : AiGrantDoor {
  explicit InFlightDoor(AiLedger& ai) : ai(ai) {}
  AiLedger& ai;
  bool down = false;
  std::string duringStep;
  std::function<void()> during;
  std::string loseStep;
  std::string holdStep;
  std::function<void()> held;
  std::vector<std::string> calls;

  GrantAnswer through(const std::string& step, std::function<GrantAnswer()> call) {
    if (down) return after(step, {GrantAnswer::Outcome::unanswered, "unreachable"});
    if (holdStep.empty() || step != holdStep) return after(step, call());
    holdStep.clear();
    calls.push_back(step + ":timeout(held)");
    held = [this, step, call = std::move(call)] { calls.push_back(step + ":" + call().answer + "(landed)"); };
    return {GrantAnswer::Outcome::unanswered, "timeout"};
  }
  void land() { std::exchange(held, {})(); }

  GrantAnswer after(const std::string& step, GrantAnswer answer) {
    calls.push_back(step + ":" + answer.answer);
    if (!duringStep.empty() && step == duringStep && during) {
      duringStep.clear();
      std::exchange(during, {})();
    }
    if (!loseStep.empty() && step == loseStep) {
      loseStep.clear();
      calls.back() += "(lost)";
      return {GrantAnswer::Outcome::unanswered, "timeout"};
    }
    return answer;
  }
  GrantAnswer fund(const std::string& r, const UserId& a, std::int64_t s, std::int64_t e) override {
    return through("fund", [=, this] { return ai.fund(r, a, s, e); });
  }
  GrantAnswer close(const std::string& r, std::int64_t at) override {
    return through("close", [=, this] { return ai.close(r, at); });
  }
  GrantAnswer reopen(const std::string& r) override {
    return through("reopen", [=, this] { return ai.reopen(r); });
  }
  void stop() override {}
};

// Every warning and failure reported while it lives.
struct Reports : FailureReporter {
  std::mutex mutex;
  std::vector<std::string> told;
  Reports() { installWriteReporter(std::shared_ptr<FailureReporter>(this, [](FailureReporter*) {})); }
  ~Reports() override { installWriteReporter(nullptr); }
  void report(const std::string&, const std::string& where, const std::string&) override {
    std::lock_guard lock{mutex};
    told.push_back(where);
  }
  void reportWrite(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                   const std::string&, const std::string&) override {
    std::lock_guard lock{mutex};
    told.push_back("error " + operation + " " + outcome);
  }
  void reportFailure(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                     const std::string&, const std::map<std::string, std::string>& tags) override {
    std::lock_guard lock{mutex};
    std::string text = "error " + operation + " " + outcome;
    for (const auto& [name, value] : tags) text += " " + name + "=" + value;
    told.push_back(text);
  }
  void reportWarning(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                     const std::string&, const std::map<std::string, std::string>& tags) override {
    std::lock_guard lock{mutex};
    std::string text = "warning " + operation + " " + outcome;
    for (const auto& [name, value] : tags) text += " " + name + "=" + value;
    told.push_back(text);
  }
  std::vector<std::string> taken() {
    std::lock_guard lock{mutex};
    return std::exchange(told, {});
  }
};

// Every `subscription.grant.*` line, as its operation's last word, outcome and code.
class GrantLines {
public:
  GrantLines() {
    installWriteSink([this](const WriteCompletion& line) {
      if (!line.operation.starts_with("subscription.grant.")) return;
      std::lock_guard lock{mutex_};
      lines_.push_back(line.operation.substr(19) + " " + line.outcome + (line.code.empty() ? "" : " code=" + line.code));
    });
  }
  ~GrantLines() { installWriteSink({}); }
  std::vector<std::string> taken() {
    std::lock_guard lock{mutex_};
    return std::exchange(lines_, {});
  }

private:
  std::mutex mutex_;
  std::vector<std::string> lines_;
};

// The follower, the copy, the backend's AI ledger and period_grants as main.cpp wires them, and the grant sweep beside
// them bringing the AI service's ledger along; `further` runs after the recorder in each page, and
// `periodNanos` is what a paid period funds in the backend's ledger.
struct Ledgers {
  explicit Ledgers(SubscriptionFeed& feed, FurtherConsumers further = {},
                   long long periodNanos = AiBudgetLimits{}.paidPeriodNanos)
      : copy{pgTestPool()}, repository{pgTestPool()},
        budgets{repository, [periodNanos] {
                  AiBudgetLimits limits;
                  limits.paidPeriodNanos = periodNanos;
                  return limits;
                }, [this] { return static_cast<long long>(clock.now); }},
        funding{budgets, periodNanos}, grants{pgTestPool()},
        recorder{grants, clock, [this] { ++asked; }},
        lock{pgTestPool(), "hashtext('subscription_grants_test')::bigint", "subscription grants test"},
        door{*ai}, sweep{grants, &door, lock, clock}, follower{feed, copy, withOurs(std::move(further)), reports} {}

  FurtherConsumers withOurs(FurtherConsumers further) {
    further.inPage.insert(further.inPage.begin(), recorder);
    further.beside.insert(further.beside.begin(), funding);
    return further;
  }

  // One page read and applied, then a pass of the sweep, as the page's commit asks for one.
  FollowStep followAndDeliver() {
    const FollowStep step = follower.follow();
    sweep.pass();
    return step;
  }

  // A pass every `stepMs` for `forMs`, the clock moving.
  void passEvery(long long stepMs, long long forMs) {
    for (long long spent = 0; spent < forMs; spent += stepMs) {
      clock.now += static_cast<std::uint64_t>(stepMs);
      sweep.pass();
    }
  }

  FakeClock clock;
  Reports reports;
  int asked = 0;
  std::unique_ptr<AiLedger> ai = aiLedger();
  PgEntitlementCopy copy;
  PgAiBudgetRepository repository;
  AiBudgetService budgets;
  PeriodFunding funding;
  PgPeriodGrants grants;
  GrantRecorder recorder;
  PgSweepMutex lock;
  InFlightDoor door;
  GrantSweep sweep;
  FeedFollower follower;
};

// A consumer of the page after the recorder that fails once at the first page it is handed.
struct FailsOnce : FeedEntryConsumer {
  bool failed = false;
  void consume(PageTxn&, const FeedEntry&) override {
    if (!std::exchange(failed, true)) throw std::runtime_error("PRIVATE_PAGE_DETAIL");
  }
};

constexpr const char* kGolden =
    "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=EPOCH/3 owed=- answer=funded\n"
    "8f04068f account=9387ec65 1796472000000-1799150400000 refunded=1797780600000 statement=EPOCH/15 owed=- "
    "answer=closed\n"
    "4c7a19e3 account=3f6c2a1e 1798970400000-1801648800000 refunded=- statement=EPOCH/24 owed=- answer=funded\n"
    "d9aaabda account=3f6c2a1e 1803304800000-1805724000000 refunded=- statement=EPOCH/22 owed=- answer=funded\n";

std::string underEpoch(std::string text, const std::string& epoch) {
  for (std::size_t at = text.find("EPOCH"); at != std::string::npos; at = text.find("EPOCH")) text.replace(at, 5, epoch);
  return text;
}
}

TEST(pg_period_grants_the_chained_pages_record_exactly_the_paid_production_periods_and_a_restore_owes_nothing_new) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve({"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble", "older_period_refunded",
              "account_erased", "caught_up"});
  Ledgers ledgers{feed};
  GrantLines lines;

  // Seq 5 is recorded before its subscription names an account, 11 and 13 are sandbox: none records a grant. Seq 15
  // closes 8f04068f at its refund. 23 refunds 4c7a19e3 after its end and 24, on the same page, reverses that: the grant
  // wants again what the service was brought to, and owes nothing.
  while (ledgers.followAndDeliver() == FollowStep::applied) {}
  CHECK_EQ(rowsAsText(), underEpoch(kGolden, "c09a3ab3"));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{
      "owe ok", "deliver funded code=ok", "owe ok", "deliver funded code=ok", "owe ok", "owe ok", "deliver closed code=ok", "deliver funded code=ok",
      "owe ok", "deliver funded code=ok", "owe ok", "owe ok"}));
  CHECK_EQ(ledgers.ai->asText(), "4c7a19e3 1798970400000-1801648800000 closed=-\n"
                                "8f04068f 1796472000000-1799150400000 closed=1797780600000\n"
                                "d9aaabda 1803304800000-1805724000000 closed=-\n"
                                "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(ledgers.asked, 6);

  // The same ledger restored whole under a new epoch is read again as one page: each grant is brought to the new epoch,
  // and nothing is owed, so the sweep asks the service nothing.
  for (const char* name : {"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble",
                           "older_period_refunded", "account_erased", "caught_up"})
    feed.serve(contractExample("feed.json", name)["request"]["after"].asUInt64(), restored(name, 27));
  const std::vector<std::string> called = ledgers.door.calls;
  CHECK(ledgers.followAndDeliver() == FollowStep::rebuilt);
  CHECK_EQ(rowsAsText(), underEpoch(kGolden, "2dd74022"));
  CHECK_EQ(ledgers.door.calls, called);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe unchanged", "owe unchanged", "owe unchanged", "owe unchanged",
                                                    "owe unchanged", "owe unchanged", "owe ok", "owe ok"}));

  // Then restored from a backup taken at seq 22 under that same epoch: nothing goes back to an older statement.
  feed.serve({"ledger_restored"});
  feed.serve(0, restored("from_zero", 22));
  feed.serve(6, restored("claimed_then_sandbox", 22));
  feed.serve(13, restored("refunded_then_renewed", 22));
  feed.serve(18, restored("payment_trouble", 22));
  CHECK(ledgers.followAndDeliver() == FollowStep::rebuilt);
  CHECK_EQ(rowsAsText(), underEpoch(kGolden, "2dd74022"));
  CHECK_EQ(ledgers.door.calls, called);
  CHECK_EQ(lines.taken(), std::vector<std::string>(6, "owe unchanged"));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"subscription.follow.restored"}));
}

TEST(pg_period_grants_sandbox_trial_unpriced_refunded_unbound_and_unknown_entries_record_nothing) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  Json::Value trial = entryOf(2, "period_recorded", "2d3e4f50-6172-4c83-9d94-e5f60718293a", kStart, kEnd);
  trial["offerKind"] = "free_trial";
  trial["period"]["offerKind"] = "free_trial";
  trial["period"]["price"]["amount"] = "0.00";
  Json::Value unpriced = entryOf(3, "period_recorded", "3e4f5061-7283-4d94-8ea5-f60718293a4b", kStart, kEnd);
  unpriced["period"]["price"] = Json::Value();
  const Json::Value refunded =
      entryOf(4, "period_recorded", "4f506172-8394-4ea5-9fb6-0718293a4b5c", kStart, kEnd, Json::Int64(kStart + 1));
  Json::Value unbound = ledgerEntry(5);
  unbound["seq"] = Json::UInt64(5);
  Json::Value gifted = entryOf(6, "period_recorded", "50617283-94a5-4fb6-8ac7-18293a4b5c6d", kStart, kEnd);
  gifted["type"] = "gifted";
  Json::Value sandbox = ledgerEntry(11);
  sandbox["seq"] = Json::UInt64(7);
  Json::Value sandboxRefund = ledgerEntry(11);
  sandboxRefund["seq"] = Json::UInt64(8);
  sandboxRefund["type"] = "period_refunded";
  sandboxRefund["period"]["refundedAt"] = sandboxRefund["occurredAt"];
  const Json::Value refundOfNothing =
      entryOf(9, "period_refunded", "61728394-a5b6-4c7d-8e9f-a0b1c2d3e4f5", kStart, kEnd, Json::Int64(kStart + 1));
  FakeFeed feed;
  feed.serve(0, pageOf({ledgerEntry(1), trial, unpriced, refunded, unbound, gifted, sandbox, sandboxRefund,
                        refundOfNothing}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(rowsAsText(), std::string());
  CHECK_EQ(backendGrantsAsText(), std::string());
  CHECK(lines.taken().empty());
  CHECK_EQ(ledgers.asked, 0);
  CHECK(ledgers.door.calls.empty());
  CHECK_EQ(ledgers.ai->asText(), std::string());
}

TEST(pg_period_grants_a_page_that_rolled_back_records_nothing_and_read_again_owes_each_grant_once) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd),
                        entryOf(2, "period_recorded", kSecond, kEnd, kEnd + 31 * kDay)}));
  FailsOnce failsOnce;
  Ledgers ledgers{feed, FurtherConsumers{.inPage = {failsOnce}}};
  GrantLines lines;

  CHECK(ledgers.follower.follow() == FollowStep::failed);
  CHECK_EQ(rowsAsText(), std::string());
  CHECK_EQ(ledgers.asked, 0);
  CHECK(ledgers.follower.follow() == FollowStep::applied);
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=0 answer=-\n"
           "6a1d2c3b account=3f6c2a1e 1798970400000-1801648800000 refunded=- statement=c09a3ab3/2 owed=0 answer=-\n");
  CHECK_EQ(ledgers.asked, 2);
  // The page that rolled back wrote no line: the recorder's line is written once its page commits.
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "owe ok"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"error subscription.follow failed"}));
  CHECK_EQ(ledgers.ai->asText(), std::string());
}

TEST(pg_period_grants_a_period_the_table_refuses_completes_its_line_failed_and_the_page_reports_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  // A stretch that ends before it starts is no period a grant can span.
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kEnd, kStart)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::failed);

  CHECK_EQ(rowsAsText(), std::string());
  CHECK_EQ(backendGrantsAsText(), std::string());
  CHECK_EQ(ledgers.ai->asText(), std::string());
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe failed code=write"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"error subscription.follow failed"}));
}

TEST(pg_period_grants_a_refund_owes_a_close_a_reversal_owes_the_grant_again_and_one_page_ends_at_its_last_statement) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundedAt = kStart + 10 * kDay;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundedAt))}));
  feed.serve(2, pageOf({entryOf(3, "period_refund_reversed", kBought, kStart, kEnd)}));
  // Recorded, refunded and reversed on one page: the page leaves the grant at the reversal, owed in force.
  feed.serve(3, pageOf({entryOf(4, "period_recorded", kSecond, kEnd, kEnd + 31 * kDay),
                        entryOf(5, "period_refunded", kSecond, kEnd, kEnd + 31 * kDay, Json::Int64(kEnd + kDay)),
                        entryOf(6, "period_refund_reversed", kSecond, kEnd, kEnd + 31 * kDay)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 1796292000000-1798970400000 closed=" + std::to_string(refundedAt) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver closed code=ok", "owe ok",
                                                    "deliver funded code=ok"}));

  CHECK(ledgers.follower.follow() == FollowStep::applied);
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/3 owed=- answer=funded\n"
           "6a1d2c3b account=3f6c2a1e 1798970400000-1801648800000 refunded=- statement=c09a3ab3/6 owed=0 answer=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "owe ok", "owe ok"}));
  ledgers.sweep.pass();
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"deliver funded code=ok"}));
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/3 owed=- answer=funded\n"
           "6a1d2c3b account=3f6c2a1e 1798970400000-1801648800000 refunded=- statement=c09a3ab3/6 owed=- answer=funded\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b 1798970400000-1801648800000 closed=-\n"
                                 "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK(ledgers.reports.taken().empty());
}

TEST(pg_period_grants_a_gone_account_records_nothing_and_a_recording_under_another_account_is_a_conflict) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const char* erased = "e7a5e7a5-1f2e-4d3c-8b4a-59687a6b5c4d";
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM users WHERE id = $1::uuid", pqxx::params{erased});
    txn.commit();
  }
  Json::Value ofTheErased = entryOf(1, "period_recorded", kSecond, kStart, kEnd);
  ofTheErased["accountId"] = erased;
  ofTheErased["entitlement"]["accountId"] = erased;
  // The bought period then recorded again under another account, as an operator's transfer would state it.
  Json::Value elsewhere = ledgerEntry(7);
  elsewhere["seq"] = Json::UInt64(3);
  elsewhere["period"]["id"] = kBought;
  FakeFeed feed;
  feed.serve(0, pageOf({ofTheErased, entryOf(2, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(2, pageOf({elsewhere}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.follower.follow() == FollowStep::applied);
  CHECK(ledgers.follower.follow() == FollowStep::applied);

  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/2 owed=0 answer=-\n");
  CHECK_EQ(ledgers.ai->asText(), std::string());
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe no_account", "owe ok", "owe conflict"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.fund conflict event=period_recorded",
                                                              "warning subscription.grant.owe conflict event=period_recorded"}));
}

TEST(pg_period_grants_an_erasure_keeps_the_grants_without_their_account_owed_a_close_and_never_deadlocks_with_a_page) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  PgEntitlementCopy copy{pgTestPool()};
  PgPeriodGrants grants{pgTestPool()};
  FakeClock clock;
  GrantRecorder recorder{grants, clock, {}};
  const FeedPage first{pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)})};
  const FeedPage second{pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + kDay))})};
  {
    const auto txn = copy.begin(FeedCursor{"c09a3ab3-2732-4415-ba88-825ff868cf13", 1}, false);
    for (const FeedEntry& entry : first.entries) recorder.consume(*txn, entry);
    txn->commit();
  }

  // The refund's page holds the account when its final erasure begins: the erasure waits for the page, then takes the
  // grant the page brought to the refund.
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE users SET deleted_at = now() - interval '40 days', closes_at = now() - interval '1 day' "
             "WHERE id = $1::uuid",
             pqxx::params{kAccount});
    txn.commit();
  }
  PgAuthRepository accounts{pgTestPool()};
  std::string erased = "not run";
  {
    const auto txn = copy.begin(FeedCursor{"c09a3ab3-2732-4415-ba88-825ff868cf13", 2}, false);
    for (const FeedEntry& entry : second.entries) recorder.consume(*txn, entry);
    std::thread eraser([&] {
      const auto now = std::chrono::system_clock::now().time_since_epoch();
      try {
        erased = accounts.eraseAccount(UserId{kAccount},
                                       std::chrono::duration_cast<std::chrono::milliseconds>(now).count())
                     ? "erased"
                     : "nothing to erase";
      } catch (const std::exception& error) {
        erased = std::string("threw: ") + error.what();
      }
    });
    bool waiting = false;
    for (int look = 0; look < 100 && !waiting; ++look) {
      PgLease lease{*pgTestPool()};
      pqxx::read_transaction probe{*lease};
      waiting = probe.exec("SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() "
                           "AND wait_event_type = 'Lock'")[0][0].as<int>() > 0;
      if (!waiting) std::this_thread::sleep_for(std::chrono::milliseconds(50));
    }
    CHECK(waiting);
    txn->commit();
    eraser.join();
  }

  CHECK_EQ(erased, std::string("erased"));
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=- 1796292000000-1798970400000 refunded=" + std::to_string(kStart + kDay) +
                             " statement=c09a3ab3/2 owed=0 answer=-\n");
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  CHECK_EQ(txn.exec("SELECT count(*) FROM period_grants WHERE account_id IS NULL AND erased_at_ms IS NOT NULL")[0][0].as<int>(), 1);
}

TEST(pg_period_grants_the_store_reads_due_grants_earliest_period_first_and_the_running_ones_settled_a_day_ago) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  // Three periods recorded out of the order of their stretches.
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kSecond, kEnd, kEnd + 31 * kDay),
                        entryOf(2, "period_recorded", kBought, kStart, kEnd),
                        entryOf(3, "period_recorded", "1c2d3e4f-5061-4b72-8c83-d4e5f6071829", kStart - 31 * kDay,
                                kStart)}));
  Ledgers ledgers{feed};
  CHECK(ledgers.follower.follow() == FollowStep::applied);
  const std::int64_t now = static_cast<std::int64_t>(ledgers.clock.now);

  std::vector<std::string> due;
  for (const PeriodGrant& grant : ledgers.grants.due(now, 20)) due.push_back(grant.periodId.substr(0, 8));
  CHECK_EQ(due, (std::vector<std::string>{"1c2d3e4f", "e2b8f0a4", "6a1d2c3b"}));
  CHECK_EQ(ledgers.grants.due(now, 2).size(), std::size_t{2});

  // Each is settled: the one whose period ended before now is never read again, and the others only a day on.
  ledgers.sweep.pass();
  CHECK(ledgers.grants.due(now, 20).empty());
  CHECK(ledgers.grants.settledBefore(now - 1, now, 20).empty());
  std::vector<std::string> again;
  for (const PeriodGrant& grant : ledgers.grants.settledBefore(now, now, 20)) again.push_back(grant.periodId.substr(0, 8));
  CHECK_EQ(again, (std::vector<std::string>{"e2b8f0a4", "6a1d2c3b"}));

  // A row a page holds is left after a brief wait, and one that is not there says so.
  const auto page = ledgers.copy.begin(FeedCursor{"c09a3ab3-2732-4415-ba88-825ff868cf13", 4}, false);
  for (const FeedEntry& entry :
       FeedPage{pageOf({entryOf(4, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + kDay))})}.entries)
    ledgers.recorder.consume(*page, entry);
  const auto began = std::chrono::steady_clock::now();
  CHECK(ledgers.grants.rewrite(kBought, [](const PeriodGrant& grant) { return grant; }, now) ==
        PeriodGrants::Rewrite::held);
  CHECK(std::chrono::steady_clock::now() - began < std::chrono::seconds(4));
  page->commit();
  CHECK(ledgers.grants.rewrite("00000000-0000-4000-8000-000000000000", [](const PeriodGrant& grant) { return grant; },
                               now) == PeriodGrants::Rewrite::gone);
  CHECK_EQ(ledgers.grants.owedSince(now), 1);
  // The refund's close is owed and not yet brought: the service holds all three open.
  CHECK_EQ(rowsAsText(),
           "1c2d3e4f account=3f6c2a1e 1793613600000-1796292000000 refunded=- statement=c09a3ab3/3 owed=- answer=funded\n"
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=1796378400000 statement=c09a3ab3/4 owed=0 "
           "answer=funded\n"
           "6a1d2c3b account=3f6c2a1e 1798970400000-1801648800000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n");
  CHECK_EQ(ledgers.ai->asText(), "1c2d3e4f 1793613600000-1796292000000 closed=-\n"
                                 "6a1d2c3b 1798970400000-1801648800000 closed=-\n"
                                 "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
}

TEST(pg_period_grants_a_second_sweep_skips_its_pass_while_another_process_holds_the_lock) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  CHECK(ledgers.follower.follow() == FollowStep::applied);
  PgSweepMutex theirs{pgTestPool(), "hashtext('subscription_grants_test')::bigint", "their sweep"};

  CHECK(theirs.underSweepLock([&] { ledgers.sweep.pass(); }));
  CHECK(ledgers.door.calls.empty());
  ledgers.sweep.pass();
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok"}));
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n");
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
}

// Where the two ledgers decide alike and where they differ (ai-service.md R-16): both funded by the same pages.
TEST(pg_period_grants_a_renewal_dated_inside_the_period_it_renews_is_funded_as_sent_in_the_service_and_replays_each_day) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long charged = kEnd - 3'600'000;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_recorded", kSecond, charged, kEnd + 31 * kDay)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(3'600'000, 25 * 3'600'000);

  // The backend's ledger funds the renewal from the end of the period it renews; the service keeps the period as the
  // store states it, beside the one it renews. Each day's check sends that period, which the service replays.
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=-\n"
                                  "6a1d2c3b 1798970400000-1801648800000 amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + std::to_string(charged) + "-1801648800000 closed=-\n"
                                 "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n"
           "6a1d2c3b account=3f6c2a1e " + std::to_string(charged) + "-1801648800000"
           " refunded=- statement=c09a3ab3/2 owed=- answer=funded\n");
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "fund:ok", "fund:replay", "reopen:ok", "fund:replay",
                                                         "reopen:ok"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver funded code=ok",
                                                    "deliver funded code=ok", "deliver funded code=ok"}));
  CHECK(ledgers.reports.taken().empty());
}

TEST(pg_period_grants_a_second_subscription_over_the_same_stretch_is_funded_in_the_service_and_a_conflict_in_the_backends_ledger) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd),
                        entryOf(2, "period_recorded", kSecond, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);

  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=-\n");
  CHECK_EQ(rowsAsText(),
           "6a1d2c3b account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/2 owed=- answer=funded\n"
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b 1796292000000-1798970400000 closed=-\n"
                                 "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "owe ok", "deliver funded code=ok", "deliver funded code=ok"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.fund conflict event=period_recorded"}));
}

TEST(pg_period_grants_a_period_recorded_and_refunded_while_the_service_is_down_is_never_funded_there) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + 2 * kDay))}));
  Ledgers ledgers{feed};
  GrantLines lines;
  ledgers.door.down = true;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = false;
  ledgers.clock.now += 60'000;
  ledgers.sweep.pass();

  // Funded and closed here, with what was spent before the refund kept; never funded there.
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=" +
                                      std::to_string(kStart + 2 * kDay) + "\n");
  CHECK_EQ(ledgers.ai->asText(), std::string());
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=" +
                             std::to_string(kStart + 2 * kDay) + " statement=c09a3ab3/2 owed=- answer=unchanged\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver owed code=unreachable", "owe ok",
                                                    "deliver owed code=unreachable", "deliver unchanged code=not_found"}));
}

TEST(pg_period_grants_a_refund_its_reversal_and_a_later_refund_while_the_service_is_down_close_it_there_at_the_last) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + 2 * kDay))}));
  feed.serve(2, pageOf({entryOf(3, "period_refund_reversed", kBought, kStart, kEnd)}));
  feed.serve(3, pageOf({entryOf(4, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + 5 * kDay))}));
  Ledgers ledgers{feed};

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = true;
  for (int page = 0; page < 3; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = false;
  ledgers.clock.now += 3'600'000;
  ledgers.sweep.pass();

  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 1796292000000-1798970400000 closed=" + std::to_string(kStart + 5 * kDay) + "\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=" +
                                      std::to_string(kStart + 5 * kDay) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=" +
                             std::to_string(kStart + 5 * kDay) + " statement=c09a3ab3/4 owed=- answer=closed\n");
}

TEST(pg_period_grants_a_reversal_over_a_later_grant_reopens_in_the_service_and_is_a_conflict_in_the_backends_ledger) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const char* later = "1c2d3e4f-5061-4b72-8c83-d4e5f6071829";
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + kDay))}));
  feed.serve(2, pageOf({entryOf(3, "period_recorded", later, kStart + 2 * kDay, kEnd)}));
  feed.serve(3, pageOf({entryOf(4, "period_refund_reversed", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  for (int page = 0; page < 3; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "1c2d3e4f " + std::to_string(kStart + 2 * kDay) + "-1798970400000 closed=-\n"
                                 "e2b8f0a4 1796292000000-1798970400000 closed=" + std::to_string(kStart + kDay) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);

  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/4 owed=- answer=funded\n"
           "1c2d3e4f account=3f6c2a1e " + std::to_string(kStart + 2 * kDay) +
           "-1798970400000 refunded=- statement=c09a3ab3/3 owed=- answer=funded\n");
  // The backend's ledger keeps the grant closed, since reopened it would overlap the later one; the service reopens it.
  CHECK_EQ(backendGrantsAsText(),
           "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=" + std::to_string(kStart + kDay) + "\n"
           "1c2d3e4f " + std::to_string(kStart + 2 * kDay) + "-1798970400000 amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "1c2d3e4f " + std::to_string(kStart + 2 * kDay) + "-1798970400000 closed=-\n"
                                 "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "close:ok", "fund:ok", "fund:replay", "reopen:ok"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver closed code=ok", "owe ok",
                                                    "deliver funded code=ok", "owe ok", "deliver funded code=ok"}));
  CHECK_EQ(ledgers.reports.taken(),
           (std::vector<std::string>{"warning subscription.refund conflict event=period_refund_reversed"}));
}

TEST(pg_period_grants_a_grant_the_services_ledger_lost_to_a_restore_is_funded_again_a_day_on) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;
  const AiLedger::Backup beforeTheGrant = ledgers.ai->backup();

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  beforeTheGrant.restore();
  ledgers.clock.now += 23 * 3'600'000;
  ledgers.sweep.pass();
  CHECK_EQ(ledgers.ai->asText(), std::string());
  ledgers.clock.now += 3'600'000;
  ledgers.sweep.pass();

  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n");
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "deliver funded code=ok"}));
}

TEST(pg_period_grants_each_ledger_funds_its_own_amount_and_the_service_is_told_none) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  // AI_ONE_PERIOD_USD at 8 while the AI service's tier table says 7: the door's Fund carries an account, a plan and a
  // period, and the service funds its own `one` amount.
  Ledgers ledgers{feed, {}, 8'000'000'000};

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);

  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=8000000000 closed=-\n");
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n");
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
}

namespace {
constexpr const char* kEpochB = "5b0e7a52-2f3c-4d1e-9a8b-7c6d5e4f3a2b";
constexpr long long kHour = 3'600'000;

std::string at(long long ms) { return std::to_string(ms); }

void eraseTheAccount() {
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE users SET deleted_at = now() - interval '40 days', closes_at = now() - interval '1 day' "
             "WHERE id = $1::uuid",
             pqxx::params{kAccount});
    txn.commit();
  }
  PgAuthRepository accounts{pgTestPool()};
  const auto now = std::chrono::system_clock::now().time_since_epoch();
  CHECK(accounts.eraseAccount(UserId{kAccount}, std::chrono::duration_cast<std::chrono::milliseconds>(now).count()));
}
}

TEST(pg_period_grants_a_resubscription_funded_before_the_refunds_close_landed_is_funded_whole_beside_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + 2 * kDay, secondStart = kStart + 3 * kDay, secondEnd = kStart + 33 * kDay;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  feed.serve(2, pageOf({entryOf(3, "period_recorded", kSecond, secondStart, secondEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  // The refund's Close waits out a missed attempt, so the re-subscription's Fund reaches the service first, which
  // funds its period as sent beside the grant still open there. The Close lands at the next pass, and nothing more is
  // owed.
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = true;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = false;
  ledgers.clock.now += 10'000;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(secondStart) + "-" + at(secondEnd) + " closed=-\ne2b8f0a4 " +
                                     at(kStart) + "-" + at(kEnd) + " closed=-\n");
  ledgers.passEvery(60'000, 2 * 60'000);

  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=" + at(refundAt) +
                                      "\n6a1d2c3b " + at(secondStart) + "-" + at(secondEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(secondStart) + "-" + at(secondEnd) + " closed=-\ne2b8f0a4 " +
                                     at(kStart) + "-" + at(kEnd) + " closed=" + at(refundAt) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) + " refunded=" + at(refundAt) +
                             " statement=c09a3ab3/2 owed=- answer=closed\n"
                             "6a1d2c3b account=3f6c2a1e " + at(secondStart) + "-" + at(secondEnd) +
                             " refunded=- statement=c09a3ab3/3 owed=- answer=funded\n");
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "close:unreachable", "fund:ok", "close:ok"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver owed code=unreachable",
                                                    "owe ok", "deliver funded code=ok", "deliver closed code=ok"}));
  CHECK(ledgers.reports.taken().empty());
}

TEST(pg_period_grants_a_restored_service_sent_the_fund_before_the_close_ends_with_the_period_whole) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + 2 * kDay, secondStart = kStart + 3 * kDay, secondEnd = kStart + 33 * kDay;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  feed.serve(2, pageOf({entryOf(3, "period_recorded", kSecond, secondStart, secondEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  // The service is restored from a backup taken once the bought period was funded, just after it takes the refund's
  // Close again at a day's check: it holds the bought period open and the re-subscription not at all. The
  // re-subscription's own day's check an hour on funds it again as sent, and the next day's Close closes the bought
  // period again.
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  const AiLedger::Backup backup = ledgers.ai->backup();
  ledgers.clock.now += kHour;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.duringStep = "close";
  ledgers.door.during = [&] { backup.restore(); };
  ledgers.passEvery(kHour, 25 * kHour);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(secondStart) + "-" + at(secondEnd) + " closed=-\ne2b8f0a4 " +
                                     at(kStart) + "-" + at(kEnd) + " closed=-\n");
  ledgers.passEvery(kHour, 25 * kHour);

  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=" + at(refundAt) +
                                      "\n6a1d2c3b " + at(secondStart) + "-" + at(secondEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(secondStart) + "-" + at(secondEnd) + " closed=-\ne2b8f0a4 " +
                                     at(kStart) + "-" + at(kEnd) + " closed=" + at(refundAt) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) + " refunded=" + at(refundAt) +
                             " statement=c09a3ab3/2 owed=- answer=closed\n"
                             "6a1d2c3b account=3f6c2a1e " + at(secondStart) + "-" + at(secondEnd) +
                             " refunded=- statement=c09a3ab3/3 owed=- answer=funded\n");
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "close:ok", "fund:ok", "close:ok", "fund:ok",
                                                         "close:ok", "fund:replay", "reopen:ok"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver closed code=ok",
                                                    "owe ok", "deliver funded code=ok", "deliver closed code=ok",
                                                    "deliver funded code=ok", "deliver closed code=ok",
                                                    "deliver funded code=ok"}));
  CHECK(ledgers.reports.taken().empty());
}

TEST(pg_period_grants_a_reversal_paged_while_the_refunds_close_is_in_flight_reopens_the_grant_at_the_next_pass) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + kDay + kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  feed.serve(2, pageOf({entryOf(3, "period_refund_reversed", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  ledgers.door.duringStep = "close";
  ledgers.door.during = [&] { CHECK(ledgers.follower.follow() == FollowStep::applied); };
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=" + at(refundAt) + "\n");
  ledgers.passEvery(60'000, 60'000);

  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) +
                             " refunded=- statement=c09a3ab3/3 owed=- answer=funded\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "owe ok",
                                                    "deliver moved code=ok", "deliver funded code=ok"}));
}

TEST(pg_period_grants_a_close_whose_answer_was_lost_and_a_reversal_after_it_reopen_the_grant) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + kDay + kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  feed.serve(2, pageOf({entryOf(3, "period_refund_reversed", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  ledgers.door.loseStep = "close";
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += 20'000;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);

  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "close:ok(lost)", "fund:replay", "reopen:ok"}));
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) +
                             " refunded=- statement=c09a3ab3/3 owed=- answer=funded\n");
}

TEST(pg_period_grants_a_fund_that_reached_the_service_after_its_close_found_nothing_is_closed_at_the_next_days_check) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + kDay + kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  Ledgers ledgers{feed};
  GrantLines lines;

  // The Fund is held on its way past the backend's wait; the refund's Close finds nothing there, and then the Fund lands.
  ledgers.door.holdStep = "fund";
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.land();
  ledgers.passEvery(kHour, 23 * kHour);
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  ledgers.passEvery(kHour, 2 * kHour);

  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:timeout(held)", "close:not_found", "fund:ok(landed)",
                                                         "close:ok"}));
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=" + at(refundAt) + "\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=" + at(refundAt) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) + " refunded=" + at(refundAt) +
                             " statement=c09a3ab3/2 owed=- answer=closed\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver owed code=timeout", "owe ok",
                                                    "deliver unchanged code=not_found", "deliver closed code=ok"}));
  CHECK(ledgers.reports.taken().empty());
}

TEST(pg_period_grants_the_same_refund_again_while_the_reversals_reopen_is_in_flight_closes_the_grant_at_the_next_pass) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + kDay + kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  feed.serve(2, pageOf({entryOf(3, "period_refund_reversed", kBought, kStart, kEnd)}));
  feed.serve(3, pageOf({entryOf(4, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  Ledgers ledgers{feed};

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  ledgers.door.duringStep = "reopen";
  ledgers.door.during = [&] { CHECK(ledgers.follower.follow() == FollowStep::applied); };
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  ledgers.passEvery(60'000, 60'000);

  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=" + at(refundAt) + "\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=" + at(refundAt) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) + " refunded=" + at(refundAt) +
                             " statement=c09a3ab3/4 owed=- answer=closed\n");
}

TEST(pg_period_grants_a_rebuild_that_lost_the_reversal_while_its_reopen_is_in_flight_closes_the_grant_again) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + kDay + kHour;
  const Json::Value recorded = entryOf(1, "period_recorded", kBought, kStart, kEnd);
  const Json::Value refunded = entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt));
  FakeFeed feed;
  feed.serve(0, pageOf({recorded}));
  feed.serve(1, pageOf({refunded}));
  feed.serve(2, pageOf({entryOf(3, "period_refund_reversed", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.clock.now += kHour;
  ledgers.door.duringStep = "reopen";
  ledgers.door.during = [&] {
    Json::Value empty = contractExample("feed.json", "caught_up")["body"];
    empty["latestSeq"] = 2;
    empty["epoch"] = kEpochB;
    feed.serve(3, empty);
    Json::Value restoredLedger = pageOf({recorded, refunded});
    restoredLedger["epoch"] = kEpochB;
    feed.serve(0, restoredLedger);
    CHECK(ledgers.follower.follow() == FollowStep::rebuilt);
  };
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(60'000, 60'000);

  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=" + at(refundAt) + "\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=" + at(refundAt) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) + " refunded=" + at(refundAt) +
                             " statement=5b0e7a52/2 owed=- answer=closed\n");
}

TEST(pg_period_grants_a_conflict_is_asked_again_each_day_as_a_line_and_funds_once_its_cause_is_gone) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  // The service holds the bought period's reference for another account, as an operator's Fund at its door naming the
  // wrong account would leave it; a day on, the operator restores the backup taken before it.
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;
  const AiLedger::Backup beforeTheMistake = ledgers.ai->backup();
  CHECK_EQ(ledgers.ai->fund(kBought, UserId{"9387ec65-ab17-4b8c-b145-fd0d622966db"}, kStart, kEnd).answer,
           std::string("ok"));
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(kHour, 25 * kHour);
  beforeTheMistake.restore();
  ledgers.passEvery(kHour, 25 * kHour);

  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) +
                             " refunded=- statement=c09a3ab3/1 owed=- answer=funded\n");
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:conflict", "fund:conflict", "fund:ok"}));
  // The conflict asked again a day on is a line, not a second warning.
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver conflict code=conflict", "deliver conflict code=conflict",
                                                    "deliver funded code=ok"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.grant.deliver conflict step=fund"}));
}

TEST(pg_period_grants_two_subscriptions_over_one_stretch_are_both_funded_in_the_service_through_their_refunds_and_a_reversal) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd),
                        entryOf(2, "period_recorded", kSecond, kStart, kEnd)}));
  feed.serve(2, pageOf({entryOf(3, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + 2 * kDay))}));
  feed.serve(3, pageOf({entryOf(4, "period_refund_reversed", kBought, kStart, kEnd)}));
  feed.serve(4, pageOf({entryOf(5, "period_refunded", kSecond, kStart, kEnd, Json::Int64(kStart + 3 * kDay))}));
  Ledgers ledgers{feed};
  ledgers.door.down = true;
  for (int page = 0; page < 3; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = false;
  ledgers.passEvery(kHour, 2 * kHour);
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(kHour, 49 * kHour);

  // The backend's ledger funds only the one recorded first, and the second's refund finds no grant there; the service
  // holds both, each closed or open as its own refund and reversal leave it.
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(kStart) + "-" + at(kEnd) + " closed=" + at(kStart + 3 * kDay) +
                                     "\ne2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  CHECK_EQ(rowsAsText(), "6a1d2c3b account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) + " refunded=" + at(kStart + 3 * kDay) +
                             " statement=c09a3ab3/5 owed=- answer=closed\n"
                             "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) +
                             " refunded=- statement=c09a3ab3/4 owed=- answer=funded\n");
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.fund conflict event=period_recorded"}));
}

TEST(pg_period_grants_an_erasure_closes_the_accounts_grants_in_the_service_and_then_keeps_nothing_of_them) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long refundAt = kStart + kDay + kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd),
                        entryOf(2, "period_recorded", kSecond, kEnd, kEnd + 31 * kDay)}));
  feed.serve(2, pageOf({entryOf(3, "period_refunded", kBought, kStart, kEnd, Json::Int64(refundAt))}));
  Ledgers ledgers{feed};
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.door.down = true;
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  eraseTheAccount();
  // The trigger stamps the erasure with the database's clock; the scenario runs on its own, an hour before the refund.
  const long long erasedAt = static_cast<long long>(ledgers.clock.now);
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE period_grants SET erased_at_ms = $1, owed_since_ms = $1 WHERE erased_at_ms IS NOT NULL",
             pqxx::params{erasedAt});
    txn.commit();
  }
  ledgers.door.down = false;
  ledgers.passEvery(kHour, 2 * kHour);

  CHECK_EQ(rowsAsText(), std::string());
  REQUIRE_EQ(ledgers.ai->grants().size(), std::size_t{2});
  CHECK(erasedAt < refundAt);
  for (const auto& [id, grant] : ledgers.ai->grants()) CHECK(grant.closedAt.has_value() && *grant.closedAt == erasedAt);
}

TEST(pg_period_grants_an_erasure_while_the_fund_is_in_flight_closes_what_the_fund_opened) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;
  ledgers.door.duringStep = "fund";
  ledgers.door.during = [] { eraseTheAccount(); };
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(60'000, 60'000);

  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "close:ok"}));
  CHECK_EQ(rowsAsText(), std::string());
  CHECK(ledgers.ai->grants().at(kBought).closedAt.has_value());
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver moved code=ok", "deliver closed code=ok"}));
}

TEST(pg_period_grants_a_page_holding_the_grant_leaves_it_to_the_next_pass_with_a_line_and_no_issue) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;
  CHECK(ledgers.follower.follow() == FollowStep::applied);
  const auto page = ledgers.copy.begin(FeedCursor{"c09a3ab3-2732-4415-ba88-825ff868cf13", 2}, false);
  for (const FeedEntry& entry :
       FeedPage{pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + kDay))})}.entries)
    ledgers.recorder.consume(*page, entry);
  const auto began = std::chrono::steady_clock::now();
  ledgers.sweep.pass();
  CHECK(std::chrono::steady_clock::now() - began < std::chrono::seconds(4));
  page->commit();
  ledgers.sweep.pass();

  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver held code=held", "owe ok",
                                                    "deliver unchanged code=not_found"}));
  CHECK(ledgers.reports.taken().empty());
  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"close:not_found"}));
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=1796378400000 "
                         "statement=c09a3ab3/2 owed=- answer=unchanged\n");
  CHECK_EQ(ledgers.ai->asText(), std::string());
}

// A renewal charged three hours before the period it renews ends; that period refunded an hour before its end, and the
// renewal refunded at an instant before that, learned after it. Both reversals, in either order, reopen both grants in
// both ledgers: the service holds the renewal as sent, the backend's ledger from the end of the period it renews.
TEST(pg_period_grants_two_refunds_out_of_order_reversed_earlier_period_first_reopen_both_grants_in_both_ledgers) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long renewed = kEnd - 3 * kHour, renewalEnd = kEnd + 31 * kDay;
  const long long earlierRefund = kEnd - kHour, renewalRefund = kEnd - 2 * kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_recorded", kSecond, renewed, renewalEnd)}));
  feed.serve(2, pageOf({entryOf(3, "period_refunded", kBought, kStart, kEnd, Json::Int64(earlierRefund))}));
  feed.serve(3, pageOf({entryOf(4, "period_refunded", kSecond, renewed, renewalEnd, Json::Int64(renewalRefund))}));
  feed.serve(4, pageOf({entryOf(5, "period_refund_reversed", kBought, kStart, kEnd)}));
  feed.serve(5, pageOf({entryOf(6, "period_refund_reversed", kSecond, renewed, renewalEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  for (int page = 0; page < 3; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=-\ne2b8f0a4 " + at(kStart) +
                                     "-" + at(kEnd) + " closed=" + at(earlierRefund) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=" + at(renewalRefund) +
                                     "\ne2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=" + at(earlierRefund) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=" + at(renewalRefund) +
                                     "\ne2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=-\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(kHour, 25 * kHour);

  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "fund:ok", "close:ok", "close:ok", "fund:replay",
                                                         "reopen:ok", "fund:replay", "reopen:ok", "fund:replay",
                                                         "reopen:ok", "fund:replay", "reopen:ok"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver funded code=ok",
                                                    "owe ok", "deliver closed code=ok", "owe ok", "deliver closed code=ok",
                                                    "owe ok", "deliver funded code=ok", "owe ok", "deliver funded code=ok",
                                                    "deliver funded code=ok", "deliver funded code=ok"}));
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) +
                             " refunded=- statement=c09a3ab3/5 owed=- answer=funded\n"
                             "6a1d2c3b account=3f6c2a1e " + at(renewed) + "-" + at(renewalEnd) +
                             " refunded=- statement=c09a3ab3/6 owed=- answer=funded\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=-\n6a1d2c3b " +
                                      at(kEnd) + "-" + at(renewalEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=-\ne2b8f0a4 " + at(kStart) +
                                     "-" + at(kEnd) + " closed=-\n");
  CHECK(ledgers.reports.taken().empty());
}

// The same refunds, the renewal's reversal paged first.
TEST(pg_period_grants_two_refunds_out_of_order_reversed_renewal_first_reopen_both_grants_in_both_ledgers) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  const long long renewed = kEnd - 3 * kHour, renewalEnd = kEnd + 31 * kDay;
  const long long earlierRefund = kEnd - kHour, renewalRefund = kEnd - 2 * kHour;
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_recorded", kSecond, renewed, renewalEnd)}));
  feed.serve(2, pageOf({entryOf(3, "period_refunded", kBought, kStart, kEnd, Json::Int64(earlierRefund))}));
  feed.serve(3, pageOf({entryOf(4, "period_refunded", kSecond, renewed, renewalEnd, Json::Int64(renewalRefund))}));
  feed.serve(4, pageOf({entryOf(5, "period_refund_reversed", kSecond, renewed, renewalEnd)}));
  feed.serve(5, pageOf({entryOf(6, "period_refund_reversed", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  for (int page = 0; page < 4; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=" + at(renewalRefund) +
                                     "\ne2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " closed=" + at(earlierRefund) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=-\ne2b8f0a4 " + at(kStart) +
                                     "-" + at(kEnd) + " closed=" + at(earlierRefund) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.passEvery(kHour, 25 * kHour);

  CHECK_EQ(ledgers.door.calls, (std::vector<std::string>{"fund:ok", "fund:ok", "close:ok", "close:ok", "fund:replay",
                                                         "reopen:ok", "fund:replay", "reopen:ok", "fund:replay",
                                                         "reopen:ok", "fund:replay", "reopen:ok"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded code=ok", "owe ok", "deliver funded code=ok",
                                                    "owe ok", "deliver closed code=ok", "owe ok", "deliver closed code=ok",
                                                    "owe ok", "deliver funded code=ok", "owe ok", "deliver funded code=ok",
                                                    "deliver funded code=ok", "deliver funded code=ok"}));
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e " + at(kStart) + "-" + at(kEnd) +
                             " refunded=- statement=c09a3ab3/6 owed=- answer=funded\n"
                             "6a1d2c3b account=3f6c2a1e " + at(renewed) + "-" + at(renewalEnd) +
                             " refunded=- statement=c09a3ab3/5 owed=- answer=funded\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 " + at(kStart) + "-" + at(kEnd) + " amount=7000000000 closed=-\n6a1d2c3b " +
                                      at(kEnd) + "-" + at(renewalEnd) + " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai->asText(), "6a1d2c3b " + at(renewed) + "-" + at(renewalEnd) + " closed=-\ne2b8f0a4 " + at(kStart) +
                                     "-" + at(kEnd) + " closed=-\n");
  CHECK(ledgers.reports.taken().empty());
}

// The model of the AI service's grants door against the service's own vectors: from each sequence's stored rows, every
// operation answers as the sequence says, and the rows end as it lists them, by account and then reference.
TEST(pg_period_grants_the_model_of_the_ai_service_answers_every_shared_grant_sequence_and_ends_with_its_rows) {
  std::ifstream file(WM_AI_GRANTS_ALLOCATION);
  std::stringstream text;
  text << file.rdbuf();
  const std::optional<Json::Value> vectors = parseWhole(text.str());
  REQUIRE(vectors.has_value());
  REQUIRE((*vectors)["sequences"].size() > 0u);
  const auto row = [](const std::string& reference, const AiLedger::Grant& grant) {
    return grant.account + " " + reference + " requested=" +
           (grant.requestedStart ? std::to_string(*grant.requestedStart) : std::string("-")) + " " +
           std::to_string(grant.start) + "-" + std::to_string(grant.end) + " closed=" +
           (grant.closedAt ? std::to_string(*grant.closedAt) : std::string("-")) + "\n";
  };
  const auto grantOf = [](const Json::Value& stored) {
    return AiLedger::Grant{stored["accountId"].asString(),
                           stored["requestedStart"].isNull() ? std::nullopt
                                                             : std::optional{stored["requestedStart"].asInt64()},
                           stored["period"]["start"].asInt64(), stored["period"]["end"].asInt64(),
                           stored["closedAt"].isNull() ? std::nullopt : std::optional{stored["closedAt"].asInt64()}};
  };
  for (const Json::Value& sequence : (*vectors)["sequences"]) {
    const std::string name = sequence["name"].asString();
    ModelAiLedger ledger;
    for (const Json::Value& stored : sequence["stored"]) ledger.held.emplace(stored["reference"].asString(), grantOf(stored));
    std::string answered;
    std::string expected;
    for (const Json::Value& operation : sequence["operations"]) {
      const std::string kind = operation["operation"].asString();
      const std::string reference = operation["reference"].asString();
      const GrantAnswer answer =
          kind == "fund" ? ledger.fund(reference, UserId{operation["accountId"].asString()},
                                       operation["period"]["start"].asInt64(), operation["period"]["end"].asInt64())
          : kind == "close" ? ledger.close(reference, operation["closedAt"].asInt64())
                            : ledger.reopen(reference);
      answered += name + " " + kind + " " + reference + " " + answer.answer + "\n";
      expected += name + " " + kind + " " + reference + " " + operation["answer"].asString() + "\n";
    }
    CHECK_EQ(answered, expected);
    std::vector<std::string> rows;
    for (const auto& [reference, grant] : ledger.held) rows.push_back(row(reference, grant));
    std::sort(rows.begin(), rows.end());
    std::string ended = name + "\n";
    for (const std::string& each : rows) ended += each;
    std::string listed = name + "\n";
    for (const Json::Value& grant : sequence["grants"]) listed += row(grant["reference"].asString(), grantOf(grant));
    CHECK_EQ(ended, listed);
  }
}

#include "platform/subscriptions/PgPeriodGrants.h"

#include "platform/adapters/postgres/PgAiBudgetRepository.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgSweepMutex.h"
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
#include <map>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

// Opt-in integration cases: a live Postgres built by db/schema.sql and WM_PG_TEST set (RUNNING.md §7); otherwise each
// reports skip. The follower reads the golden pages of packages/api-contract/subscriptions/feed.json, or pages made of
// their entries, into the copy, the backend's AI ledger and period_grants, and the grant sweep brings a model of the AI
// service's ledger (ai-service.md §5.5) to what period_grants holds.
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
      "SELECT left(period_id::text, 8), left(account_id::text, 8), period_start_ms, period_end_ms, "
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

// The AI service's ledger as ai-service.md §5.5 and its decisions decide grants: Fund replays only the same account and
// period and conflicts with any other under the reference or any grant of the account it overlaps up to its close;
// Close keeps the earliest close; Reopen conflicts where the whole period overlaps another grant. `down` is a service
// that does not answer.
struct ModelAiLedger : AiGrantDoor {
  struct Grant {
    std::string account;
    std::int64_t start = 0;
    std::int64_t end = 0;
    std::optional<std::int64_t> closedAt;
  };
  std::map<std::string, Grant> grants;
  bool down = false;
  int calls = 0;

  static bool overlaps(const Grant& grant, std::int64_t start, std::int64_t end) {
    const std::int64_t until = std::min(grant.end, grant.closedAt.value_or(grant.end));
    return grant.start < until && grant.start < end && start < until;
  }
  GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t start, std::int64_t end) override {
    ++calls;
    if (down) return {GrantAnswer::Outcome::unanswered, "unreachable"};
    if (const auto held = grants.find(reference); held != grants.end()) {
      const bool same = held->second.account == account.str() && held->second.start == start && held->second.end == end;
      return same ? GrantAnswer{GrantAnswer::Outcome::replay, "replay"} : GrantAnswer{GrantAnswer::Outcome::conflict, "conflict"};
    }
    for (const auto& [id, grant] : grants)
      if (grant.account == account.str() && overlaps(grant, start, end)) return {GrantAnswer::Outcome::conflict, "conflict"};
    grants.emplace(reference, Grant{account.str(), start, end, std::nullopt});
    return {GrantAnswer::Outcome::ok, "ok"};
  }
  GrantAnswer close(const std::string& reference, std::int64_t closedAt) override {
    ++calls;
    if (down) return {GrantAnswer::Outcome::unanswered, "unreachable"};
    const auto held = grants.find(reference);
    if (held == grants.end()) return {GrantAnswer::Outcome::notFound, "not_found"};
    held->second.closedAt = std::min({held->second.end, held->second.closedAt.value_or(held->second.end), closedAt});
    return {GrantAnswer::Outcome::ok, "ok"};
  }
  GrantAnswer reopen(const std::string& reference) override {
    ++calls;
    if (down) return {GrantAnswer::Outcome::unanswered, "unreachable"};
    const auto held = grants.find(reference);
    if (held == grants.end()) return {GrantAnswer::Outcome::notFound, "not_found"};
    for (const auto& [id, grant] : grants)
      if (id != reference && grant.account == held->second.account && overlaps(grant, held->second.start, held->second.end))
        return {GrantAnswer::Outcome::conflict, "conflict"};
    held->second.closedAt = std::nullopt;
    return {GrantAnswer::Outcome::ok, "ok"};
  }

  std::string asText() const {
    std::string text;
    for (const auto& [id, grant] : grants)
      text += id.substr(0, 8) + " " + std::to_string(grant.start) + "-" + std::to_string(grant.end) + " closed=" +
              (grant.closedAt ? std::to_string(*grant.closedAt) : std::string("-")) + "\n";
    return text;
  }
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
// them bringing the model of the AI service's ledger along; `further` runs after the recorder in each page, and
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
        sweep{grants, ai, lock, clock}, follower{feed, copy, withOurs(std::move(further)), reports} {}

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

  FakeClock clock;
  Reports reports;
  int asked = 0;
  ModelAiLedger ai;
  PgEntitlementCopy copy;
  PgAiBudgetRepository repository;
  AiBudgetService budgets;
  PeriodFunding funding;
  PgPeriodGrants grants;
  GrantRecorder recorder;
  PgSweepMutex lock;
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
      "owe ok", "deliver funded", "owe ok", "deliver funded", "owe ok", "owe ok", "deliver closed", "deliver funded",
      "owe ok", "deliver funded", "owe ok", "owe ok"}));
  CHECK_EQ(ledgers.ai.asText(), "4c7a19e3 1798970400000-1801648800000 closed=-\n"
                                "8f04068f 1796472000000-1799150400000 closed=1797780600000\n"
                                "d9aaabda 1803304800000-1805724000000 closed=-\n"
                                "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(ledgers.asked, 6);

  // The same ledger restored whole under a new epoch is read again as one page: each grant is brought to the new epoch,
  // and nothing is owed, so the sweep asks the service nothing.
  for (const char* name : {"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble",
                           "older_period_refunded", "account_erased", "caught_up"})
    feed.serve(contractExample("feed.json", name)["request"]["after"].asUInt64(), restored(name, 27));
  const int called = ledgers.ai.calls;
  CHECK(ledgers.followAndDeliver() == FollowStep::rebuilt);
  CHECK_EQ(rowsAsText(), underEpoch(kGolden, "2dd74022"));
  CHECK_EQ(ledgers.ai.calls, called);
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
  CHECK_EQ(ledgers.ai.calls, called);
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
  CHECK(lines.taken().empty());
  CHECK_EQ(ledgers.asked, 0);
  CHECK_EQ(ledgers.ai.calls, 0);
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
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "owe ok", "owe ok"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"error subscription.follow failed"}));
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
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe failed"}));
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
  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=" + std::to_string(refundedAt) + "\n");
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded", "owe ok", "deliver closed", "owe ok",
                                                    "deliver funded"}));

  CHECK(ledgers.follower.follow() == FollowStep::applied);
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/3 owed=- answer=funded\n"
           "6a1d2c3b account=3f6c2a1e 1798970400000-1801648800000 refunded=- statement=c09a3ab3/6 owed=0 answer=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "owe ok", "owe ok"}));
  ledgers.sweep.pass();
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"deliver funded"}));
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
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe no_account", "owe ok", "owe conflict"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.grant.owe conflict event=period_recorded",
                                                              "warning subscription.fund conflict event=period_recorded"}));
}

TEST(pg_period_grants_an_erasure_takes_the_accounts_grants_and_a_page_holding_the_account_never_deadlocks_with_it) {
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
  CHECK_EQ(rowsAsText(), std::string());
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

  // An attempt is written only where the row still holds the statement it delivered.
  PeriodGrant stale = ledgers.grants.settledBefore(now, now, 1).front();
  stale.statement.seq = 1;
  CHECK_FALSE(ledgers.grants.attempted(stale.afterAttempt(now, OwedPace{})));
  CHECK(ledgers.grants.due(now + 3'600'000, 20).empty());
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
  CHECK_EQ(ledgers.ai.calls, 0);
  ledgers.sweep.pass();
  CHECK_EQ(ledgers.ai.calls, 1);
}

// Where the two ledgers decide alike and where they differ (ai-service.md R-16): both funded by the same pages.
TEST(pg_period_grants_a_renewal_dated_inside_the_period_it_renews_funds_the_rest_here_and_is_a_conflict_there) {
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

  // Until the AI service funds the rest of such a period, a paying person holds no grant there for it: a warning says so.
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=-\n"
                                  "6a1d2c3b 1798970400000-" + std::to_string(kEnd + 31 * kDay) +
                                  " amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(rowsAsText(),
           "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=- statement=c09a3ab3/1 owed=- answer=funded\n"
           "6a1d2c3b account=3f6c2a1e " + std::to_string(charged) + "-" + std::to_string(kEnd + 31 * kDay) +
           " refunded=- statement=c09a3ab3/2 owed=- answer=conflict\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded", "owe ok", "deliver conflict code=fund"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.grant.deliver conflict step=fund"}));
}

TEST(pg_period_grants_a_second_subscription_over_the_same_stretch_is_a_conflict_in_both_ledgers) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd),
                        entryOf(2, "period_recorded", kSecond, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);

  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=-\n");
  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "owe ok", "deliver funded", "deliver conflict code=fund"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{"warning subscription.fund conflict event=period_recorded",
                                                              "warning subscription.grant.deliver conflict step=fund"}));
}

TEST(pg_period_grants_a_period_recorded_and_refunded_while_the_service_is_down_is_never_funded_there) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  feed.serve(1, pageOf({entryOf(2, "period_refunded", kBought, kStart, kEnd, Json::Int64(kStart + 2 * kDay))}));
  Ledgers ledgers{feed};
  GrantLines lines;
  ledgers.ai.down = true;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.ai.down = false;
  ledgers.clock.now += 60'000;
  ledgers.sweep.pass();

  // Funded and closed here, with what was spent before the refund kept; never funded there.
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=" +
                                      std::to_string(kStart + 2 * kDay) + "\n");
  CHECK_EQ(ledgers.ai.asText(), std::string());
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=" +
                             std::to_string(kStart + 2 * kDay) + " statement=c09a3ab3/2 owed=- answer=unchanged\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver owed code=unreachable", "owe ok",
                                                    "deliver owed code=unreachable", "deliver unchanged"}));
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
  ledgers.ai.down = true;
  for (int page = 0; page < 3; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.ai.down = false;
  ledgers.clock.now += 3'600'000;
  ledgers.sweep.pass();

  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=" + std::to_string(kStart + 5 * kDay) + "\n");
  CHECK_EQ(backendGrantsAsText(), "e2b8f0a4 1796292000000-1798970400000 amount=7000000000 closed=" +
                                      std::to_string(kStart + 5 * kDay) + "\n");
  CHECK_EQ(rowsAsText(), "e2b8f0a4 account=3f6c2a1e 1796292000000-1798970400000 refunded=" +
                             std::to_string(kStart + 5 * kDay) + " statement=c09a3ab3/4 owed=- answer=closed\n");
}

TEST(pg_period_grants_a_reversal_that_would_overlap_a_later_grant_is_a_conflict_in_both_ledgers) {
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

  for (int page = 0; page < 4; ++page) CHECK(ledgers.followAndDeliver() == FollowStep::applied);

  CHECK_EQ(ledgers.ai.asText(), "1c2d3e4f " + std::to_string(kStart + 2 * kDay) + "-1798970400000 closed=-\n"
                                "e2b8f0a4 1796292000000-1798970400000 closed=" + std::to_string(kStart + kDay) + "\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded", "owe ok", "deliver closed", "owe ok",
                                                    "deliver funded", "owe ok", "deliver conflict code=reopen"}));
  CHECK_EQ(ledgers.reports.taken(), (std::vector<std::string>{
      "warning subscription.refund conflict event=period_refund_reversed",
      "warning subscription.grant.deliver conflict step=reopen"}));
}

TEST(pg_period_grants_a_grant_the_services_ledger_lost_to_a_restore_is_funded_again_a_day_on) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger();
  FakeFeed feed;
  feed.serve(0, pageOf({entryOf(1, "period_recorded", kBought, kStart, kEnd)}));
  Ledgers ledgers{feed};
  GrantLines lines;

  CHECK(ledgers.followAndDeliver() == FollowStep::applied);
  ledgers.ai.grants.clear();
  ledgers.clock.now += 23 * 3'600'000;
  ledgers.sweep.pass();
  CHECK_EQ(ledgers.ai.asText(), std::string());
  ledgers.clock.now += 3'600'000;
  ledgers.sweep.pass();

  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owe ok", "deliver funded", "deliver funded"}));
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
  CHECK_EQ(ledgers.ai.asText(), "e2b8f0a4 1796292000000-1798970400000 closed=-\n");
}

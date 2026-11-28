#include "platform/subscriptions/GrantSweep.h"

#include "platform/application/WriteObservation.h"
#include "test/testing.h"

#include <algorithm>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <tuple>
#include <utility>
#include <vector>

// The grant sweep over fakes of the store, the AI service's grants door and the fleet lock, on a clock the test moves.
// The Postgres store under it is PgPeriodGrantsTest's.
using namespace wm;
using namespace wm::subscriptions;

namespace {
constexpr std::int64_t kMinute = 60'000;
constexpr std::int64_t kNow = 1'800'000'000'000;
constexpr std::int64_t kDay = 86'400'000;
constexpr const char* kAccount = "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61";
constexpr const char* kSecret = "funding-secret-not-to-be-logged-00";

struct FakeClock : Clock {
  std::uint64_t now = kNow;
  std::uint64_t nowMs() override { return now; }
  std::int64_t at() const { return static_cast<std::int64_t>(now); }
};

// period_grants held in memory, read as Postgres reads it: owed and due, or settled funded or closed long enough ago with
// the period still running, the earliest period first. An attempt is written only where the row still holds the
// statement it delivered.
struct FakeGrants : PeriodGrants {
  std::map<std::string, PeriodGrant> rows;
  bool attemptFails = false;

  std::optional<PeriodGrant> find(PageTxn&, const std::string&) override { throw std::logic_error("the page's"); }
  void write(PageTxn&, const PeriodGrant&) override { throw std::logic_error("the page's"); }

  std::vector<PeriodGrant> due(std::int64_t nowMs, int limit) override {
    return ordered([&](const PeriodGrant& grant) { return grant.owed && grant.owed->dueAt(nowMs); }, limit);
  }
  std::vector<PeriodGrant> settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) override {
    return ordered([&](const PeriodGrant& grant) {
      return !grant.owed && grant.settled && grant.settled->atMs <= settledByMs && grant.endMs > nowMs &&
             (grant.settled->answer == Settled::funded || grant.settled->answer == Settled::closed);
    }, limit);
  }
  bool attempted(const PeriodGrant& grant) override {
    if (attemptFails) throw std::runtime_error("the store is down");
    PeriodGrant& row = rows.at(grant.periodId);
    if (row.statement != grant.statement) return false;
    row = grant;
    return true;
  }

  std::vector<PeriodGrant> ordered(const std::function<bool(const PeriodGrant&)>& keep, int limit) const {
    std::vector<PeriodGrant> found;
    for (const auto& [id, grant] : rows)
      if (keep(grant)) found.push_back(grant);
    std::sort(found.begin(), found.end(), [](const PeriodGrant& a, const PeriodGrant& b) {
      return std::tuple{a.startMs, a.statement.seq, a.periodId} < std::tuple{b.startMs, b.statement.seq, b.periodId};
    });
    if (static_cast<int>(found.size()) > limit) found.erase(found.begin() + limit, found.end());
    return found;
  }
};

// The grants door, answering each call with the next answer queued and remembering what it was asked; `onCall` runs
// before each answer, as a page committing while the call is in flight.
struct FakeDoor : AiGrantDoor {
  std::deque<GrantAnswer> answers;
  std::vector<std::string> asked;
  std::function<void()> onCall;

  GrantAnswer next(std::string call) {
    asked.push_back(std::move(call));
    if (onCall) onCall();
    GrantAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
  GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t startMs, std::int64_t endMs) override {
    return next("fund " + reference + " " + account.str().substr(0, 8) + " " + std::to_string(startMs) + "-" +
                std::to_string(endMs));
  }
  GrantAnswer close(const std::string& reference, std::int64_t closedAtMs) override {
    return next("close " + reference + " " + std::to_string(closedAtMs));
  }
  GrantAnswer reopen(const std::string& reference) override { return next("reopen " + reference); }
};

struct FakeLock : SweepMutex {
  bool heldElsewhere = false;
  bool underSweepLock(const std::function<void()>& pass) override {
    if (heldElsewhere) return false;
    pass();
    return true;
  }
};

// Every report filed, as operation, outcome and tags.
struct Reports : FailureReporter {
  std::mutex mutex;
  std::vector<std::string> told;
  void report(const std::string& kind, const std::string& where, const std::string&) override {
    std::lock_guard lock{mutex};
    told.push_back(kind + " " + where);
  }
  void reportWrite(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                   const std::string&, const std::string&) override {
    std::lock_guard lock{mutex};
    told.push_back("error " + operation + " " + outcome);
  }
  void reportFailure(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                     const std::string&, const std::map<std::string, std::string>& tags) override {
    std::lock_guard lock{mutex};
    told.push_back("error " + operation + " " + outcome + tagged(tags));
  }
  void reportWarning(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                     const std::string&, const std::map<std::string, std::string>& tags) override {
    std::lock_guard lock{mutex};
    told.push_back("warning " + operation + " " + outcome + tagged(tags));
  }
  static std::string tagged(const std::map<std::string, std::string>& tags) {
    std::string text;
    for (const auto& [name, value] : tags) text += " " + name + "=" + value;
    return text;
  }
};

// Every `subscription.grant.deliver` line as outcome/level and its code, and every line whole as the sink saw it, with
// the reports filed meanwhile.
class DeliverLines {
public:
  DeliverLines() : reports_(std::make_shared<Reports>()) {
    installWriteReporter(reports_);
    installWriteSink([this](const WriteCompletion& line) {
      std::lock_guard lock{mutex_};
      whole_.push_back(writeCompletionJson(line));
      if (line.operation != "subscription.grant.deliver") return;
      const char* level = line.severity == WriteSeverity::error  ? "error"
                          : line.severity == WriteSeverity::warn ? "warn"
                          : line.severity == WriteSeverity::info ? "info"
                                                                 : "debug";
      lines_.push_back(line.outcome + "/" + level + (line.code.empty() ? "" : " code=" + line.code));
    });
  }
  ~DeliverLines() {
    installWriteSink({});
    installWriteReporter(nullptr);
  }

  std::vector<std::string> taken() {
    std::lock_guard lock{mutex_};
    return std::exchange(lines_, {});
  }
  std::vector<std::string> whole() {
    std::lock_guard lock{mutex_};
    return whole_;
  }
  std::vector<std::string> reports() {
    std::lock_guard lock{reports_->mutex};
    return std::exchange(reports_->told, {});
  }

private:
  std::mutex mutex_;
  std::vector<std::string> lines_;
  std::vector<std::string> whole_;
  std::shared_ptr<Reports> reports_;
};

GrantAnswer said(GrantAnswer::Outcome outcome, const char* word) { return GrantAnswer{outcome, word}; }

// A grant of the account over a month from `start`, wanted in force or refunded at `refundedAt`, brought to the
// statement at `seq`, owed as `owed` says and settled as `settled` says.
PeriodGrant grantOf(const char* periodId, std::int64_t start, std::optional<std::int64_t> refundedAt, Seq seq,
                    std::optional<Owed> owed, std::optional<Settlement> settled = std::nullopt) {
  return PeriodGrant{periodId, UserId{kAccount}, start, start + 30 * kDay, refundedAt, PeriodStatement{"epoch-a", seq},
                     owed, settled};
}

void hold(FakeGrants& grants, const PeriodGrant& grant) { grants.rows.insert_or_assign(grant.periodId, grant); }

using Outcome = GrantAnswer::Outcome;
}

TEST(grant_sweep_brings_each_grant_to_what_its_answer_settles_and_reopens_one_the_service_funded_before) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-new", kNow - 3 * kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-funded-before", kNow - 2 * kDay, std::nullopt, 4, Owed{kNow}));
  hold(grants, grantOf("c-overlapping", kNow - kDay, std::nullopt, 5, Owed{kNow}));
  hold(grants, grantOf("d-refunded", kNow, kNow + kDay, 6, Owed{kNow}));
  hold(grants, grantOf("e-refunded-unknown", kNow + kDay, kNow + 40 * kDay, 7, Owed{kNow}));
  hold(grants, grantOf("f-reopened-into-another", kNow + 2 * kDay, std::nullopt, 8, Owed{kNow}));
  door.answers = {said(Outcome::ok, "ok"),           said(Outcome::replay, "replay"),   said(Outcome::ok, "ok"),
                  said(Outcome::conflict, "conflict"), said(Outcome::ok, "ok"),       said(Outcome::notFound, "not_found"),
                  said(Outcome::replay, "replay"),   said(Outcome::conflict, "conflict")};
  GrantSweep sweep{grants, door, lock, clock};

  clock.now += 1000;
  sweep.pass();

  // A refund after the period's end closes it at its end.
  CHECK_EQ(door.asked, (std::vector<std::string>{
      "fund a-new 3f6c2a1e 1799740800000-1802332800000",
      "fund b-funded-before 3f6c2a1e 1799827200000-1802419200000", "reopen b-funded-before",
      "fund c-overlapping 3f6c2a1e 1799913600000-1802505600000",
      "close d-refunded 1800086400000",
      "close e-refunded-unknown 1802678400000",
      "fund f-reopened-into-another 3f6c2a1e 1800172800000-1802764800000", "reopen f-reopened-into-another"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"funded/info", "funded/info", "conflict/warn code=fund",
                                                    "closed/info", "unchanged/info", "conflict/warn code=reopen"}));
  const std::int64_t at = clock.at();
  CHECK(grants.rows.at("a-new") == grantOf("a-new", kNow - 3 * kDay, std::nullopt, 3, std::nullopt,
                                            Settlement{Settled::funded, at, std::nullopt}));
  CHECK(grants.rows.at("c-overlapping").settled == (Settlement{Settled::conflict, at, std::nullopt}));
  CHECK(grants.rows.at("d-refunded").settled == (Settlement{Settled::closed, at, kNow + kDay}));
  CHECK(grants.rows.at("e-refunded-unknown").settled == (Settlement{Settled::unchanged, at, kNow + 40 * kDay}));
  for (const auto& [id, grant] : grants.rows) CHECK(!grant.owed);
  CHECK_EQ(lines.reports(), (std::vector<std::string>{"warning subscription.grant.deliver conflict step=fund",
                                                      "warning subscription.grant.deliver conflict step=reopen"}));
}

TEST(grant_sweep_a_grant_the_service_gave_no_answer_for_stays_owed_waits_a_doubled_time_and_ends_the_pass) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-first", kNow - 2 * kDay, std::nullopt, 3, Owed{kNow, 2, kNow, std::nullopt}));
  hold(grants, grantOf("b-behind-it", kNow - kDay, std::nullopt, 4, Owed{kNow}));
  door.answers = {said(Outcome::unanswered, "timeout")};
  GrantSweep sweep{grants, door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked.size(), std::size_t{1});
  CHECK(grants.rows.at("a-first").owed == (Owed{kNow, 3, kNow + 4 * kMinute, std::nullopt}));
  CHECK(grants.rows.at("b-behind-it").owed == (Owed{kNow}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owed/warn code=timeout"}));
  CHECK(lines.reports().empty());
}

TEST(grant_sweep_a_request_the_door_refused_stays_owed_and_the_pass_goes_on) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-refused", kNow - 2 * kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-a-word-out-of-place", kNow - kDay, kNow, 4, Owed{kNow}));
  hold(grants, grantOf("c-behind-them", kNow, std::nullopt, 5, Owed{kNow}));
  // A close answered `replay`, which the door never answers a close, is a grant left owed like a refusal.
  door.answers = {said(Outcome::refused, "400"), said(Outcome::replay, "replay"), said(Outcome::ok, "ok")};
  GrantSweep sweep{grants, door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked.size(), std::size_t{3});
  CHECK(grants.rows.at("a-refused").owed == (Owed{kNow, 1, kNow + kMinute, std::nullopt}));
  CHECK(grants.rows.at("b-a-word-out-of-place").owed == (Owed{kNow, 1, kNow + kMinute, std::nullopt}));
  CHECK(!grants.rows.at("c-behind-them").owed);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owed/warn code=400", "owed/warn code=replay", "funded/info"}));
}

TEST(grant_sweep_an_owed_grant_is_reported_once_owed_five_minutes_then_hourly_tagged_with_its_answer_and_attempt) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-owed", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  GrantSweep sweep{grants, door, lock, clock};

  // Attempts at 0, 1, 3, 7, 15, 31, 63, 123 and 183 minutes owed: reported at 7, then 123 and 183.
  std::vector<std::string> reported;
  for (int attempt = 0; attempt < 9; ++attempt) {
    door.answers = {said(Outcome::unanswered, "unreachable")};
    sweep.pass();
    for (const std::string& report : lines.reports())
      reported.push_back(std::to_string((clock.at() - kNow) / kMinute) + " " + report);
    clock.now = static_cast<std::uint64_t>(*grants.rows.at("a-owed").owed->nextAttemptMs);
  }

  CHECK_EQ(reported, (std::vector<std::string>{
      "7 error subscription.grant.deliver owed attempt=4 code=unreachable",
      "123 error subscription.grant.deliver owed attempt=8 code=unreachable",
      "183 error subscription.grant.deliver owed attempt=9 code=unreachable"}));
  CHECK_EQ(lines.taken().size(), std::size_t{9});
}

TEST(grant_sweep_an_answer_for_a_statement_a_page_moved_past_mid_attempt_is_not_written_and_the_grant_stays_owed) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-refunded-meanwhile", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-moved-while-unanswered", kNow, std::nullopt, 4, Owed{kNow}));
  // The refund's page commits while the fund is in flight: the grant now wants a close, owed from then.
  const PeriodGrant refunded = grantOf("a-refunded-meanwhile", kNow - kDay, kNow + 1, 9, Owed{kNow + 1});
  const PeriodGrant restated = grantOf("b-moved-while-unanswered", kNow, std::nullopt, 10, Owed{kNow});
  int calls = 0;
  door.onCall = [&] {
    if (++calls == 1) hold(grants, refunded);
    if (calls == 2) hold(grants, restated);
  };
  door.answers = {said(Outcome::ok, "ok"), said(Outcome::unanswered, "503")};
  GrantSweep sweep{grants, door, lock, clock};

  sweep.pass();

  CHECK(grants.rows.at("a-refunded-meanwhile") == refunded);
  CHECK(grants.rows.at("b-moved-while-unanswered") == restated);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"moved/warn code=funded", "moved/warn code=503"}));

  door.onCall = {};
  door.answers = {said(Outcome::ok, "ok"), said(Outcome::ok, "ok")};
  sweep.pass();
  CHECK_EQ(door.asked.back(), std::string("fund b-moved-while-unanswered 3f6c2a1e 1800000000000-1802592000000"));
  CHECK_EQ(door.asked.at(2), std::string("close a-refunded-meanwhile 1800000000001"));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"closed/info", "funded/info"}));
}

TEST(grant_sweep_brings_the_service_again_to_a_running_grant_settled_a_day_ago_and_to_nothing_else) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  const std::int64_t dayAgo = kNow - kDay;
  hold(grants, grantOf("a-funded-a-day-ago", kNow - 10 * kDay, std::nullopt, 3, std::nullopt,
                       Settlement{Settled::funded, dayAgo, std::nullopt}));
  hold(grants, grantOf("b-closed-a-day-ago", kNow - 9 * kDay, kNow - 5 * kDay, 4, std::nullopt,
                       Settlement{Settled::closed, dayAgo, kNow - 5 * kDay}));
  hold(grants, grantOf("c-funded-an-hour-ago", kNow - 8 * kDay, std::nullopt, 5, std::nullopt,
                       Settlement{Settled::funded, kNow - 3'600'000, std::nullopt}));
  hold(grants, grantOf("d-ended", kNow - 40 * kDay, std::nullopt, 6, std::nullopt,
                       Settlement{Settled::funded, dayAgo, std::nullopt}));
  hold(grants, grantOf("e-conflict", kNow - 7 * kDay, std::nullopt, 7, std::nullopt,
                       Settlement{Settled::conflict, dayAgo, std::nullopt}));
  hold(grants, grantOf("f-unchanged", kNow - 6 * kDay, kNow - 6 * kDay, 8, std::nullopt,
                       Settlement{Settled::unchanged, dayAgo, kNow - 6 * kDay}));
  // The service's ledger was restored: it lost the funded grant and holds the closed one open again.
  door.answers = {said(Outcome::ok, "ok"), said(Outcome::ok, "ok")};
  GrantSweep sweep{grants, door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked, (std::vector<std::string>{"fund a-funded-a-day-ago 3f6c2a1e 1799136000000-1801728000000",
                                                 "close b-closed-a-day-ago 1799568000000"}));
  CHECK(grants.rows.at("a-funded-a-day-ago").settled == (Settlement{Settled::funded, kNow, std::nullopt}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"funded/info", "closed/info"}));

  // A grant settled again waits another day; one the service did not answer then is owed from that attempt.
  sweep.pass();
  CHECK_EQ(door.asked.size(), std::size_t{2});
  clock.now += kDay;
  door.answers = {said(Outcome::unanswered, "unreachable")};
  sweep.pass();
  CHECK(grants.rows.at("a-funded-a-day-ago").owed == (Owed{clock.at(), 1, clock.at() + kMinute, std::nullopt}));
}

TEST(grant_sweep_skips_a_pass_another_process_holds_the_lock_for_and_a_failing_store_ends_its_pass) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-owed", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-owed", kNow, std::nullopt, 4, Owed{kNow}));
  GrantSweep sweep{grants, door, lock, clock};

  lock.heldElsewhere = true;
  sweep.pass();
  CHECK(door.asked.empty());

  lock.heldElsewhere = false;
  grants.attemptFails = true;
  door.answers = {said(Outcome::ok, "ok"), said(Outcome::ok, "ok")};
  sweep.pass();
  CHECK_EQ(door.asked.size(), std::size_t{1});
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"failed/error"}));
  CHECK_EQ(lines.reports(), (std::vector<std::string>{"error subscription.grant.deliver failed"}));
}

TEST(grant_sweep_no_line_or_report_names_the_account_the_period_or_the_secret) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  const char* period = "e2b8f0a4-7c19-4d6e-a3f5-91c0d7b42e86";
  hold(grants, grantOf(period, kNow - kDay, std::nullopt, 3, Owed{kNow - 10 * kMinute}));
  door.answers = {said(Outcome::unanswered, "401"), said(Outcome::conflict, "conflict")};
  GrantSweep sweep{grants, door, lock, clock};

  sweep.pass();
  clock.now += 2 * kMinute;
  sweep.pass();

  const std::vector<std::string> reports = lines.reports();
  CHECK_EQ(reports.size(), std::size_t{2});
  for (const std::vector<std::string>& told : {lines.whole(), reports})
    for (const std::string& text : told) {
      CHECK(text.find(period) == std::string::npos);
      CHECK(text.find("3f6c2a1e") == std::string::npos);
      CHECK(text.find(kSecret) == std::string::npos);
    }
}

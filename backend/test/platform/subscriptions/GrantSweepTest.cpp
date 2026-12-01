#include "platform/subscriptions/GrantSweep.h"

#include "platform/application/WriteObservation.h"
#include "test/testing.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <stdexcept>
#include <string>
#include <thread>
#include <tuple>
#include <utility>
#include <vector>

// The grant sweep over fakes of the store, the AI service's grants door and the fleet lock, on a clock the test moves.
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

// period_grants held in memory, read and rewritten as Postgres does; a period in `held` is a row a page keeps locked.
struct FakeGrants : PeriodGrants {
  std::map<std::string, PeriodGrant> rows;
  std::set<std::string> held;
  bool rewriteFails = false;

  std::optional<PeriodGrant> find(PageTxn&, const std::string&) override { throw std::logic_error("the page's"); }
  void write(PageTxn&, const PeriodGrant&) override { throw std::logic_error("the page's"); }

  std::vector<PeriodGrant> due(std::int64_t nowMs, int limit) override {
    return ordered([&](const PeriodGrant& grant) { return grant.owed && grant.owed->dueAt(nowMs); }, limit);
  }
  std::vector<PeriodGrant> settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) override {
    return ordered([&](const PeriodGrant& grant) {
      return !grant.owed && grant.known && grant.known->atMs <= settledByMs && grant.endMs > nowMs;
    }, limit);
  }
  Rewrite rewrite(const std::string& periodId, const std::function<PeriodGrant(const PeriodGrant&)>& change,
                  std::int64_t nowMs) override {
    if (rewriteFails) throw std::runtime_error("the store is down");
    if (held.count(periodId)) return Rewrite::held;
    const auto found = rows.find(periodId);
    if (found == rows.end()) return Rewrite::gone;
    const PeriodGrant written = change(found->second);
    if (written.forgotten()) rows.erase(found);
    else found->second = written;
    if (written.owesTheAccountsGrantsAgain())
      for (auto& [id, grant] : rows)
        if (grant.account == written.account && grant.known &&
            (grant.known->answer == Settled::funded || grant.known->answer == Settled::conflict) && !grant.owed &&
            grant.endMs > nowMs)
          grant.owed = Owed{nowMs};
    return Rewrite::written;
  }
  int owedSince(std::int64_t sinceMs) override {
    return static_cast<int>(std::count_if(rows.begin(), rows.end(), [&](const auto& row) {
      return row.second.owed && row.second.owed->sinceMs <= sinceMs;
    }));
  }

  std::vector<PeriodGrant> ordered(const std::function<bool(const PeriodGrant&)>& keep, int limit) const {
    std::vector<PeriodGrant> found;
    for (const auto& [id, grant] : rows)
      if (keep(grant)) found.push_back(grant);
    std::stable_sort(found.begin(), found.end(), PeriodGrant::deliveredBefore);
    if (static_cast<int>(found.size()) > limit) found.erase(found.begin() + limit, found.end());
    return found;
  }
};

// The grants door, answering each call with the next answer queued; `onCall` runs before each answer, as a page
// committing while the call is in flight.
struct FakeDoor : AiGrantDoor {
  std::deque<GrantAnswer> answers;
  std::vector<std::string> asked;
  std::function<void()> onCall;
  bool stopped = false;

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
  void stop() override { stopped = true; }
};

struct FakeLock : SweepMutex {
  bool heldElsewhere = false;
  bool underSweepLock(const std::function<void()>& pass) override {
    if (heldElsewhere) return false;
    pass();
    return true;
  }
};

// Every report filed, as its level, operation, outcome and tags.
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

// Every `subscription.grant.deliver` line as outcome/level with its step and code, every line whole, and the reports.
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
      const auto step = line.metadata.find("step");
      lines_.push_back(line.outcome + "/" + level + (step == line.metadata.end() ? "" : " step=" + step->second) +
                       (line.code.empty() ? "" : " code=" + line.code));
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

// A grant of the account over a month from `start`, recorded at `seq`, wanted in force or refunded at `refundedAt`.
PeriodGrant grantOf(const char* periodId, std::int64_t start, std::optional<std::int64_t> refundedAt, Seq seq,
                    std::optional<Owed> owed, std::optional<Known> known = std::nullopt) {
  return PeriodGrant{periodId, UserId{kAccount}, start, start + 30 * kDay, seq, refundedAt, std::nullopt,
                     PeriodStatement{"epoch-a", seq}, owed, known};
}

void hold(FakeGrants& grants, const PeriodGrant& grant) { grants.rows.insert_or_assign(grant.periodId, grant); }

using Outcome = GrantAnswer::Outcome;
}

TEST(grant_sweep_brings_each_grant_to_what_its_answer_says_closes_first_and_reopens_one_funded_before) {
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
  door.answers = {said(Outcome::ok, "ok"),           said(Outcome::notFound, "not_found"), said(Outcome::ok, "ok"),
                  said(Outcome::replay, "replay"),   said(Outcome::ok, "ok"),              said(Outcome::conflict, "conflict"),
                  said(Outcome::replay, "replay"),   said(Outcome::conflict, "conflict")};
  GrantSweep sweep{grants, &door, lock, clock};

  clock.now += 1000;
  sweep.pass();

  // Closes go first; a refund after the period's end closes it at its end.
  CHECK_EQ(door.asked, (std::vector<std::string>{
      "close d-refunded 1800086400000", "close e-refunded-unknown 1802678400000",
      "fund a-new 3f6c2a1e 1799740800000-1802332800000",
      "fund b-funded-before 3f6c2a1e 1799827200000-1802419200000", "reopen b-funded-before",
      "fund c-overlapping 3f6c2a1e 1799913600000-1802505600000",
      "fund f-reopened-into-another 3f6c2a1e 1800172800000-1802764800000", "reopen f-reopened-into-another"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{
      "closed/info step=close code=ok", "unchanged/info step=close code=not_found", "funded/info step=fund code=ok",
      "funded/info step=reopen code=ok", "conflict/warn step=fund code=conflict", "conflict/warn step=reopen code=conflict"}));
  const std::int64_t at = clock.at();
  CHECK(grants.rows.at("a-new") == grantOf("a-new", kNow - 3 * kDay, std::nullopt, 3, std::nullopt,
                                            Known{Settled::funded, at, std::nullopt}));
  CHECK(grants.rows.at("c-overlapping").known == (Known{Settled::conflict, at, std::nullopt}));
  CHECK(grants.rows.at("d-refunded").known == (Known{Settled::closed, at, kNow + kDay}));
  CHECK(grants.rows.at("e-refunded-unknown").known == (Known{Settled::unchanged, at, std::nullopt}));
  for (const auto& [id, grant] : grants.rows) CHECK(!grant.owed);
  CHECK_EQ(lines.reports(), (std::vector<std::string>{"warning subscription.grant.deliver conflict step=fund",
                                                      "warning subscription.grant.deliver conflict step=reopen"}));
}

TEST(grant_sweep_a_grant_the_service_gave_no_answer_for_knows_nothing_waits_a_doubled_time_and_ends_the_pass) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-first", kNow - 2 * kDay, std::nullopt, 3, Owed{kNow, 2, kNow, std::nullopt},
                       Known{Settled::funded, kNow - kDay, std::nullopt}));
  hold(grants, grantOf("b-behind-it", kNow - kDay, std::nullopt, 4, Owed{kNow}));
  door.answers = {said(Outcome::unanswered, "timeout")};
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked.size(), std::size_t{1});
  CHECK(grants.rows.at("a-first").owed == (Owed{kNow, 3, kNow + 4 * kMinute, std::nullopt}));
  CHECK(!grants.rows.at("a-first").known);
  CHECK(grants.rows.at("b-behind-it").owed == (Owed{kNow}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owed/warn step=fund code=timeout"}));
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
  door.answers = {said(Outcome::replay, "replay"), said(Outcome::refused, "400"), said(Outcome::ok, "ok")};
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked.size(), std::size_t{3});
  CHECK(grants.rows.at("a-refused").owed == (Owed{kNow, 1, kNow + kMinute, std::nullopt}));
  CHECK(grants.rows.at("b-a-word-out-of-place").owed == (Owed{kNow, 1, kNow + kMinute, std::nullopt}));
  CHECK(!grants.rows.at("c-behind-them").owed);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"owed/warn step=close code=replay", "owed/warn step=fund code=400",
                                                    "funded/info step=fund code=ok"}));
}

TEST(grant_sweep_an_owed_grant_is_reported_once_owed_five_minutes_then_hourly_with_its_step_answer_and_attempt) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-owed", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  GrantSweep sweep{grants, &door, lock, clock};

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
      "7 error subscription.grant.deliver owed answer=unreachable attempt=4 step=fund",
      "123 error subscription.grant.deliver owed answer=unreachable attempt=8 step=fund",
      "183 error subscription.grant.deliver owed answer=unreachable attempt=9 step=fund"}));
  CHECK_EQ(lines.taken().size(), std::size_t{9});
}

TEST(grant_sweep_an_answer_that_lands_while_a_page_moves_the_grant_is_kept_and_the_grant_stays_owed) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-refunded-meanwhile", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  // The refund's page commits while the Fund is in flight: the grant now wants a close and, nothing being known, is owed.
  const PeriodGrant refunded = grantOf("a-refunded-meanwhile", kNow - kDay, kNow + 1, 9, Owed{kNow + 1});
  door.onCall = [&] { hold(grants, refunded); };
  door.answers = {said(Outcome::ok, "ok")};
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();

  // The service's answer is a fact: the grant is funded there, and owed a close at once.
  CHECK(grants.rows.at("a-refunded-meanwhile").known == (Known{Settled::funded, clock.at(), std::nullopt}));
  CHECK(grants.rows.at("a-refunded-meanwhile").owed == (Owed{kNow + 1}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"moved/warn step=fund code=ok"}));

  door.onCall = {};
  door.answers = {said(Outcome::ok, "ok")};
  sweep.pass();
  CHECK_EQ(door.asked.back(), std::string("close a-refunded-meanwhile 1800000000001"));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"closed/info step=close code=ok"}));
  CHECK(!grants.rows.at("a-refunded-meanwhile").owed);
}

TEST(grant_sweep_brings_the_service_again_each_day_to_every_settled_grant_of_a_running_period_and_warns_no_conflict_twice) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  const std::int64_t dayAgo = kNow - kDay;
  hold(grants, grantOf("a-funded-a-day-ago", kNow - 10 * kDay, std::nullopt, 3, std::nullopt,
                       Known{Settled::funded, dayAgo, std::nullopt}));
  hold(grants, grantOf("b-closed-a-day-ago", kNow - 9 * kDay, kNow - 5 * kDay, 4, std::nullopt,
                       Known{Settled::closed, dayAgo, kNow - 5 * kDay}));
  hold(grants, grantOf("c-funded-an-hour-ago", kNow - 8 * kDay, std::nullopt, 5, std::nullopt,
                       Known{Settled::funded, kNow - 3'600'000, std::nullopt}));
  hold(grants, grantOf("d-ended", kNow - 40 * kDay, std::nullopt, 6, std::nullopt,
                       Known{Settled::funded, dayAgo, std::nullopt}));
  hold(grants, grantOf("e-conflict", kNow - 7 * kDay, std::nullopt, 7, std::nullopt,
                       Known{Settled::conflict, dayAgo, std::nullopt}));
  hold(grants, grantOf("f-unchanged", kNow - 6 * kDay, kNow - 6 * kDay, 8, std::nullopt,
                       Known{Settled::unchanged, dayAgo, std::nullopt}));
  hold(grants, grantOf("g-unchanged", kNow - 4 * kDay, kNow - 4 * kDay, 9, std::nullopt,
                       Known{Settled::unchanged, dayAgo, std::nullopt}));
  // The service's ledger was restored: it lost the funded grant and holds the closed one open again. A Fund of f that
  // landed after its Close was answered not_found left f open there; g the service still holds nothing under.
  door.answers = {said(Outcome::ok, "ok"), said(Outcome::ok, "ok"), said(Outcome::notFound, "not_found"),
                  said(Outcome::ok, "ok"), said(Outcome::conflict, "conflict")};
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked, (std::vector<std::string>{"close b-closed-a-day-ago 1799568000000",
                                                 "close f-unchanged 1799481600000", "close g-unchanged 1799654400000",
                                                 "fund a-funded-a-day-ago 3f6c2a1e 1799136000000-1801728000000",
                                                 "fund e-conflict 3f6c2a1e 1799395200000-1801987200000"}));
  CHECK(grants.rows.at("a-funded-a-day-ago").known == (Known{Settled::funded, kNow, std::nullopt}));
  CHECK(grants.rows.at("f-unchanged").known == (Known{Settled::closed, kNow, kNow - 6 * kDay}));
  CHECK(grants.rows.at("g-unchanged").known == (Known{Settled::unchanged, kNow, std::nullopt}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"closed/info step=close code=ok", "closed/info step=close code=ok",
                                                    "unchanged/info step=close code=not_found",
                                                    "funded/info step=fund code=ok",
                                                    "conflict/warn step=fund code=conflict"}));
  CHECK(lines.reports().empty());

  // A Close the service took owes the account's other grants of running periods again at once, so the grant funded an
  // hour ago is brought to the service in the next pass. Settled again, each waits another day; one the service did
  // not answer then is owed from that attempt.
  CHECK(grants.rows.at("c-funded-an-hour-ago").owed == (Owed{kNow}));
  CHECK(!grants.rows.at("d-ended").owed);
  door.answers = {said(Outcome::replay, "replay"), said(Outcome::ok, "ok")};
  sweep.pass();
  CHECK_EQ(std::vector<std::string>(door.asked.begin() + 5, door.asked.end()),
           (std::vector<std::string>{"fund c-funded-an-hour-ago 3f6c2a1e 1799308800000-1801900800000",
                                     "reopen c-funded-an-hour-ago"}));
  CHECK(grants.rows.at("c-funded-an-hour-ago").known == (Known{Settled::funded, kNow, std::nullopt}));
  sweep.pass();
  CHECK_EQ(door.asked.size(), std::size_t{7});
  clock.now += kDay;
  door.answers = {said(Outcome::unanswered, "unreachable")};
  sweep.pass();
  CHECK(grants.rows.at("b-closed-a-day-ago").owed == (Owed{clock.at(), 1, clock.at() + kMinute, std::nullopt}));
}

TEST(grant_sweep_a_close_the_service_takes_owes_the_accounts_running_funded_and_conflict_grants_again_at_once) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-refunded", kNow - 2 * kDay, kNow - kDay, 3, Owed{kNow},
                       Known{Settled::funded, kNow - kDay, std::nullopt}));
  hold(grants, grantOf("b-resubscribed", kNow - kDay + 1, std::nullopt, 4, std::nullopt,
                       Known{Settled::conflict, kNow, std::nullopt}));
  hold(grants, grantOf("c-funded-its-rest", kNow - kDay + 2, std::nullopt, 5, std::nullopt,
                       Known{Settled::funded, kNow, std::nullopt}));
  hold(grants, grantOf("d-ended", kNow - 40 * kDay, std::nullopt, 6, std::nullopt,
                       Known{Settled::funded, kNow, std::nullopt}));
  door.answers = {said(Outcome::ok, "ok"), said(Outcome::ok, "ok"), said(Outcome::replay, "replay"),
                  said(Outcome::ok, "ok")};
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();
  CHECK(grants.rows.at("b-resubscribed").owed == (Owed{kNow}));
  CHECK(grants.rows.at("c-funded-its-rest").owed == (Owed{kNow}));
  CHECK(!grants.rows.at("d-ended").owed);
  sweep.pass();

  CHECK_EQ(door.asked, (std::vector<std::string>{"close a-refunded 1799913600000",
                                                 "fund b-resubscribed 3f6c2a1e 1799913600001-1802505600001",
                                                 "fund c-funded-its-rest 3f6c2a1e 1799913600002-1802505600002",
                                                 "reopen c-funded-its-rest"}));
  for (const char* id : {"b-resubscribed", "c-funded-its-rest", "d-ended"}) {
    CHECK(grants.rows.at(id).known == (Known{Settled::funded, kNow, std::nullopt}));
    CHECK(!grants.rows.at(id).owed);
  }
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"closed/info step=close code=ok", "funded/info step=fund code=ok",
                                                    "funded/info step=reopen code=ok"}));
}

TEST(grant_sweep_a_row_a_page_holds_is_left_to_the_next_pass_as_a_line_and_no_issue) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-held", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-free", kNow, std::nullopt, 4, Owed{kNow}));
  grants.held.insert("a-held");
  door.answers = {said(Outcome::ok, "ok")};
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();

  CHECK_EQ(door.asked.size(), std::size_t{1});
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"held/warn code=held", "funded/info step=fund code=ok"}));
  CHECK(lines.reports().empty());
  CHECK(grants.rows.at("a-held").owed == (Owed{kNow}));
}

TEST(grant_sweep_with_no_attempt_possible_reports_how_many_grants_wait_on_the_owed_reports_pace) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeLock lock;
  hold(grants, grantOf("a-owed", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-owed", kNow, std::nullopt, 4, Owed{kNow + 4 * kMinute}));
  GrantSweep off{grants, nullptr, lock, clock};
  FakeDoor door;
  GrantSweep locked{grants, &door, lock, clock};
  lock.heldElsewhere = true;

  std::vector<std::string> reported;
  for (int minute = 0; minute <= 125; ++minute) {
    off.pass();
    locked.pass();
    for (const std::string& report : lines.reports()) reported.push_back(std::to_string(minute) + " " + report);
    clock.now += kMinute;
  }

  CHECK(door.asked.empty());
  CHECK_EQ(reported, (std::vector<std::string>{
      "5 error subscription.grant.deliver unattempted cause=door_off owed=1",
      "5 error subscription.grant.deliver unattempted cause=locked owed=1",
      "65 error subscription.grant.deliver unattempted cause=door_off owed=2",
      "65 error subscription.grant.deliver unattempted cause=locked owed=2",
      "125 error subscription.grant.deliver unattempted cause=door_off owed=2",
      "125 error subscription.grant.deliver unattempted cause=locked owed=2"}));
  const std::vector<std::string> taken = lines.taken();
  CHECK_EQ(taken.front(), std::string("unattempted/warn code=door_off"));
  CHECK_EQ(taken.size(), std::size_t{6});
}

TEST(grant_sweep_a_failing_store_names_what_failed_and_ends_its_pass) {
  DeliverLines lines;
  FakeClock clock;
  FakeGrants grants;
  FakeDoor door;
  FakeLock lock;
  hold(grants, grantOf("a-owed", kNow - kDay, std::nullopt, 3, Owed{kNow}));
  hold(grants, grantOf("b-owed", kNow, std::nullopt, 4, Owed{kNow}));
  grants.rewriteFails = true;
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();

  CHECK(door.asked.empty());
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"failed/error code=claim"}));
  CHECK_EQ(lines.reports(), (std::vector<std::string>{"error subscription.grant.deliver failed"}));
}

TEST(grant_sweep_stopping_ends_the_pass_after_the_call_in_flight_and_stops_the_door) {
  FakeClock clock;
  FakeGrants grants;
  FakeLock lock;
  struct SlowDoor : AiGrantDoor {
    std::atomic<int> calls{0};
    std::atomic<bool> stopped{false};
    GrantAnswer slow() {
      ++calls;
      for (int waited = 0; waited < 50 && !stopped; ++waited) std::this_thread::sleep_for(std::chrono::milliseconds(20));
      return {Outcome::unanswered, stopped ? "stopping" : "timeout"};
    }
    GrantAnswer fund(const std::string&, const UserId&, std::int64_t, std::int64_t) override { return slow(); }
    GrantAnswer close(const std::string&, std::int64_t) override { return slow(); }
    GrantAnswer reopen(const std::string&) override { return slow(); }
    void stop() override { stopped = true; }
  } door;
  for (const char* id : {"a", "b", "c", "d", "e"}) hold(grants, grantOf(id, kNow - kDay, std::nullopt, 3, Owed{kNow}));
  GrantSweep sweep{grants, &door, lock, clock};
  sweep.soon();
  for (int waited = 0; waited < 500 && door.calls.load() == 0; ++waited)
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
  REQUIRE(door.calls.load() == 1);

  const auto began = std::chrono::steady_clock::now();
  sweep.stop();
  const auto took = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - began);

  CHECK(took.count() < 1000);
  CHECK_EQ(door.calls.load(), 1);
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
  GrantSweep sweep{grants, &door, lock, clock};

  sweep.pass();
  clock.now += 2 * kMinute;
  sweep.pass();
  lock.heldElsewhere = true;
  hold(grants, grantOf(period, kNow - kDay, std::nullopt, 3, Owed{kNow - 10 * kMinute}));
  sweep.pass();

  const std::vector<std::string> reports = lines.reports();
  CHECK_EQ(reports.size(), std::size_t{3});
  for (const std::vector<std::string>& told : {lines.whole(), reports})
    for (const std::string& text : told) {
      CHECK(text.find(period) == std::string::npos);
      CHECK(text.find("3f6c2a1e") == std::string::npos);
      CHECK(text.find(kSecret) == std::string::npos);
    }
}

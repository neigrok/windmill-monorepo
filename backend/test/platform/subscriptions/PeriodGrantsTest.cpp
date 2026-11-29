#include "platform/subscriptions/PeriodGrants.h"

#include "test/platform/subscriptions/FeedFixture.h"
#include "test/testing.h"

#include <algorithm>
#include <string>
#include <vector>

// The rules of a grant a paid period owes the AI service, pure: what it wants, what is known, what a statement and an
// answer make of it, and the order a pass delivers in.
using namespace wm;
using namespace wm::subscriptions;
using namespace wm::subscriptions::test;

namespace {
constexpr std::int64_t kStart = 1'796'292'000'000;
constexpr std::int64_t kEnd = 1'798'970'400'000;
constexpr std::int64_t kNow = 1'796'378'400'000;
constexpr const char* kAccount = "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61";
using Outcome = GrantAnswer::Outcome;

PeriodGrant grantOf(std::optional<std::int64_t> refundedAt, std::optional<Known> known, std::optional<Owed> owed = {},
                    std::optional<std::int64_t> erasedAt = {}) {
  return PeriodGrant{"e2b8f0a4-7c19-4d6e-a3f5-91c0d7b42e86",
                     erasedAt ? std::nullopt : std::optional{UserId{kAccount}},
                     kStart, kEnd, 3, refundedAt, erasedAt, PeriodStatement{"epoch-a", 3}, owed, known};
}

Known knownAs(Settled answer, std::optional<std::int64_t> closedAt = {}) { return Known{answer, kNow - 1000, closedAt}; }

// The fixture ledger's paid recording at seq 3, renumbered as `seq` and turned into `type`, refunded at `refundedAt`.
FeedEntry entryOf(Seq seq, const char* type, Json::Value refundedAt = Json::Value()) {
  Json::Value page = contractExample("feed.json", "from_zero")["body"];
  Json::Value entry;
  for (const Json::Value& each : page["entries"])
    if (each["seq"].asUInt64() == 3) entry = each;
  entry["seq"] = Json::UInt64(seq);
  entry["type"] = type;
  entry["period"]["refundedAt"] = std::move(refundedAt);
  return FeedEntry{entry};
}
}

TEST(period_grant_holds_what_it_wants_by_what_is_known_of_the_service) {
  const std::int64_t refund = kStart + 86'400'000;
  CHECK_FALSE(grantOf(std::nullopt, std::nullopt).holdsWhatItWants());
  CHECK(grantOf(std::nullopt, knownAs(Settled::funded)).holdsWhatItWants());
  CHECK(grantOf(std::nullopt, knownAs(Settled::conflict)).holdsWhatItWants());
  CHECK_FALSE(grantOf(std::nullopt, knownAs(Settled::closed, refund)).holdsWhatItWants());
  CHECK_FALSE(grantOf(std::nullopt, knownAs(Settled::unchanged)).holdsWhatItWants());
  CHECK_FALSE(grantOf(refund, knownAs(Settled::funded)).holdsWhatItWants());
  CHECK_FALSE(grantOf(refund, knownAs(Settled::conflict)).holdsWhatItWants());
  CHECK(grantOf(refund, knownAs(Settled::unchanged)).holdsWhatItWants());
  CHECK(grantOf(refund, knownAs(Settled::closed, refund)).holdsWhatItWants());
  CHECK(grantOf(refund, knownAs(Settled::closed, refund - 1)).holdsWhatItWants());
  CHECK_FALSE(grantOf(refund, knownAs(Settled::closed, refund + 1)).holdsWhatItWants());
  // A refund after the period's end wants it closed at its end.
  CHECK_EQ(grantOf(kEnd + 5, std::nullopt).closeAt(), std::optional<std::int64_t>{kEnd});
  // An erasure wants it closed at its instant, the earlier of that and a refund.
  CHECK_EQ(grantOf(refund, std::nullopt, {}, refund - 7).closeAt(), std::optional<std::int64_t>{refund - 7});
  CHECK_EQ(grantOf(std::nullopt, std::nullopt, {}, kNow).closeAt(), std::optional<std::int64_t>{kNow});
}

TEST(period_grant_a_statement_owes_it_unless_the_service_holds_what_it_now_wants) {
  const std::int64_t refund = kStart + 86'400'000;
  // In force and known funded: a refund owes a close.
  const Restatement refunded =
      grantOf(std::nullopt, knownAs(Settled::funded)).restatedBy(entryOf(4, "period_refunded", Json::Int64(refund)),
                                                                  PeriodStatement{"epoch-a", 4}, kNow);
  CHECK(refunded.verdict == Restatement::Verdict::restated);
  CHECK(refunded.grant->owed == (Owed{kNow}));
  // Its reversal on the same page wants again what the service holds: nothing is owed.
  const Restatement reversed =
      refunded.grant->restatedBy(entryOf(5, "period_refund_reversed"), PeriodStatement{"epoch-a", 5}, kNow);
  CHECK(reversed.verdict == Restatement::Verdict::restated);
  CHECK(!reversed.grant->owed);
  // While nothing is known, as during an attempt, the reversal still owes it.
  const Restatement unknown =
      grantOf(refund, std::nullopt, Owed{kNow - 5}).restatedBy(entryOf(5, "period_refund_reversed"),
                                                               PeriodStatement{"epoch-a", 5}, kNow);
  CHECK(unknown.grant->owed == (Owed{kNow}));
  // A statement that wants what it did moves the statement and leaves what is owed.
  const Restatement again = grantOf(std::nullopt, std::nullopt, Owed{kNow - 5, 2, kNow + 9, std::nullopt})
                                .restatedBy(entryOf(6, "period_recorded"), PeriodStatement{"epoch-b", 1}, kNow);
  CHECK(again.verdict == Restatement::Verdict::unchanged);
  CHECK(again.grant->owed == (Owed{kNow - 5, 2, kNow + 9, std::nullopt}));
  CHECK(again.grant->statement == (PeriodStatement{"epoch-b", 1}));
  // No later in the same epoch: nothing is written.
  CHECK(!grantOf(std::nullopt, std::nullopt).restatedBy(entryOf(3, "period_refunded", Json::Int64(refund)),
                                                        PeriodStatement{"epoch-a", 3}, kNow)
             .grant);
  // An erased account's grant takes no conflict from a recording a rebuild reads again.
  CHECK(grantOf(std::nullopt, std::nullopt, Owed{kNow}, kNow)
            .restatedBy(entryOf(7, "period_recorded"), PeriodStatement{"epoch-b", 7}, kNow)
            .verdict == Restatement::Verdict::unchanged);
}

TEST(period_grant_each_answer_of_each_step_says_what_the_service_holds_or_nothing) {
  const std::int64_t refund = kStart + 86'400'000;
  const PeriodGrant inForce = grantOf(std::nullopt, std::nullopt);
  const PeriodGrant refunded = grantOf(refund, std::nullopt);
  CHECK(inForce.firstStep() == GrantStep::fund);
  CHECK(refunded.firstStep() == GrantStep::close);
  CHECK(PeriodGrant::stepAfter(GrantStep::fund, Outcome::replay) == std::optional{GrantStep::reopen});
  for (const GrantStep step : {GrantStep::fund, GrantStep::reopen, GrantStep::close})
    for (const Outcome outcome : {Outcome::ok, Outcome::replay, Outcome::conflict, Outcome::notFound, Outcome::refused,
                                  Outcome::unanswered})
      if (step != GrantStep::fund || outcome != Outcome::replay) CHECK(!PeriodGrant::stepAfter(step, outcome));

  std::vector<std::string> known;
  for (const auto& [grant, step] : std::vector<std::pair<PeriodGrant, GrantStep>>{
           {inForce, GrantStep::fund}, {inForce, GrantStep::reopen}, {refunded, GrantStep::close}})
    for (const Outcome outcome : {Outcome::ok, Outcome::replay, Outcome::conflict, Outcome::notFound, Outcome::refused,
                                  Outcome::unanswered}) {
      const std::optional<Known> after = grant.knownAfter(step, outcome, kNow);
      known.push_back(std::string(stepName(step)) + ":" +
                      (after ? std::string(settledName(after->answer)) +
                                   (after->closedAtMs ? "@" + std::to_string(*after->closedAtMs - kStart) : "")
                             : "-"));
    }
  CHECK_EQ(known, (std::vector<std::string>{
      "fund:funded", "fund:-", "fund:conflict", "fund:-", "fund:-", "fund:-",
      "reopen:funded", "reopen:-", "reopen:conflict", "reopen:-", "reopen:-", "reopen:-",
      "close:closed@86400000", "close:-", "close:-", "close:unchanged", "close:-", "close:-"}));
}

TEST(period_grant_an_answer_is_kept_as_a_fact_and_owes_what_the_grant_now_wants_else) {
  const OwedPace pace;
  const std::int64_t refund = kStart + 86'400'000;
  const PeriodGrant claimed = grantOf(std::nullopt, knownAs(Settled::funded)).claimed(kNow);
  CHECK(!claimed.known);
  CHECK(claimed.owed == (Owed{kNow}));
  // Funded and wanting it: nothing owed, the fact kept.
  const PeriodGrant settled = claimed.brought(Known{Settled::funded, kNow, std::nullopt}, kNow, pace);
  CHECK(!settled.owed);
  CHECK(settled.known == (Known{Settled::funded, kNow, std::nullopt}));
  // Closed while a reversal made it want to be in force again: the fact kept, owed at once, the attempt not counted.
  const PeriodGrant moved = grantOf(std::nullopt, std::nullopt, Owed{kNow - 9, 2, kNow + 60'000, kNow - 9})
                                .brought(Known{Settled::closed, kNow, refund}, kNow, pace);
  CHECK(moved.known == (Known{Settled::closed, kNow, refund}));
  CHECK(moved.owed == (Owed{kNow - 9, 2, std::nullopt, kNow - 9}));
  // No answer: nothing known, the attempt counted and the wait doubled.
  const PeriodGrant unanswered = grantOf(std::nullopt, std::nullopt, Owed{kNow, 1, kNow, std::nullopt}).brought(std::nullopt, kNow, pace);
  CHECK(!unanswered.known);
  CHECK(unanswered.owed == (Owed{kNow, 2, kNow + 120'000, std::nullopt}));
  // An erased account's grant the service holds closed is forgotten, and a close owes its account's grants again.
  const PeriodGrant erased = grantOf(std::nullopt, std::nullopt, Owed{kNow}, kNow).brought(Known{Settled::closed, kNow, kNow}, kNow, pace);
  CHECK(erased.forgotten());
  CHECK_FALSE(erased.owesTheAccountsGrantsAgain());
  CHECK(grantOf(refund, Known{Settled::closed, kNow, refund}).owesTheAccountsGrantsAgain());
  CHECK(grantOf(refund, Known{Settled::unchanged, kNow, std::nullopt}).owesTheAccountsGrantsAgain());
  CHECK_FALSE(grantOf(std::nullopt, Known{Settled::funded, kNow, std::nullopt}).owesTheAccountsGrantsAgain());
}

TEST(period_grant_a_pass_delivers_closes_before_funds_then_by_start_and_the_statement_that_recorded_it) {
  const auto make = [](const char* id, std::int64_t start, Seq recorded, std::optional<std::int64_t> refund) {
    return PeriodGrant{id, UserId{kAccount}, start, start + 1000, recorded, refund, std::nullopt,
                       PeriodStatement{"epoch-a", 99}, Owed{kNow}, std::nullopt};
  };
  std::vector<PeriodGrant> grants{make("d-late-fund", kStart + 9, 1, std::nullopt),
                                  make("c-same-start-recorded-second", kStart, 7, std::nullopt),
                                  make("b-same-start-recorded-first", kStart, 2, std::nullopt),
                                  make("a-close", kStart + 50, 9, kStart + 60)};
  std::stable_sort(grants.begin(), grants.end(), PeriodGrant::deliveredBefore);
  std::vector<std::string> order;
  for (const PeriodGrant& grant : grants) order.push_back(grant.periodId);
  CHECK_EQ(order, (std::vector<std::string>{"a-close", "b-same-start-recorded-first", "c-same-start-recorded-second",
                                            "d-late-fund"}));
}

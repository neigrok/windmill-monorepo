#include "products/journal/application/EchoDerivations.h"

#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/products/journal/Fakes.h"
#include "test/testing.h"

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

const std::string kOldDay = "2026-01-01";
const std::string kNewDay = "2026-05-01";
const std::string kOldLine = "i want to learn kotlin properly this time, not just skimming it.";
const std::string kNewLine = "i like kotlin now and the work is finally fun to sit down with.";

// One older page already derived, one page owed a derivation, and two lines that share a subject and an anchor word.
void armReachingBack(FakeEchoRepository& echoes, FakeEmbedder& embedder) {
  echoes.addUser(uid("u1"));
  echoes.plantSpan(uid("u1"), ld(kOldDay), 11, kOldLine, embedder.embed({kOldLine})[0]);
  echoes.addDuePage(uid("u1"), ld(kNewDay), kNewLine);
}

struct LiveStack {
  FakeEchoRepository echoes;
  FakeEmbedder embedder;
  FakeCurator curator;
  FakeClock clock;
  FakeSegmenter segmenter;
  EveryAccountOn consent;
  EchoSweep sweep{echoes, consent, segmenter, embedder, curator, clock, SelectionRules{}, SweepBudget{}};
};

constexpr std::uint64_t kQuietMs = 8'000;

LiveDerivationRules rules() {
  return LiveDerivationRules{kQuietMs, 400, 4, 24ull * 60 * 60 * 1000};
}

}

TEST(a_save_derives_the_page_once_the_writer_has_gone_quiet) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());

  const EchoLiveReport early = live.drain(stack.clock.now + kQuietMs - 1);
  CHECK_EQ(early.derived, 0);
  CHECK_EQ(stack.curator.calls, 0);

  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);
  CHECK_EQ(report.derived, 1);
  CHECK_EQ(report.failed, 0);
  CHECK_EQ(report.deferred, 0);
  CHECK_EQ(stack.curator.calls, 1);

  const std::vector<EchoRow> rows = stack.echoes.rowsOn(uid("u1"), ld(kNewDay));
  REQUIRE_EQ(rows.size(), std::size_t{1});
  CHECK_EQ(rows[0].matchSpanId, std::int64_t{11});
  CHECK(rows[0].matchDay == ld(kOldDay));
}

// Each save pushes the quiet deadline out again, so the page is derived once the writer actually stops.
TEST(rapid_successive_saves_coalesce_into_a_single_derivation) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  for (int save = 0; save < 6; ++save) {
    stack.clock.now += 2'000;
    live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size() + static_cast<std::size_t>(save));
    CHECK_EQ(live.drain(stack.clock.now).derived, 0);
  }
  CHECK_EQ(stack.curator.calls, 0);   // not one of the six bought anything

  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);
  CHECK_EQ(report.derived, 1);
  CHECK_EQ(stack.curator.calls, 1);
}

// An evening of steady writing never goes quiet, and a page that has grown by a paragraph is answered without waiting for a pause.
TEST(a_paragraph_of_new_text_is_derived_without_waiting_for_the_quiet_time) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  live.pageSaved(uid("u1"), ld(kNewDay), 100);
  stack.clock.now += 1'000;
  live.pageSaved(uid("u1"), ld(kNewDay), 100 + 400);

  const EchoLiveReport report = live.drain(stack.clock.now);   // no quiet time waited at all
  CHECK_EQ(report.derived, 1);
  CHECK_EQ(stack.curator.calls, 1);
}

// The cap DEFERS: nothing is written past it, so the page's stamps never advance and it is still owed.
TEST(the_per_page_daily_cap_defers_to_the_repair_pass_rather_than_spending) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  for (int round = 0; round < 5; ++round) {
    stack.echoes.addDuePage(uid("u1"), ld(kNewDay), kNewLine);   // the body moved again
    live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
    stack.clock.now += kQuietMs;
    const EchoLiveReport report = live.drain(stack.clock.now);
    if (round < 4) {
      CHECK_EQ(report.derived, 1);
      CHECK_EQ(report.deferred, 0);
    } else {
      CHECK_EQ(report.derived, 0);
      CHECK_EQ(report.deferred, 1);
    }
  }
  CHECK_EQ(stack.curator.calls, 4);
  CHECK(stack.echoes.duePage(uid("u1"), ld(kNewDay), 0, PipelineVersions{}).has_value());

  stack.clock.now += 24ull * 60 * 60 * 1000;
  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
  CHECK_EQ(live.drain(stack.clock.now + kQuietMs).derived, 1);
  CHECK_EQ(stack.curator.calls, 5);
}

// Every date is a valid page, so the queue is capped per account.
TEST(an_account_may_hold_only_a_few_pages_in_the_queue_at_once) {
  LiveStack stack;
  stack.echoes.addUser(uid("u1"));
  stack.echoes.plantSpan(uid("u1"), ld(kOldDay), 11, kOldLine, stack.embedder.embed({kOldLine})[0]);
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  for (int day = 1; day <= 8; ++day) {
    const std::string iso = "2026-06-0" + std::to_string(day);
    stack.echoes.addDuePage(uid("u1"), ld(iso), kNewLine);
    live.pageSaved(uid("u1"), ld(iso), kNewLine.size());
  }

  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);

  CHECK_EQ(report.derived, 5);     // the five the queue would hold
  CHECK_EQ(report.queueFull, 3);   // and the three it refused to hold
  CHECK_EQ(stack.echoes.derived.size(), std::size_t{5});
  CHECK(stack.echoes.duePage(uid("u1"), ld("2026-06-06"), 0, PipelineVersions{}).has_value());
  CHECK(stack.echoes.duePage(uid("u1"), ld("2026-06-07"), 0, PipelineVersions{}).has_value());
  CHECK(stack.echoes.duePage(uid("u1"), ld("2026-06-08"), 0, PipelineVersions{}).has_value());
}

// Dealt round-robin, a second writer waits behind one page, never five.
TEST(one_accounts_flood_does_not_go_ahead_of_another_writers_page) {
  LiveStack stack;
  for (const char* who : {"u1", "u2"}) {
    stack.echoes.addUser(uid(who));
    stack.echoes.plantSpan(uid(who), ld(kOldDay), 11, kOldLine, stack.embedder.embed({kOldLine})[0]);
  }
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  for (int day = 1; day <= 5; ++day) {
    const std::string iso = "2026-06-0" + std::to_string(day);
    stack.echoes.addDuePage(uid("u1"), ld(iso), kNewLine);
    live.pageSaved(uid("u1"), ld(iso), kNewLine.size());
  }
  stack.echoes.addDuePage(uid("u2"), ld(kNewDay), kNewLine);
  live.pageSaved(uid("u2"), ld(kNewDay), kNewLine.size());

  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);

  CHECK_EQ(report.derived, 6);
  REQUIRE_EQ(stack.echoes.derived.size(), std::size_t{6});
  const std::string theirs = uid("u2").str() + "|" + kNewDay;
  CHECK(stack.echoes.derived[0] == theirs || stack.echoes.derived[1] == theirs);
}

// The embedder is CPU we pay for on every derivation, before the curator's dollars are metered, so the account has a day's worth too.
TEST(an_account_may_only_buy_so_many_derivations_in_a_day) {
  LiveStack stack;
  stack.echoes.addUser(uid("u1"));
  stack.echoes.plantSpan(uid("u1"), ld(kOldDay), 11, kOldLine, stack.embedder.embed({kOldLine})[0]);
  LiveDerivationRules capped = rules();
  capped.perUserDaily = 2;
  EchoDerivations live{stack.sweep, stack.clock, capped};

  for (int day = 1; day <= 5; ++day) {
    const std::string iso = "2026-06-0" + std::to_string(day);
    stack.echoes.addDuePage(uid("u1"), ld(iso), kNewLine);
    live.pageSaved(uid("u1"), ld(iso), kNewLine.size());
  }

  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);

  CHECK_EQ(report.derived, 2);
  CHECK_EQ(report.deferred, 3);
  CHECK_EQ(stack.curator.calls, 2);

  stack.clock.now += 24ull * 60 * 60 * 1000;
  live.pageSaved(uid("u1"), ld("2026-06-03"), kNewLine.size());
  CHECK_EQ(live.drain(stack.clock.now + kQuietMs).derived, 1);
}

// A page the AI service defers — its background budgets, its own state, or no answer — is neither derived nor failed,
// nor taken for one already derived: nothing is bought, no stamp moves, and the page is still owed.
TEST(a_page_the_ai_service_defers_is_counted_apart_and_left_due) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  stack.curator.callSucceeds = false;
  stack.curator.failure = "background_exhausted";
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);

  CHECK_EQ(report.aiDeferred, 1);
  CHECK_EQ(report.derived, 0);
  CHECK_EQ(report.failed, 0);
  CHECK_EQ(report.alreadyDerived, 0);
  CHECK(stack.echoes.duePage(uid("u1"), ld(kNewDay), 0, PipelineVersions{}).has_value());

  stack.curator.callSucceeds = true;
  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
  CHECK_EQ(live.drain(stack.clock.now + 2 * kQuietMs).derived, 1);
}

// A writer who goes on typing changes the page under each of its passes. The pass ends there, over the passages of the
// older text, and the cut it bought still meets the daily cap.
TEST(a_page_that_moves_during_its_pass_asks_no_curator_and_counts_to_the_cap) {
  LiveStack stack;
  const std::string read = kNewLine + "\nthe evening was long.";
  stack.echoes.addUser(uid("u1"));
  stack.echoes.plantSpan(uid("u1"), ld(kOldDay), 11, kOldLine, stack.embedder.embed({kOldLine})[0]);
  stack.echoes.plantSpan(uid("u1"), ld(kNewDay), 21, kNewLine, stack.embedder.embed({kNewLine})[0]);
  stack.echoes.addDuePage(uid("u1"), ld(kNewDay), read);
  stack.echoes.plantPage(uid("u1"), ld(kNewDay), read + " so was the walk home.");
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  std::vector<std::string> rounds;
  for (int round = 0; round < 5; ++round) {
    live.pageSaved(uid("u1"), ld(kNewDay), read.size());
    stack.clock.now += kQuietMs;
    const EchoLiveReport report = live.drain(stack.clock.now);
    rounds.push_back(std::to_string(report.derived) + " derived " + std::to_string(report.aiDeferred) +
                     " deferred by the AI service " + std::to_string(report.moved) + " moved " +
                     std::to_string(report.deferred) + " past the cap");
  }
  const std::string moved = "0 derived 0 deferred by the AI service 1 moved 0 past the cap";
  CHECK_EQ(rounds, (std::vector<std::string>{moved, moved, moved, moved,
                                             "0 derived 0 deferred by the AI service 0 moved 1 past the cap"}));
  CHECK_EQ(stack.segmenter.calls, 4);
  CHECK_EQ(stack.curator.calls, 0);

  const std::vector<StoredSpan> held = stack.echoes.spansOf(uid("u1"), ld(kNewDay));
  REQUIRE_EQ(held.size(), std::size_t{1});
  CHECK_EQ(held[0].text, kNewLine);

  const auto& curation = stack.echoes.curations.at(FakeEchoRepository::pageKey(uid("u1"), ld(kNewDay)));
  CHECK(curation.status == CurationStatus::budgetLimited);
  CHECK_EQ(curation.lastError, std::string("page_moved"));
  CHECK_EQ(curation.attempts, 0);
  CHECK_EQ(curation.versions.segment + curation.versions.embed, std::string{});
}

// A vendor blip costs the page a derivation, never its echoes: the stamps stay where they were and the page is still owed.
TEST(a_failed_curate_leaves_the_page_still_due) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  stack.curator.callSucceeds = false;
  stack.curator.failure = "provider_failed";
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);

  CHECK_EQ(report.failed, 1);
  CHECK_EQ(report.derived, 0);
  REQUIRE_EQ(stack.echoes.outcomes.size(), std::size_t{1});
  CHECK(stack.echoes.outcomes[0].status == CurationStatus::transport);
  CHECK(!isSuccess(stack.echoes.outcomes[0].status));
  CHECK(stack.echoes.duePage(uid("u1"), ld(kNewDay), 0, PipelineVersions{}).has_value());
  CHECK_EQ(stack.echoes.rowsOn(uid("u1"), ld(kNewDay)).size(), std::size_t{0});
}

// A second debounced save carrying nothing new never enters the pipeline: the page is no longer owed.
TEST(a_page_already_derived_is_not_bought_a_second_time) {
  LiveStack stack;
  armReachingBack(stack.echoes, stack.embedder);
  EchoDerivations live{stack.sweep, stack.clock, rules()};

  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
  CHECK_EQ(live.drain(stack.clock.now + kQuietMs).derived, 1);

  stack.clock.now += 60'000;
  live.pageSaved(uid("u1"), ld(kNewDay), kNewLine.size());
  const EchoLiveReport report = live.drain(stack.clock.now + kQuietMs);

  CHECK_EQ(report.alreadyDerived, 1);
  CHECK_EQ(report.derived, 0);
  CHECK_EQ(stack.curator.calls, 1);
}

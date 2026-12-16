#include "platform/ai_consent/AnswerAiFeature.h"
#include "products/journal/application/EchoDerivations.h"
#include "products/journal/application/EchoSweep.h"

#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/products/journal/Fakes.h"
#include "test/testing.h"

#include <functional>
#include <map>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

// Storage as Postgres meets the line: every span it replaces is a write the line counts.
struct CountedSpans : FakeEchoRepository {
  std::vector<Vectored> replaceSpans(const UserId& user, const LocalDate& day, const std::vector<SpanWrite>& writes,
                                     const std::string& embedVersion, const std::string& body,
                                     std::uint64_t bodyStampMs) override {
    markCurrentWrite();
    return FakeEchoRepository::replaceSpans(user, day, writes, embedVersion, body, bodyStampMs);
  }
};

// Echoes over answers in memory, wired as main.cpp wires it: the sweep watches Echoes being turned on.
struct EchoesOverAnswers {
  FakeAiConsent consent;
  CountedSpans echoes;
  FakeSegmenter segmenter;
  FakeEmbedder embedder;
  FakeCurator curator;
  FakeClock clock;
  EchoSweep sweep;
  AnswerAiFeature answering;

  explicit EchoesOverAnswers(SweepBudget budget = SweepBudget{})
      : sweep{echoes, consent, segmenter, embedder, curator, clock, SelectionRules{}, budget},
        answering{consent, std::map<AiFeature, std::reference_wrapper<AiConsentWatcher>>{{AiFeature::echoes, sweep}},
                  clock} {}

  // Each page's curation as `day status`, in day order.
  std::vector<std::string> curated() const {
    std::vector<std::string> shown;
    for (const auto& [key, row] : echoes.curations)
      shown.push_back(key.substr(key.find('|') + 1) + " " + (isSettled(row.status) ? "settled" : "owed"));
    return shown;
  }
};

}

TEST(an_account_whose_echoes_is_not_on_is_given_no_echo_work_on_any_path) {
  EchoesOverAnswers stack;
  stack.consent.answer(uid("u2"), AiFeature::echoes, AiAnswer::off);
  for (const char* account : {"u1", "u2"}) {
    stack.echoes.addUser(uid(account));
    stack.echoes.addDuePage(uid(account), ld("2026-05-01"), "i like kotlin now and the work is finally fun.");
  }
  std::vector<std::string> lines;
  installWriteSink([&](const WriteCompletion& line) { lines.push_back(line.operation + " " + line.outcome); });

  EchoDerivations live{stack.sweep, stack.clock, LiveDerivationRules{}};
  live.pageSaved(uid("u1"), ld("2026-05-01"), 50);
  live.pageSaved(uid("u2"), ld("2026-05-01"), 50);
  const EchoLiveReport saved = live.drain(stack.clock.now + LiveDerivationRules{}.quietMs);

  const EchoSweepReport repaired = stack.sweep.run(stack.clock.now - 86'400'000);
  const EchoSweepReport rejudged = stack.sweep.run(stack.clock.now - 86'400'000, /*rejudgeAll=*/true);
  installWriteSink({});

  CHECK_EQ(saved.withheld, 2);
  CHECK_EQ(std::to_string(repaired.usersScanned) + " " + std::to_string(repaired.accountsWithheld),
           std::string("2 2"));
  CHECK_EQ(std::to_string(rejudged.usersScanned) + " " + std::to_string(rejudged.accountsWithheld),
           std::string("2 2"));

  CHECK_EQ(lines, (std::vector<std::string>{"journal.echo.derive_page withheld", "journal.echo.derive_page withheld",
                                            "journal.echo.sweep withheld", "journal.echo.sweep withheld"}));

  const std::string work = "segmenter=" + std::to_string(stack.segmenter.calls) +
                           " embedder=" + std::to_string(stack.embedder.calls) +
                           " curator=" + std::to_string(stack.curator.calls) +
                           " spans=" + std::to_string(stack.echoes.spans.size()) +
                           " curations=" + std::to_string(stack.echoes.curations.size());
  CHECK_EQ(work, std::string("segmenter=0 embedder=0 curator=0 spans=0 curations=0"));
}

TEST(turning_echoes_on_catches_up_the_newest_page_under_its_own_request_and_turning_it_off_stops_the_work) {
  EchoesOverAnswers stack{SweepBudget{1, 20}};
  stack.echoes.addDuePage(uid("u1"), ld("2026-05-01"), "the older page, still owed.");
  stack.echoes.addDuePage(uid("u1"), ld("2026-05-02"), "the newer page, also owed.");
  std::vector<std::string> catchUps;
  installWriteSink([&](const WriteCompletion& line) {
    if (line.operation == "journal.echo.catch_up")
      catchUps.push_back(line.outcome + (line.requestId == "answer-request" ? " under the answer's request" : ""));
  });

  {
    WriteContext request{std::string("answer-request")};
    stack.answering.run(uid("u1"), AiFeature::echoes, {AiAnswer::on, stack.clock.now});
  }
  stack.sweep.stop();
  installWriteSink({});

  CHECK_EQ(catchUps, std::vector<std::string>{"ok"});
  CHECK_EQ(stack.curated(), std::vector<std::string>{"2026-05-02 settled"});
  CHECK_EQ(stack.segmenter.calls, 1);

  stack.answering.run(uid("u1"), AiFeature::echoes, {AiAnswer::off, stack.clock.now + 1});
  const EchoSweepReport savedWhileOff = stack.sweep.derivePage(uid("u1"), ld("2026-05-01"));

  CHECK_EQ(savedWhileOff.pagesWithheld, 1);
  CHECK_EQ(stack.segmenter.calls, 1);
  CHECK_EQ(stack.curated(), std::vector<std::string>{"2026-05-02 settled"});
}

// The account wrote nothing since; the repair pass finds it because it turned Echoes on within the day.
TEST(a_catch_up_halted_by_the_live_call_is_finished_by_the_next_repair_pass) {
  EchoesOverAnswers stack;
  stack.echoes.addDuePage(uid("u1"), ld("2026-05-01"), "the older page, still owed.");
  stack.echoes.addDuePage(uid("u1"), ld("2026-05-02"), "the newer page, also owed.");
  stack.segmenter.callSucceeds = false;
  stack.segmenter.failure = "concurrency_exhausted";

  stack.answering.run(uid("u1"), AiFeature::echoes, {AiAnswer::on, stack.clock.now});
  stack.sweep.stop();

  CHECK_EQ(stack.segmenter.calls, 1);
  CHECK_EQ(stack.curated(), std::vector<std::string>{"2026-05-02 owed"});

  stack.segmenter.callSucceeds = true;
  const EchoSweepReport repaired = stack.sweep.run(stack.clock.now - 86'400'000);

  CHECK_EQ(std::to_string(repaired.usersScanned) + " " + std::to_string(repaired.pagesDerived), std::string("1 2"));
  CHECK_EQ(stack.curated(), (std::vector<std::string>{"2026-05-01 settled", "2026-05-02 settled"}));
}

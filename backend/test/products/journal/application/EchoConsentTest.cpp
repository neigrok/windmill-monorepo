#include "platform/ai_consent/AnswerAiFeature.h"
#include "platform/ai_service/ConsentedAiText.h"
#include "products/journal/adapters/llm/AiServiceCurator.h"
#include "products/journal/adapters/llm/AiServiceSegmenter.h"
#include "products/journal/application/EchoDerivations.h"
#include "products/journal/application/EchoExplain.h"
#include "products/journal/application/EchoSweep.h"

#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/products/journal/Fakes.h"
#include "test/testing.h"

#include <memory>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

// The AI service as Echoes' two steps meet it: the operation of every question it is asked, and the answers that cut
// the page below into its two lines and keep the one pairing it proposes.
struct AnsweringAiService : AiText {
  std::vector<std::string> asked;

  TextAnswer ask(const UserId&, const TextQuestion& question) override {
    asked.push_back(question.operation);
    if (question.operation == "echo.segment") return {"completed", R"({"starts":[1,2]})"};
    return {"completed", R"({"verdicts":[{"pairing":1,"related":true,"relation":0.8,"speaker_is_self":true}]})"};
  }
};

// Echoes as main.cpp builds it, its two steps reaching the AI service only through ConsentedAiText over u1's answers.
// u1 once wrote a line about kotlin, and the page of 2026-05-01, due, reaches back to it.
struct EchoesBehindTheGate {
  std::shared_ptr<FakeAiConsent> consent = std::make_shared<FakeAiConsent>();
  std::shared_ptr<AnsweringAiService> service = std::make_shared<AnsweringAiService>();
  std::shared_ptr<ConsentedAiText> gate = std::make_shared<ConsentedAiText>(service, consent);
  AiServiceSegmenter segmenter{gate};
  AiServiceCurator curator{gate};
  FakeEchoRepository echoes;
  FakeEmbedder embedder;
  FakeClock clock;
  FakeJournalRepository pages;
  EchoSweep sweep{echoes, segmenter, embedder, curator, clock, SelectionRules{}, SweepBudget{}};
  const std::string kotlin = "i like kotlin now and the work is finally fun to sit down with.";
  const std::string today = kotlin + "\nthe rain kept on all afternoon and i stayed in.";

  EchoesBehindTheGate() {
    const std::string older = "i want to learn kotlin properly this time, not just skimming it.";
    echoes.addUser(uid("u1"));
    echoes.plantSpan(uid("u1"), ld("2026-01-01"), 11, older, embedder.embed({older})[0]);
    echoes.addDuePage(uid("u1"), ld("2026-05-01"), today);
    pages.byKey.emplace(FakeJournalRepository::key(uid("u1"), ld("2026-05-01")),
                        Page{uid("u1"), ld("2026-05-01"), today, std::nullopt, std::nullopt, Source::typed,
                             Hlc{clock.now, 0, "device"}, clock.now});
  }
};

}

// The save, the repair pass, the operator's rejudge and the operator's explain with curate: none of them reaches the AI
// service for an account that never answered, and none records anything of the page.
TEST(an_account_that_never_answered_echoes_sends_the_ai_service_nothing_on_any_path) {
  EchoesBehindTheGate stack;

  EchoDerivations live{stack.sweep, stack.clock, LiveDerivationRules{}};
  live.pageSaved(uid("u1"), ld("2026-05-01"), stack.today.size());
  const EchoLiveReport saved = live.drain(stack.clock.now + LiveDerivationRules{}.quietMs);

  const EchoSweepReport repaired = stack.sweep.run(stack.clock.now - 86'400'000);
  const EchoSweepReport rejudged = stack.sweep.run(stack.clock.now - 86'400'000, /*rejudgeAll=*/true);

  EchoExplainer explainer{stack.echoes, stack.segmenter, stack.embedder, stack.curator, stack.pages};
  ExplainRequest explain{ld("2026-05-01")};
  explain.curate = true;
  const EchoExplanation cut = explainer.explain(uid("u1"), explain);
  stack.echoes.plantSpan(uid("u1"), ld("2026-05-01"), 21, stack.kotlin, stack.embedder.embed({stack.kotlin})[0], 0,
                         stack.today);
  const EchoExplanation curated = explainer.explain(uid("u1"), explain);

  const std::string reports =
      "save derived=" + std::to_string(saved.derived) + " withheld=" + std::to_string(saved.withheld) +
      "; repair derived=" + std::to_string(repaired.pagesDerived) + " withheld=" + std::to_string(repaired.pagesWithheld) +
      " stopped=" + std::to_string(repaired.accountsStopped) +
      "; rejudge derived=" + std::to_string(rejudged.pagesDerived) + " withheld=" + std::to_string(rejudged.pagesWithheld) +
      " stopped=" + std::to_string(rejudged.accountsStopped) +
      "; explain error=" + cut.error + " curation=" + curated.curationFailure;
  CHECK_EQ(reports, std::string("save derived=0 withheld=1; repair derived=0 withheld=1 stopped=1; "
                                "rejudge derived=0 withheld=1 stopped=1; "
                                "explain error=segmenter: feature_unasked curation=feature_unasked"));
  CHECK(stack.service->asked.empty());
  CHECK(stack.echoes.outcomes.empty());
  CHECK(stack.echoes.rowsOn(uid("u1"), ld("2026-05-01")).empty());
}

// Turning Echoes on queues the account's own pass onto the sweep's loop, which derives the page left due; turning it
// off leaves that echo where it is, and a page saved after asks the AI service nothing.
TEST(turning_echoes_on_derives_the_due_page_at_once_and_turning_it_off_asks_nothing_more) {
  EchoesBehindTheGate stack;
  AnswerAiFeature answering{*stack.consent, stack.sweep, stack.clock};

  answering.run(uid("u1"), AiFeature::echoes, {AiAnswer::on, stack.clock.now});
  stack.sweep.stop();   // the pass turning on queued runs before the sweep's loop ends
  const std::vector<std::string> askedWhileOn = stack.service->asked;
  const std::vector<EchoRow> foundWhileOn = stack.echoes.rowsOn(uid("u1"), ld("2026-05-01"));

  answering.run(uid("u1"), AiFeature::echoes, {AiAnswer::off, stack.clock.now + 1});
  stack.echoes.addDuePage(uid("u1"), ld("2026-05-02"), stack.today + "\nand kotlin again tomorrow, i hope.");
  const EchoSweepReport savedWhileOff = stack.sweep.derivePage(uid("u1"), ld("2026-05-02"));

  CHECK_EQ(askedWhileOn, (std::vector<std::string>{"echo.segment", "echo.curate"}));
  REQUIRE_EQ(foundWhileOn.size(), std::size_t{1});
  CHECK_EQ(foundWhileOn[0].matchSpanId, std::int64_t{11});
  CHECK_EQ(savedWhileOff.pagesWithheld, 1);
  CHECK_EQ(stack.service->asked.size(), std::size_t{2});
  CHECK_EQ(stack.echoes.rowsOn(uid("u1"), ld("2026-05-01")).size(), std::size_t{1});
}

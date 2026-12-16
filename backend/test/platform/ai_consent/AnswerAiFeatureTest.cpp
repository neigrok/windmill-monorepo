#include "platform/ai_consent/AnswerAiFeature.h"

#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/testing.h"

#include <functional>
#include <map>
#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

struct TurnedOn : AiConsentWatcher {
  std::vector<std::string> accounts;
  void turnedOn(const UserId& account) override { accounts.push_back(account.str()); }
};

// The store as another device's answer reaches it between this answer's load and its save.
struct RacedAiConsent : AiConsentRepository {
  FakeAiConsent& stored;
  FeatureAnswer racing;

  RacedAiConsent(FakeAiConsent& stored, FeatureAnswer racing) : stored(stored), racing(racing) {}

  AiConsent load(const UserId& account) override { return stored.load(account); }

  bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) override {
    stored.save(account, feature, racing, storedAtMs);
    return stored.save(account, feature, answer, storedAtMs);
  }

  std::vector<UserId> turnedOnSince(AiFeature feature, UnixMs sinceMs) override {
    return stored.turnedOnSince(feature, sinceMs);
  }
};

std::string shown(const AnsweredConsent& answered, AiFeature feature) {
  const std::optional<FeatureAnswer> answer = answered.consent.answer(feature);
  const std::string standing =
      answer ? std::string(aiAnswerName(answer->answer)) + "@" + std::to_string(answer->answeredAtMs) : "unasked";
  return standing + (answered.changed ? " changed" : " unchanged");
}

}

TEST(an_answer_a_racing_device_beat_to_the_store_changes_nothing_and_wakes_nobody) {
  FakeClock clock;
  FakeAiConsent stored;
  RacedAiConsent raced{stored, FeatureAnswer{AiAnswer::off, 2'000}};
  TurnedOn echoes;
  AnswerAiFeature answering{raced, {{AiFeature::echoes, echoes}}, clock};

  const AnsweredConsent answered = answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 1'000});

  CHECK_EQ(shown(answered, AiFeature::echoes), std::string("off@2000 unchanged"));
  CHECK(echoes.accounts.empty());
}

TEST(only_an_answer_that_turns_a_feature_on_wakes_that_features_watcher) {
  FakeClock clock;
  FakeAiConsent stored;
  TurnedOn echoes;
  AnswerAiFeature answering{stored, {{AiFeature::echoes, echoes}}, clock};

  const std::vector<std::string> answered{
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 1'000}), AiFeature::echoes),
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 2'000}), AiFeature::echoes),
      shown(answering.run(UserId{"u1"}, AiFeature::talk, {AiAnswer::on, 3'000}), AiFeature::talk),
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::off, 4'000}), AiFeature::echoes),
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 5'000}), AiFeature::echoes),
  };

  CHECK_EQ(answered, (std::vector<std::string>{"on@1000 changed", "on@2000 changed", "on@3000 changed",
                                               "off@4000 changed", "on@5000 changed"}));
  CHECK_EQ(echoes.accounts, (std::vector<std::string>{"u1", "u1"}));
  CHECK_EQ(stored.rows["u1"].at(AiFeature::echoes).storedAtMs, clock.now);
}

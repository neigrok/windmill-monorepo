#include "platform/ai_consent/AnswerAiFeature.h"

#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/testing.h"

#include <string>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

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
};

std::string shown(const AnsweredConsent& answered, AiFeature feature) {
  const std::optional<FeatureAnswer> answer = answered.consent.answer(feature);
  const std::string standing =
      answer ? std::string(aiAnswerName(answer->answer)) + "@" + std::to_string(answer->answeredAtMs) : "unasked";
  return standing + (answered.changed ? " changed" : " unchanged");
}

}

TEST(an_answer_a_racing_device_beat_to_the_store_changes_nothing) {
  FakeClock clock;
  FakeAiConsent stored;
  RacedAiConsent raced{stored, FeatureAnswer{AiAnswer::off, 2'000}};
  AnswerAiFeature answering{raced, clock};

  const AnsweredConsent answered = answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 1'000});

  CHECK_EQ(shown(answered, AiFeature::echoes), std::string("off@2000 unchanged"));
}

TEST(every_later_answer_stands_and_is_stored_at_the_servers_time) {
  FakeClock clock;
  FakeAiConsent stored;
  AnswerAiFeature answering{stored, clock};

  const std::vector<std::string> answered{
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 1'000}), AiFeature::echoes),
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 2'000}), AiFeature::echoes),
      shown(answering.run(UserId{"u1"}, AiFeature::talk, {AiAnswer::on, 3'000}), AiFeature::talk),
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::off, 4'000}), AiFeature::echoes),
      shown(answering.run(UserId{"u1"}, AiFeature::echoes, {AiAnswer::on, 5'000}), AiFeature::echoes),
  };

  CHECK_EQ(answered, (std::vector<std::string>{"on@1000 changed", "on@2000 changed", "on@3000 changed",
                                               "off@4000 changed", "on@5000 changed"}));
  CHECK_EQ(stored.rows["u1"].at(AiFeature::echoes).storedAtMs, clock.now);
}

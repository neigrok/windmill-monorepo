#include "platform/ai_consent/AiConsent.h"

#include "test/testing.h"

#include <optional>
#include <string>

using namespace wm;

namespace {

// An answer as `on@<ms>`, or `none` when the given one changes nothing.
std::string shown(const std::optional<FeatureAnswer>& answer) {
  if (!answer) return "none";
  return std::string(aiAnswerName(answer->answer)) + "@" + std::to_string(answer->answeredAtMs);
}

}

TEST(the_last_answer_given_wins_and_one_given_no_later_changes_nothing) {
  const AiConsent consent{{{AiFeature::echoes, FeatureAnswer{AiAnswer::on, 2'000}}}};

  const std::string replacements = shown(consent.replacement(AiFeature::echoes, {AiAnswer::off, 3'000}, 10'000)) + " " +
                                   shown(consent.replacement(AiFeature::echoes, {AiAnswer::off, 2'000}, 10'000)) + " " +
                                   shown(consent.replacement(AiFeature::echoes, {AiAnswer::off, 1'000}, 10'000));

  CHECK_EQ(replacements, std::string("off@3000 none none"));
}

TEST(an_unasked_feature_takes_any_answer_whatever_the_others_hold) {
  const AiConsent consent{{{AiFeature::coach, FeatureAnswer{AiAnswer::on, 5'000}}}};

  const std::string replacements = shown(consent.replacement(AiFeature::echoes, {AiAnswer::off, 1'000}, 10'000)) + " " +
                                   shown(consent.replacement(AiFeature::talk, {AiAnswer::on, 1}, 10'000));
  const std::string on = std::to_string(consent.isOn(AiFeature::coach)) + std::to_string(consent.isOn(AiFeature::talk)) +
                         std::to_string(consent.isOn(AiFeature::echoes));

  CHECK_EQ(replacements, std::string("off@1000 on@1"));
  CHECK_EQ(on, std::string("100"));
}

// A device clock far ahead would otherwise hold its answer above every answer given after it.
TEST(an_answer_said_given_more_than_five_minutes_ahead_counts_as_given_now) {
  const AiConsent unasked;
  const AiConsent answeredNow{{{AiFeature::talk, FeatureAnswer{AiAnswer::on, 1'000'000}}}};

  const std::string replacements =
      shown(unasked.replacement(AiFeature::talk, {AiAnswer::on, 1'000'000 + 300'000}, 1'000'000)) + " " +
      shown(unasked.replacement(AiFeature::talk, {AiAnswer::on, 1'000'000 + 300'001}, 1'000'000)) + " " +
      shown(answeredNow.replacement(AiFeature::talk, {AiAnswer::off, 9'000'000'000'000}, 1'000'000)) + " " +
      shown(answeredNow.replacement(AiFeature::talk, {AiAnswer::off, 9'000'000'000'000}, 1'000'001));

  CHECK_EQ(replacements, std::string("on@1300000 on@1000000 none off@1000001"));
}

TEST(only_an_on_stored_over_an_answer_not_on_turns_a_feature_on) {
  const AiConsent consent{{{AiFeature::coach, FeatureAnswer{AiAnswer::on, 1'000}},
                           {AiFeature::talk, FeatureAnswer{AiAnswer::off, 1'000}}}};

  const std::string turnsOn = std::to_string(consent.turnsOn(AiFeature::echoes, {AiAnswer::on, 2'000})) +
                              std::to_string(consent.turnsOn(AiFeature::talk, {AiAnswer::on, 2'000})) +
                              std::to_string(consent.turnsOn(AiFeature::coach, {AiAnswer::on, 2'000})) +
                              std::to_string(consent.turnsOn(AiFeature::echoes, {AiAnswer::off, 2'000}));

  CHECK_EQ(turnsOn, std::string("1100"));
}

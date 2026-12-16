#include "platform/ai_consent/AiConsent.h"

#include <stdexcept>

namespace wm {

std::string_view aiFeatureName(AiFeature feature) {
  switch (feature) {
    case AiFeature::coach: return "coach";
    case AiFeature::talk: return "talk";
    case AiFeature::echoes: return "echoes";
  }
  throw std::logic_error("an AI feature outside coach, talk and echoes");
}

std::optional<AiFeature> parseAiFeature(std::string_view name) {
  for (const AiFeature feature : kAiFeatures)
    if (aiFeatureName(feature) == name) return feature;
  return std::nullopt;
}

std::string_view aiAnswerName(AiAnswer answer) {
  switch (answer) {
    case AiAnswer::on: return "on";
    case AiAnswer::off: return "off";
  }
  throw std::logic_error("an AI answer outside on and off");
}

std::optional<AiAnswer> parseAiAnswer(std::string_view name) {
  for (const AiAnswer answer : kAiAnswers)
    if (aiAnswerName(answer) == name) return answer;
  return std::nullopt;
}

std::optional<FeatureAnswer> AiConsent::answer(AiFeature feature) const {
  const auto stored = answers_.find(feature);
  if (stored == answers_.end()) return std::nullopt;
  return stored->second;
}

bool AiConsent::isOn(AiFeature feature) const {
  const std::optional<FeatureAnswer> stored = answer(feature);
  return stored && stored->answer == AiAnswer::on;
}

std::optional<FeatureAnswer> AiConsent::replacement(AiFeature feature, FeatureAnswer given, UnixMs nowMs) const {
  if (given.answeredAtMs > nowMs + kAnsweredAheadMs) given.answeredAtMs = nowMs;

  const std::optional<FeatureAnswer> stored = answer(feature);
  if (stored && given.answeredAtMs <= stored->answeredAtMs) return std::nullopt;

  return given;
}

bool AiConsent::turnsOn(AiFeature feature, const FeatureAnswer& replacement) const {
  return replacement.answer == AiAnswer::on && !isOn(feature);
}

}

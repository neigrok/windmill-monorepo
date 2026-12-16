#include "platform/ai_consent/AnswerAiFeature.h"

namespace wm {

AnsweredConsent AnswerAiFeature::run(const UserId& account, AiFeature feature, const FeatureAnswer& given) {
  const AiConsent stored = consent_.load(account);
  const std::optional<FeatureAnswer> replacement = stored.replacement(feature, given, clock_.nowMs());
  if (!replacement) return {stored, false};

  const bool changed = consent_.save(account, feature, *replacement);
  const AiConsent answered = consent_.load(account);

  if (changed && answered.isOn(feature) && !stored.isOn(feature)) watcher_.turnedOn(account, feature);
  return {answered, changed};
}

}

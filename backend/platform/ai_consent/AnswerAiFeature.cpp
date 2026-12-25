#include "platform/ai_consent/AnswerAiFeature.h"

namespace wm {

AnsweredConsent AnswerAiFeature::run(const UserId& account, AiFeature feature, const FeatureAnswer& given) {
  const UnixMs nowMs = clock_.nowMs();
  const AiConsent stored = consent_.load(account);
  const std::optional<FeatureAnswer> replacement = stored.replacement(feature, given, nowMs);
  if (!replacement) return {stored, false};

  const bool changed = consent_.save(account, feature, *replacement, nowMs);
  return {consent_.load(account), changed};
}

}

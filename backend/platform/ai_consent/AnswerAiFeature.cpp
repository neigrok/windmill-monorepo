#include "platform/ai_consent/AnswerAiFeature.h"

namespace wm {

AnsweredConsent AnswerAiFeature::run(const UserId& account, AiFeature feature, const FeatureAnswer& given) {
  const UnixMs nowMs = clock_.nowMs();
  const AiConsent stored = consent_.load(account);
  const std::optional<FeatureAnswer> replacement = stored.replacement(feature, given, nowMs);
  if (!replacement) return {stored, false};

  const bool changed = consent_.save(account, feature, *replacement, nowMs);
  const AiConsent answered = consent_.load(account);
  if (!changed) return {answered, false};

  const auto watcher = watchers_.find(feature);
  if (stored.turnsOn(feature, *replacement) && watcher != watchers_.end()) watcher->second.get().turnedOn(account);
  return {answered, true};
}

}

#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/application/WriteObservation.h"

#include <map>
#include <string>

namespace wm::fake {

// Every account's answers in memory, kept as `ai_consent` keeps them: a save lands only over an answer given earlier.
struct FakeAiConsent : AiConsentRepository {
  std::map<std::string, std::map<AiFeature, FeatureAnswer>> answers;

  AiConsent load(const UserId& account) override { return AiConsent{answers[account.str()]}; }

  bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer) override {
    std::map<AiFeature, FeatureAnswer>& stored = answers[account.str()];
    const auto standing = stored.find(feature);
    if (standing != stored.end() && standing->second.answeredAtMs >= answer.answeredAtMs) return false;

    stored.insert_or_assign(feature, answer);
    markCurrentWrite();
    return true;
  }

  void answer(const UserId& account, AiFeature feature, AiAnswer answer) {
    answers[account.str()].insert_or_assign(feature, FeatureAnswer{answer, 1});
  }
};

}

#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/application/WriteObservation.h"

#include <map>
#include <string>

namespace wm::fake {

// Every account's answers in memory, kept as `ai_consent` keeps them: a save lands only over an answer given earlier.
struct FakeAiConsent : AiConsentRepository {
  struct Row {
    FeatureAnswer answer;
    UnixMs storedAtMs = 0;
  };

  std::map<std::string, std::map<AiFeature, Row>> rows;

  AiConsent load(const UserId& account) override {
    std::map<AiFeature, FeatureAnswer> answers;
    for (const auto& [feature, row] : rows[account.str()]) answers.emplace(feature, row.answer);
    return AiConsent{answers};
  }

  bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) override {
    std::map<AiFeature, Row>& stored = rows[account.str()];
    const auto standing = stored.find(feature);
    if (standing != stored.end() && standing->second.answer.answeredAtMs >= answer.answeredAtMs) return false;

    stored.insert_or_assign(feature, Row{answer, storedAtMs});
    markCurrentWrite();
    return true;
  }

  // An answer given and stored at the time 1, long before any test's clock.
  void answer(const UserId& account, AiFeature feature, AiAnswer answer) {
    rows[account.str()].insert_or_assign(feature, Row{FeatureAnswer{answer, 1}, 1});
  }
};

}

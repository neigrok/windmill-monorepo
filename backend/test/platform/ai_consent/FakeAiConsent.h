#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/application/WriteObservation.h"

#include <map>
#include <stdexcept>
#include <string>
#include <vector>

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

  std::vector<UserId> turnedOnSince(AiFeature feature, UnixMs sinceMs) override {
    std::vector<UserId> accounts;
    for (const auto& [account, answers] : rows) {
      const auto row = answers.find(feature);
      if (row != answers.end() && row->second.answer.answer == AiAnswer::on && row->second.storedAtMs >= sinceMs)
        accounts.emplace_back(account);
    }
    return accounts;
  }

  // An answer given and stored at the time 1, long before any test's clock.
  void answer(const UserId& account, AiFeature feature, AiAnswer answer) {
    rows[account.str()].insert_or_assign(feature, Row{FeatureAnswer{answer, 1}, 1});
  }
};

// Every account turned every feature on long ago, for tests about something else; it takes no answers.
struct EveryAccountOn : AiConsentRepository {
  AiConsent load(const UserId&) override {
    std::map<AiFeature, FeatureAnswer> answers;
    for (const AiFeature feature : kAiFeatures) answers.emplace(feature, FeatureAnswer{AiAnswer::on, 1});
    return AiConsent{answers};
  }

  bool save(const UserId&, AiFeature, const FeatureAnswer&, UnixMs) override {
    throw std::logic_error("EveryAccountOn takes no answers");
  }

  std::vector<UserId> turnedOnSince(AiFeature, UnixMs) override { return {}; }
};

}

#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ports/Clock.h"

#include <functional>
#include <map>
#include <utility>

namespace wm {

// The account's answers once one was given, and whether the given one changed them.
struct AnsweredConsent {
  AiConsent consent;
  bool changed = false;
};

// A person answering one feature's ask: the last answer given wins, and the feature's watcher hears when it turned on.
class AnswerAiFeature {
public:
  AnswerAiFeature(AiConsentRepository& consent, std::map<AiFeature, std::reference_wrapper<AiConsentWatcher>> watchers,
                  Clock& clock)
      : consent_(consent), watchers_(std::move(watchers)), clock_(clock) {}

  AnsweredConsent run(const UserId& account, AiFeature feature, const FeatureAnswer& given);

private:
  AiConsentRepository& consent_;
  std::map<AiFeature, std::reference_wrapper<AiConsentWatcher>> watchers_;
  Clock& clock_;
};

}

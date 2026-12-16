#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ports/Clock.h"

namespace wm {

// An account's answers once one was given, and whether the given one changed them.
struct AnsweredConsent {
  AiConsent consent;
  bool changed = false;
};

// A person answering one feature's ask: the account's answers are loaded, the last answer given wins (AiConsent), the
// winner is stored under the store's own last-writer guard, and the watcher is told when the answer turned the feature
// on. What comes back is the account's answers as they stand after it, whoever won.
class AnswerAiFeature {
public:
  AnswerAiFeature(AiConsentRepository& consent, AiConsentWatcher& watcher, Clock& clock)
      : consent_(consent), watcher_(watcher), clock_(clock) {}

  AnsweredConsent run(const UserId& account, AiFeature feature, const FeatureAnswer& given);

private:
  AiConsentRepository& consent_;
  AiConsentWatcher& watcher_;
  Clock& clock_;
};

}

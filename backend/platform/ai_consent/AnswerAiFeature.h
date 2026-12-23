#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ports/Clock.h"

namespace wm {

// The account's answers once one was given, and whether the given one changed them.
struct AnsweredConsent {
  AiConsent consent;
  bool changed = false;
};

// A person answering one feature's ask: the last answer given wins.
class AnswerAiFeature {
public:
  AnswerAiFeature(AiConsentRepository& consent, Clock& clock) : consent_(consent), clock_(clock) {}

  AnsweredConsent run(const UserId& account, AiFeature feature, const FeatureAnswer& given);

private:
  AiConsentRepository& consent_;
  Clock& clock_;
};

}

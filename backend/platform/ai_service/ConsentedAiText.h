#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ai_service/AiText.h"

#include <memory>
#include <utility>

namespace wm {

// The AI service's text door as every backend caller reaches it, and the one place the account's answers are honoured
// for the backend's own calls: a question goes on to the service only for an account whose answer for the question's
// feature is on. For any other nothing leaves the backend, and the question ends `feature_unasked` or `feature_off`.
// The composition root builds the service's client inside this and hands out nothing else, so no path the backend grows
// reaches the service around it.
class ConsentedAiText final : public AiText {
public:
  ConsentedAiText(std::shared_ptr<AiText> service, std::shared_ptr<AiConsentRepository> consent)
      : service_(std::move(service)), consent_(std::move(consent)) {}

  TextAnswer ask(const UserId& account, const TextQuestion& question) override;

private:
  std::shared_ptr<AiText> service_;
  std::shared_ptr<AiConsentRepository> consent_;
};

}

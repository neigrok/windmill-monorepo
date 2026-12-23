#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/ai_passes/AiPasses.h"
#include "platform/ports/AuthRepository.h"
#include "platform/ports/Clock.h"

#include <string>
#include <variant>

namespace wm {

struct SignedServerPass {
  std::string pass;
  UnixMs expiresAt = 0;
};

// Why an account gets no server pass: its answer for the feature is not on, or no account stands by that id, one closed
// and still in its grace among them.
enum class ServerPassRefusal { featureUnasked, featureOff, accountGone };

// The backend's pass for one model call a product service is about to make for an account (journal-service.md §7.4),
// signed only where the account's answer for the feature, read now, is on.
class SignServerPass {
public:
  SignServerPass(AuthRepository& accounts, AiConsentRepository& consent, const AiPasses& passes, Clock& clock)
      : accounts_(accounts), consent_(consent), passes_(passes), clock_(clock) {}

  std::variant<SignedServerPass, ServerPassRefusal> run(const std::string& account, AiFeature feature);

private:
  AuthRepository& accounts_;
  AiConsentRepository& consent_;
  const AiPasses& passes_;
  Clock& clock_;
};

}

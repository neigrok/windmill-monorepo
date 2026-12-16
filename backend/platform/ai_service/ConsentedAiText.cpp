#include "platform/ai_service/ConsentedAiText.h"

#include <stdexcept>

namespace wm {

TextAnswer ConsentedAiText::ask(const UserId& account, const TextQuestion& question) {
  const std::optional<FeatureAnswer> given = consent_->load(account).answer(question.feature);
  if (!given) return TextAnswer{"feature_unasked", ""};

  switch (given->answer) {
    case AiAnswer::on: return service_->ask(account, question);
    case AiAnswer::off: return TextAnswer{"feature_off", ""};
  }
  throw std::logic_error("an AI answer outside on and off");
}

}

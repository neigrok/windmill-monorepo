#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"

#include <array>
#include <map>
#include <optional>
#include <string_view>
#include <utility>

namespace wm {

// What a person is asked about before it uses an AI service (docs/design/ios/ai-consent.md); its name labels the call.
enum class AiFeature { coach, talk, echoes };

inline constexpr std::array kAiFeatures{AiFeature::coach, AiFeature::talk, AiFeature::echoes};

std::string_view aiFeatureName(AiFeature feature);
std::optional<AiFeature> parseAiFeature(std::string_view name);

// Unasked is no answer at all, so it is no value of this.
enum class AiAnswer { on, off };

inline constexpr std::array kAiAnswers{AiAnswer::on, AiAnswer::off};

std::string_view aiAnswerName(AiAnswer answer);
std::optional<AiAnswer> parseAiAnswer(std::string_view name);

struct FeatureAnswer {
  AiAnswer answer;
  UnixMs answeredAtMs;
};

// An account's answers; a feature it holds no answer for is unasked.
class AiConsent {
public:
  // An answer said to be given further ahead of the server's clock than this counts as given now.
  static constexpr UnixMs kAnsweredAheadMs = 5 * 60 * 1000;

  AiConsent() = default;
  explicit AiConsent(std::map<AiFeature, FeatureAnswer> answers) : answers_(std::move(answers)) {}

  std::optional<FeatureAnswer> answer(AiFeature feature) const;

  // The answer `given` leaves standing at the server's `nowMs`, or none when an answer given no earlier stands.
  std::optional<FeatureAnswer> replacement(AiFeature feature, FeatureAnswer given, UnixMs nowMs) const;

private:
  std::map<AiFeature, FeatureAnswer> answers_;
};

// The table `ai_consent`: a row per answered feature, stamped with the server's time it was stored.
struct AiConsentRepository {
  virtual ~AiConsentRepository() = default;
  virtual AiConsent load(const UserId& account) = 0;
  // False when an answer given no earlier already stands, which a racing write may have stored since the load.
  virtual bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) = 0;
};

}

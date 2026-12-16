#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"

#include <array>
#include <map>
#include <optional>
#include <string_view>
#include <utility>
#include <vector>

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

// An account's answers; a feature it holds no answer for is unasked, and an unasked feature is not on.
class AiConsent {
public:
  // An answer said to be given further ahead of the server's clock than this counts as given now.
  static constexpr UnixMs kAnsweredAheadMs = 5 * 60 * 1000;

  AiConsent() = default;
  explicit AiConsent(std::map<AiFeature, FeatureAnswer> answers) : answers_(std::move(answers)) {}

  std::optional<FeatureAnswer> answer(AiFeature feature) const;
  bool isOn(AiFeature feature) const;

  // The answer `given` leaves standing at the server's `nowMs`, or none when an answer given no earlier stands.
  std::optional<FeatureAnswer> replacement(AiFeature feature, FeatureAnswer given, UnixMs nowMs) const;

  // Whether storing `replacement` over these answers turns `feature` on.
  bool turnsOn(AiFeature feature, const FeatureAnswer& replacement) const;

private:
  std::map<AiFeature, FeatureAnswer> answers_;
};

// The table `ai_consent`: a row per answered feature, stamped with the server's time it was stored.
struct AiConsentRepository {
  virtual ~AiConsentRepository() = default;
  virtual AiConsent load(const UserId& account) = 0;
  // False when an answer given no earlier already stands, which a racing write may have stored since the load.
  virtual bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer, UnixMs storedAtMs) = 0;
  // The accounts whose answer for `feature` is on and was stored at `sinceMs` or later.
  virtual std::vector<UserId> turnedOnSince(AiFeature feature, UnixMs sinceMs) = 0;
};

// Told when an account turns on the one feature it watches; returns at once.
struct AiConsentWatcher {
  virtual ~AiConsentWatcher() = default;
  virtual void turnedOn(const UserId& account) = 0;
};

}

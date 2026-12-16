#pragma once

#include "platform/domain/Ids.h"

#include <array>
#include <cstdint>
#include <map>
#include <optional>
#include <string_view>
#include <utility>

namespace wm {

// The features a person is asked about before one of them uses an AI service for them (docs/design/ios/ai-consent.md,
// "The answers"). Each is also the AI service's reporting label for a call made for it (ai-service.md §6.2).
enum class AiFeature { coach, talk, echoes };

inline constexpr std::array<AiFeature, 3> kAiFeatures{AiFeature::coach, AiFeature::talk, AiFeature::echoes};

std::string_view aiFeatureName(AiFeature feature);
std::optional<AiFeature> parseAiFeature(std::string_view name);

// A person's answer to one feature's ask. Unasked is no answer at all, so it is no value of this.
enum class AiAnswer { on, off };

std::string_view aiAnswerName(AiAnswer answer);
std::optional<AiAnswer> parseAiAnswer(std::string_view name);

// One answer and when the person gave it, in epoch milliseconds of the clock that took it.
struct FeatureAnswer {
  AiAnswer answer;
  std::uint64_t answeredAtMs;
};

// An account's answers. A feature it holds no answer for is unasked, and an unasked feature is not on.
class AiConsent {
public:
  // How far past the server's clock an answer may say it was given; one said later is taken as given now.
  static constexpr std::uint64_t kAnsweredAheadMs = 5 * 60 * 1000;

  AiConsent() = default;
  explicit AiConsent(std::map<AiFeature, FeatureAnswer> answers) : answers_(std::move(answers)) {}

  std::optional<FeatureAnswer> answer(AiFeature feature) const;
  bool isOn(AiFeature feature) const;

  // The answer `given` leaves standing for `feature` at the server's `nowMs`, or none when it changes nothing. The last
  // answer given wins, an unasked feature takes any, and one said to be given past kAnsweredAheadMs ahead of `nowMs`
  // counts as given at `nowMs`, so a device clock far ahead cannot hold an answer above every later one.
  std::optional<FeatureAnswer> replacement(AiFeature feature, FeatureAnswer given, std::uint64_t nowMs) const;

private:
  std::map<AiFeature, FeatureAnswer> answers_;
};

// Where an account's answers are kept: a row per answered feature, removed with the account.
struct AiConsentRepository {
  virtual ~AiConsentRepository() = default;
  virtual AiConsent load(const UserId& account) = 0;
  // Stores `answer` for `feature` unless an answer given no earlier already stands, which a racing write may have put
  // there since the caller loaded: then nothing is written and the answer is false.
  virtual bool save(const UserId& account, AiFeature feature, const FeatureAnswer& answer) = 0;
};

// Told when an account turns a feature on, so the work that waited on its answer can start. Returns at once.
struct AiConsentWatcher {
  virtual ~AiConsentWatcher() = default;
  virtual void turnedOn(const UserId& account, AiFeature feature) = 0;
};

}

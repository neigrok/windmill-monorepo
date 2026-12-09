#pragma once

#include <stdexcept>
#include <string>

namespace wm {

// What the AI service's tiers allow, as the backend quotes them, in billionths of a dollar: each is its row's `amount` in
// services/ai/config/tiers.toml, and ai_infrastructure_test.py holds them equal.
inline constexpr long long kAnonymousAiAllowanceNanos = 250'000'000;
inline constexpr long long kFreeAiAllowanceNanos = 500'000'000;
inline constexpr long long kWindmillOneAiAllowanceNanos = 7'000'000'000;

// Billionths of a dollar written as dollars with all nine fraction digits (`0.250000000`).
inline std::string formatAiUsd(long long nanos) {
  if (nanos < 0) throw std::invalid_argument("negative_ai_usd");
  const std::string fraction = std::to_string(nanos % 1'000'000'000);
  return std::to_string(nanos / 1'000'000'000) + "." + std::string(9 - fraction.size(), '0') + fraction;
}

}

#include "platform/domain/AiUsage.h"

#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <string_view>

namespace wm {
namespace {

// Nanos per token: the per-MTok USD rate times a thousand, so $5/MTok is 5000 nanos.
struct ModelRate {
  const char* model;
  long long inputNanos;
  long long outputNanos;
};

constexpr std::array<ModelRate, 10> kRates{{
    {"claude-opus-5", 5'000, 25'000},
    {"claude-opus-4-8", 5'000, 25'000},
    {"claude-opus-4-7", 5'000, 25'000},
    {"claude-opus-4-6", 5'000, 25'000},
    {"claude-fable-5", 10'000, 50'000},
    {"claude-mythos-5", 10'000, 50'000},
    {"claude-sonnet-5", 2'000, 10'000},
    {"claude-sonnet-4-6", 3'000, 15'000},
    {"claude-haiku-4-5", 1'000, 5'000},
    {"claude-haiku-4-5-20251001", 1'000, 5'000},
}};

// Nanos per second of audio duration.
struct DurationRate {
  const char* model;
  long long nanosPerSecond;
};

constexpr std::array<DurationRate, 1> kDurationRates{{
    // OpenAI gpt-transcribe: $0.0045 / minute = $0.000075 / second = 75,000 nano-USD / second.
    {"gpt-transcribe", 75'000},
}};

// 24-hour sanity cap on vendor-reported audio duration: prevents overflow while letting vendor
// overruns past a model's nominal request limit settle honestly.
constexpr long long kMaxDurationSeconds = 86'400;

// True when everything after `at` is "-" followed by digits: the shape of a pinned snapshot.
bool datedSnapshot(const std::string& model, std::size_t at) {
  if (at + 1 >= model.size() || model[at] != '-') return false;
  for (std::size_t i = at + 1; i < model.size(); ++i) {
    if (model[i] < '0' || model[i] > '9') return false;
  }
  return true;
}

template <typename Rate, std::size_t N>
const Rate* findRate(const std::array<Rate, N>& table, const std::string& model) {
  for (const Rate& candidate : table)
    if (model == candidate.model) return &candidate;
  // A dated snapshot is priced as the alias it pins, so fall back to the longest matching prefix.
  // The remainder must be a date and nothing else, or a cheaper sibling would inherit this rate.
  const Rate* match = nullptr;
  std::size_t matched = 0;
  for (const Rate& candidate : table) {
    const std::string_view name = candidate.model;
    if (!model.starts_with(name) || name.size() <= matched) continue;
    if (!datedSnapshot(model, name.size())) continue;
    matched = name.size();
    match = &candidate;
  }
  return match;
}

long long countAt(const Json::Value& usage, const char* field) {
  const Json::Value& value = usage[field];
  if (!value.isInt64()) return 0;
  const long long count = value.asInt64();
  return count > 0 ? count : 0;
}

}

TokenUse tokensFrom(const Json::Value& usage) {
  if (!usage.isObject()) return TokenUse{};
  return TokenUse{countAt(usage, "input_tokens"), countAt(usage, "output_tokens"),
                  countAt(usage, "cache_read_input_tokens"),
                  countAt(usage, "cache_creation_input_tokens")};
}

std::optional<long long> durationSecondsFrom(const Json::Value& usage) {
  if (!usage.isObject() || !usage["type"].isString() || usage["type"].asString() != "duration")
    return std::nullopt;
  const Json::Value& value = usage["seconds"];
  if (value.isBool() || !value.isNumeric()) return std::nullopt;
  if (value.isInt64()) {
    const long long seconds = value.asInt64();
    if (seconds < 0 || seconds > kMaxDurationSeconds) return std::nullopt;
    return seconds;
  }
  if (value.isUInt64()) {
    const Json::UInt64 seconds = value.asUInt64();
    if (seconds > static_cast<Json::UInt64>(kMaxDurationSeconds)) return std::nullopt;
    return static_cast<long long>(seconds);
  }
  const double seconds = value.asDouble();
  if (!std::isfinite(seconds) || seconds < 0.0 || seconds > static_cast<double>(kMaxDurationSeconds))
    return std::nullopt;
  if (seconds == 0.0) return 0;
  return static_cast<long long>(std::ceil(seconds));
}

// An unpriced model is charged the dearest rate known, so the guess errs toward refusing. The
// ledger still stores NULL for the true cost.
long long floorCostNanos(const std::string& model, const TokenUse& tokens) {
  if (const std::optional<long long> known = costNanos(model, tokens)) return *known;
  long long dearest = 0;
  for (const ModelRate& rate : kRates) {
    const long long at = tokens.input * rate.inputNanos + tokens.output * rate.outputNanos +
                         tokens.cacheRead * (rate.inputNanos / 10) +
                         tokens.cacheWrite * (rate.inputNanos * 5 / 4);
    if (at > dearest) dearest = at;
  }
  return dearest;
}

std::optional<long long> costNanos(const std::string& model, const TokenUse& tokens) {
  const ModelRate* rate = findRate(kRates, model);
  if (!rate) return std::nullopt;

  // Cache modifiers ride on the input rate: a read is a tenth of it, a 5m-ephemeral write a
  // quarter more. Integer maths only — every input rate is a multiple of 20 nanos, so nothing is lost.
  return tokens.input * rate->inputNanos + tokens.output * rate->outputNanos +
         tokens.cacheRead * (rate->inputNanos / 10) + tokens.cacheWrite * (rate->inputNanos * 5 / 4);
}

std::optional<long long> durationCostNanos(const std::string& model, long long seconds) {
  if (seconds < 0) return std::nullopt;
  const DurationRate* rate = findRate(kDurationRates, model);
  if (!rate) return std::nullopt;
  if (rate->nanosPerSecond > 0 && seconds > std::numeric_limits<long long>::max() / rate->nanosPerSecond)
    return std::nullopt;
  return seconds * rate->nanosPerSecond;
}

long long floorDurationCostNanos(const std::string& model, long long seconds) {
  if (seconds <= 0) return 0;
  if (const std::optional<long long> known = durationCostNanos(model, seconds)) return *known;
  long long dearest = 0;
  for (const DurationRate& rate : kDurationRates) {
    if (rate.nanosPerSecond > dearest) dearest = rate.nanosPerSecond;
  }
  if (dearest <= 0) return 0;
  if (seconds > std::numeric_limits<long long>::max() / dearest)
    return std::numeric_limits<long long>::max();
  return seconds * dearest;
}

std::optional<long long> costNanos(const AiSpend& spend) {
  if (findRate(kDurationRates, spend.model))
    return durationCostNanos(spend.model, spend.audioSeconds);
  return costNanos(spend.model, spend.tokens);
}

long long floorCostNanos(const AiSpend& spend) {
  if (const std::optional<long long> known = costNanos(spend)) return *known;
  const long long tokenFloor = floorCostNanos(spend.model, spend.tokens);
  const long long durationFloor = floorDurationCostNanos(spend.model, spend.audioSeconds);
  if (tokenFloor > std::numeric_limits<long long>::max() - durationFloor)
    return std::numeric_limits<long long>::max();
  return tokenFloor + durationFloor;
}

}

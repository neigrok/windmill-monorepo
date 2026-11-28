#include "platform/subscriptions/PeriodGrants.h"

#include <algorithm>
#include <array>
#include <utility>

namespace wm::subscriptions {

namespace {
constexpr std::array<std::pair<Settled, std::string_view>, 4> kSettledNames{
    {{Settled::funded, "funded"}, {Settled::closed, "closed"}, {Settled::unchanged, "unchanged"},
     {Settled::conflict, "conflict"}}};
}

std::string_view settledName(Settled settled) {
  for (const auto& [each, name] : kSettledNames)
    if (each == settled) return name;
  return "unknown";
}

std::optional<Settled> settledFrom(std::string_view name) {
  for (const auto& [each, word] : kSettledNames)
    if (word == name) return each;
  return std::nullopt;
}

PeriodGrant::PeriodGrant(const FeedEntry& entry, PeriodStatement statement, std::int64_t nowMs)
    : periodId(entry.period->id), account(*entry.accountId), startMs(entry.period->start), endMs(entry.period->end),
      statement(std::move(statement)), owed(Owed{nowMs}) {}

PeriodGrant::PeriodGrant(std::string periodId, UserId account, std::int64_t startMs, std::int64_t endMs,
                         std::optional<std::int64_t> refundedAtMs, PeriodStatement statement, std::optional<Owed> owed,
                         std::optional<Settlement> settled)
    : periodId(std::move(periodId)), account(std::move(account)), startMs(startMs), endMs(endMs),
      refundedAtMs(refundedAtMs), statement(std::move(statement)), owed(std::move(owed)), settled(std::move(settled)) {}

bool PeriodGrant::recordedBy(const FeedEntry& entry) {
  if (!entry.knownType || !entry.period || entry.environment != "production" || !entry.accountId) return false;
  if (entry.type != "period_recorded" && entry.type != "period_refund_reversed") return false;
  const Period& period = *entry.period;
  return period.price && !period.refundedAt &&
         std::any_of(period.price->amount.begin(), period.price->amount.end(), [](char c) { return c >= '1' && c <= '9'; });
}

std::optional<std::int64_t> PeriodGrant::closeAt() const {
  if (!refundedAtMs) return std::nullopt;
  return std::min(endMs, *refundedAtMs);
}

Restatement PeriodGrant::restatedBy(const FeedEntry& entry, PeriodStatement next, std::int64_t nowMs) const {
  if (!next.after(statement)) return {Restatement::Verdict::unchanged, std::nullopt};
  if (entry.type == "period_recorded" && entry.accountId && *entry.accountId != account)
    return {Restatement::Verdict::conflict, std::nullopt};

  PeriodGrant restated = *this;
  restated.statement = std::move(next);
  // The refund's event occurs at the refund's instant (§3.4), which its period states.
  if (entry.type == "period_refunded") restated.refundedAtMs = entry.period->refundedAt.value_or(entry.occurredAt);
  if (entry.type == "period_refund_reversed") restated.refundedAtMs = std::nullopt;
  if (restated.refundedAtMs == refundedAtMs) return {Restatement::Verdict::unchanged, std::move(restated)};

  const bool asSettled = settled && settled->refundedAtMs == restated.refundedAtMs;
  restated.owed = asSettled ? std::nullopt : std::optional<Owed>{Owed{nowMs}};
  return {Restatement::Verdict::restated, std::move(restated)};
}

PeriodGrant PeriodGrant::settledAs(Settled answer, std::int64_t nowMs) const {
  PeriodGrant done = *this;
  done.owed = std::nullopt;
  done.settled = Settlement{answer, nowMs, refundedAtMs};
  return done;
}

PeriodGrant PeriodGrant::afterAttempt(std::int64_t nowMs, const OwedPace& pace) const {
  PeriodGrant kept = *this;
  kept.owed = owed.value_or(Owed{nowMs}).afterAttempt(nowMs, pace);
  return kept;
}

}

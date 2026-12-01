#include "platform/subscriptions/PeriodGrants.h"

#include <algorithm>
#include <array>
#include <tuple>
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

std::string_view stepName(GrantStep step) {
  switch (step) {
    case GrantStep::fund: return "fund";
    case GrantStep::reopen: return "reopen";
    case GrantStep::close: return "close";
  }
  return "unknown";
}

PeriodGrant::PeriodGrant(const FeedEntry& entry, PeriodStatement statement, std::int64_t nowMs)
    : periodId(entry.period->id), account(entry.accountId), startMs(entry.period->start), endMs(entry.period->end),
      recordedSeq(statement.seq), statement(std::move(statement)), owed(Owed{nowMs}) {}

PeriodGrant::PeriodGrant(std::string periodId, std::optional<UserId> account, std::int64_t startMs, std::int64_t endMs,
                         Seq recordedSeq, std::optional<std::int64_t> refundedAtMs,
                         std::optional<std::int64_t> erasedAtMs, PeriodStatement statement, std::optional<Owed> owed,
                         std::optional<Known> known)
    : periodId(std::move(periodId)), account(std::move(account)), startMs(startMs), endMs(endMs),
      recordedSeq(recordedSeq), refundedAtMs(refundedAtMs), erasedAtMs(erasedAtMs), statement(std::move(statement)),
      owed(std::move(owed)), known(std::move(known)) {}

bool PeriodGrant::recordedBy(const FeedEntry& entry) {
  return entry.statesAProductionPeriod() && entry.accountId &&
         (entry.type == "period_recorded" || entry.type == "period_refund_reversed") && entry.period->paid();
}

std::optional<std::int64_t> PeriodGrant::closeAt() const {
  if (!refundedAtMs && !erasedAtMs) return std::nullopt;
  std::int64_t at = endMs;
  if (refundedAtMs) at = std::min(at, *refundedAtMs);
  if (erasedAtMs) at = std::min(at, *erasedAtMs);
  return at;
}

bool PeriodGrant::holdsWhatItWants() const {
  if (!known) return false;
  const std::optional<std::int64_t> close = closeAt();
  if (!close) return known->answer == Settled::funded || known->answer == Settled::conflict;
  if (known->answer == Settled::unchanged) return true;
  return known->answer == Settled::closed && known->closedAtMs && *known->closedAtMs <= *close;
}

bool PeriodGrant::owesTheAccountsGrantsAgain() const {
  return account && known && (known->answer == Settled::closed || known->answer == Settled::unchanged);
}

Restatement PeriodGrant::restatedBy(const FeedEntry& entry, PeriodStatement next, std::int64_t nowMs) const {
  if (!next.after(statement)) return {Restatement::Verdict::unchanged, std::nullopt};
  if (account && entry.type == "period_recorded" && entry.accountId && *entry.accountId != *account)
    return {Restatement::Verdict::conflict, std::nullopt};

  PeriodGrant restated = *this;
  restated.statement = std::move(next);
  // The refund's event occurs at the refund's instant (§3.4), which its period states; a recording never reshapes it.
  if (entry.type == "period_refunded") restated.refundedAtMs = entry.period->refundedAt.value_or(entry.occurredAt);
  if (entry.type == "period_refund_reversed") restated.refundedAtMs = std::nullopt;
  if (restated.closeAt() == closeAt()) return {Restatement::Verdict::unchanged, std::move(restated)};

  restated.owed = restated.holdsWhatItWants() ? std::nullopt : std::optional<Owed>{Owed{nowMs}};
  return {Restatement::Verdict::restated, std::move(restated)};
}

bool PeriodGrant::deliveredBefore(const PeriodGrant& first, const PeriodGrant& second) {
  const auto order = [](const PeriodGrant& grant) {
    return std::tuple{grant.closeAt() ? 0 : 1, grant.startMs, grant.recordedSeq, std::string_view(grant.periodId)};
  };
  return order(first) < order(second);
}

PeriodGrant PeriodGrant::claimed(std::int64_t nowMs) const {
  PeriodGrant claim = *this;
  claim.known = std::nullopt;
  claim.owed = owed.value_or(Owed{nowMs});
  return claim;
}

std::optional<GrantStep> PeriodGrant::stepAfter(GrantStep step, GrantAnswer::Outcome outcome) {
  if (step == GrantStep::fund && outcome == GrantAnswer::Outcome::replay) return GrantStep::reopen;
  return std::nullopt;
}

std::optional<Known> PeriodGrant::knownAfter(GrantStep step, GrantAnswer::Outcome outcome, std::int64_t nowMs) const {
  if (step == GrantStep::close) {
    if (outcome == GrantAnswer::Outcome::ok) return Known{Settled::closed, nowMs, closeAt()};
    if (outcome == GrantAnswer::Outcome::notFound) return Known{Settled::unchanged, nowMs, std::nullopt};
    return std::nullopt;
  }
  if (outcome == GrantAnswer::Outcome::ok) return Known{Settled::funded, nowMs, std::nullopt};
  if (outcome == GrantAnswer::Outcome::conflict) return Known{Settled::conflict, nowMs, std::nullopt};
  return std::nullopt;
}

PeriodGrant PeriodGrant::brought(std::optional<Known> answered, std::int64_t nowMs, const OwedPace& pace) const {
  PeriodGrant after = *this;
  after.known = std::move(answered);
  if (!after.known) {
    after.owed = owed.value_or(Owed{nowMs}).afterAttempt(nowMs, pace);
    return after;
  }
  if (after.holdsWhatItWants()) {
    after.owed = std::nullopt;
    return after;
  }
  const Owed still = owed.value_or(Owed{nowMs});
  after.owed = Owed{still.sinceMs, still.attempts, std::nullopt, still.reportedAtMs};
  return after;
}

}

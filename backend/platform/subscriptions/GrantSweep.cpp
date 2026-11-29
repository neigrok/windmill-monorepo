#include "platform/subscriptions/GrantSweep.h"

#include "platform/application/WriteObservation.h"

#include <trantor/utils/Logger.h>

#include <algorithm>
#include <exception>
#include <iterator>
#include <string>

namespace wm::subscriptions {

namespace {
constexpr const char* kOperation = "subscription.grant.deliver";
const WriteMetadataField kStepLabel{"step", {"fund", "reopen", "close"}};
const WriteMetadataField kOwedLabel{"owed", {}, 12, true};
}

GrantSweep::GrantSweep(PeriodGrants& grants, AiGrantDoor* door, SweepMutex& lock, Clock& clock, OwedPace pace)
    : grants_(grants), door_(door), lock_(lock), clock_(clock), pace_(pace) {}

void GrantSweep::start() {
  if (door_)
    LOG_INFO << "subscriptions: each paid period's grant is brought to the AI service until it takes it, every "
             << kPeriodSeconds << " s";
  heartbeat_.start(kFirstTickSeconds, kPeriodSeconds, [this] { pass(); });
}

void GrantSweep::stop() {
  stopping_ = true;
  if (door_) door_->stop();
  heartbeat_.stop();
}

void GrantSweep::soon() {
  if (asked_.exchange(true)) return;
  heartbeat_.queue([this] { pass(); });
}

void GrantSweep::pass() {
  asked_ = false;
  if (!door_) return reportUnattempted("door_off");
  const bool ran = lock_.underSweepLock([this] {
    const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
    std::vector<PeriodGrant> grants = grants_.due(now, kPerPass);
    if (grants.size() < static_cast<std::size_t>(kPerPass)) {
      std::vector<PeriodGrant> again =
          grants_.settledBefore(now - kSettledAgainAfterMs, now, kPerPass - static_cast<int>(grants.size()));
      grants.insert(grants.end(), std::make_move_iterator(again.begin()), std::make_move_iterator(again.end()));
    }
    std::stable_sort(grants.begin(), grants.end(), PeriodGrant::deliveredBefore);
    for (const PeriodGrant& grant : grants)
      if (stopping_ || !attempt(grant)) return;
  });
  if (!ran) reportUnattempted("locked");
}

bool GrantSweep::attempt(const PeriodGrant& loaded) {
  WriteObservation observation{kOperation, "platform", "background", freshWriteRequestId()};
  WriteContext context{observation};
  const char* stage = "claim";
  try {
    const std::int64_t claimedAt = static_cast<std::int64_t>(clock_.nowMs());
    std::optional<PeriodGrant> claimed;
    const PeriodGrants::Rewrite claim = grants_.rewrite(
        loaded.periodId, [&](const PeriodGrant& current) { return *(claimed = current.claimed(claimedAt)); }, claimedAt);
    if (claim == PeriodGrants::Rewrite::gone) {
      observation.skip();
      return true;
    }
    if (claim == PeriodGrants::Rewrite::held) {
      observation.code("held");
      observation.finish("held");
      return true;
    }

    const auto call = [&](GrantStep step) {
      switch (step) {
        case GrantStep::fund: return door_->fund(claimed->periodId, *claimed->account, claimed->startMs, claimed->endMs);
        case GrantStep::reopen: return door_->reopen(claimed->periodId);
        case GrantStep::close: return door_->close(claimed->periodId, *claimed->closeAt());
      }
      return GrantAnswer{};
    };
    GrantStep step = claimed->firstStep();
    GrantAnswer answer = call(step);
    for (std::optional<GrantStep> next; (next = PeriodGrant::stepAfter(step, answer.outcome));) answer = call(step = *next);

    stage = "write";
    const std::int64_t answeredAt = static_cast<std::int64_t>(clock_.nowMs());
    const std::optional<Known> known = claimed->knownAfter(step, answer.outcome, answeredAt);
    std::optional<PeriodGrant> after;
    const PeriodGrants::Rewrite written = grants_.rewrite(
        loaded.periodId, [&](const PeriodGrant& current) { return *(after = current.brought(known, answeredAt, pace_)); },
        answeredAt);
    const bool answered = answer.outcome != GrantAnswer::Outcome::unanswered;
    observation.wrote();
    observation.code(answer.answer);
    observation.metadata({&kStepLabel, 1}, {{"step", std::string(stepName(step))}});
    if (written == PeriodGrants::Rewrite::held) {
      observation.finish("held");
      return answered;
    }
    if (!known) {
      const int attempts = after ? after->owed->attempts : claimed->owed->attempts + 1;
      LOG_WARN << "subscription grant: a paid period's grant is still owed to the AI service (step=" << std::string(stepName(step))
               << " answer=" << answer.answer << " attempt=" << attempts << ")";
      observation.finish("owed");
      if (claimed->reportDue(answeredAt, pace_))
        reportWriteFailure(kOperation, "platform", "background", "owed", observation.requestId(),
                           {{"step", std::string(stepName(step))}, {"answer", answer.answer},
                            {"attempt", std::to_string(attempts)}});
      return answered;
    }
    if (after && after->owed) {
      observation.finish("moved");
      return true;
    }
    if (known->answer == Settled::conflict) {
      if (!loaded.known || loaded.known->answer != Settled::conflict)
        reportWriteWarning(kOperation, "platform", "background", "conflict", observation.requestId(),
                           {{"step", std::string(stepName(step))}});
      observation.finish("conflict");
      return true;
    }
    const std::string outcome{settledName(known->answer)};
    if (known->answer == Settled::unchanged) observation.finish(outcome);
    else observation.succeed(outcome);
    return true;
  } catch (const std::exception& error) {
    observation.code(stage);
    observation.fail(error);
  } catch (...) {
    observation.code(stage);
    observation.failUnknown();
  }
  return false;
}

void GrantSweep::reportUnattempted(const char* cause) {
  const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
  if (unattemptedReportedMs_ && now - *unattemptedReportedMs_ < pace_.reportEveryMs) return;
  const int owed = grants_.owedSince(now - pace_.firstReportAfterMs);
  if (owed == 0) return;
  unattemptedReportedMs_ = now;
  WriteObservation observation{kOperation, "platform", "background", freshWriteRequestId()};
  observation.code(cause);
  observation.metadata({&kOwedLabel, 1}, {{"owed", std::to_string(owed)}});
  LOG_WARN << "subscription grant: no grant can be brought to the AI service (cause=" << cause << " owed=" << owed << ")";
  observation.finish("unattempted");
  reportWriteFailure(kOperation, "platform", "background", "unattempted", observation.requestId(),
                     {{"cause", cause}, {"owed", std::to_string(owed)}});
}

}

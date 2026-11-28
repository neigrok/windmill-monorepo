#include "platform/subscriptions/GrantSweep.h"

#include "platform/application/WriteObservation.h"

#include <trantor/utils/Logger.h>

#include <exception>
#include <iterator>
#include <optional>
#include <string>

namespace wm::subscriptions {

namespace {
constexpr const char* kOperation = "subscription.grant.deliver";
}

GrantSweep::GrantSweep(PeriodGrants& grants, AiGrantDoor& door, SweepMutex& lock, Clock& clock, OwedPace pace)
    : grants_(grants), door_(door), lock_(lock), clock_(clock), pace_(pace) {}

void GrantSweep::start() {
  LOG_INFO << "subscriptions: each paid period's grant is brought to the AI service until it takes it, every "
           << kPeriodSeconds << " s";
  heartbeat_.start(kFirstTickSeconds, kPeriodSeconds, [this] { pass(); });
}

void GrantSweep::soon() {
  if (asked_.exchange(true)) return;
  heartbeat_.queue([this] { pass(); });
}

void GrantSweep::pass() {
  asked_ = false;
  lock_.underSweepLock([this] {
    const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
    std::vector<PeriodGrant> grants = grants_.due(now, kPerPass);
    if (grants.size() < static_cast<std::size_t>(kPerPass)) {
      std::vector<PeriodGrant> again =
          grants_.settledBefore(now - kSettledAgainAfterMs, now, kPerPass - static_cast<int>(grants.size()));
      grants.insert(grants.end(), std::make_move_iterator(again.begin()), std::make_move_iterator(again.end()));
    }
    for (const PeriodGrant& grant : grants)
      if (!attempt(grant)) return;
  });
}

// Fund a grant wanted in force, Reopen it where the service funded it before, Close one wanted closed. An answer that
// settles the grant is written where its row still holds the statement delivered, else the line is `moved`; any other
// leaves it owed, and an answer that is none ends the pass, since the next grant would meet the same.
bool GrantSweep::attempt(const PeriodGrant& grant) {
  WriteObservation observation{kOperation, "platform", "background", freshWriteRequestId()};
  WriteContext context{observation};
  try {
    GrantAnswer answer;
    std::optional<Settled> settled;
    std::string step;
    if (const std::optional<std::int64_t> closeAt = grant.closeAt()) {
      step = "close";
      answer = door_.close(grant.periodId, *closeAt);
      if (answer.outcome == GrantAnswer::Outcome::ok) settled = Settled::closed;
      if (answer.outcome == GrantAnswer::Outcome::notFound) settled = Settled::unchanged;
    } else {
      step = "fund";
      answer = door_.fund(grant.periodId, grant.account, grant.startMs, grant.endMs);
      if (answer.outcome == GrantAnswer::Outcome::replay) {
        step = "reopen";
        answer = door_.reopen(grant.periodId);
      }
      if (answer.outcome == GrantAnswer::Outcome::ok) settled = Settled::funded;
      if (answer.outcome == GrantAnswer::Outcome::conflict) settled = Settled::conflict;
    }

    const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
    const bool answered = answer.outcome != GrantAnswer::Outcome::unanswered;
    if (settled) {
      const bool written = grants_.attempted(grant.settledAs(*settled, now));
      observation.wrote();
      if (!written) {
        observation.code(std::string(settledName(*settled)));
        observation.finish("moved");
        return true;
      }
      if (*settled == Settled::conflict) {
        observation.code(step);
        reportWriteWarning(kOperation, "platform", "background", "conflict", observation.requestId(), {{"step", step}});
      }
      const std::string outcome{settledName(*settled)};
      if (*settled == Settled::funded || *settled == Settled::closed) observation.succeed(outcome);
      else observation.finish(outcome);
      return true;
    }

    const PeriodGrant after = grant.afterAttempt(now, pace_);
    const bool written = grants_.attempted(after);
    observation.wrote();
    observation.code(answer.answer);
    if (!written) {
      observation.finish("moved");
      return answered;
    }
    LOG_WARN << "subscription grant: a paid period's grant is still owed to the AI service (answer=" << answer.answer
             << " attempt=" << after.owed->attempts << ")";
    observation.finish("owed");
    if (grant.reportDue(now, pace_))
      reportWriteFailure(kOperation, "platform", "background", "owed", observation.requestId(),
                         {{"code", answer.answer}, {"attempt", std::to_string(after.owed->attempts)}});
    return answered;
  } catch (const std::exception& error) {
    observation.fail(error);
  } catch (...) {
    observation.failUnknown();
  }
  return false;
}

}

#include "platform/subscriptions/UnbindSweep.h"

#include <trantor/utils/Logger.h>

#include <string>

namespace wm::subscriptions {

UnbindSweep::UnbindSweep(OwedUnbinds& owed, AccountUnbinder& service, Clock& clock, OwedPace pace)
    : OwedSweep("subscription.unbind", clock, pace), owed_(owed), service_(service) {}

void UnbindSweep::start() {
  LOG_INFO << "subscriptions: an erased account's unbind is repeated until the service takes it, every "
           << kPeriodSeconds << " s";
  heartbeat_.start(kFirstTickSeconds, kPeriodSeconds, [this] { pass(); });
}

void UnbindSweep::soon() {
  heartbeat_.queue([this] { pass(); });
}

void UnbindSweep::pass() {
  for (const OwedUnbind& unbind : owed_.due(nowMs(), kPerPass))
    if (!attempt(unbind)) return;
}

bool UnbindSweep::deliver(const OwedUnbind& unbind, Attempt& attempt) {
  const UnbindAnswer answer = service_.unbind(unbind.account);
  if (answer.settled) {
    owed_.settle(unbind.account);
    attempt.line.wrote();
    attempt.line.finish("ok");
    return true;
  }
  const std::int64_t now = nowMs();
  const OwedUnbind after{unbind.account, unbind.owed.afterAttempt(now, pace_)};
  owed_.keep(after);
  attempt.line.wrote();
  attempt.line.code(answer.answer);
  LOG_WARN << "subscription unbind: an erased account's unbind is still owed to the service (answer=" << answer.answer
           << " attempt=" << after.owed.attempts << ")";
  stillOwed(attempt, unbind.owed, now, pace_,
            {{"code", answer.answer}, {"attempt", std::to_string(after.owed.attempts)}});
  return true;
}

}

#include "platform/subscriptions/UnbindSweep.h"

#include "platform/application/WriteObservation.h"

#include <trantor/utils/Logger.h>

#include <exception>
#include <string>

namespace wm::subscriptions {

namespace {
constexpr const char* kOperation = "subscription.unbind";
}

UnbindSweep::UnbindSweep(OwedUnbinds& owed, AccountUnbinder& service, Clock& clock, OwedPace pace)
    : owed_(owed), service_(service), clock_(clock), pace_(pace) {}

void UnbindSweep::start() {
  LOG_INFO << "subscriptions: an erased account's unbind is repeated until the service takes it, every "
           << kPeriodSeconds << " s";
  heartbeat_.start(kFirstTickSeconds, kPeriodSeconds, [this] { pass(); });
}

void UnbindSweep::soon() {
  heartbeat_.queue([this] { pass(); });
}

void UnbindSweep::pass() {
  for (const OwedUnbind& unbind : owed_.due(static_cast<std::int64_t>(clock_.nowMs()), kPerPass))
    if (!attempt(unbind)) return;
}

// Taken, `ok`. Still owed, `owed` with the service's answer as its `code` and one line naming it, and the account's Issue,
// tagged with the answer and the attempt, when its report is due.
bool UnbindSweep::attempt(const OwedUnbind& unbind) {
  WriteObservation observation{kOperation, "platform", "background", freshWriteRequestId()};
  WriteContext context{observation};
  try {
    const UnbindAnswer answer = service_.unbind(unbind.account);
    if (answer.settled) {
      owed_.settle(unbind.account);
      observation.wrote();
      observation.finish("ok");
      return true;
    }
    const std::int64_t now = static_cast<std::int64_t>(clock_.nowMs());
    const OwedUnbind after{unbind.account, unbind.owed.afterAttempt(now, pace_)};
    owed_.keep(after);
    observation.wrote();
    observation.code(answer.answer);
    LOG_WARN << "subscription unbind: an erased account's unbind is still owed to the service (answer=" << answer.answer
             << " attempt=" << after.owed.attempts << ")";
    observation.finish("owed");
    if (unbind.owed.reportDue(now, pace_))
      reportWriteFailure(kOperation, "platform", "background", "owed", observation.requestId(),
                         {{"code", answer.answer}, {"attempt", std::to_string(after.owed.attempts)}});
    return true;
  } catch (const std::exception& error) {
    observation.fail(error);
  } catch (...) {
    observation.failUnknown();
  }
  return false;
}

}

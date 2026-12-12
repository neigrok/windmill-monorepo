#include "platform/application/AppleRevokeSweep.h"

#include <trantor/utils/Logger.h>

#include <map>
#include <string>

namespace wm {

AppleRevokeSweep::AppleRevokeSweep(OwedAppleRevokes& owed, AppleRevoker& apple, Clock& clock, OwedPace pace)
    : OwedSweep("auth.apple.revoke", clock, pace), owed_(owed), apple_(apple) {}

void AppleRevokeSweep::start() {
  LOG_INFO << "apple tokens: kept=yes, a deleted Apple door's revoke is repeated until Apple takes it, every "
           << kPeriodSeconds << " s, and given up after 30 days";
  heartbeat_.start(kFirstTickSeconds, kPeriodSeconds, [this] { pass(); });
}

void AppleRevokeSweep::soon() {
  heartbeat_.queue([this] { pass(); });
}

void AppleRevokeSweep::pass() {
  for (const OwedAppleRevoke& revoke : owed_.due(nowMs(), kPerPass))
    if (!attempt(revoke)) return;
}

bool AppleRevokeSweep::deliver(const OwedAppleRevoke& revoke, Attempt& attempt) {
  const AppleRevokeAnswer answer = apple_.revoke(revoke.refreshToken);
  OwedPace pace = pace_;
  switch (answer.outcome) {
    case AppleRevokeOutcome::settled:
      owed_.settle(revoke.id);
      attempt.line.wrote();
      attempt.line.code(answer.answer);
      attempt.line.finish("ok");
      return true;
    case AppleRevokeOutcome::unsealable:
      // Every attempt answers alike until the token's key is back: reported once, not every hour.
      pace = pace_.reportedOnce();
      break;
    case AppleRevokeOutcome::owed:
      break;
  }

  const std::int64_t now = nowMs();
  const OwedAppleRevoke after{revoke.id, revoke.refreshToken, revoke.owed.afterAttempt(now, pace)};
  owed_.keep(after);
  attempt.line.wrote();
  attempt.line.code(answer.answer);
  LOG_WARN << "apple revoke: a deleted Apple door's revoke is still owed to Apple (answer=" << answer.answer
           << " attempt=" << after.owed.attempts << ")";
  stillOwed(attempt, revoke.owed, now, pace,
            {{"code", answer.answer}, {"attempt", std::to_string(after.owed.attempts)}});
  return true;
}

}

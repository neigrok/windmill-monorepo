#pragma once

#include "platform/ai_service/AiGrants.h"
#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/ports/SweepMutex.h"
#include "platform/subscriptions/OwedSweep.h"
#include "platform/subscriptions/PeriodGrants.h"

#include <atomic>
#include <optional>

namespace wm::subscriptions {

// Brings the AI service to every grant a paid period owes it (ai-service.md I-7), one pass a minute and soon after a page.
class GrantSweep final : public OwedSweep<PeriodGrant> {
public:
  // `door` none: the grants door is off, and the sweep only reports what waits.
  GrantSweep(PeriodGrants& grants, AiGrantDoor* door, SweepMutex& lock, Clock& clock, OwedPace pace = {});

  void start();
  // A pass running ends after the attempt in flight, whose call the door ends at once.
  void stop();
  void soon();

  // Under the lock, at most kPerPass grants, owed ones first, closes before funds; with no attempt possible, a report.
  void pass();

  static constexpr std::int64_t kSettledAgainAfterMs = 24 * 3'600'000;

private:
  // The grant claimed and brought to the service's answer to its step, the pass ending where the door gave none.
  bool deliver(const PeriodGrant& loaded, Attempt& attempt) override;
  // The grants owed past the first report window, counted on the owed report's pace while no attempt can be made.
  void reportUnattempted(const char* cause);

  PeriodGrants& grants_;
  AiGrantDoor* door_;
  SweepMutex& lock_;
  std::atomic<bool> asked_{false};
  std::atomic<bool> stopping_{false};
  std::optional<std::int64_t> unattemptedReportedMs_;
  // Last, so it destructs first — the rule Heartbeat asks of its callers.
  Heartbeat heartbeat_{"subscription-grants"};
};

}

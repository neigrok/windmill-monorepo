#pragma once

#include "platform/ai_service/AiGrants.h"
#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/ports/SweepMutex.h"
#include "platform/subscriptions/PeriodGrants.h"

#include <atomic>

namespace wm::subscriptions {

// Brings the AI service to every grant a paid period owes it (ai-service.md I-7) through its grants door, on a thread of
// its own: a pass soon after a page that left a grant owed commits, 10 s after start, then one a minute, under a lock no
// other process's pass holds meanwhile. A grant the service did not take waits a doubled time and is reported at most
// once a window while it stays owed. Once a day it brings the service again to each grant of a running period it settled
// as funded or closed, so a service whose ledger was restored is brought back to what the backend holds.
class GrantSweep {
public:
  GrantSweep(PeriodGrants& grants, AiGrantDoor& door, SweepMutex& lock, Clock& clock, OwedPace pace = {});

  void start();
  void stop() { heartbeat_.stop(); }

  // A page that left a grant owed committed: one pass soon, on the sweep's own thread, however many pages ask first.
  void soon();

  // Under the lock, at most kPerPass grants: those owed and due, the earliest period first, and with room left those
  // settled a day ago or more whose period still runs. A grant the service gave no answer for ends the pass; a store that
  // fails throws, and the next pass tries again. What the heartbeat repeats and a test drives.
  void pass();

  static constexpr int kPerPass = 20;
  static constexpr std::int64_t kSettledAgainAfterMs = 24 * 3'600'000;

private:
  // One `subscription.grant.deliver` line under a request of its own; false when the pass ends at it.
  bool attempt(const PeriodGrant& grant);

  static constexpr double kFirstTickSeconds = 10;
  static constexpr double kPeriodSeconds = 60;

  PeriodGrants& grants_;
  AiGrantDoor& door_;
  SweepMutex& lock_;
  Clock& clock_;
  const OwedPace pace_;
  std::atomic<bool> asked_{false};
  // Last, so it destructs first — the rule Heartbeat asks of its callers.
  Heartbeat heartbeat_{"subscription-grants"};
};

}

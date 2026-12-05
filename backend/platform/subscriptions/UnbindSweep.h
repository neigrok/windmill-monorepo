#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/subscriptions/AccountUnbinds.h"
#include "platform/subscriptions/OwedSweep.h"

namespace wm::subscriptions {

// Repeats every unbind an erasure owes the subscription service until the service takes it (subscriptions.md §6.4), on
// a thread of its own: a pass as soon as an erasure commits, and one a minute, the longest owed first. Nothing names the
// account.
class UnbindSweep final : public OwedSweep<OwedUnbind> {
public:
  UnbindSweep(OwedUnbinds& owed, AccountUnbinder& service, Clock& clock, OwedPace pace = {});

  // Armed a few seconds past boot, then every minute.
  void start();
  void stop() { heartbeat_.stop(); }

  // An erasure committed: a pass now, on the sweep's own thread rather than the erasing caller's.
  void soon();

  // Every unbind due attempted once: what the heartbeat repeats and a test drives. A store that fails ends the pass, and
  // the next pass tries again.
  void pass();

private:
  // Taken, the line `ok`; still owed whatever else the service answered, the pass going on either way.
  bool deliver(const OwedUnbind& unbind, Attempt& attempt) override;

  OwedUnbinds& owed_;
  AccountUnbinder& service_;
  // Last, so it destructs first — the rule Heartbeat asks of its callers.
  Heartbeat heartbeat_{"subscription-unbinds"};
};

}

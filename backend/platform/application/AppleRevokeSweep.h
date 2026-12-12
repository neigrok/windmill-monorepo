#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/application/OwedSweep.h"
#include "platform/ports/AppleRevocations.h"
#include "platform/ports/Clock.h"

#include <cstdint>

namespace wm {

// Brings every revoke a deleted Apple door owes to Apple until Apple takes it (AUTH.md, Apple's tokens), on a thread of
// its own: a pass as soon as an erasure commits, and one a minute, the longest owed first. A revoke owed 30 days is
// given up after its last attempt, and its sealed token goes. Nothing it logs or reports names an account or a token.
class AppleRevokeSweep final : public OwedSweep<OwedAppleRevoke> {
public:
  static constexpr std::int64_t kGiveUpAfterMs = 30LL * 24 * 60 * 60 * 1000;

  AppleRevokeSweep(OwedAppleRevokes& owed, AppleRevoker& apple, Clock& clock, OwedPace pace = {});

  // Armed a few seconds past boot, then every minute.
  void start();
  void stop() { heartbeat_.stop(); }

  // An erasure committed: a pass now, on the sweep's own thread rather than the erasing caller's.
  void soon();

  // Every revoke due attempted once: what the heartbeat repeats and a test drives. A store that fails ends the pass, and
  // the next pass tries again.
  void pass();

private:
  // Taken or given up, the row deleted; still owed whatever else Apple answered. The pass goes on either way.
  bool deliver(const OwedAppleRevoke& revoke, Attempt& attempt) override;

  OwedAppleRevokes& owed_;
  AppleRevoker& apple_;
  // Last, so it destructs first — the rule Heartbeat asks of its callers.
  Heartbeat heartbeat_{"apple-revokes"};
};

}

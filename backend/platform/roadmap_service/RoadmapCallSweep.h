#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/roadmap_service/RoadmapCallAttempts.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <atomic>
#include <set>
#include <string>

namespace wm::roadmap_service {

// The one worker of the calls owed to the roadmap service (roadmap-service.md §8.5), from start, so a call owed before a
// restart is called after it. It runs three lanes, each on a thread of its own: the prompt lane's names and revocations,
// 2 s each, never wait behind the plant lane's 5 s or the erasure lane's 30 s. Each second a lane takes up to kPerPass of
// its due calls, earliest first, and attempts each over the version it read: a claim lost to another backend or a
// sign-in is skipped. A call of a kind this backend does not call is left for the backend that owes it, its kind
// reported once.
class RoadmapCallSweep {
public:
  RoadmapCallSweep(OwedRoadmapCalls& calls, RoadmapCallAttempts& attempts, Clock& clock);

  void start();
  // No pass takes a call after it; the call in flight runs on.
  void close();
  // Closed, then every lane joined after its call in flight.
  void stop();

  // Every due call of `lane` attempted once: what the lane's heartbeat repeats and a test drives. A store that fails ends
  // the pass, in one line naming why; the call it held is due again once its lease ends.
  void pass(Lane lane);

  static constexpr int kPerPass = 20;
  static constexpr double kPeriodSeconds = 1;

private:
  OwedRoadmapCalls& calls_;
  RoadmapCallAttempts& attempts_;
  Clock& clock_;
  std::atomic<bool> stopping_{false};
  // The kinds this backend does not call that it reported, each once: only the prompt lane reads and writes it.
  std::set<std::string> reportedKinds_;
  // Last, so they destruct first — the rule Heartbeat asks of its callers.
  Heartbeat prompt_{"roadmap-calls"};
  Heartbeat plants_{"roadmap-plants"};
  Heartbeat erasures_{"roadmap-erasures"};
};

}

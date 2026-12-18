#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <atomic>

namespace wm::roadmap_service {

// The one worker of the calls owed to the roadmap service (roadmap-service.md §8.5), on a thread of its own from start, so
// a call owed before a restart is called after it. Each second it takes up to kPerPass due calls, earliest first, and for
// each: claims it by a versioned write, calls its door, and finishes it with the version it claimed. An answer that ends
// a call deletes it once its follow-up ran; one that leaves it owed moves it by the backoff; a 400 parks it. A claim lost
// to another backend is skipped, a finish lost to one writes nothing. One line per attempt names its kind, the answer's
// word, the outcome and the attempt, never an id, a name or the secret.
class RoadmapCallSweep {
public:
  RoadmapCallSweep(OwedRoadmapCalls& calls, RoadmapDoors& doors, Acknowledgements& acknowledgements, Clock& clock);

  void start();
  // A pass running ends after the call in flight.
  void stop();

  // Every due call attempted once: what the heartbeat repeats and a test drives. A store that fails ends the pass; the
  // call it held is due again once its lease ends.
  void pass();

  static constexpr int kPerPass = 20;
  static constexpr double kPeriodSeconds = 1;

private:
  // `due` claimed, called and finished; false where the store failed and the pass ends.
  bool attempt(const OwedRoadmapCall& due);
  // What the platform finishes of its own once the service acknowledged `call`.
  void followUp(const OwedRoadmapCall& call);

  OwedRoadmapCalls& calls_;
  RoadmapDoors& doors_;
  Acknowledgements& acknowledgements_;
  Clock& clock_;
  std::atomic<bool> stopping_{false};
  // Last, so it destructs first — the rule Heartbeat asks of its callers.
  Heartbeat heartbeat_{"roadmap-calls"};
};

}

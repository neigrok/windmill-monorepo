#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/ports/Clock.h"
#include "platform/ports/RoadmapAcknowledgements.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <atomic>
#include <optional>
#include <set>
#include <string>

namespace wm::roadmap_service {

// The one worker of the calls owed to the roadmap service (roadmap-service.md §8.5), from start, so a call owed before a
// restart is called after it. It runs three lanes, each on a thread of its own: the prompt lane's names and revocations,
// 2 s each, never wait behind the plant lane's 5 s or the erasure lane's 30 s. Each second a lane takes up to kPerPass of
// its due calls, earliest first, and for each: claims it by a versioned write, calls its door, and finishes it with the
// version it claimed. An answer that ends a call deletes it once its follow-up ran; one that leaves it owed moves it by
// the backoff; one that stops it parks it. A claim lost to another backend or a sign-in is skipped, a finish lost to one
// writes nothing. A call of a kind this backend does not call is left for the backend that owes it, its kind reported
// once. One line per attempt names its kind, the answer's word, the outcome and the attempt, never an id, a name or the
// secret.
class RoadmapCallSweep {
public:
  RoadmapCallSweep(OwedRoadmapCalls& calls, RoadmapDoors& doors, RoadmapAcknowledgements& acknowledgements,
                   Clock& clock);

  void start();
  // A pass running ends after the call in flight.
  void stop();

  // Every due call of `lane` attempted once: what the lane's heartbeat repeats and a test drives. A store that fails ends
  // the pass; the call it held is due again once its lease ends.
  void pass(Lane lane);

  // `due` claimed, called and finished at the claimed version: the answer, or nullopt where another caller claimed first.
  std::optional<DoorAnswer> attempt(const OwedRoadmapCall& due);

  static constexpr int kPerPass = 20;
  static constexpr double kPeriodSeconds = 1;

private:
  // What the platform finishes of its own once the service acknowledged `call`.
  void followUp(const OwedRoadmapCall& call);

  OwedRoadmapCalls& calls_;
  RoadmapDoors& doors_;
  RoadmapAcknowledgements& acknowledgements_;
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

#pragma once

#include "platform/domain/Ids.h"
#include "platform/ports/Clock.h"
#include "platform/ports/RoadmapAcknowledgements.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <optional>
#include <string>

namespace wm::roadmap_service {

// One attempt at a call owed to the roadmap service, the sweep's and a sign-in's alike: claimed, called, then finished.
class RoadmapCallAttempts {
public:
  RoadmapCallAttempts(OwedRoadmapCalls& calls, RoadmapDoors& doors, RoadmapAcknowledgements& acknowledgements,
                      Clock& clock);

  // `due` claimed over the version it was read at, else nullopt; throws where the store failed, leaving it to its lease.
  std::optional<DoorAnswer> attempt(const OwedRoadmapCall& due);
  // A sign-in's plant claimed only while no attempt has, else nullopt; throws where the store failed, leaving it owed.
  std::optional<DoorAnswer> attemptUnclaimedPlant(const UserId& account, const std::string& source);

private:
  // `claimed` called and finished at the version it was claimed at, in one line naming its kind, answer and outcome.
  DoorAnswer made(const OwedRoadmapCall& claimed);
  // What the platform finishes of its own once the service acknowledged `call`.
  void followUp(const OwedRoadmapCall& call);

  OwedRoadmapCalls& calls_;
  RoadmapDoors& doors_;
  RoadmapAcknowledgements& acknowledgements_;
  Clock& clock_;
};

}

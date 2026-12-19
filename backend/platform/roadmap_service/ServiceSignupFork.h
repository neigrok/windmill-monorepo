#pragma once

#include "platform/ports/SignupFork.h"
#include "platform/roadmap_service/RoadmapCallSweep.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <optional>
#include <string>

namespace wm::roadmap_service {

// The sign-up fork of a backend with the roadmap service configured: the service describes it and plants it.
class ServiceSignupFork final : public SignupFork {
public:
  ServiceSignupFork(OwedRoadmapCalls& calls, RoadmapCallSweep& sweep, RoadmapDoors& doors);

  // The service's words within 2 s; any other answer is no description, logged in one line and never thrown.
  std::optional<ForkDescription> describe(const std::string& source) override;
  // The plant the sign-in owed, made once now while unclaimed: the copy on a `200`, else none and the sweep's to finish.
  std::optional<std::string> plant(const std::string& source, const UserId& user) override;

private:
  OwedRoadmapCalls& calls_;
  RoadmapCallSweep& sweep_;
  RoadmapDoors& doors_;
};

}

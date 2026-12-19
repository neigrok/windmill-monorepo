#pragma once

#include "platform/application/WorkerPool.h"
#include "platform/ports/SignupFork.h"
#include "platform/roadmap_service/RoadmapCallAttempts.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <trantor/net/EventLoop.h>

#include <optional>
#include <string>

namespace wm::roadmap_service {

// The sign-up fork of a backend with the roadmap service configured: the service describes it and plants it.
class ServiceSignupFork final : public SignupFork {
public:
  ServiceSignupFork(RoadmapCallAttempts& attempts, RoadmapDoors& doors, WorkerPool& workers,
                    trantor::EventLoop& deadlines);

  // The service's words within 2 s; any other answer is no description, logged in one line and never thrown.
  std::optional<ForkDescription> describe(const std::string& source) override;
  // The sign-in's plant made on `workers`, never an IO thread, and handed on when it ends or its deadline passes.
  void plant(const std::string& source, const UserId& user, Planted planted) override;

private:
  // The plant made once now while unclaimed: the copy on a `200` naming one, else none and the sweep's to finish.
  std::optional<std::string> made(const std::string& source, const UserId& user);

  RoadmapCallAttempts& attempts_;
  RoadmapDoors& doors_;
  WorkerPool& workers_;
  trantor::EventLoop& deadlines_;
};

}

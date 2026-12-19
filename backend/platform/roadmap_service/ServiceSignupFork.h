#pragma once

#include "platform/application/WorkerPool.h"
#include "platform/ports/SignupFork.h"
#include "platform/roadmap_service/RoadmapCallAttempts.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <trantor/net/EventLoop.h>

#include <chrono>
#include <optional>
#include <string>

namespace wm::roadmap_service {

// The sign-up fork of a backend with the roadmap service configured: the service describes it and plants it.
class ServiceSignupFork final : public SignupFork {
public:
  ServiceSignupFork(RoadmapCallAttempts& attempts, RoadmapDoors& doors, WorkerPool& descriptionWorkers,
                    WorkerPool& plantWorkers, trantor::EventLoop& deadlines, std::chrono::milliseconds plantDeadline);

  // The service's words asked on `descriptionWorkers`, never an IO thread; workers that refuse it describe none at once.
  void describe(const std::string& source, Described described) override;
  // The sign-in's plant made on `plantWorkers`, never an IO thread, and handed on when it ends or its deadline passes.
  void plant(const std::string& source, const UserId& user, Planted planted) override;

private:
  // The service's words for `source`, or none, in one line naming neither.
  std::optional<ForkDescription> description(const std::string& source);
  // The plant made once now while unclaimed: the copy on a `200` naming one, else none and the sweep's to finish.
  std::optional<std::string> made(const std::string& source, const UserId& user);

  RoadmapCallAttempts& attempts_;
  RoadmapDoors& doors_;
  WorkerPool& descriptionWorkers_;
  WorkerPool& plantWorkers_;
  trantor::EventLoop& deadlines_;
  std::chrono::milliseconds plantDeadline_;
};

}

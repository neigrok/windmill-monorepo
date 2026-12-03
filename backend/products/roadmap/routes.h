#pragma once

#include "platform/application/AuthService.h"
#include "platform/ports/Clock.h"
#include "platform/ports/TokenGenerator.h"
#include "products/roadmap/application/EngineReadModels.h"
#include "products/roadmap/application/ReminderSweep.h"
#include "products/roadmap/application/TendingService.h"
#include "products/roadmap/ports/OgImageRepository.h"
#include "products/roadmap/ports/OgVideoRepository.h"
#include "products/roadmap/ports/ReminderRepository.h"
#include "products/roadmap/ports/TreeForks.h"

#include <drogon/HttpAppFramework.h>

#include <memory>
#include <set>
#include <string>

namespace wm {

// Everything the roadmap product's routes need, built once in main.cpp and handed across the seam.
struct RoadmapDeps {
  std::shared_ptr<AuthService> authService;
  std::shared_ptr<TreeForks> forkService;
  std::shared_ptr<OgImageRepository> ogImages;
  std::shared_ptr<OgVideoRepository> ogVideos;
  std::string webRoot;
  std::string appBaseUrl;  // the app's public origin, where the share page's own address points
  std::shared_ptr<TendingService> tendingService;
  std::shared_ptr<ReminderSweep> reminderSweep;
  std::shared_ptr<ReminderRepository> reminderRepo;
  std::shared_ptr<TokenGenerator> tokens;
  std::shared_ptr<Clock> clock;
  std::string remindersAdminToken;
  // The activity, the progress, the share page, its card and video, and the gallery read the engine's records.
  std::shared_ptr<EngineReadModels> engineReads;
};

// Mounts the roadmap product on the shared app: every roadmap HTTP route (/v1/trees/{id}/…, /gallery, /t/:id,
// /v1/reminders*, /v1/tend*, …), and the retirement of the routes and the socket roadmap's own sync served.
void registerRoutes(drogon::HttpAppFramework& app, const RoadmapDeps& deps);

}

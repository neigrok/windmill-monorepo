#pragma once

#include "platform/application/AuthService.h"
#include "products/gym/ports/CatalogRepository.h"
#include "products/gym/ports/NotesRepository.h"
#include "products/gym/ports/ProgramRepository.h"
#include "products/gym/application/TrainingService.h"
#include "products/gym/ports/BodyweightRepository.h"
#include "products/gym/ports/PreferencesRepository.h"

#include <drogon/HttpAppFramework.h>

#include <memory>
#include <string>

namespace wm::gym {

// The HTTP collaborators, built once in main.cpp. Reads use repositories or the services that derive
// their answers; imports use the same write door GymTools uses.
struct GymDeps {
  std::shared_ptr<TrainingService> trainingService;
  std::shared_ptr<GymWriteDoor> door;
  std::shared_ptr<CatalogRepository> catalog;
  std::shared_ptr<ProgramRepository> program;
  std::shared_ptr<NotesRepository> notes;
  std::shared_ptr<PreferencesRepository> preferences;
  std::shared_ptr<BodyweightRepository> bodyweight;
  std::shared_ptr<AuthService> authService;
  std::string appBaseUrl;                  // the browser app's origin — a workout share's link
};

// Mounts the gym product on the shared app: every /v1/gym/* route. All of them are owner-scoped
// except the two public share reads, where the token in the path is the whole credential, and the
// retired paths, which answer before any credential. main.cpp calls this beside the roadmap and
// journal mounts.
void registerRoutes(drogon::HttpAppFramework& app, const GymDeps& deps);

}

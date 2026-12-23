#pragma once

#include "platform/domain/ProductService.h"
#include "platform/ports/Clock.h"

#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>

#include <memory>
#include <string>
#include <vector>

namespace wm {

// This backend's sync engine stopped for gym and journal, for the day their data moves to their own services
// (gym-service.md §11.2, journal-service.md §8.4): it serves none of the doors that read or write their data, and main
// starts none of their background work. Sign-in, roadmap's own doors and an account's deletion go on.
class SyncStop {
public:
  static constexpr int kRetryAfterSeconds = 30;

  // The stop WINDMILL_SYNC_STOPPED, `setting`, asks for: `1` stops, and unset or empty runs, answering null. Any other value
  // throws, so a value meant to stop never leaves the engine running unnoticed. So does a stop while gym's or journal's
  // service is not among those `called`, naming its variables: it would never be told of an account erased meanwhile, and
  // would keep the copy it had made. `epoch` is the engine's.
  static std::shared_ptr<const SyncStop> from(const char* setting, const std::vector<ProductService>& called,
                                              std::string mcpPath, std::string epoch, Clock& clock);

  // The 503 to a request for a door the stop closes, Retry-After kRetryAfterSeconds: under `/v1/sync` in the engine's own
  // form, which its clients wait out as it says, and under `/v1/gym`, `/v1/journal`, `/v1/admin/journal` and at the MCP path
  // a sentence a person can read with `unavailable`. nullptr to every other request, and to a preflight.
  drogon::HttpResponsePtr refusal(const drogon::HttpRequestPtr& request) const;

private:
  SyncStop(std::string mcpPath, std::string epoch, Clock& clock);

  std::string mcpPath_;
  std::string epoch_;
  Clock& clock_;
};

}

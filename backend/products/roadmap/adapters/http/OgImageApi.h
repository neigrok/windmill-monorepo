#pragma once

#include "platform/application/AuthService.h"
#include "products/roadmap/ports/OgImageRepository.h"
#include "products/roadmap/application/EngineReadModels.h"

#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>

#include <functional>
#include <memory>
#include <string>

namespace wm {

using HttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;

// Per-tree share unfurl cards: PUT is owner-only, GET /og/:id.png is gated by canRead. Any miss
// redirects to the generic card rather than 404.
class OgImageApi {
public:
  OgImageApi(std::shared_ptr<OgImageRepository> images,
             std::shared_ptr<AuthService> auth, std::shared_ptr<EngineReadModels> engine);

  void putImage(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& id);
  void getImage(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& id);

private:
  std::shared_ptr<OgImageRepository> images_;
  std::shared_ptr<AuthService> auth_;
  // The tree's access, read from the engine's records.
  std::shared_ptr<EngineReadModels> engine_;
};

}

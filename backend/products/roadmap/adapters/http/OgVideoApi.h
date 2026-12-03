#pragma once

#include "platform/application/AuthService.h"
#include "products/roadmap/ports/OgVideoRepository.h"
#include "products/roadmap/application/EngineReadModels.h"

#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>

#include <functional>
#include <memory>
#include <string>

namespace wm {

using HttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;

// Per-tree share videos: PUT is owner-only, GET is gated by canRead. There is no generic
// fallback here — any miss is a plain 404.
class OgVideoApi {
public:
  OgVideoApi(std::shared_ptr<OgVideoRepository> videos,
             std::shared_ptr<AuthService> auth, std::shared_ptr<EngineReadModels> engine);

  void putVideo(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& id);
  void getVideo(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& id);

private:
  std::shared_ptr<OgVideoRepository> videos_;
  std::shared_ptr<AuthService> auth_;
  // The tree's access, read from the engine's records.
  std::shared_ptr<EngineReadModels> engine_;
};

}

#pragma once

#include "platform/application/AuthService.h"
#include "platform/ports/FailureReporter.h"
#include "products/roadmap/application/EngineReadModels.h"
#include "products/roadmap/ports/TreeForks.h"
#include "products/roadmap/domain/Ids.h"

#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>
#include <json/json.h>

#include <cstddef>
#include <functional>
#include <memory>
#include <optional>

namespace wm {

using HttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;

// A roadmap's fork, its progress and its activity. The progress and the activity read the engine's records
// (roadmap-on-the-engine.md §7); the fork goes through roadmap's door.
class TreeApi {
public:
  // `failures` takes the failure of every read this route observes; none reports it as the request's Issue, as the
  // server does.
  TreeApi(std::shared_ptr<AuthService> auth, std::shared_ptr<TreeForks> fork, std::shared_ptr<EngineReadModels> engine,
          std::shared_ptr<FailureReporter> failures);

  void forkTree(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& treeId);
  void getProgress(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& treeId);
  void getActivity(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& treeId);

  // What GET /v1/trees/{id}/progress and GET /v1/trees/{id}/activity answer `caller` with, nothing where they answer 404.
  std::optional<Json::Value> progressAnswer(const std::string& treeId, const std::optional<UserId>& caller);
  std::optional<Json::Value> activityAnswer(const std::string& treeId, const std::optional<UserId>& caller, Seq since,
                                            std::size_t limit);

private:
  // The read gate every read of the engine's records shares: answers false without a reason when the roadmap does not
  // stand, the caller may not read it, or the read fails, which files one Issue under `roadmap.tree.read`.
  bool readRecords(const std::string& treeId, const std::optional<UserId>& caller,
                   const std::function<void(const ReadableRoadmap&)>& read);

  std::shared_ptr<AuthService> auth_;
  std::shared_ptr<TreeForks> fork_;
  std::shared_ptr<EngineReadModels> engine_;
  std::shared_ptr<FailureReporter> failures_;
};

}

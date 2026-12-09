#pragma once

#include "platform/application/AuthService.h"
#include "platform/ports/FailureReporter.h"

#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>
#include <functional>
#include <memory>

namespace wm {

// GET /v1/ai/allowance: the backend keeps no AI allowance, so a signed-in caller is told it is not enabled. The AI service
// answers the allowance a person has.
class AiAllowanceApi {
public:
  AiAllowanceApi(std::shared_ptr<AuthService> auth, std::shared_ptr<FailureReporter> failures);
  void get(const drogon::HttpRequestPtr& request,
           std::function<void(const drogon::HttpResponsePtr&)>&& reply);

private:
  std::shared_ptr<AuthService> auth_;
  std::shared_ptr<FailureReporter> failures_;
};

}

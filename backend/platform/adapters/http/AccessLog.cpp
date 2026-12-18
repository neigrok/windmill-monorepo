#include "platform/adapters/http/AccessLog.h"

#include "platform/adapters/http/Caller.h"
#include "platform/adapters/http/WriteRoutes.h"

#include <trantor/utils/Logger.h>

#include <chrono>
#include <string>

namespace wm {

namespace {
constexpr char kStartAttribute[] = "wm.received";
constexpr char kRouteAttribute[] = "wm.route";

// A probe fires every few seconds forever and says nothing when it is healthy, so it stays at debug: the public
// listener's routes, and the internal listener's `/health`. `path` is the route a request matched.
bool isProbe(const std::string& path) {
  return path == "/healthz" || path == "/v1/health" || path == "/" || path == "/health";
}
}

Severity accessSeverity(const drogon::HttpRequestPtr& request, const drogon::HttpResponsePtr& response) {
  if (writeFailureReported(request)) return Severity::error;
  const int status = static_cast<int>(response->getStatusCode());
  // A write that settled as an expected outcome before its answer, as a report finding nothing to record, is no refusal
  // whatever 4xx it answered; a server failure after it stays one.
  if (status < 500 && writeFinishedQuietly(request)) return Severity::info;
  const Severity severity = severityForStatus(status);
  if (severity == Severity::error && writeHttpOutcome(response, httpOperation(request), writeRoutePolicy(request)) != "failed")
    return Severity::warn;
  return severity;
}

std::string accessLine(const std::string& method, const std::string& path, int status,
                       long long micros, const std::string& caller) {
  // Every caller-steered field goes through the hygiene in LogFormat before it is concatenated.
  std::string line = "http " + loggableField(method) + " " + loggableField(redactedPath(path)) +
                     " " + std::to_string(status) + " " + tookMs(micros) + "ms";
  line += " caller=" + (caller.empty() ? std::string("anon") : loggableField(caller));
  return line;
}

void installAccessLog(drogon::HttpAppFramework& app) {
  // Stamped before routing so the measurement includes everything the server does with the request.
  app.registerPreRoutingAdvice([](const drogon::HttpRequestPtr& req) {
    req->attributes()->insert(kStartAttribute, std::chrono::steady_clock::now());
  });

  // The route a request matched, copied while the framework still holds it: a request a worker answers once the
  // framework has stopped would read the pattern out of a router that is gone.
  app.registerPreHandlingAdvice([](const drogon::HttpRequestPtr& req) {
    req->attributes()->insert(kRouteAttribute, std::string(req->matchedPathPattern()));
  });

  app.registerPostHandlingAdvice([](const drogon::HttpRequestPtr& req,
                                    const drogon::HttpResponsePtr& resp) {
    const std::string route = req->attributes()->find(kRouteAttribute) ? req->attributes()->get<std::string>(kRouteAttribute) : std::string{};
    const std::string path = route.empty() ? std::string("unmatched") : route;
    const int status = static_cast<int>(resp->getStatusCode());

    long long micros = -1;
    if (req->attributes()->find(kStartAttribute)) {
      const auto started = req->attributes()->get<std::chrono::steady_clock::time_point>(kStartAttribute);
      micros = std::chrono::duration_cast<std::chrono::microseconds>(
                   std::chrono::steady_clock::now() - started)
                   .count();
    }

    std::string caller;
    if (req->attributes()->find(kCallerAttribute))
      caller = req->attributes()->get<std::string>(kCallerAttribute);

    const std::string line = accessLine(req->methodString(), path, status, micros, caller);
    if (isProbe(path)) {
      LOG_DEBUG << line;
      return;
    }
    switch (accessSeverity(req, resp)) {
      case Severity::error: LOG_ERROR << line; return;
      case Severity::warn: LOG_WARN << line; return;
      case Severity::info: LOG_INFO << line; return;
    }
  });
}

}

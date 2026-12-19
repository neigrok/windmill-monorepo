#pragma once

#include "platform/application/WriteObservation.h"
#include "platform/adapters/http/JsonReply.h"

#include <drogon/drogon.h>

#include <algorithm>
#include <functional>
#include <memory>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace wm {

using WriteHttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;
inline constexpr char kWriteObservationAttribute[] = "wm.write_observation";

struct WriteRoutePolicy {
  std::string cacheControl;
  std::string failureOperation;
  std::vector<std::string> unavailableRefusals;
};

struct WriteRoute {
  std::string path;
  std::string operation;
  std::string product;
  std::string door;
  std::vector<drogon::HttpMethod> methods;
  bool retired = false;
  WriteRoutePolicy policy;
};

bool mutatingMethod(drogon::HttpMethod method);
std::string routeOperation(const std::string& product, const std::string& path,
                           const std::vector<drogon::HttpMethod>& methods);
void declareWriteRoute(WriteRoute route);
std::vector<WriteRoute> registeredWriteRoutes();
// A route WriteRoutes registers for a read: no observation, but its static operation still names it (httpOperation).
void declareReadRoute(WriteRoute route);
std::vector<WriteRoute> registeredReadRoutes();
// Whether the request matched a retired path: its tombstone answers it, and no rate limit counts it.
bool retiredRoute(const drogon::HttpRequestPtr& request);
// What a retired path answers: 410 `client-update-required`, with the sentence an old client shows.
drogon::HttpResponsePtr retiredRouteResponse();
std::shared_ptr<WriteObservation> beginWriteRequest(const drogon::HttpRequestPtr& request);
std::shared_ptr<WriteObservation> beginWriteRequest(const drogon::HttpRequestPtr& request,
                                                  const WriteRoute& route);
// The policy of the write route the request matched, none for any other request.
WriteRoutePolicy writeRoutePolicy(const drogon::HttpRequestPtr& request);
void applyWriteResponsePolicy(const drogon::HttpRequestPtr& request, const drogon::HttpResponsePtr& response);
void finishWriteRequest(const drogon::HttpRequestPtr& request, const drogon::HttpResponsePtr& response);
// The static operation of the route the request matched: its write route's, else its declared read route's, else empty.
std::string httpOperation(const drogon::HttpRequestPtr& request);
// Keeps in each request the route it matched, copied before its handler runs, while the framework still holds it.
void keepMatchedRoutes(drogon::HttpAppFramework& app);
// The route the request matched as kept before its handler ran, `unmatched` without one; never the router quit frees.
std::string matchedRoute(const drogon::HttpRequestPtr& request);
// Whether the request's write observation failed or its request reported a failure; false without one.
bool writeFailureReported(const drogon::HttpRequestPtr& request);
// Whether the request's write finished at the level `ok` takes before its answer was logged; false without one.
bool writeFinishedQuietly(const drogon::HttpRequestPtr& request);
void writeHttpFailure(const drogon::HttpRequestPtr& request, const std::exception& error);
void writeHttpFailureUnknown(const drogon::HttpRequestPtr& request);
std::string writeHttpOutcome(const drogon::HttpResponsePtr& response, const std::string& operation,
                             const WriteRoutePolicy& policy = {});
void installPrivacySafeExceptionHandler(drogon::HttpAppFramework& app,
    std::function<void(const std::exception&, const drogon::HttpRequestPtr&)> onFailure = {},
    bool jsonError = false);

template <typename Run>
decltype(auto) observeHttpWork(const drogon::HttpRequestPtr& request, Run&& run) {
  const auto observation = beginWriteRequest(request);
  if (!observation) return std::forward<Run>(run)();
  WriteContext context(*observation);
  try {
    return std::forward<Run>(run)();
  } catch (const std::exception& error) {
    observation->fail(error);
    throw;
  } catch (...) {
    observation->failUnknown();
    throw;
  }
}

template <typename Callback>
auto observedHttpCallback(const drogon::HttpRequestPtr& request, Callback callback) {
  return [request, callback = std::move(callback)](auto&&... arguments) mutable -> decltype(auto) {
    return observeHttpWork(request, [&]() -> decltype(auto) {
      return callback(std::forward<decltype(arguments)>(arguments)...);
    });
  };
}

namespace detail {

template <typename Signature> struct ObservedHttpHandler;

template <typename Host, typename... Arguments>
struct ObservedHttpHandler<void (Host::*)(const drogon::HttpRequestPtr&, WriteHttpCallback&&,
                                         Arguments...) const> {
  template <typename Handler>
  static auto wrap(const WriteRoute& route, Handler handler) {
    return [route, handler = std::move(handler)](const drogon::HttpRequestPtr& request,
                                               WriteHttpCallback&& callback, Arguments... arguments) {
      beginWriteRequest(request, route);
      WriteHttpCallback observed = observedHttpCallback(request,
          [request, callback = std::move(callback)](const drogon::HttpResponsePtr& response) {
            callback(response);
            finishWriteRequest(request, response);
          });
      observeHttpWork(request, [&] {
        handler(request, std::move(observed), std::forward<Arguments>(arguments)...);
      });
    };
  }
};

}

class WriteRoutes {
public:
  explicit WriteRoutes(drogon::HttpAppFramework& app, std::string product,
                       std::string door = "rest")
      : app_(app), product_(std::move(product)), door_(std::move(door)) {}

  template <typename Handler>
  void registerHandler(const std::string& path, Handler handler,
                       const std::vector<drogon::HttpMethod>& methods) {
    for (const auto method : methods) {
      if (!mutatingMethod(method)) continue;
      registerWriteHandler(routeOperation(product_, path, methods), path, std::move(handler), methods);
      return;
    }
    declareReadRoute({path, routeOperation(product_, path, methods), product_, door_, methods});
    std::vector<drogon::internal::HttpConstraint> constraints;
    for (const auto method : methods) constraints.emplace_back(method);
    app_.registerHandler(path, std::move(handler), constraints);
  }

  template <typename Handler>
  void registerWriteHandler(const std::string& operation, const std::string& path, Handler handler,
                            const std::vector<drogon::HttpMethod>& methods, WriteRoutePolicy policy = {}) {
    registerRoute({path, operation, product_, door_, methods, false, std::move(policy)}, std::move(handler));
  }

  // A path an installed client still calls after what it served moved elsewhere, a read or a write: it answers
  // retiredRouteResponse() before auth with nothing behind it, and is observed like any write.
  void retire(drogon::HttpMethod method, const std::string& path) {
    const WriteRoute route{path, routeOperation(product_, path, {method}), product_, door_, {method}, true};
    switch (std::count(path.begin(), path.end(), '{')) {
      case 0:
        registerRoute(route, [](const drogon::HttpRequestPtr&, WriteHttpCallback&& cb) { cb(retiredRouteResponse()); });
        return;
      case 1:
        registerRoute(route, [](const drogon::HttpRequestPtr&, WriteHttpCallback&& cb, const std::string&) {
          cb(retiredRouteResponse());
        });
        return;
      case 2:
        registerRoute(route, [](const drogon::HttpRequestPtr&, WriteHttpCallback&& cb, const std::string&,
                                const std::string&) { cb(retiredRouteResponse()); });
        return;
      case 3:
        registerRoute(route, [](const drogon::HttpRequestPtr&, WriteHttpCallback&& cb, const std::string&,
                                const std::string&, const std::string&) { cb(retiredRouteResponse()); });
        return;
      default:
        throw std::logic_error("a retired path names at most three parameters: " + path);
    }
  }

  // A WebSocket path an installed client still opens after what it served moved elsewhere. Its upgrade and a plain GET
  // of it both answer retiredRouteResponse() before auth, observed as the path's retired GET: a browser cannot read why
  // an upgrade failed, so it reads the plain GET.
  void retireSocket(const std::string& path);

private:
  template <typename Handler>
  void registerRoute(WriteRoute route, Handler handler) {
    declareWriteRoute(route);
    std::vector<drogon::internal::HttpConstraint> constraints;
    for (const auto method : route.methods) constraints.emplace_back(method);
    app_.registerHandler(route.path, detail::ObservedHttpHandler<decltype(&Handler::operator())>::wrap(
                                   route, std::move(handler)), constraints);
  }

  drogon::HttpAppFramework& app_;
  std::string product_;
  std::string door_;
};

}

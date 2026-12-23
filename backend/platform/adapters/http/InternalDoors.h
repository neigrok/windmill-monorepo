#pragma once

#include "platform/ai_passes/SignServerPass.h"
#include "platform/application/AuthService.h"
#include "platform/application/CredentialResolution.h"
#include "platform/domain/ProductService.h"

#include <drogon/HttpAppFramework.h>
#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>

#include <algorithm>
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace wm {

using HttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;

// The backend's second listener, on the internal-doors network, where the product services call the platform
// (roadmap-service.md §8.5, gym-service.md §8.4, journal-service.md §8.4). It serves the doors and `/health` alone, and the
// public listener serves none of them. Each service presents a secret of its own, and the secret says which service asks,
// so it opens that service's doors and no other's.
class InternalListener {
public:
  static constexpr char kDefaultAddress[] = "127.0.0.1:8081";

  // `<SERVICE>_PLATFORM_SECRET`, one or more, turns the listener on, at WINDMILL_INTERNAL_ADDRESS or else
  // kDefaultAddress; nullopt while no service has one. The address is a host and a port, an IPv6 host in brackets, and its
  // host is resolved here, once, to the address the listener binds: of a name's several, the first IPv4 one. A refusal
  // names the variable, never a value: an address with no secret, one that is not a host and a port, a host that does not
  // resolve, or the public listener's port `publicPort`. The secrets are ServiceSettings', no two of them equal.
  static std::optional<InternalListener> from(const char* address,
                                              const std::map<ProductService, std::string>& platformSecrets,
                                              int publicPort);

  const std::string& host() const { return host_; }
  std::uint16_t port() const { return port_; }

  // What `request` is answered before it is routed, so each listener serves its own paths alone: nullptr to route it. A
  // bare 404 to a request for `/health` or under `/internal/` on any other listener, and on this one to any other path.
  // A bare 401 to a door's request whose one Authorization is not `Bearer <secret>` with some service's secret, compared
  // in constant time; `/health` takes no secret.
  drogon::HttpResponsePtr admit(const drogon::HttpRequestPtr& request) const;

  // A bare 404 to a request that reached another listener's port; nullptr to one that reached this one's.
  drogon::HttpResponsePtr elsewhere(const drogon::HttpRequestPtr& request) const;

  // The service whose secret `request` presents, none where it presents no service's.
  std::optional<ProductService> asker(const drogon::HttpRequestPtr& request) const;

  // The services that hold a secret, in kProductServices' order.
  std::vector<ProductService> askers() const;

  // `door` on `doors` as a route serves it to the services of `askers`, told which of them asks: a request that reached
  // another listener's port is answered elsewhere's 404, one with another service's secret a bare 401, and neither asks the
  // door. Every door is registered through it, so none serves on the public listener even should a request reach it past
  // admit.
  template <typename Doors, typename... PathParameters>
  auto guarded(std::vector<ProductService> askers, std::shared_ptr<Doors> doors,
               void (Doors::*door)(const drogon::HttpRequestPtr&, HttpCallback&&, ProductService,
                                   PathParameters...)) const {
    return [listener = *this, askers = std::move(askers), doors = std::move(doors), door](
               const drogon::HttpRequestPtr& req, HttpCallback&& cb, PathParameters... parameters) {
      if (const drogon::HttpResponsePtr refused = listener.elsewhere(req)) {
        cb(refused);
        return;
      }
      const std::optional<ProductService> asker = listener.asker(req);
      if (!asker || std::find(askers.begin(), askers.end(), *asker) == askers.end()) {
        cb(listener.unopened(asker));
        return;
      }
      ((*doors).*door)(req, std::move(cb), *asker, parameters...);
    };
  }

private:
  InternalListener(std::string host, std::uint16_t port, const std::map<ProductService, std::string>& platformSecrets);

  // The bare 401 to a door's request `asker`'s secret does not open, or that presents none, in one line naming whose.
  drogon::HttpResponsePtr unopened(std::optional<ProductService> asker) const;

  std::string host_;
  std::uint16_t port_ = 0;
  // The SHA-256 of each service's secret, so a comparison takes as long whatever the length of what a request presents.
  std::map<ProductService, std::string> secretDigests_;
};

// The doors the product services call on the internal listener (roadmap-service.md §8.5, journal-service.md §8.4). An error
// answers with no body, but a refused pass, whose `code` says how the person answered; no line names a token, a replica, a
// pass or an id.
class InternalDoorsApi {
public:
  // `passes` is null on a backend with no pass signing key, whose pass door answers 503.
  InternalDoorsApi(std::shared_ptr<CredentialResolution> credentials, std::shared_ptr<AuthService> sessions,
                   std::shared_ptr<SignServerPass> passes);

  void health(const drogon::HttpRequestPtr& req, HttpCallback&& cb);  // GET /health
  void resolveCredential(const drogon::HttpRequestPtr& req, HttpCallback&& cb,  // POST /internal/credentials/resolve
                         ProductService asker);
  void recordReplica(const drogon::HttpRequestPtr& req, HttpCallback&& cb,  // PUT /internal/sessions/{sid}/replicas/<asker>
                     ProductService asker, const std::string& sessionId);
  void signAiPass(const drogon::HttpRequestPtr& req, HttpCallback&& cb,  // POST /internal/ai-passes
                  ProductService asker);

private:
  std::shared_ptr<CredentialResolution> credentials_;
  std::shared_ptr<AuthService> sessions_;
  std::shared_ptr<SignServerPass> passes_;
};

// Mounts `listener`'s admission on `app` as its next sync advice, and behind it the doors of the services that hold a
// secret: every one's resolution and its own replicas, and journal's passes. Registered ahead of every
// advice that reads a request, so no other advice sees one the listener refuses.
void registerInternalDoors(drogon::HttpAppFramework& app, const InternalListener& listener,
                           std::shared_ptr<InternalDoorsApi> doors);

}

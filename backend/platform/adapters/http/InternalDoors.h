#pragma once

#include "platform/application/AuthService.h"
#include "platform/application/CredentialResolution.h"

#include <drogon/HttpAppFramework.h>
#include <drogon/HttpRequest.h>
#include <drogon/HttpResponse.h>

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <utility>

namespace wm {

using HttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;

// The backend's second listener, on the internal-doors network, where the platform's own services call the platform
// (roadmap-service.md §8.5). It serves the doors and `/health` alone, and the public listener serves none of them. One
// secret opens every path under `/internal/`, for whichever service holds it.
class InternalListener {
public:
  static constexpr char kDefaultAddress[] = "127.0.0.1:8081";

  // ROADMAP_PLATFORM_SECRET turns the listener on, at WINDMILL_INTERNAL_ADDRESS or else kDefaultAddress; nullopt while the
  // secret is unset. The address is a host and a port, an IPv6 host in brackets, and its host is resolved here, once, to
  // the address the listener binds: of a name's several, the first IPv4 one. A refusal names the variable, never a
  // value: an address with no secret, one that is not a host and a port, a host that does not resolve, the public
  // listener's port `publicPort`, or a secret holding whitespace or a control character.
  static std::optional<InternalListener> from(const char* address, const char* secret, int publicPort);

  const std::string& host() const { return host_; }
  std::uint16_t port() const { return port_; }

  // What `request` is answered before it is routed, so each listener serves its own paths alone: nullptr to route it. A
  // bare 404 to a request for `/health` or under `/internal/` on any other listener, and on this one to any other path.
  // A bare 401 to a door's request whose one Authorization is not `Bearer <secret>`, compared in constant time; `/health`
  // takes no secret.
  drogon::HttpResponsePtr admit(const drogon::HttpRequestPtr& request) const;

  // A bare 404 to a request that reached another listener's port; nullptr to one that reached this one's.
  drogon::HttpResponsePtr elsewhere(const drogon::HttpRequestPtr& request) const;

  // `door` on `doors` as a route serves it: a request that reached another listener's port is answered elsewhere's 404
  // and never asks it. Every door is registered through it, so none serves on the public listener even should a request
  // reach it past admit.
  template <typename Doors, typename... PathParameters>
  auto guarded(std::shared_ptr<Doors> doors,
               void (Doors::*door)(const drogon::HttpRequestPtr&, HttpCallback&&, PathParameters...)) const {
    return [listener = *this, doors = std::move(doors), door](const drogon::HttpRequestPtr& req, HttpCallback&& cb,
                                                             PathParameters... parameters) {
      if (const drogon::HttpResponsePtr refused = listener.elsewhere(req)) {
        cb(refused);
        return;
      }
      ((*doors).*door)(req, std::move(cb), parameters...);
    };
  }

private:
  InternalListener(std::string host, std::uint16_t port, const std::string& secret);

  std::string host_;
  std::uint16_t port_ = 0;
  // The SHA-256 of the secret, so the comparison takes as long whatever the length of what a request presents.
  std::string secretDigest_;
};

// The doors the roadmap service calls on the internal listener (roadmap-service.md §8.5). An error answers with no body;
// no line names a token, a replica or a session's id.
class InternalDoorsApi {
public:
  InternalDoorsApi(std::shared_ptr<CredentialResolution> credentials, std::shared_ptr<AuthService> sessions);

  void health(const drogon::HttpRequestPtr& req, HttpCallback&& cb);             // GET  /health
  void resolveCredential(const drogon::HttpRequestPtr& req, HttpCallback&& cb);  // POST /internal/credentials/resolve
  void recordRoadmapReplica(const drogon::HttpRequestPtr& req, HttpCallback&& cb,  // PUT  /internal/sessions/{sid}/replicas/roadmap
                            const std::string& sessionId);

private:
  std::shared_ptr<CredentialResolution> credentials_;
  std::shared_ptr<AuthService> sessions_;
};

// Mounts `listener`'s admission on `app` as its next sync advice, and the doors behind it. Registered ahead of every
// advice that reads a request, so no other advice sees one the listener refuses.
void registerInternalDoors(drogon::HttpAppFramework& app, const InternalListener& listener,
                           std::shared_ptr<InternalDoorsApi> doors);

}

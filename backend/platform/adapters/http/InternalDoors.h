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

namespace wm {

using HttpCallback = std::function<void(const drogon::HttpResponsePtr&)>;

// The backend's second listener, on the internal-doors network, where the platform's own services call the platform
// (roadmap-service.md §8.5). It serves the doors and `/health` alone, and the public listener serves none of them.
class InternalListener {
public:
  static constexpr char kDefaultAddress[] = "0.0.0.0:8081";

  // ROADMAP_PLATFORM_SECRET turns the listener on, at WINDMILL_INTERNAL_ADDRESS or else kDefaultAddress; nullopt while the
  // secret is unset. A refusal names the variable, never a value: an address with no secret, an address that is not an
  // IP and a port (an IPv6 one in brackets), the public listener's port `publicPort`, or a secret holding whitespace or a
  // control character.
  static std::optional<InternalListener> from(const char* address, const char* secret, int publicPort);

  const std::string& host() const { return host_; }
  std::uint16_t port() const { return port_; }

  // What `request` is answered before it is routed, so each listener serves its own paths alone: nullptr to route it. A
  // bare 404 to a request for `/health` or under `/internal/` on any other listener, and on this one to any other path.
  // A bare 401 to a door's request whose one Authorization is not `Bearer <secret>`, compared in constant time; `/health`
  // takes no secret.
  drogon::HttpResponsePtr admit(const drogon::HttpRequestPtr& request) const;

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

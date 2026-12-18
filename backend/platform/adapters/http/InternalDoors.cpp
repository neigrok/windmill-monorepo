#include "platform/adapters/http/InternalDoors.h"

#include "platform/adapters/http/Caller.h"  // secretEqual
#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/domain/Ids.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"

#include <arpa/inet.h>
#include <trantor/utils/Logger.h>

#include <algorithm>
#include <cctype>
#include <stdexcept>
#include <string_view>
#include <utility>
#include <vector>

namespace wm {

namespace {
// The product whose grants the resolve door answers: the roadmap service's, which `/roadmap/mcp` serves.
constexpr char kServedProduct[] = "roadmap";

std::string lowered(std::string_view value) {
  std::string out(value);
  std::transform(out.begin(), out.end(), out.begin(), [](unsigned char c) { return std::tolower(c); });
  return out;
}

drogon::HttpResponsePtr bare(drogon::HttpStatusCode status) {
  auto response = drogon::HttpResponse::newHttpResponse();
  response->setStatusCode(status);
  return response;
}

// An IP and a port as a socket address is written: `0.0.0.0:8081`, `[::]:8081`; the port 1 to 65535 in decimal.
std::optional<std::pair<std::string, std::uint16_t>> listenAddress(std::string_view address) {
  const std::size_t colon = address.rfind(':');
  if (colon == std::string_view::npos) return std::nullopt;
  const std::string_view written = address.substr(0, colon);
  const std::string_view digits = address.substr(colon + 1);
  if (digits.empty() || digits.size() > 5 || !std::all_of(digits.begin(), digits.end(), ::isdigit)) return std::nullopt;
  const unsigned long port = std::stoul(std::string(digits));
  if (port == 0 || port > 65535) return std::nullopt;

  in_addr v4{};
  const std::string host(written);
  if (inet_pton(AF_INET, host.c_str(), &v4) == 1) return std::pair{host, static_cast<std::uint16_t>(port)};
  if (written.size() < 2 || written.front() != '[' || written.back() != ']') return std::nullopt;
  in6_addr v6{};
  const std::string bracketed(written.substr(1, written.size() - 2));
  if (inet_pton(AF_INET6, bracketed.c_str(), &v6) != 1) return std::nullopt;
  return std::pair{bracketed, static_cast<std::uint16_t>(port)};
}

// One Authorization line, as received, holding `Bearer <secret>`: the scheme in any ASCII case and one space, space and
// tab trimmed around the value. Two lines, or none, present no secret.
bool presentsSecret(const drogon::HttpRequestPtr& request, const std::string& secretDigest) {
  std::vector<std::string> values;
  for (const auto& [name, value] : request->headerOccurrences())
    if (lowered(name) == "authorization") values.push_back(value);
  if (values.size() != 1) return false;
  const std::string& sent = values.front();
  const std::size_t begin = sent.find_first_not_of(" \t");
  if (begin == std::string::npos) return false;
  const std::string value = sent.substr(begin, sent.find_last_not_of(" \t") - begin + 1);
  constexpr std::string_view scheme = "bearer ";
  if (value.size() <= scheme.size() || lowered(std::string_view(value).substr(0, scheme.size())) != scheme) return false;
  return secretEqual(sync::sha256(std::string_view(value).substr(scheme.size())).hex(), secretDigest);
}

struct ResolveRequest {
  std::string token;
  Audience audience;
};

// `{"token": <string>, "audience": "app" | "mcp"}` as strict JSON; a field the door does not know is ignored.
std::optional<ResolveRequest> resolveRequest(std::string_view body) {
  Json::Value request;
  try {
    request = sync::parseJson(body);
  } catch (const sync::JsonError&) {
    return std::nullopt;
  }
  if (!request.isObject() || !request["token"].isString() || !request["audience"].isString()) return std::nullopt;
  const std::string audience = request["audience"].asString();
  if (audience == "app") return ResolveRequest{request["token"].asString(), Audience::app};
  if (audience == "mcp") return ResolveRequest{request["token"].asString(), Audience::mcp};
  return std::nullopt;
}

// `{"replica": "rp_<32 lowercase hex>"}` as strict JSON; a field the door does not know is ignored.
std::optional<std::string> reportedReplica(std::string_view body) {
  Json::Value report;
  try {
    report = sync::parseJson(body);
  } catch (const sync::JsonError&) {
    return std::nullopt;
  }
  if (!report.isObject() || !report["replica"].isString()) return std::nullopt;
  const std::string replica = report["replica"].asString();
  if (!isReplicaId(replica)) return std::nullopt;
  return replica;
}

std::string kindName(ResolvedCredential::Kind kind) {
  switch (kind) {
    case ResolvedCredential::Kind::session: return "session";
    case ResolvedCredential::Kind::mcpKey: return "mcpKey";
    case ResolvedCredential::Kind::oauthToken: return "oauthToken";
  }
  throw std::logic_error("a credential of no kind");
}

// §8.5's answer: the kind, and for a credential its id, account and expiry where it has one, and an MCP credential's
// grants on the served product.
Json::Value resolution(const std::optional<ResolvedCredential>& credential) {
  Json::Value body(Json::objectValue);
  if (!credential) {
    body["kind"] = "unknown";
    return body;
  }
  body["kind"] = kindName(credential->kind);
  body["id"] = credential->id;
  body["account"] = credential->account.str();
  if (credential->expiresAt) body["expiresAt"] = static_cast<Json::Int64>(*credential->expiresAt);
  switch (credential->kind) {
    case ResolvedCredential::Kind::session:
      return body;
    case ResolvedCredential::Kind::mcpKey:
    case ResolvedCredential::Kind::oauthToken:
      break;
  }
  Json::Value grants(Json::arrayValue);
  for (const std::string& grant : credential->grants.grantsFor(kServedProduct)) grants.append(grant);
  body["grants"] = grants;
  return body;
}
}

std::optional<InternalListener> InternalListener::from(const char* address, const char* secret, int publicPort) {
  const bool hasAddress = address && *address;
  const bool hasSecret = secret && *secret;
  if (!hasSecret && !hasAddress) return std::nullopt;
  if (!hasSecret)
    throw std::invalid_argument("ROADMAP_PLATFORM_SECRET is required with WINDMILL_INTERNAL_ADDRESS: its doors take no "
                                "request without it");

  const auto listen = listenAddress(hasAddress ? address : kDefaultAddress);
  if (!listen)
    throw std::invalid_argument("WINDMILL_INTERNAL_ADDRESS must be an IP address and a port, such as 0.0.0.0:8081");
  if (listen->second == publicPort)
    throw std::invalid_argument("WINDMILL_INTERNAL_ADDRESS must name a port other than PORT, the public listener's");

  const std::string_view key(secret);
  if (std::any_of(key.begin(), key.end(), [](unsigned char c) { return c <= ' ' || c == 0x7f; }))
    throw std::invalid_argument("ROADMAP_PLATFORM_SECRET must hold no whitespace or control characters");
  return InternalListener(listen->first, listen->second, std::string(key));
}

InternalListener::InternalListener(std::string host, std::uint16_t port, const std::string& secret)
    : host_(std::move(host)), port_(port), secretDigest_(sync::sha256(secret).hex()) {}

drogon::HttpResponsePtr InternalListener::admit(const drogon::HttpRequestPtr& request) const {
  // Drogon routes a path in any case, so the listener reads it lowercased, as the router does.
  const std::string path = lowered(request->path());
  const bool open = path == "/health";
  const bool door = path.starts_with("/internal/");
  if (request->localAddr().toPort() != port_) return open || door ? bare(drogon::k404NotFound) : nullptr;

  if (open) return nullptr;
  if (!door) return bare(drogon::k404NotFound);

  if (!presentsSecret(request, secretDigest_)) {
    LOG_WARN << "internal listener: refused 401 a door's request whose Authorization is not one Bearer "
                "ROADMAP_PLATFORM_SECRET; on internal-doors that means the services hold different secrets";
    return bare(drogon::k401Unauthorized);
  }
  return nullptr;
}

InternalDoorsApi::InternalDoorsApi(std::shared_ptr<CredentialResolution> credentials,
                                   std::shared_ptr<AuthService> sessions)
    : credentials_(std::move(credentials)), sessions_(std::move(sessions)) {}

void InternalDoorsApi::health(const drogon::HttpRequestPtr&, HttpCallback&& cb) {
  Json::Value body(Json::objectValue);
  body["status"] = "serving";
  cb(jsonResponse(body));
}

void InternalDoorsApi::resolveCredential(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  const std::optional<ResolveRequest> asked = resolveRequest(req->body());
  if (!asked) {
    LOG_WARN << "internal door POST /internal/credentials/resolve refused 400: its body is not "
                "{\"token\": a string, \"audience\": \"app\" or \"mcp\"}";
    cb(bare(drogon::k400BadRequest));
    return;
  }

  const std::optional<ResolvedCredential> credential = credentials_->resolve(asked->token, asked->audience);
  cb(jsonResponse(resolution(credential)));
}

void InternalDoorsApi::recordRoadmapReplica(const drogon::HttpRequestPtr& req, HttpCallback&& cb,
                                            const std::string& sessionId) {
  const std::optional<std::string> replica = reportedReplica(req->body());
  if (!replica) {
    LOG_WARN << "internal door PUT /internal/sessions/{sid}/replicas/roadmap refused 400: its body is not "
                "{\"replica\": \"rp_\" and 32 lowercase hexadecimal characters}";
    cb(bare(drogon::k400BadRequest));
    return;
  }

  if (!sessions_->recordRoadmapReplica(sessionId, *replica)) {
    cb(bare(drogon::k404NotFound));
    return;
  }
  cb(bare(drogon::k204NoContent));
}

void registerInternalDoors(drogon::HttpAppFramework& app, const InternalListener& listener,
                           std::shared_ptr<InternalDoorsApi> doors) {
  app.registerSyncAdvice([listener](const drogon::HttpRequestPtr& req) { return listener.admit(req); });

  WriteRoutes routes(app, "platform", "internal");
  routes.registerHandler(
      "/health",
      [doors](const drogon::HttpRequestPtr& req, HttpCallback&& cb) { doors->health(req, std::move(cb)); },
      {drogon::Get});
  // A resolution writes nothing, but it is asked with a POST, and is observed as every POST is.
  routes.registerWriteHandler(
      "auth.credentials.resolve", "/internal/credentials/resolve",
      [doors](const drogon::HttpRequestPtr& req, WriteHttpCallback&& cb) { doors->resolveCredential(req, std::move(cb)); },
      {drogon::Post});
  routes.registerWriteHandler(
      "auth.session.roadmap_replica", "/internal/sessions/{sid}/replicas/roadmap",
      [doors](const drogon::HttpRequestPtr& req, WriteHttpCallback&& cb, const std::string& sessionId) {
        doors->recordRoadmapReplica(req, std::move(cb), sessionId);
      },
      {drogon::Put});
}

}

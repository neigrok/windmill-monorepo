#include "platform/ai_installations/AiInstallationApi.h"

#include "platform/adapters/http/Caller.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/ai_service/AiTiers.h"
#include "platform/application/WriteObservation.h"

namespace wm {
namespace {

std::string headerName(std::string value) {
  for (auto& c : value) if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
  return value;
}

std::string trimHeader(const std::string& value) {
  const auto first = value.find_first_not_of(" \t");
  if (first == std::string::npos) return {};
  return value.substr(first, value.find_last_not_of(" \t") - first + 1);
}

bool emptyObject(const drogon::HttpRequestPtr& request) {
  if (request->getBody().size() > 256) return false;
  const auto body = request->getJsonObject();
  return body && body->isObject() && body->empty();
}

drogon::HttpResponsePtr privateResponse(const drogon::HttpResponsePtr& response) {
  response->addHeader("Cache-Control", "no-store");
  return response;
}

Json::Value installationBody(bool bound, const AiInstallationAllowance& quoted) {
  Json::Value body(Json::objectValue);
  body["bound"] = bound;
  // Released builds decode this field, and it goes when none does.
  Json::Value& allowance = body["allowance"];
  allowance["code"] = std::string(quoted.code);
  allowance["currency"] = "USD";
  allowance["period"] = std::string(quoted.period);
  allowance["tier"] = std::string(quoted.tier);
  allowance["configured"] = true;
  allowance["limit"] = formatAiUsd(quoted.amountNanos);
  allowance["used"] = formatAiUsd(0);
  allowance["reserved"] = formatAiUsd(0);
  allowance["remaining"] = formatAiUsd(quoted.amountNanos);
  allowance["resetsAtMs"] = quoted.resetsAtMs ? Json::Value(Json::Int64(*quoted.resetsAtMs)) : Json::Value();
  allowance["budgetResetsAtMs"] = Json::Value();
  return body;
}

}

std::optional<std::string> aiInstallationClientAddress(const sync::HeaderOccurrences& headers,
                                                      const std::string& peer, AiInstallationProxy proxy) {
  std::optional<std::string> forwarded;
  for (const auto& [name, value] : headers) {
    const auto key = headerName(name);
    if (proxy == AiInstallationProxy::Direct &&
        (key == "cf-connecting-ip" || key == "x-forwarded-for" || key == "forwarded")) return std::nullopt;
    if (key != "cf-connecting-ip") continue;
    if (forwarded) return std::nullopt;
    forwarded = trimHeader(value);
  }
  if (proxy == AiInstallationProxy::Cloudflare && !forwarded) return std::nullopt;
  const auto& address = proxy == AiInstallationProxy::Cloudflare ? *forwarded : peer;
  return aiInstallationNetworkAddress(address);
}

AiInstallationApi::AiInstallationApi(std::shared_ptr<AiInstallations> installations, std::shared_ptr<AuthService> auth,
                                     std::shared_ptr<FailureReporter> failures, AiInstallationProxy proxy)
    : installations_(std::move(installations)), auth_(std::move(auth)), failures_(std::move(failures)), proxy_(proxy) {}

AiInstallationAccess AiInstallationApi::resolve(const drogon::HttpRequestPtr& request, bool requireAccount,
                                               bool requireInstallation) const {
  AiInstallationAccess result;
  const SentCaller caller = SentCaller::of(request, *auth_);
  if (caller.credential.fails() || (requireAccount && !caller.user)) {
    result.refusal = "unauthenticated";
    return result;
  }
  result.account = caller.user;
  std::optional<std::string> installationToken;
  for (const auto& [name, value] : request->headerOccurrences()) {
    if (headerName(name) != "x-windmill-installation") continue;
    if (installationToken) {
      result.refusal = "invalid_installation";
      return result;
    }
    installationToken = trimHeader(value);
  }
  if (!installationToken && !requireInstallation) return result;
  if (installationToken) result.installation = installations_->authenticate(*installationToken);
  if (!result.installation) result.refusal = "invalid_installation";
  return result;
}

std::optional<std::string> AiInstallationApi::clientAddress(const drogon::HttpRequestPtr& request) const {
  return aiInstallationClientAddress(request->headerOccurrences(), request->peerAddr().toIp(), proxy_);
}

// Issue and bind complete through their route's write observation, which reads the answer (writeHttpOutcome).
void AiInstallationApi::issue(const drogon::HttpRequestPtr& request,
                              std::function<void(const drogon::HttpResponsePtr&)>&& reply) {
  const auto refuse = [&](drogon::HttpStatusCode status, const std::string& code) {
    reply(privateResponse(error(status, "Anonymous AI access could not be started.", code.c_str())));
  };
  try {
    const auto access = resolve(request, false, false);
    if (!access.refusal.empty()) {
      refuse(drogon::k401Unauthorized, access.refusal);
      return;
    }
    if (!installations_->anonymousEnabled()) {
      refuse(drogon::k503ServiceUnavailable, "anonymous_ai_unavailable");
      return;
    }
    if (access.account || access.installation) {
      refuse(drogon::k409Conflict, "installation_already_present");
      return;
    }
    if (!emptyObject(request)) {
      refuse(drogon::k400BadRequest, "invalid_request");
      return;
    }
    const auto address = clientAddress(request);
    if (!address) {
      refuse(drogon::k400BadRequest, "invalid_client_address");
      return;
    }
    const auto issued = installations_->issue(*address);
    if (!issued.principal) {
      refuse(drogon::k429TooManyRequests, std::string(aiInstallationCodeName(issued.code)));
      return;
    }
    auto body = installationBody(false, installations_->allowance(*issued.principal));
    body["credential"] = issued.credential;
    auto response = jsonResponse(body);
    response->setStatusCode(drogon::k201Created);
    reply(privateResponse(response));
  } catch (...) {
    reportCurrentUnknownWriteFailure();
    reply(privateResponse(error(drogon::k503ServiceUnavailable, "Anonymous AI access is unavailable.", "ai_accounting_unavailable")));
  }
}

void AiInstallationApi::current(const drogon::HttpRequestPtr& request,
                                std::function<void(const drogon::HttpResponsePtr&)>&& reply) {
  WriteObservation observation{"ai.installation.read", "platform", "rest", "", failures_.get()};
  WriteContext context{observation};
  try {
    const auto access = resolve(request);
    if (!access.refusal.empty()) {
      observation.skip();
      reply(privateResponse(error(drogon::k401Unauthorized, "Anonymous AI access is unavailable.", access.refusal.c_str())));
      return;
    }
    const auto& installation = *access.installation;
    const auto body = installationBody(installation.boundAccount().has_value(), installations_->allowance(installation));
    observation.skip();
    reply(privateResponse(jsonResponse(body)));
  } catch (...) {
    observation.failUnknown();
    reply(privateResponse(error(drogon::k503ServiceUnavailable, "Anonymous AI access is unavailable.", "ai_accounting_unavailable")));
  }
}

void AiInstallationApi::bind(const drogon::HttpRequestPtr& request,
                             std::function<void(const drogon::HttpResponsePtr&)>&& reply) {
  const auto refuse = [&](drogon::HttpStatusCode status, const std::string& code) {
    reply(privateResponse(error(status, "Anonymous AI access could not be linked.", code.c_str())));
  };
  try {
    const auto access = resolve(request, true);
    if (!access.refusal.empty()) {
      refuse(drogon::k401Unauthorized, access.refusal);
      return;
    }
    if (!emptyObject(request)) {
      refuse(drogon::k400BadRequest, "invalid_request");
      return;
    }
    const auto code = installations_->bind(*access.installation, access.account->id);
    if (code != AiInstallationCode::Ok && code != AiInstallationCode::Replay) {
      refuse(drogon::k409Conflict, std::string(aiInstallationCodeName(code)));
      return;
    }
    reply(privateResponse(jsonResponse(installationBody(true, installations_->accountAllowance()))));
  } catch (...) {
    reportCurrentUnknownWriteFailure();
    reply(privateResponse(error(drogon::k503ServiceUnavailable, "Anonymous AI access could not be linked.", "ai_accounting_unavailable")));
  }
}

}

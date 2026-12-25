#include "platform/adapters/http/OAuthApi.h"

#include "platform/adapters/http/Caller.h"
#include "platform/domain/ToolScope.h"

#include <drogon/utils/Utilities.h>
#include <trantor/utils/Logger.h>

#include <algorithm>

namespace wm {

namespace {
drogon::HttpResponsePtr jsonResponse(const Json::Value& body, drogon::HttpStatusCode code = drogon::k200OK) {
  auto response = drogon::HttpResponse::newHttpJsonResponse(body);
  response->setStatusCode(code);
  return response;
}

// An OAuth error object (RFC 6749 §5.2 shape): {"error", "error_description"}.
drogon::HttpResponsePtr oauthError(const std::string& error, const std::string& description,
                                   drogon::HttpStatusCode code) {
  Json::Value body(Json::objectValue);
  body["error"] = error;
  if (!description.empty()) body["error_description"] = description;
  return jsonResponse(body, code);
}

// urlEncodeCOMPONENT, not urlEncode: drogon's urlEncode is a FORM encoder that leaves '&' and '='
// alone, and every caller below is building a query string.
std::string enc(const std::string& value) { return drogon::utils::urlEncodeComponent(value); }

// The second line of defence where a registered redirect_uri becomes the BASE of a Location header
// rather than a parameter in one (enc() would break such a URL). Only the bytes that can end a
// header or a response are escaped.
std::string headerSafe(const std::string& value) {
  static const char* kHex = "0123456789ABCDEF";
  std::string out;
  for (char c : value) {
    const unsigned char byte = static_cast<unsigned char>(c);
    if (byte > 0x20 && byte != 0x7f) {
      out.push_back(c);
      continue;
    }
    out.push_back('%');
    out.push_back(kHex[byte >> 4]);
    out.push_back(kHex[byte & 0x0F]);
  }
  return out;
}

Json::Value strArray(const std::vector<std::string>& items) {
  Json::Value out(Json::arrayValue);
  for (const std::string& item : items) out.append(item);
  return out;
}

drogon::HttpResponsePtr redirect(const std::string& url) {
  return drogon::HttpResponse::newRedirectionResponse(url);
}

// What each door says beside `invalid_target` (RFC 8707 §2).
std::string foreignResource(const McpResource& mcp) { return "access is granted to " + mcp.uri() + " alone"; }

// What each door says beside `invalid_scope` (RFC 6749 §4.1.2.1).
std::string foreignScope(const McpResource& mcp) { return "a scope names any of " + mcp.everyScope().words(); }
}

OAuthApi::OAuthApi(std::shared_ptr<OAuthService> oauth, std::shared_ptr<AuthService> auth,
                   std::string issuerUrl, std::string appBaseUrl, std::string consentPath,
                   McpResource mcp)
    : oauth_(std::move(oauth)), auth_(std::move(auth)), issuerUrl_(std::move(issuerUrl)),
      appBaseUrl_(std::move(appBaseUrl)), consentPath_(std::move(consentPath)),
      mcp_(std::move(mcp)) {}

void OAuthApi::metadata(const drogon::HttpRequestPtr&, HttpCallback&& cb) {
  Json::Value m(Json::objectValue);
  m["issuer"] = issuerUrl_;
  m["authorization_endpoint"] = issuerUrl_ + "/oauth/authorize";
  m["token_endpoint"] = issuerUrl_ + "/oauth/token";
  m["registration_endpoint"] = issuerUrl_ + "/oauth/register";
  m["response_types_supported"] = strArray({"code"});
  m["grant_types_supported"] = strArray({"authorization_code", "refresh_token"});
  m["code_challenge_methods_supported"] = strArray({"S256"});
  m["token_endpoint_auth_methods_supported"] = strArray({"none"});
  // Publish the whole scope vocabulary: a client cannot ask for a level it was never told about.
  m["scopes_supported"] = strArray(mcp_.scopes());
  cb(jsonResponse(m));
}

void OAuthApi::registerClient(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  std::shared_ptr<Json::Value> body = req->getJsonObject();
  if (!body) {
    cb(oauthError("invalid_client_metadata", "expected a JSON body", drogon::k400BadRequest));
    return;
  }
  std::vector<std::string> redirectUris;
  for (const Json::Value& uri : (*body)["redirect_uris"])
    if (uri.isString()) redirectUris.push_back(uri.asString());

  const OAuthService::Registration registration =
      oauth_->registerClient(std::move(redirectUris), body->get("client_name", "").asString());
  // A registration over the burst ceiling is our door being briefly shut, not the caller's metadata
  // being wrong, so it says so loudly — the only symptom elsewhere is that no new MCP client connects.
  if (registration.error == OAuthService::RegisterError::atCapacity) {
    LOG_ERROR << "oauth registration refused: " << registration.unattachedInWindow
              << " clients registered in the last hour have never completed an authorization — "
                 "the door is shut to new clients until that burst ages out";
    cb(oauthError("temporarily_unavailable",
                  "too many clients have registered here recently; try again shortly",
                  drogon::k503ServiceUnavailable));
    return;
  }
  if (registration.error != OAuthService::RegisterError::ok || !registration.client) {
    cb(oauthError("invalid_redirect_uri",
                  "redirect_uris must be non-empty, https or loopback, at most 5, and at most 512 "
                  "characters each",
                  drogon::k400BadRequest));
    return;
  }
  const std::optional<OAuthClient>& client = registration.client;

  Json::Value out(Json::objectValue);
  out["client_id"] = client->clientId;
  out["client_name"] = client->name;
  out["redirect_uris"] = strArray(client->redirectUris);
  out["token_endpoint_auth_method"] = "none";
  out["grant_types"] = strArray({"authorization_code", "refresh_token"});
  out["response_types"] = strArray({"code"});
  cb(jsonResponse(out, drogon::k201Created));
}

void OAuthApi::clientInfo(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  // The consent screen fetches the registered client by id so it shows a verified name and redirect.
  std::optional<OAuthClient> client = oauth_->describeClient(req->getParameter("client_id"));
  if (!client) {
    cb(oauthError("invalid_client", "unknown client", drogon::k404NotFound));
    return;
  }
  Json::Value out(Json::objectValue);
  out["client_id"] = client->clientId;
  out["client_name"] = client->name;
  out["redirect_uris"] = strArray(client->redirectUris);
  cb(jsonResponse(out));
}

void OAuthApi::authorize(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  const std::string clientId = req->getParameter("client_id");
  const std::string redirectUri = req->getParameter("redirect_uri");
  const std::string codeChallenge = req->getParameter("code_challenge");
  const std::string method = req->getParameter("code_challenge_method");
  const std::string responseType = req->getParameter("response_type");
  const std::string resource = req->getParameter("resource");
  const std::string scope = req->getParameter("scope");
  const std::string state = req->getParameter("state");

  const OAuthService::AuthorizeCheck check =
      oauth_->checkAuthorize(clientId, redirectUri, codeChallenge, method);
  // The redirect is untrusted, so the refusal is told on our own page, which is given its name and nothing of the request.
  if (check.error == OAuthService::AuthorizeError::unknownClient) {
    cb(redirect(appBaseUrl_ + consentPath_ + "?error=invalid_client"));
    return;
  }
  if (check.error == OAuthService::AuthorizeError::badRedirect) {
    cb(redirect(appBaseUrl_ + consentPath_ + "?error=invalid_redirect_uri"));
    return;
  }
  if (responseType != "code") {
    cb(redirect(headerSafe(redirectUri) + "?error=unsupported_response_type&state=" + enc(state)));
    return;
  }
  if (check.error == OAuthService::AuthorizeError::unsupportedChallenge) {
    cb(redirect(headerSafe(redirectUri) + "?error=invalid_request&error_description=" +
                enc("PKCE S256 required") + "&state=" + enc(state)));
    return;
  }
  if (!mcp_.namedBy(resource)) {
    cb(redirect(headerSafe(redirectUri) + "?error=invalid_target&error_description=" +
                enc(foreignResource(mcp_)) + "&state=" + enc(state)));
    return;
  }
  if (!mcp_.grantedScope(scope)) {
    cb(redirect(headerSafe(redirectUri) + "?error=invalid_scope&error_description=" + enc(foreignScope(mcp_)) +
                "&state=" + enc(state)));
    return;
  }

  // The decision endpoint re-validates client + redirect, so passing them through is safe.
  const std::string url = appBaseUrl_ + consentPath_ + "?client_id=" + enc(clientId) +
                          "&redirect_uri=" + enc(redirectUri) + "&code_challenge=" + enc(codeChallenge) +
                          "&code_challenge_method=S256&resource=" + enc(resource) + "&scope=" + enc(scope) +
                          "&state=" + enc(state);
  cb(redirect(url));
}

void OAuthApi::decision(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  const SentCaller caller = SentCaller::of(req, *auth_);
  if (!caller.user) {
    cb(oauthError("login_required", "sign in to authorize", drogon::k401Unauthorized));
    return;
  }
  std::shared_ptr<Json::Value> body = req->getJsonObject();
  if (!body || !body->isObject()) {
    cb(oauthError("invalid_request", "expected a JSON object", drogon::k400BadRequest));
    return;
  }
  for (const std::string field : {"client_id", "redirect_uri", "code_challenge", "resource", "scope", "state"}) {
    const Json::Value value = body->get(field, "");
    if (value.isString() && value.asString().find('\0') == std::string::npos) continue;
    cb(oauthError("invalid_request", field + " must be a string with no NUL in it", drogon::k400BadRequest));
    return;
  }
  const Json::Value approve = body->get("approve", false);
  if (!approve.isBool()) {
    cb(oauthError("invalid_request", "approve must be true or false", drogon::k400BadRequest));
    return;
  }

  const std::string clientId = body->get("client_id", "").asString();
  const std::string redirectUri = body->get("redirect_uri", "").asString();
  const std::string codeChallenge = body->get("code_challenge", "").asString();
  const std::string resource = body->get("resource", "").asString();
  const std::string scope = body->get("scope", "").asString();
  const std::string state = body->get("state", "").asString();

  if (oauth_->checkAuthorize(clientId, redirectUri, codeChallenge, "S256").error !=
      OAuthService::AuthorizeError::ok) {
    cb(oauthError("invalid_request", "authorization request is no longer valid", drogon::k400BadRequest));
    return;
  }
  if (!mcp_.namedBy(resource)) {
    cb(oauthError("invalid_target", foreignResource(mcp_), drogon::k400BadRequest));
    return;
  }
  const std::optional<GrantedScope> granted = mcp_.grantedScope(scope);
  if (!granted) {
    cb(oauthError("invalid_scope", foreignScope(mcp_), drogon::k400BadRequest));
    return;
  }

  Json::Value out(Json::objectValue);
  if (!approve.asBool()) {
    out["redirect"] = headerSafe(redirectUri) + "?error=access_denied&state=" + enc(state);
  } else {
    const std::string code = oauth_->issueCode(clientId, redirectUri, codeChallenge, *granted, caller.user->id,
                                               *caller.credential.session());
    if (code.empty()) {
      cb(oauthError("login_required", "sign in to authorize", drogon::k401Unauthorized));
      return;
    }
    out["redirect"] = headerSafe(redirectUri) + "?code=" + enc(code) + "&state=" + enc(state);
  }
  cb(jsonResponse(out));
}

void OAuthApi::token(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  const std::string grantType = req->getParameter("grant_type");
  const std::string clientId = req->getParameter("client_id");
  if (!mcp_.namedBy(req->getParameter("resource"))) {
    cb(oauthError("invalid_target", foreignResource(mcp_), drogon::k400BadRequest));
    return;
  }

  OAuthService::TokenResult result;
  if (grantType == "authorization_code") {
    result = oauth_->exchangeCode(req->getParameter("code"), clientId, req->getParameter("redirect_uri"),
                                  req->getParameter("code_verifier"));
  } else if (grantType == "refresh_token") {
    result = oauth_->refresh(req->getParameter("refresh_token"), clientId);
  } else {
    cb(oauthError("unsupported_grant_type", "", drogon::k400BadRequest));
    return;
  }

  if (result.error != OAuthService::GrantError::ok || !result.tokens) {
    cb(oauthError("invalid_grant", "", drogon::k400BadRequest));
    return;
  }

  Json::Value out(Json::objectValue);
  out["access_token"] = result.tokens->accessToken;
  out["token_type"] = "Bearer";
  out["expires_in"] = static_cast<Json::Int64>(result.tokens->accessLifetimeMs / 1000);
  out["refresh_token"] = result.tokens->refreshToken;
  // RFC 6749 §5.1: echo the scope the token actually carries.
  out["scope"] = result.tokens->scope;
  auto response = jsonResponse(out);
  response->addHeader("Cache-Control", "no-store");  // token responses are never cached
  cb(response);
}

void OAuthApi::listGrants(const drogon::HttpRequestPtr& req, HttpCallback&& cb) {
  std::optional<UserId> caller = SentCaller::of(req, *auth_).account();
  if (!caller) {
    cb(oauthError("login_required", "sign in to see your connected tools", drogon::k401Unauthorized));
    return;
  }
  Json::Value list(Json::arrayValue);
  for (const GrantView& grant : oauth_->listGrants(*caller)) {
    Json::Value row(Json::objectValue);
    row["clientId"] = grant.clientId;
    row["name"] = grant.clientName;
    row["grantedMs"] = static_cast<Json::Int64>(grant.grantedMs);
    row["lastUsedMs"] = static_cast<Json::Int64>(grant.lastUsedMs);
    // What this tool may do, in the wire spelling.
    row["scope"] = grant.scope;
    // The products its tokens open anything of now: none for one that signed in at an address since closed.
    const bool serves = std::any_of(grant.resources.begin(), grant.resources.end(),
                                    [&](const std::string& bound) { return audienceMatches(bound, mcp_.uri()); });
    const ToolScope scope = parseToolScope(grant.scope);
    Json::Value products(Json::arrayValue);
    for (const ProductService product : mcp_.products()) {
      const std::string name = productServiceName(product);
      if (serves && !scope.grantsFor(name).empty()) products.append(name);
    }
    row["products"] = products;
    list.append(row);
  }
  Json::Value body(Json::objectValue);
  body["grants"] = list;
  cb(jsonResponse(body));
}

void OAuthApi::disconnectGrant(const drogon::HttpRequestPtr& req, HttpCallback&& cb,
                               const std::string& clientId) {
  std::optional<UserId> caller = SentCaller::of(req, *auth_).account();
  if (!caller) {
    cb(oauthError("login_required", "sign in to disconnect a tool", drogon::k401Unauthorized));
    return;
  }
  oauth_->disconnect(*caller, clientId);  // idempotent — a stale clientId is still a clean 204
  auto response = drogon::HttpResponse::newHttpResponse();
  response->setStatusCode(drogon::k204NoContent);
  cb(response);
}

}

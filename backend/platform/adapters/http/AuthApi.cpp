#include "platform/adapters/http/MutationPolicy.h"
#include "platform/adapters/http/AuthApi.h"

#include "platform/adapters/http/CarriedHttpAnswer.h"
#include "platform/adapters/http/Caller.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/domain/Overloaded.h"

#include <drogon/Cookie.h>

#include <openssl/rand.h>

#include <algorithm>
#include <ctime>
#include <iterator>
#include <optional>
#include <set>
#include <string_view>
#include <vector>

namespace wm {

namespace {
Json::Value userJson(const User& user) {
  Json::Value out(Json::objectValue);
  out["id"] = user.id.str();
  out["email"] = user.email.value;
  out["name"] = user.name;
  return out;
}

// wm_session holding `secret` for `maxAge` seconds (0 expires it), in `domain`'s scope: "" is host-only.
drogon::Cookie sessionCookie(const std::string& secret, int maxAge, bool secure, const std::string& domain) {
  drogon::Cookie cookie("wm_session", secret);
  cookie.setHttpOnly(true);
  cookie.setPath("/");
  cookie.setSameSite(drogon::Cookie::SameSite::kLax);
  if (secure) cookie.setSecure(true);
  if (!domain.empty()) cookie.setDomain(domain);
  cookie.setMaxAge(maxAge);
  return cookie;
}

// Writes `cookies` as wm_session's Set-Cookie lines, the first ahead of the rest: it rides as Drogon's raw Set-Cookie
// header, which Drogon writes before its cookies, and each other one as a cookie of its own scope (third_party/drogon).
void writeSessionCookies(const drogon::HttpResponsePtr& response, const std::vector<drogon::Cookie>& cookies) {
  constexpr std::string_view header = "Set-Cookie: ";
  const std::string first = cookies.front().cookieString();
  response->addHeader("Set-Cookie", first.substr(header.size(), first.size() - header.size() - 2));
  for (auto cookie = std::next(cookies.begin()); cookie != cookies.end(); ++cookie) response->addCookie(*cookie);
}

// §9.1 Session cookie scopes: a response that sets the session cookie writes the live cookie in the live scope first,
// then expires it in every other scope the deployment has set it in, so a variant a change of Domain left behind never
// outlives the next sign-in. Each app lifts the first wm_session a response sets, so it lifts the live one.
void setSessionCookie(const drogon::HttpResponsePtr& response, const std::string& secret, bool secure, const SessionCookieScopes& scopes) {
  std::vector<drogon::Cookie> cookies{sessionCookie(secret, 7776000, secure, scopes.live())};  // 90 days
  for (const std::string& scope : scopes.others()) cookies.push_back(sessionCookie("", 0, secure, scope));
  writeSessionCookies(response, cookies);
}

// A response that clears the session cookie expires it in every scope the deployment has set it in.
void clearSessionCookie(const drogon::HttpResponsePtr& response, bool secure, const SessionCookieScopes& scopes) {
  std::vector<drogon::Cookie> cookies;
  for (const std::string& scope : scopes.all()) cookies.push_back(sessionCookie("", 0, secure, scope));
  writeSessionCookies(response, cookies);
}

// Expires ONLY wm_oauth_state — never wm_session, so a bounced callback can't log a signed-in user out.
void expireStateCookie(const drogon::HttpResponsePtr& response, const std::string& domain) {
  drogon::Cookie cookie("wm_oauth_state", "");
  cookie.setPath("/");
  if (!domain.empty()) cookie.setDomain(domain);
  cookie.setMaxAge(0);
  response->addCookie(std::move(cookie));
}

drogon::HttpResponsePtr appleTicketRefusal(AppleTicketOutcome outcome) {
  switch (outcome) {
    case AppleTicketOutcome::identityTaken:
      return error(drogon::k409Conflict, "that Apple ID already opens another account", "identity-taken");
    case AppleTicketOutcome::noAccount:
      return error(drogon::k404NotFound, "No account at this email", "no-account");
    case AppleTicketOutcome::erasureOwed:
      return accountErasing();
    case AppleTicketOutcome::expired:
    case AppleTicketOutcome::codeRefused:
    case AppleTicketOutcome::completed:
      break;
  }
  Json::Value body(Json::objectValue);
  body["error"] = "Continue with Apple again";
  body["detail"] = "Apple's sign-in lasts 15 minutes, and this one ran out. Nothing was created.";
  body["code"] = "apple-ticket-expired";
  return jsonResponse(body, drogon::k410Gone);
}

void respondAppleSignIn(const AuthService::ProviderSignIn& signIn, bool secure,
                         const SessionCookieScopes& scopes, HttpCallback& callback) {
  Json::Value body(Json::objectValue);
  body["user"] = userJson(signIn.signedIn.user);
  body["session"] = signIn.signedIn.sessionSecret;
  body["created"] = signIn.created;
  body["privateEmail"] = signIn.privateEmail;
  auto response = jsonResponse(body);
  setSessionCookie(response, signIn.signedIn.sessionSecret, secure, scopes);
  callback(response);
}

void respondApple(AuthService& auth, bool secure, const SessionCookieScopes& scopes,
                  const std::optional<ProviderIdentity>& identity, const std::string& name,
                  const std::optional<User>& caller, const SessionContext& ctx, HttpCallback& callback) {
  if (!identity) {
    callback(error(drogon::k401Unauthorized, "apple sign-in could not be completed"));
    return;
  }
  ProviderIdentity namedIdentity = *identity;
  namedIdentity.name = name;

  if (caller) {
    AuthService::AttachResult result;
    try {
      result = auth.attachIdentity(caller->id, namedIdentity);
    } catch (const FootprintUnanswered& unanswered) {
      callback(footprintUnanswered(unanswered));
      return;
    }

    switch (result.outcome) {
      case AuthService::AttachOutcome::takenByAnother:
        callback(error(drogon::k409Conflict, "that Apple ID already opens another account", "identity-taken"));
        return;
      case AuthService::AttachOutcome::refused:
        callback(error(drogon::k401Unauthorized, "apple sign-in could not be completed"));
        return;
      case AuthService::AttachOutcome::busy:
        callback(releaseMoved(result.releaseMoved.value(), "the account that Apple ID opens"));
        return;
      case AuthService::AttachOutcome::attached:
      case AuthService::AttachOutcome::alreadyMine: {
        Json::Value body(Json::objectValue);
        body["user"] = userJson(*caller);
        body["attached"] = true;
        callback(jsonResponse(body));
        return;
      }
    }
    return;
  }

  const auto started = auth.beginApple(namedIdentity, ctx);
  const AuthService::AppleStart* result = std::get_if<AuthService::AppleStart>(&started);
  if (!result) {
    callback(accountErasing());
    return;
  }
  if (result->signIn) {
    respondAppleSignIn(*result->signIn, secure, scopes, callback);
    return;
  }
  if (result->ticket.empty()) {
    callback(error(drogon::k401Unauthorized, "apple sign-in could not be completed"));
    return;
  }
  Json::Value body(Json::objectValue);
  body["appleTicket"] = result->ticket;
  body["expiresAt"] = static_cast<Json::UInt64>(result->expiresAt);
  callback(jsonResponse(body));
}

// The OAuth `state` CSRF nonce, echoed in the authorize URL and stashed in a cookie; empty on an entropy failure.
std::string randomState() {
  unsigned char buf[16];
  if (RAND_bytes(buf, sizeof(buf)) != 1) return "";
  static const char* hex = "0123456789abcdef";
  std::string out;
  out.reserve(sizeof(buf) * 2);
  for (unsigned char b : buf) {
    out.push_back(hex[b >> 4]);
    out.push_back(hex[b & 0x0F]);
  }
  return out;
}

std::string isoUtc(UnixMs ms) {
  const std::time_t secs = static_cast<std::time_t>(ms / 1000);
  std::tm tm{};
  gmtime_r(&secs, &tm);
  char buffer[32];
  std::strftime(buffer, sizeof(buffer), "%Y-%m-%dT%H:%M:%SZ", &tm);
  return buffer;
}

struct AccountClosureIn {
  std::string account;
  std::string operationId;
  std::string proof;
  UnixMs requestedAt;

  static std::optional<AccountClosureIn> parse(const std::shared_ptr<Json::Value>& body) {
    if (!body || !body->isObject()) return std::nullopt;
    for (const auto* field : {"account", "operationId", "proof"})
      if (!(*body)[field].isString()) return std::nullopt;
    if (((*body)["requestedAtMs"].type() != Json::intValue && (*body)["requestedAtMs"].type() != Json::uintValue) ||
        !(*body)["requestedAtMs"].isUInt64() || (*body)["requestedAtMs"].asUInt64() == 0 ||
        (*body)["requestedAtMs"].asUInt64() >= (1ULL << 53)) return std::nullopt;
    AccountClosureIn value{(*body)["account"].asString(), (*body)["operationId"].asString(),
        (*body)["proof"].asString(), (*body)["requestedAtMs"].asUInt64()};
    for (const auto& id : {value.account, value.operationId}) {
      if (id.size() != 36) return std::nullopt;
      for (std::size_t i = 0; i < id.size(); ++i) {
        if (i == 8 || i == 13 || i == 18 || i == 23) {
          if (id[i] != '-') return std::nullopt;
          continue;
        }
        if (!(id[i] >= '0' && id[i] <= '9') && !(id[i] >= 'a' && id[i] <= 'f')) return std::nullopt;
      }
    }
    if (value.proof.size() != 64 || !std::all_of(value.proof.begin(), value.proof.end(), [](char c) {
      return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
    })) return std::nullopt;
    return value;
  }
};

drogon::HttpResponsePtr closureFailure(drogon::HttpStatusCode status, const char* state, const char* code) {
  Json::Value body(Json::objectValue);
  body["state"] = state;
  body["code"] = code;
  auto response = jsonResponse(body, status);
  response->addHeader("Cache-Control", "private, no-store");
  return response;
}

drogon::HttpResponsePtr closureResponse(const ClosureReceipt& receipt) {
  if (receipt.outcome == ClosureOutcome::unauthorized)
    return closureFailure(drogon::k401Unauthorized, "pending", "unauthenticated");
  if (receipt.outcome == ClosureOutcome::clockAhead)
    return closureFailure(drogon::k409Conflict, "refused", "clock-ahead");
  if (receipt.outcome != ClosureOutcome::closed)
    return closureFailure(drogon::k404NotFound, "unavailable", "unavailable");
  Json::Value body(Json::objectValue);
  body["state"] = "closed";
  body["closesMs"] = Json::UInt64(receipt.closesAt);
  body["closingOn"] = isoUtc(receipt.closesAt);
  body["receiptExpiresMs"] = Json::UInt64(receipt.expiresAt);
  auto response = jsonResponse(body);
  response->addHeader("Cache-Control", "private, no-store");
  return response;
}

// A close's line counts the API keys it revoked, a bucket and never a key: a replayed or refused close revoked none.
void lineRevokedKeys(const drogon::HttpRequestPtr& req, const RevokedCredentials& revoked) {
  if (const auto observation = beginWriteRequest(req)) observation->countBucket("revoked_keys", revoked.keys);
}
}

AuthApi::AuthApi(std::shared_ptr<AuthService> auth, std::shared_ptr<SignupFork> signupFork, bool secureCookies,
                 SessionCookieScopes cookieScopes, std::shared_ptr<GoogleOAuthClient> google, std::string appUrl,
                 std::shared_ptr<AppleOAuthClient> apple, std::shared_ptr<AppleIdentityVerifier> appleNative,
                 std::set<std::string> allowedOrigins)
    : auth_(std::move(auth)), signupFork_(std::move(signupFork)), secureCookies_(secureCookies),
      cookieScopes_(std::move(cookieScopes)), google_(std::move(google)), appUrl_(std::move(appUrl)),
      apple_(std::move(apple)), appleNative_(std::move(appleNative)), allowedOrigins_(std::move(allowedOrigins)) {}

bool AuthApi::allowAppleMutation(const drogon::HttpRequestPtr& req, HttpCallback& callback, bool jsonBody) {
  const bool cookies = !req->getHeader("cookie").empty() || !req->getCookie("wm_session").empty();
  const auto refusal = MutationPolicy{MutationHeaders::Compatible, cookies, jsonBody || cookies}.check(req, allowedOrigins_);
  if (refusal == MutationRefusal::UntrustedOrigin) {
    callback(error(drogon::k403Forbidden, "untrusted origin", "untrusted-origin"));
    return false;
  }
  if (refusal == MutationRefusal::UnsupportedMediaType) {
    callback(error(drogon::k415UnsupportedMediaType, "application/json required", "unsupported-media-type"));
    return false;
  }
  return true;
}

void AuthApi::requestLink(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  std::string email = json ? json->get("email", "").asString() : "";
  if (email.empty()) {
    Json::Value body(Json::objectValue);
    body["error"] = "That address looks unfinished — check the ending.";
    body["code"] = "invalid_email";
    callback(jsonResponse(body, drogon::k400BadRequest));
    return;
  }

  std::string forkOf = json ? json->get("forkOf", "").asString() : "";
  if (forkOf.size() > 64) forkOf.clear();  // an id, not a payload — drop junk quietly

  // door "app" mails the row's 6-digit code instead of the link; anything else mails the link.
  const std::string door = json ? json->get("door", "").asString() : "";

  // The send is async: the verdict rides back through `answer`, freeing the thread the send began on.
  CarriedHttpAnswer::carry(req, std::move(callback), [&](const std::shared_ptr<CarriedHttpAnswer>& answer) {
    auto send = [auth = auth_, email, forkOf, door, answer](const std::optional<ForkDescription>& forkDescription) {
      auth->requestLink(email, forkOf, forkDescription, door, [answer](AuthService::RequestResult result) {
        if (result == AuthService::RequestResult::sent) {
          Json::Value body(Json::objectValue);
          body["status"] = "sent";
          answer->give(jsonResponse(body));
          return;
        }
        if (result == AuthService::RequestResult::invalidEmail) {
          Json::Value body(Json::objectValue);
          body["error"] = "That address looks unfinished — check the ending.";
          body["code"] = "invalid_email";
          answer->give(jsonResponse(body, drogon::k400BadRequest));
          return;
        }
        if (result == AuthService::RequestResult::rateLimited) {
          Json::Value body(Json::objectValue);
          body["error"] = "That's a few links in a row. Check your spam folder first — or try again in 10 minutes.";
          body["code"] = "rate_limited";
          answer->give(jsonResponse(body, drogon::k429TooManyRequests));
          return;
        }
        Json::Value body(Json::objectValue);
        body["error"] = "Can't reach windmill.works";
        body["detail"] = "Nothing you've written is lost.";
        body["code"] = "unreachable";
        answer->give(jsonResponse(body, drogon::k502BadGateway));
      });
    };
    if (forkOf.empty() || !signupFork_) {
      send(std::nullopt);
      return;
    }

    // A source described late or never mails the plain template, from whichever thread it ends on; the port logs why.
    signupFork_->describe(forkOf, answer->continuation(std::move(send)));
  });
}

void AuthApi::verify(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  std::string token = json ? json->get("token", "").asString() : "";
  if (token.empty()) {
    Json::Value body(Json::objectValue);
    body["error"] = "Missing token";
    body["code"] = "bad_request";
    callback(jsonResponse(body, drogon::k400BadRequest));
    return;
  }

  const auto completed = auth_->completeLink(token, sessionContext(req));
  const AuthService::Completion* completion = std::get_if<AuthService::Completion>(&completed);
  if (!completion) {
    callback(accountErasing());
    return;
  }
  if (completion->verdict != LinkVerdict::valid) {
    Json::Value body(Json::objectValue);
    body["error"] = "That link has expired";
    body["detail"] = "Links work once and last 15 minutes.";
    body["code"] = "expired";
    callback(jsonResponse(body, drogon::k410Gone));
    return;
  }
  respondSignedIn(req, *completion->signedIn, completion->forkSource, std::move(callback),
                  (*json)["sessionTransport"].isString() && (*json)["sessionTransport"].asString() == "bearer");
}

void AuthApi::verifyCode(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  if (json && json->isMember("appleTicket") && !allowAppleMutation(req, callback)) return;
  const std::string email = json && (*json)["email"].isString() ? (*json)["email"].asString() : "";
  const std::string code = json && (*json)["code"].isString() ? (*json)["code"].asString() : "";
  if ((email.empty() || code.empty()) && !(json && json->isMember("appleTicket"))) {
    Json::Value body(Json::objectValue);
    body["error"] = "Missing code";
    body["code"] = "bad_request";
    callback(jsonResponse(body, drogon::k400BadRequest));
    return;
  }

  std::optional<std::string> ticket;
  if (json && json->isMember("appleTicket"))
    ticket = (*json)["appleTicket"].isString() ? (*json)["appleTicket"].asString() : "";
  const auto completed = auth_->completeCode(email, code, sessionContext(req), ticket);
  const AuthService::CodeCompletion* completion = std::get_if<AuthService::CodeCompletion>(&completed);
  if (!completion) {
    callback(accountErasing());
    return;
  }
  if (completion->appleOutcome != AppleTicketOutcome::completed) {
    callback(appleTicketRefusal(completion->appleOutcome));
    return;
  }
  if (completion->verdict != CodeVerdict::valid) {
    // Every failure answers one identical brick, so this endpoint is never an oracle for which
    // addresses hold pending codes or accounts.
    Json::Value body(Json::objectValue);
    body["error"] = "That code didn't work";
    body["detail"] = "Check the digits, or send a fresh one.";
    body["code"] = "expired";
    callback(jsonResponse(body, drogon::k410Gone));
    return;
  }
  respondSignedIn(req, *completion->signedIn, completion->forkSource, std::move(callback),
                  (*json)["sessionTransport"].isString() && (*json)["sessionTransport"].asString() == "bearer", completion->appleAttached);
}

void AuthApi::respondSignedIn(const drogon::HttpRequestPtr& req, const AuthService::SignedIn& signedIn,
                              const std::string& forkSource, HttpCallback&& callback, bool bearerSession,
                              bool appleAttached) {
  Json::Value body(Json::objectValue);
  body["user"] = userJson(signedIn.user);
  if (appleAttached) body["appleAttached"] = true;
  if (bearerSession) body["session"] = signedIn.sessionSecret;

  CarriedHttpAnswer::carry(req, std::move(callback), [&](const std::shared_ptr<CarriedHttpAnswer>& answer) {
    auto respond = [body, secret = signedIn.sessionSecret, secure = secureCookies_, scopes = cookieScopes_,
                    answer](const std::optional<std::string>& planted) mutable {
      if (planted) body["forkedTree"] = *planted;
      auto response = jsonResponse(body);
      setSessionCookie(response, secret, secure, scopes);
      answer->give(response);
    };
    if (forkSource.empty() || !signupFork_) {
      respond(std::nullopt);
      return;
    }

    // A plant that fails or runs late answers a plain sign-in, from whichever thread it ends on; the port logs why.
    signupFork_->plant(forkSource, signedIn.user.id, answer->continuation(std::move(respond)));
  });
}

// Google door one: mint a CSRF state, stash it in a short-lived HttpOnly cookie, 302 to consent.
void AuthApi::googleStart(const drogon::HttpRequestPtr&, HttpCallback&& callback) {
  const std::string state = (google_ && google_->configured()) ? randomState() : "";
  if (state.empty()) {  // unconfigured, or an entropy failure — bounce rather than start a broken flow
    callback(drogon::HttpResponse::newRedirectionResponse(appUrl_ + "/#/"));
    return;
  }
  auto response = drogon::HttpResponse::newRedirectionResponse(google_->authorizeUrl(state));

  drogon::Cookie stateCookie("wm_oauth_state", state);
  stateCookie.setHttpOnly(true);
  stateCookie.setPath("/");
  stateCookie.setSameSite(drogon::Cookie::SameSite::kLax);  // Lax rides the top-level callback nav back
  if (secureCookies_) stateCookie.setSecure(true);
  if (!cookieScopes_.live().empty()) stateCookie.setDomain(cookieScopes_.live());
  stateCookie.setMaxAge(600);  // 10 minutes to complete the consent
  response->addCookie(std::move(stateCookie));
  callback(response);
}

// Google door two: validate the state against the cookie, exchange the code, mint a session.
// Any failure lands unauthenticated — the user simply isn't signed in and can retry.
void AuthApi::googleCallback(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  // A bounce expires only the OAuth state cookie — never wm_session.
  auto bounce = [this](const std::string& location) {
    auto response = drogon::HttpResponse::newRedirectionResponse(appUrl_ + location);
    expireStateCookie(response, cookieScopes_.live());
    return response;
  };

  if (!google_ || !google_->configured()) {
    callback(drogon::HttpResponse::newRedirectionResponse(appUrl_ + "/#/"));
    return;
  }
  const std::string code = req->getParameter("code");
  const std::string state = req->getParameter("state");
  const std::string cookieState = req->getCookie("wm_oauth_state");
  if (code.empty() || state.empty() || cookieState.empty() || state != cookieState) {
    callback(bounce("/?signin=google_failed"));
    return;
  }

  const SessionContext ctx = sessionContext(req);
  google_->exchangeCode(
      code, observedHttpCallback(req, [auth = auth_, secure = secureCookies_, scopes = cookieScopes_, appUrl = appUrl_,
             callback = std::move(callback), ctx](std::optional<ProviderIdentity> identity) mutable {
        const AuthService::UnlessErasing<std::optional<AuthService::ProviderSignIn>> completion =
            identity ? auth->completeProvider(*identity, ctx) : std::optional<AuthService::ProviderSignIn>{};
        const std::optional<AuthService::ProviderSignIn>* signedIn =
            std::get_if<std::optional<AuthService::ProviderSignIn>>(&completion);
        // Google's code is spent either way, so an account still being erased bounces as a refusal does, named apart,
        // in the query the web's sign-in door words.
        if (!signedIn || !*signedIn) {
          const std::string marker = signedIn ? "google_failed" : "account-erasing";
          auto response = drogon::HttpResponse::newRedirectionResponse(appUrl + "/?signin=" + marker);
          expireStateCookie(response, scopes.live());
          callback(response);
          return;
        }
        const AuthService::ProviderSignIn& signIn = **signedIn;
        auto response = drogon::HttpResponse::newRedirectionResponse(appUrl + "/#/");
        setSessionCookie(response, signIn.signedIn.sessionSecret, secure, scopes);
        expireStateCookie(response, scopes.live());
        callback(response);
      }));
}

// Apple's code door: the app posts { authorizationCode, name? } and the session comes back as JSON
// for the Keychain (the cookie is set too). The caller's session is read BEFORE the exchange: a
// provider sign-in taken while already signed in ATTACHES the door to that account, never resolves one.
void AuthApi::apple(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  if (!allowAppleMutation(req, callback)) return;
  if (!apple_ || !apple_->configured()) {
    callback(error(drogon::k404NotFound, "apple sign-in is not configured"));
    return;
  }
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  const std::string code = json ? json->get("authorizationCode", "").asString() : "";
  if (code.empty()) {
    callback(error(drogon::k400BadRequest, "missing authorization code"));
    return;
  }
  // Apple sends the name only on the first authorization ever: it seeds a NEW account and is
  // never allowed to overwrite the name on an existing one.
  std::string name = json ? json->get("name", "").asString() : "";
  if (name.size() > 200) name.clear();

  const SessionContext ctx = sessionContext(req);
  const SentCaller caller = SentCaller::of(req, *auth_, ctx);
  if (caller.refused()) {
    callback(refusedCredentials());
    return;
  }

  apple_->exchangeCode(
      code, observedHttpCallback(req, [auth = auth_, secure = secureCookies_, scopes = cookieScopes_, name, caller = caller.user, ctx,
             callback = std::move(callback)](AppleCodeAnswer exchanged) mutable {
        respondApple(*auth, secure, scopes, exchanged.grant ? exchanged.grant->identity : std::nullopt, name, caller,
                     ctx, callback);
      }));
}

void AuthApi::appleNative(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  if (!allowAppleMutation(req, callback)) return;
  if (!appleNative_ || !appleNative_->configured()) {
    callback(error(drogon::k404NotFound, "apple sign-in is not configured"));
    return;
  }
  const std::shared_ptr<Json::Value> json = req->getJsonObject();
  const std::string token = json && (*json)["identityToken"].isString() ? (*json)["identityToken"].asString() : "";
  const std::string nonce = json && (*json)["nonce"].isString() ? (*json)["nonce"].asString() : "";
  if (token.empty() || token.size() > 16384 || nonce.empty() || nonce.size() > 256) {
    callback(error(drogon::k400BadRequest, "missing or invalid identity token or nonce"));
    return;
  }
  std::string name = json && (*json)["name"].isString() ? (*json)["name"].asString() : "";
  if (name.size() > 200) name.clear();
  // Optional, and never a reason to refuse: an app that sends none, or one that is not a code, signs in as before.
  std::string code = json && (*json)["authorizationCode"].isString() ? (*json)["authorizationCode"].asString() : "";
  if (code.size() > 1024) code.clear();
  const SessionContext ctx = sessionContext(req);
  const SentCaller caller = SentCaller::of(req, *auth_, ctx);
  if (caller.refused()) {
    callback(refusedCredentials());
    return;
  }
  // The identity is the verified token's. Its code, redeemed after, only brings the refresh token Apple granted the
  // same subject, kept sealed beside the door; a code Apple refuses or leaves unanswered, or one granted to another
  // subject, keeps none, and the warning says which.
  appleNative_->verify(token, nonce,
      observedHttpCallback(req, [req, apple = apple_, code, auth = auth_, secure = secureCookies_, scopes = cookieScopes_,
       name, caller = caller.user, ctx, callback = std::move(callback)](std::optional<ProviderIdentity> identity) mutable {
        if (!identity || code.empty() || !apple || !apple->keepsTokens()) {
          respondApple(*auth, secure, scopes, identity, name, caller, ctx, callback);
          return;
        }
        apple->exchangeCode(code, observedHttpCallback(req, [auth, secure, scopes, name, caller, ctx,
            identity = *identity, callback = std::move(callback)](AppleCodeAnswer exchanged) mutable {
          const bool forSubject = exchanged.grant && exchanged.grant->subject == identity.subject;
          if (forSubject) identity.appleRefreshToken = exchanged.grant->refreshToken;
          else LOG_WARN << "apple native: the authorization code granted no token for the signed subject, none is kept "
                        << "(cause=" << (exchanged.grant ? std::string("another-subject") : exchanged.answer) << ")";
          respondApple(*auth, secure, scopes, identity, name, caller, ctx, callback);
        }));
      }));
}

void AuthApi::appleCreate(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  if (!allowAppleMutation(req, callback)) return;
  const auto json = req->getJsonObject();
  const std::string ticket = json && (*json)["appleTicket"].isString() ? (*json)["appleTicket"].asString() : "";
  const auto created = auth_->createApple(ticket, sessionContext(req));
  const AuthService::AppleCreation* result = std::get_if<AuthService::AppleCreation>(&created);
  if (!result) {
    callback(accountErasing());
    return;
  }
  if (result->outcome != AppleTicketOutcome::completed) {
    callback(appleTicketRefusal(result->outcome));
    return;
  }
  respondAppleSignIn(*result->signIn, secureCookies_, cookieScopes_, callback);
}

void AuthApi::removeApple(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  if (!allowAppleMutation(req, callback, false)) return;
  const std::optional<User> caller = SentCaller::of(req, *auth_, sessionContext(req)).user;
  if (!caller) {
    callback(error(drogon::k401Unauthorized, "sign in to remove Apple"));
    return;
  }
  if (!auth_->removeApple(caller->id)) {
    callback(error(drogon::k404NotFound, "no Apple sign-in method"));
    return;
  }
  auto response = drogon::HttpResponse::newHttpResponse();
  response->setStatusCode(drogon::k204NoContent);
  callback(response);
}

// The link door: the caller's account folds into the one this magic link names, carrying its
// provider doors with it. Refused unless the caller's account is empty.
void AuthApi::link(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  const SessionContext ctx = sessionContext(req);
  const std::optional<User> caller = SentCaller::of(req, *auth_, ctx).user;
  if (!caller) {
    callback(error(drogon::k401Unauthorized, "sign in to link this account"));
    return;
  }
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  const std::string token = json ? json->get("token", "").asString() : "";
  if (token.empty()) {
    callback(error(drogon::k400BadRequest, "missing token"));
    return;
  }

  AuthService::LinkResult result;
  try {
    result = auth_->linkAccount(caller->id, token, ctx);
  } catch (const FootprintUnanswered& unanswered) {
    callback(footprintUnanswered(unanswered));
    return;
  }

  switch (result.outcome) {
    case AuthService::LinkOutcome::badLink: {
      Json::Value body(Json::objectValue);
      body["error"] = "That link has expired";
      body["detail"] = "Links work once and last 15 minutes.";
      body["code"] = "expired";
      callback(jsonResponse(body, drogon::k410Gone));
      return;
    }
    case AuthService::LinkOutcome::notEmpty:
      callback(error(drogon::k409Conflict, "this account already holds data of its own", "account-not-empty"));
      return;
    case AuthService::LinkOutcome::erasing:
      callback(accountErasing());
      return;
    case AuthService::LinkOutcome::callerGone:
      callback(error(drogon::k401Unauthorized, "sign in to link this account"));
      return;
    case AuthService::LinkOutcome::busy:
      callback(releaseMoved(result.releaseMoved.value(), "this account"));
      return;
    case AuthService::LinkOutcome::sameAccount: {
      Json::Value body(Json::objectValue);
      body["user"] = userJson(*caller);
      body["linked"] = false;  // already one account; the link was spent proving it
      callback(jsonResponse(body));
      return;
    }
    case AuthService::LinkOutcome::linked: {
      const AuthService::SignedIn& signedIn = result.signedIn.value();
      Json::Value body(Json::objectValue);
      body["user"] = userJson(signedIn.user);
      body["session"] = signedIn.sessionSecret;  // the caller's own row is gone, and its session with it
      body["linked"] = true;
      auto response = jsonResponse(body);
      setSessionCookie(response, signedIn.sessionSecret, secureCookies_, cookieScopes_);
      callback(response);
      return;
    }
  }
}

void AuthApi::me(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  // Read as the product services read a caller, so the session it answers is the one a push records its replica on.
  const SentCaller caller = SentCaller::of(req, *auth_, sessionContext(req));
  const std::optional<User>& user = caller.user;
  if (!user) {
    callback(jsonResponse(Json::Value(Json::objectValue), drogon::k401Unauthorized));
    return;
  }
  Json::Value body(Json::objectValue);
  body["user"] = userJson(*user);
  Json::Value methods(Json::arrayValue);
  Json::Value email(Json::objectValue);
  email["kind"] = "email";
  email["email"] = user->email.value;
  methods.append(email);
  for (const auto& method : auth_->signInMethods(user->id)) {
    Json::Value row(Json::objectValue);
    row["kind"] = toString(method.provider);
    row["email"] = method.email;
    if (method.provider == Provider::apple) row["relay"] = method.relay;
    methods.append(row);
  }
  body["signInMethods"] = methods;
  const StoredSession session = auth_->storedSession(caller.credential.session().value_or("")).value_or(StoredSession{});
  const auto orNull = [](const std::optional<std::string>& value) { return value ? Json::Value(*value) : Json::Value(); };
  body["session"] = session.id.empty() ? Json::Value() : Json::Value(session.id);
  body["roadmapReplica"] = orNull(session.roadmapReplica);
  body["gymReplica"] = orNull(session.gymReplica);
  body["journalReplica"] = orNull(session.journalReplica);
  callback(jsonResponse(body));
}

void AuthApi::logout(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  // Each token the request sends proves its session, so every one is ended, whatever shape the credentials take and
  // whether or not its session is live; a credential that carries no token ends nothing. The cookie goes either way.
  const SentCredentials sent = sentCredentialsOf(req, *auth_);
  SentCaller::read(sent, *auth_).leaveOn(req);
  std::set<std::string> ended;
  for (const SentCredential& credential : sent.each())
    if (credential.digest && ended.insert(*credential.digest).second) auth_->signOut(*credential.digest);

  auto response = drogon::HttpResponse::newHttpResponse();
  response->setStatusCode(drogon::k204NoContent);
  clearSessionCookie(response, secureCookies_, cookieScopes_);
  callback(response);
}

void AuthApi::patchMe(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  const std::optional<User> caller = SentCaller::of(req, *auth_, sessionContext(req)).user;
  if (!caller) {
    callback(error(drogon::k401Unauthorized, "sign in to edit your profile"));
    return;
  }
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  const std::string name = json ? json->get("name", "").asString() : "";

  std::optional<User> updated = auth_->updateName(caller->id, name);
  if (!updated) {
    callback(error(drogon::k400BadRequest, "That name's blank, or too long — 80 characters at most."));
    return;
  }
  Json::Value body(Json::objectValue);
  body["user"] = userJson(*updated);
  callback(jsonResponse(body));
}

void AuthApi::deleteMe(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  const auto requested = req->getJsonObject();
  if (requested && requested->isObject() &&
      (requested->isMember("operationId") || requested->isMember("proof") || requested->isMember("requestedAtMs"))) {
    try {
      const auto request = AccountClosureIn::parse(requested);
      if (!request) {
        callback(closureFailure(drogon::k400BadRequest, "refused", "malformed"));
        return;
      }
      const SentCaller caller = SentCaller::of(req, *auth_, sessionContext(req));
      if (!caller.user) {
        callback(closureResponse({ClosureOutcome::unauthorized}));
        return;
      }
      if (caller.user->id.str() != request->account) {
        callback(closureFailure(drogon::k409Conflict, "refused", "account-mismatch"));
        return;
      }
      const auto result = auth_->closeAccount(caller.user->id, request->operationId, request->proof, request->requestedAt,
                                              *caller.credential.session());
      lineRevokedKeys(req, result.revoked);
      auto response = closureResponse(result.receipt);
      if (result.revoked.sessions > 0) clearSessionCookie(response, secureCookies_, cookieScopes_);
      callback(response);
    } catch (const std::exception& failure) {
      writeHttpFailure(req, failure);
      callback(closureFailure(drogon::k503ServiceUnavailable, "pending", "temporarily_unavailable"));
    } catch (...) {
      writeHttpFailureUnknown(req);
      callback(closureFailure(drogon::k503ServiceUnavailable, "pending", "temporarily_unavailable"));
    }
    return;
  }
  // Soft-close with a 30-day grace; every session, connected tool and API key is revoked with it.
  const std::optional<User> caller = SentCaller::of(req, *auth_, sessionContext(req)).user;
  if (!caller) {
    callback(error(drogon::k401Unauthorized, "sign in to close your account"));
    return;
  }
  const auto json = req->getJsonObject();
  if (!json || !json->isObject() || !(*json)["account"].isString() || (*json)["account"].asString().empty()) {
    callback(error(drogon::k400BadRequest, "name the account to close", "malformed"));
    return;
  }
  if ((*json)["account"].asString() != caller->id.str()) {
    callback(error(drogon::k409Conflict, "the signed-in account changed; no account was closed", "account-mismatch"));
    return;
  }
  const LegacyCloseResult closed = auth_->closeAccount(caller->id);
  lineRevokedKeys(req, closed.revoked);

  Json::Value body(Json::objectValue);
  body["closesMs"] = static_cast<Json::Int64>(closed.closesAt);
  body["closingOn"] = isoUtc(closed.closesAt);
  auto response = jsonResponse(body);
  clearSessionCookie(response, secureCookies_, cookieScopes_);  // this device's session is gone too
  callback(response);
}

void AuthApi::deletionResult(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  try {
    const auto request = AccountClosureIn::parse(req->getJsonObject());
    if (!request) {
      callback(closureFailure(drogon::k400BadRequest, "refused", "malformed"));
      return;
    }
    callback(closureResponse(auth_->closureReceipt(UserId{request->account}, request->operationId,
        request->proof, request->requestedAt)));
  } catch (const std::exception& failure) {
    writeHttpFailure(req, failure);
    callback(closureFailure(drogon::k503ServiceUnavailable, "pending", "temporarily_unavailable"));
  } catch (...) {
    writeHttpFailureUnknown(req);
    callback(closureFailure(drogon::k503ServiceUnavailable, "pending", "temporarily_unavailable"));
  }
}

void AuthApi::listSessions(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  const SentCaller caller = SentCaller::of(req, *auth_, sessionContext(req));
  if (!caller.user) {
    callback(error(drogon::k401Unauthorized, "sign in to see your devices"));
    return;
  }
  Json::Value list(Json::arrayValue);
  for (const SessionView& view : auth_->listSessions(caller.user->id, *caller.credential.session())) {
    Json::Value row(Json::objectValue);
    row["id"] = view.id;
    row["userAgent"] = view.userAgent;
    row["lastSeenMs"] = static_cast<Json::Int64>(view.lastSeenMs);
    row["createdMs"] = static_cast<Json::Int64>(view.createdMs);
    row["current"] = view.current;
    list.append(row);
  }
  Json::Value body(Json::objectValue);
  body["sessions"] = list;
  callback(jsonResponse(body));
}

void AuthApi::revokeSession(const drogon::HttpRequestPtr& req, HttpCallback&& callback,
                            const std::string& sessionId) {
  const SentCaller caller = SentCaller::of(req, *auth_, sessionContext(req));
  const AuthService::RevokeOutcome outcome =
      auth_->revokeSession(caller.account(), sessionId, caller.credential.session());
  if (outcome == AuthService::RevokeOutcome::unproven) {
    callback(error(drogon::k401Unauthorized, "sign in to revoke a device"));
    return;
  }
  if (outcome == AuthService::RevokeOutcome::anothers) {
    callback(error(drogon::k404NotFound, "no such session of this account"));
    return;
  }

  auto response = drogon::HttpResponse::newHttpResponse();
  response->setStatusCode(drogon::k204NoContent);
  // The cookie of a session that has ended goes with it, the caller's own ended now or, on a repeat, before.
  if (outcome == AuthService::RevokeOutcome::endedCurrent || caller.lapsed)
    clearSessionCookie(response, secureCookies_, cookieScopes_);
  callback(response);
}

void AuthApi::signOutEverywhere(const drogon::HttpRequestPtr& req, HttpCallback&& callback) {
  // Every other device; the caller's own session is left alive.
  const SentCaller caller = SentCaller::of(req, *auth_, sessionContext(req));
  if (!caller.user) {
    callback(error(drogon::k401Unauthorized, "sign in to sign out your other devices"));
    return;
  }
  auth_->signOutEverywhere(caller.user->id, *caller.credential.session());

  auto response = drogon::HttpResponse::newHttpResponse();
  response->setStatusCode(drogon::k204NoContent);
  callback(response);
}

drogon::HttpResponsePtr releaseMoved(const AuthRepository::ReleaseMoved& moved, const std::string& dropped) {
  const std::string reason = std::visit(
      overloaded{
          [&](const AuthRepository::HoldOutlasted& outlasted) {
            return "this request held " + dropped + " for longer than " + std::to_string(outlasted.holdMs / 1000) +
                   " s and was rolled back; try again";
          },
          [&](const AuthRepository::OvertakenByLink&) {
            return "a later request for " + dropped +
                   " overtook this one, so this one was rolled back; try again in a moment";
          },
          [&](const AuthRepository::ReleaseAnswered& answered) {
            return "the " + productServiceName(answered.service) + " service let " + dropped +
                   " go before this request finished, so it was rolled back; try again";
          },
          [&](const AuthRepository::ErasureOwed&) {
            return dropped + " is being erased, so this request was rolled back; try again in a moment";
          },
      },
      moved);

  auto response = error(drogon::k503ServiceUnavailable, reason, "unavailable");
  response->addHeader("Retry-After", "1");
  return response;
}

drogon::HttpResponsePtr footprintUnanswered(const FootprintUnanswered& unanswered) {
  auto response =
      error(drogon::k503ServiceUnavailable, std::string(unanswered.what()) + "; try again in a moment", "unavailable");
  response->addHeader("Retry-After", "1");
  return response;
}

drogon::HttpResponsePtr accountErasing() {
  auto response = error(drogon::k503ServiceUnavailable, "the account at this address is still being erased",
                        "account-erasing");
  response->addHeader("Retry-After", "1");
  return response;
}

}

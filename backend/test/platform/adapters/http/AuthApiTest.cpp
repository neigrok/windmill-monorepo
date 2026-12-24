#include "platform/adapters/http/AuthApi.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/adapters/http/WriteRoutes.h"
#include "platform/adapters/oidc/AppleOAuthClient.h"
#include "platform/application/WorkerPool.h"

#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <json/json.h>

#include <algorithm>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

const std::string kApp = "https://windmill.works";
const std::string kDomain = ".windmill.works";

struct FakeSignupFork : SignupFork {
  std::optional<ForkDescription> description;
  std::optional<std::string> planted;
  std::vector<std::string> plantedFor;
  WorkerPool* describers = nullptr;  // when set, describes on its worker, as the service's port does

  void describe(const std::string&, Described described) override {
    if (!describers) {
      described(description);
      return;
    }

    describers->post([described, description = description] { described(description); });
  }
  void plant(const std::string& source, const UserId&, Planted answer) override {
    plantedFor.push_back(source);
    answer(planted);
  }
};

struct FakeAppleVerifier : AppleIdentityVerifier {
  bool enabled = true;
  std::optional<ProviderIdentity> identity =
      ProviderIdentity{Provider::apple, "apple-subject", Email{"sam@example.com"}, "", true, false};
  std::vector<std::pair<std::string, std::string>> calls;
  bool configured() const override { return enabled; }
  void verify(const std::string& token, const std::string& nonce, Completion done) override {
    calls.emplace_back(token, nonce);
    done(identity);
  }
};

// Apple's token endpoint as the native door redeems a code at it: keeping tokens, unless built without a seal, and
// answering a code with `answer` the first time. As at Apple, a code redeemed again answers `invalid_grant` and
// revokes the token its first redemption granted.
struct FakeAppleCodes : AppleOAuthClient {
  explicit FakeAppleCodes(bool sealed)
      : AppleOAuthClient("com.example.windmill", "", "", "",
                         sealed ? std::optional<SecretSeal>(SecretSeal{"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"})
                                : std::nullopt) {}
  AppleCodeAnswer answer{AppleCodeGrant{"apple-subject", SealedSecret{"630dcd2966c43366", "first-box"}, std::nullopt},
                         "granted"};
  std::vector<std::string> codes;
  std::map<std::string, std::optional<SealedSecret>> granted;  // code -> the token its first redemption granted
  std::vector<SealedSecret> revoked;
  bool configured() const override { return true; }
  void exchangeCode(const std::string& code, std::function<void(AppleCodeAnswer)> done) override {
    codes.push_back(code);
    const auto first = granted.find(code);
    if (first != granted.end()) {
      if (first->second) revoked.push_back(*first->second);
      return done(AppleCodeAnswer{std::nullopt, "invalid_grant"});
    }
    granted.emplace(code, answer.grant ? answer.grant->refreshToken : std::nullopt);
    done(answer);
  }
};

struct Harness {
  FakeAuthRepository authRepo;
  FakeEmail email;
  FakeTokens tokens;
  std::shared_ptr<FakeClock> clock = std::make_shared<FakeClock>();
  FakeAccountFootprint footprint;
  std::shared_ptr<AuthService> auth = std::make_shared<AuthService>(
      authRepo, email, tokens, *clock, footprint, kApp);
  std::shared_ptr<FakeSignupFork> fork = std::make_shared<FakeSignupFork>();
  std::shared_ptr<GoogleOAuthClient> google;
  std::shared_ptr<AuthApi> api;

  explicit Harness(bool secure = true, SessionCookieScopes scopes = {kDomain, ""},
                   std::shared_ptr<GoogleOAuthClient> googleClient = nullptr)
      : google(std::move(googleClient)),
        api(std::make_shared<AuthApi>(auth, fork, secure, std::move(scopes), google, kApp, nullptr, nullptr, std::set<std::string>{kApp})) {}

  UserId signIn(const std::string& sessionSecret, const std::string& address = "sam@example.com") {
    User user = authRepo.createUser(Email{address}, "sam");
    authRepo.insertSession(tokens.digestOf(sessionSecret), user.id, clock->now + 1'000'000, "", clock->now);
    return user.id;
  }

  std::string linkFor(const std::string& address, const std::string& forkSource = "") {
    std::string secret;
    auth->requestLink(address, forkSource, fork->description, "",
                      [&](AuthService::RequestResult) { secret = email.sent.back().url; });
    return secret.substr(secret.rfind('=') + 1);
  }

  std::string codeFor(const std::string& address) {
    auth->requestLink(address, "", std::nullopt, "app", [](AuthService::RequestResult) {});
    return email.sent.back().code;
  }
};

drogon::HttpRequestPtr request(drogon::HttpMethod method, const std::string& path,
                               const std::string& body = "", const std::string& session = "") {
  auto req = drogon::HttpRequest::newHttpRequest();
  req->setMethod(method);
  req->setPath(path);
  if (!body.empty()) {
    req->setContentTypeCode(drogon::CT_APPLICATION_JSON);
    req->addHeader("Content-Type", "application/json");
    req->setBody(body);
  }
  if (!session.empty()) {
    req->addCookie("wm_session", session);
    req->addHeader("Origin", kApp);
  }
  return req;
}

bool hasCookie(const drogon::HttpResponsePtr& response, const std::string& name) {
  return std::any_of(response->cookies().begin(), response->cookies().end(), [&name](const auto& cookie) { return cookie.second.key() == name; });
}

// Every Set-Cookie line a response writes for wm_session: its raw Set-Cookie header first, as Drogon writes it ahead of
// its cookies, then each cookie of the name, in text order, since Drogon writes those in no order of their own.
std::vector<std::string> sessionCookieLines(const drogon::HttpResponsePtr& response) {
  std::vector<std::string> lines;
  if (const std::string& header = response->getHeader("set-cookie"); header.starts_with("wm_session=")) lines.push_back(header);
  std::vector<std::string> cookies;
  for (const auto& [scope, cookie] : response->cookies()) {
    if (cookie.key() != "wm_session") continue;
    const std::string line = cookie.cookieString();
    cookies.push_back(line.substr(std::string("Set-Cookie: ").size(), line.size() - std::string("Set-Cookie: \r\n").size()));
  }
  std::sort(cookies.begin(), cookies.end());
  lines.insert(lines.end(), cookies.begin(), cookies.end());
  return lines;
}

// The session cookie's lines when a response sets it for `maxAge` seconds (0 clears it) in `domain`'s scope ("" is
// host-only): that cookie first, then, with a Domain configured, the host-only one expired. Answers the token it set.
std::string checkSessionCookies(const drogon::HttpResponsePtr& response, bool secure, const std::string& domain, int maxAge) {
  const std::vector<std::string> lines = sessionCookieLines(response);
  if (lines.empty()) {
    CHECK(!lines.empty());
    return "";
  }
  const std::string token = lines[0].substr(11, lines[0].find(';') - 11);
  const std::string flags = std::string("Path=/; SameSite=Lax; ") + (secure ? "Secure; " : "") + "HttpOnly";
  std::vector<std::string> expected{"wm_session=" + token + "; Max-Age=" + std::to_string(maxAge) + "; " +
                                    (domain.empty() ? "" : "Domain=" + domain + "; ") + flags};
  if (!domain.empty()) expected.push_back("wm_session=; Max-Age=0; " + flags);
  CHECK_EQ(lines, expected);
  CHECK_EQ(token.empty(), maxAge == 0);
  return token;
}

// Every failure a request reports, as `kind|operation|detail` or `operation|product|door|outcome`.
struct Reports : FailureReporter {
  std::vector<std::string> failures;
  void report(const std::string& kind, const std::string& operation, const std::string& detail) override {
    failures.push_back(kind + "|" + operation + "|" + detail);
  }
  void reportWrite(const std::string& operation, const std::string& product, const std::string& door,
                   const std::string& outcome, const std::string&, const std::string&) override {
    failures.push_back(operation + "|" + product + "|" + door + "|" + outcome);
  }
};

drogon::HttpResponsePtr call(Harness& h, void (AuthApi::*route)(const drogon::HttpRequestPtr&, HttpCallback&&),
                             const drogon::HttpRequestPtr& req) {
  drogon::HttpResponsePtr captured;
  (h.api.get()->*route)(wm::test::DrogonLoopback::received(req), [&](const drogon::HttpResponsePtr& r) { captured = r; });
  return captured;
}

// GET /v1/me as Drogon parses it from the wire with `lines`, each a whole field line: /v1/me reads its caller from the
// lines a request was received with, which a request built in place carries none of.
drogon::HttpResponsePtr getMe(Harness& h, const std::vector<std::string>& lines = {}) {
  std::string bytes = "GET /v1/me HTTP/1.1\r\nHost: auth-api-test\r\n";
  for (const std::string& line : lines) bytes += line + "\r\n";
  wm::test::DrogonLoopback::Connection connection;
  const drogon::HttpRequestPtr req = connection.exchange(bytes + "\r\n").request;
  if (!req) throw std::runtime_error("Drogon answered GET /v1/me without handing it over");
  return call(h, &AuthApi::me, req);
}

drogon::HttpResponsePtr revoke(Harness& h, const std::string& session, const std::string& id) {
  drogon::HttpResponsePtr captured;
  h.api->revokeSession(wm::test::DrogonLoopback::received(request(drogon::Delete, "/v1/sessions/" + id, "", session)),
                       [&](const drogon::HttpResponsePtr& r) { captured = r; }, id);
  return captured;
}

const std::string kVerified = R"({"token":")";

}

TEST(auth_every_account_endpoint_refuses_a_caller_with_no_session) {
  Harness h;
  h.signIn("s-live");

  CHECK_EQ(getMe(h)->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ(call(h, &AuthApi::patchMe, request(drogon::Patch, "/v1/me", R"({"name":"Ada"})"))
               ->getStatusCode(),
           drogon::k401Unauthorized);
  CHECK_EQ(call(h, &AuthApi::deleteMe, request(drogon::Delete, "/v1/me"))->getStatusCode(),
           drogon::k401Unauthorized);
  CHECK_EQ(call(h, &AuthApi::listSessions, request(drogon::Get, "/v1/sessions"))->getStatusCode(),
           drogon::k401Unauthorized);
  CHECK_EQ(call(h, &AuthApi::signOutEverywhere, request(drogon::Delete, "/v1/sessions"))
               ->getStatusCode(),
           drogon::k401Unauthorized);
  CHECK_EQ(call(h, &AuthApi::link, request(drogon::Post, "/v1/auth/link", R"({"token":"t"})"))
               ->getStatusCode(),
           drogon::k401Unauthorized);
  CHECK_EQ(revoke(h, "", "sess1")->getStatusCode(), drogon::k401Unauthorized);

  CHECK_EQ(getMe(h, {"Cookie: wm_session=s-forged"})->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ(h.authRepo.sessions.size(), std::size_t{1});
}

TEST(auth_the_identity_probe_refuses_with_an_empty_body_and_every_other_route_explains_itself) {
  Harness h;
  h.signIn("s-live");

  const drogon::HttpResponsePtr probe = getMe(h);
  CHECK_EQ(probe->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ((*probe->getJsonObject()).size(), 0u);

  CHECK_EQ((*call(h, &AuthApi::patchMe, request(drogon::Patch, "/v1/me", R"({"name":"Ada"})"))
                 ->getJsonObject())["error"]
               .asString(),
           std::string("sign in to edit your profile"));
  CHECK_EQ((*call(h, &AuthApi::deleteMe, request(drogon::Delete, "/v1/me"))
                 ->getJsonObject())["error"]
               .asString(),
           std::string("sign in to close your account"));
  CHECK_EQ((*call(h, &AuthApi::listSessions, request(drogon::Get, "/v1/sessions"))
                 ->getJsonObject())["error"]
               .asString(),
           std::string("sign in to see your devices"));
  CHECK_EQ((*revoke(h, "", "sess1")->getJsonObject())["error"].asString(),
           std::string("sign in to revoke a device"));
}

TEST(auth_a_spent_link_is_gone_and_a_non_empty_account_is_a_conflict) {
  Harness h;
  const std::string token = h.linkFor("sam@example.com");

  const drogon::HttpResponsePtr first =
      call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}"));
  CHECK_EQ(first->getStatusCode(), drogon::k200OK);

  const drogon::HttpResponsePtr replay =
      call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}"));
  CHECK_EQ(replay->getStatusCode(), drogon::k410Gone);
  const Json::Value gone = *replay->getJsonObject();
  CHECK_EQ(gone["error"].asString(), std::string("That link has expired"));
  CHECK_EQ(gone["detail"].asString(), std::string("Links work once and last 15 minutes."));
  CHECK_EQ(gone["code"].asString(), std::string("expired"));
  CHECK(sessionCookieLines(replay).empty());

  CHECK_EQ(call(h, &AuthApi::verify,
                request(drogon::Post, "/v1/auth/verify", R"({"token":"never-minted"})"))
               ->getStatusCode(),
           drogon::k410Gone);
  CHECK_EQ(call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", "{}"))
               ->getStatusCode(),
           drogon::k400BadRequest);
  CHECK_EQ(call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", "not json"))
               ->getStatusCode(),
           drogon::k400BadRequest);

  const UserId caller = h.signIn("s-live", "ada@example.com");
  h.footprint.withData.insert(caller.str());
  const std::string second = h.linkFor("sam@example.com");
  const drogon::HttpResponsePtr conflict = call(
      h, &AuthApi::link, request(drogon::Post, "/v1/auth/link", kVerified + second + "\"}", "s-live"));
  CHECK_EQ(conflict->getStatusCode(), drogon::k409Conflict);
  CHECK_EQ((*conflict->getJsonObject())["code"].asString(), std::string("account-not-empty"));
}

TEST(auth_the_link_door_refuses_a_request_carrying_no_token_before_it_spends_anything) {
  Harness h;
  h.signIn("s-live");
  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::link, request(drogon::Post, "/v1/auth/link", "{}", "s-live"));
  CHECK_EQ(response->getStatusCode(), drogon::k400BadRequest);
  CHECK_EQ((*response->getJsonObject())["error"].asString(), std::string("missing token"));
}

TEST(auth_signing_in_mints_the_session_cookie_with_every_flag_it_needs) {
  Harness h;
  const std::string token = h.linkFor("sam@example.com");

  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}"));
  CHECK_EQ(response->getStatusCode(), drogon::k200OK);

  const std::string session = checkSessionCookies(response, true, kDomain, 7776000);  // 90 days

  const drogon::HttpResponsePtr me = getMe(h, {"Cookie: wm_session=" + session});
  CHECK_EQ(me->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*me->getJsonObject())["user"]["email"].asString(), std::string("sam@example.com"));

  Harness local(false, {"", ""});
  const std::string localToken = local.linkFor("sam@example.com");
  const drogon::HttpResponsePtr insecure = call(
      local, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + localToken + "\"}"));
  checkSessionCookies(insecure, false, "", 7776000);

  Harness insecureDomain(false, {kDomain, ""});
  const std::string insecureToken = insecureDomain.linkFor("sam@example.com");
  checkSessionCookies(call(insecureDomain, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + insecureToken + "\"}")), false,
                      kDomain, 7776000);
}

TEST(auth_signing_out_expires_the_cookie_with_the_same_flags_it_was_set_with) {
  Harness h;
  h.signIn("s-live");

  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::logout, request(drogon::Post, "/v1/auth/logout", "", "s-live"));
  CHECK_EQ(response->getStatusCode(), drogon::k204NoContent);
  checkSessionCookies(response, true, kDomain, 0);

  CHECK(h.authRepo.sessions.empty());
  CHECK_EQ(getMe(h, {"Cookie: wm_session=s-live"})->getStatusCode(), drogon::k401Unauthorized);

  const drogon::HttpResponsePtr anonymous =
      call(h, &AuthApi::logout, request(drogon::Post, "/v1/auth/logout"));
  CHECK_EQ(anonymous->getStatusCode(), drogon::k204NoContent);
  checkSessionCookies(anonymous, true, kDomain, 0);

  Harness local(false, {"", ""});
  local.signIn("s-live");
  checkSessionCookies(call(local, &AuthApi::logout, request(drogon::Post, "/v1/auth/logout", "", "s-live")), false, "", 0);
}

TEST(auth_a_sign_in_writes_the_live_cookie_first_then_expires_it_in_every_other_scope_the_deployment_has_used) {
  Harness h(true, {"windmill.works", " api.windmill.works, .WINDMILL.works ,, old.example "});
  const std::string token = h.linkFor("sam@example.com");
  const drogon::HttpResponsePtr signedIn = call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}"));
  const std::vector<std::string> set = sessionCookieLines(signedIn);
  REQUIRE_EQ(set.size(), std::size_t{4});
  const std::string session = set[0].substr(11, set[0].find(';') - 11);
  CHECK_EQ(set, (std::vector<std::string>{"wm_session=" + session + "; Max-Age=7776000; Domain=windmill.works; Path=/; SameSite=Lax; Secure; HttpOnly",
                                          "wm_session=; Max-Age=0; Domain=api.windmill.works; Path=/; SameSite=Lax; Secure; HttpOnly",
                                          "wm_session=; Max-Age=0; Domain=old.example; Path=/; SameSite=Lax; Secure; HttpOnly",
                                          "wm_session=; Max-Age=0; Path=/; SameSite=Lax; Secure; HttpOnly"}));

  CHECK_EQ(sessionCookieLines(call(h, &AuthApi::logout, request(drogon::Post, "/v1/auth/logout", "", session))),
           (std::vector<std::string>{"wm_session=; Max-Age=0; Domain=windmill.works; Path=/; SameSite=Lax; Secure; HttpOnly",
                                     "wm_session=; Max-Age=0; Domain=api.windmill.works; Path=/; SameSite=Lax; Secure; HttpOnly",
                                     "wm_session=; Max-Age=0; Domain=old.example; Path=/; SameSite=Lax; Secure; HttpOnly",
                                     "wm_session=; Max-Age=0; Path=/; SameSite=Lax; Secure; HttpOnly"}));
}

TEST(auth_a_host_only_deployment_that_retired_a_domain_sets_the_host_only_cookie_first_and_expires_the_domain_one) {
  Harness h(false, {"", "windmill.works"});
  const std::string token = h.linkFor("sam@example.com");
  const std::vector<std::string> set =
      sessionCookieLines(call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}")));
  REQUIRE_EQ(set.size(), std::size_t{2});
  const std::string session = set[0].substr(11, set[0].find(';') - 11);
  CHECK_EQ(set, (std::vector<std::string>{"wm_session=" + session + "; Max-Age=7776000; Path=/; SameSite=Lax; HttpOnly",
                                          "wm_session=; Max-Age=0; Domain=windmill.works; Path=/; SameSite=Lax; HttpOnly"}));
  CHECK_EQ(sessionCookieLines(call(h, &AuthApi::logout, request(drogon::Post, "/v1/auth/logout", "", session))),
           (std::vector<std::string>{"wm_session=; Max-Age=0; Path=/; SameSite=Lax; HttpOnly",
                                     "wm_session=; Max-Age=0; Domain=windmill.works; Path=/; SameSite=Lax; HttpOnly"}));
}

TEST(auth_the_link_door_signs_the_surviving_account_in_across_both_cookie_scopes) {
  Harness h;
  h.signIn("s-live", "ada@example.com");
  const std::string token = h.linkFor("sam@example.com");
  const drogon::HttpResponsePtr linked =
      call(h, &AuthApi::link, request(drogon::Post, "/v1/auth/link", kVerified + token + "\"}", "s-live"));
  CHECK_EQ(linked->getStatusCode(), drogon::k200OK);
  CHECK((*linked->getJsonObject())["linked"].asBool());
  checkSessionCookies(linked, true, kDomain, 7776000);
}

TEST(auth_a_link_whose_caller_another_tab_folded_first_asks_it_to_sign_in_again) {
  Harness h;
  h.signIn("s-live", "ada@example.com");
  const std::string token = h.linkFor("sam@example.com");
  h.authRepo.foldedFirst = true;

  const drogon::HttpResponsePtr late =
      call(h, &AuthApi::link, request(drogon::Post, "/v1/auth/link", kVerified + token + "\"}", "s-live"));

  CHECK_EQ(late->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ((*late->getJsonObject())["error"].asString(), std::string("sign in to link this account"));
}

// A fold whose fence release moved before it committed answers a retryable 503 worded from how it moved, naming no
// order, and spends nothing, so the same link links after; so does a footprint kept elsewhere that gave no answer.
TEST(auth_a_link_whose_fence_release_moved_or_whose_footprint_gave_no_answer_answers_503_and_links_after) {
  Harness h;
  h.signIn("s-live", "ada@example.com");
  const std::string token = h.linkFor("sam@example.com");
  const auto link = [&] {
    return call(h, &AuthApi::link, request(drogon::Post, "/v1/auth/link", kVerified + token + "\"}", "s-live"));
  };

  h.authRepo.releaseMoved = AuthRepository::HoldOutlasted{30'000};
  const drogon::HttpResponsePtr outlasted = link();
  h.authRepo.releaseMoved = AuthRepository::OvertakenByLink{FenceOrder{7}};
  const drogon::HttpResponsePtr overtaken = link();
  h.authRepo.releaseMoved = AuthRepository::ReleaseAnswered{};
  const drogon::HttpResponsePtr answered = link();
  h.authRepo.releaseMoved = AuthRepository::ErasureOwed{};
  const drogon::HttpResponsePtr erasing = link();
  h.authRepo.releaseMoved = std::nullopt;
  h.footprint.unanswered = "the roadmap service did not answer the footprint: timeout";
  const drogon::HttpResponsePtr unanswered = link();
  h.footprint.unanswered = std::nullopt;
  const drogon::HttpResponsePtr linked = link();

  const auto answer = [](const drogon::HttpResponsePtr& response) {
    return std::to_string(response->getStatusCode()) + " retry=" + response->getHeader("Retry-After") + " " +
           (*response->getJsonObject())["code"].asString() + ": " + (*response->getJsonObject())["error"].asString();
  };
  CHECK_EQ(answer(outlasted), std::string("503 retry=1 unavailable: this request held this account for longer than "
                                          "30 s and was rolled back; try again"));
  CHECK_EQ(answer(overtaken), std::string("503 retry=1 unavailable: a later request for this account overtook this "
                                          "one, so this one was rolled back; try again in a moment"));
  CHECK_EQ(answer(answered), std::string("503 retry=1 unavailable: the roadmap service let this account go before this "
                                         "request finished, so it was rolled back; try again"));
  CHECK_EQ(answer(erasing), std::string("503 retry=1 unavailable: this account is being erased, so this request "
                                        "was rolled back; try again in a moment"));
  CHECK_EQ(answer(unanswered),
           std::string("503 retry=1 unavailable: the roadmap service did not answer the footprint: timeout; try again "
                       "in a moment"));
  CHECK_EQ(linked->getStatusCode(), drogon::k200OK);
  CHECK((*linked->getJsonObject())["linked"].asBool());
}

// The answer a final close gives a sign-in that meets it is the one it gives a sign-in whose clock read it as not yet
// final, once the account's erasure is owed: every door's, retryable, its link and code still good.
TEST(auth_a_sign_in_late_to_a_final_close_answers_as_one_that_meets_it_does) {
  Harness h;
  const UserId closed = h.signIn("s-closed");
  h.signIn("s-live", "ada@example.com");
  h.auth->closeAccount(closed);
  h.clock->now += AuthPolicy::closeGraceMs;
  h.authRepo.insertSession(h.tokens.digestOf("s-live"), h.authRepo.findUserByEmail(Email{"ada@example.com"})->id,
                           h.clock->now + 1'000'000, "", h.clock->now);
  h.authRepo.erasureOwed = true;
  const std::string token = h.linkFor("sam@example.com");
  h.clock->now += 1;  // the code the later request, so the live one
  const std::string code = h.codeFor("sam@example.com");
  const auto verify = [&] {
    return call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}"));
  };
  const auto answer = [](const drogon::HttpResponsePtr& response) {
    return std::to_string(response->getStatusCode()) + " retry=" + response->getHeader("Retry-After") + " " +
           (*response->getJsonObject())["code"].asString() + ": " + (*response->getJsonObject())["error"].asString();
  };

  const std::string met = answer(verify());
  h.clock->now -= 2;
  const std::string late = answer(verify());
  const std::string lateCode = answer(call(h, &AuthApi::verifyCode, request(drogon::Post, "/v1/auth/verify-code",
      R"({"email":"sam@example.com","code":")" + code + "\"}")));
  const std::string lateLink = answer(call(h, &AuthApi::link, request(drogon::Post, "/v1/auth/link",
      kVerified + token + "\"}", "s-live")));
  h.clock->now += 2;
  h.authRepo.erasureOwed = false;
  const drogon::HttpResponsePtr erased = verify();

  CHECK_EQ(met, std::string("503 retry=1 account-erasing: the account at this address is still being erased"));
  CHECK_EQ(late, met);
  CHECK_EQ(lateCode, met);
  CHECK_EQ(lateLink, met);
  CHECK_EQ(erased->getStatusCode(), drogon::k200OK);
}

TEST(auth_closing_an_account_clears_this_device_s_cookie_and_names_the_day_it_ends) {
  Harness h;
  const UserId mine = h.signIn("s-live");

  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::deleteMe, request(drogon::Delete, "/v1/me", "{\"account\":\"" + mine.str() + "\"}", "s-live"));
  CHECK_EQ(response->getStatusCode(), drogon::k200OK);
  checkSessionCookies(response, true, kDomain, 0);

  const Json::Value body = *response->getJsonObject();
  const UnixMs closesMs = static_cast<UnixMs>(body["closesMs"].asInt64());
  CHECK_EQ(closesMs, h.clock->now + 30ull * 24 * 60 * 60 * 1000);   // the 30-day grace
  REQUIRE_EQ(body["closingOn"].asString().size(), std::size_t{20});   // ISO 8601 UTC, to the second
  CHECK_EQ(body["closingOn"].asString().back(), 'Z');
  CHECK(h.authRepo.sessions.empty());
}

TEST(auth_closing_an_account_refuses_a_shared_cookie_for_another_account) {
  Harness h;
  const UserId intended = h.signIn("s-intended", "ada@example.com");
  const UserId successor = h.signIn("s-successor", "sam@example.com");
  const auto response = call(h, &AuthApi::deleteMe,
      request(drogon::Delete, "/v1/me", "{\"account\":\"" + intended.str() + "\"}", "s-successor"));

  CHECK_EQ(response->getStatusCode(), drogon::k409Conflict);
  Json::Value expected(Json::objectValue);
  expected["error"] = "the signed-in account changed; no account was closed";
  expected["code"] = "account-mismatch";
  CHECK_EQ(*response->getJsonObject(), expected);
  CHECK(sessionCookieLines(response).empty());
  CHECK_FALSE(h.authRepo.findUserById(intended)->deletedAt);
  CHECK_FALSE(h.authRepo.findUserById(successor)->deletedAt);
  CHECK_EQ(h.authRepo.sessions.size(), std::size_t{2});
  CHECK(h.auth->revalidate(h.auth->digestOf("s-intended")));
  CHECK(h.auth->revalidate(h.auth->digestOf("s-successor")));
}

TEST(auth_closing_an_account_requires_the_intended_account) {
  for (const std::string body : {"", "{}", "[]", "null", "{", "{\"account\":null}", "{\"account\":42}", "{\"account\":\"\"}"}) {
    Harness h;
    const UserId mine = h.signIn("s-live");
    const auto response = call(h, &AuthApi::deleteMe, request(drogon::Delete, "/v1/me", body, "s-live"));
    CHECK_EQ(response->getStatusCode(), drogon::k400BadRequest);
    Json::Value expected(Json::objectValue);
    expected["error"] = "name the account to close";
    expected["code"] = "malformed";
    CHECK_EQ(*response->getJsonObject(), expected);
    CHECK(sessionCookieLines(response).empty());
    CHECK_FALSE(h.authRepo.findUserById(mine)->deletedAt);
    CHECK(h.auth->revalidate(h.auth->digestOf("s-live")));
  }
}

TEST(auth_ending_a_session_answers_a_repeat_as_the_first_and_clears_the_cookie_of_the_callers_own) {
  Harness h;
  const UserId mine = h.signIn("s-mine", "sam@example.com");
  h.authRepo.insertSession(h.tokens.digestOf("s-phone"), mine, h.clock->now + 1'000'000, "iPhone", h.clock->now);
  const std::string phoneId = h.authRepo.sessions[h.tokens.digestOf("s-phone")].id;
  const std::string ownId = h.authRepo.sessions[h.tokens.digestOf("s-mine")].id;

  for (int attempt = 0; attempt < 2; ++attempt) {
    const drogon::HttpResponsePtr phone = revoke(h, "s-mine", phoneId);
    CHECK_EQ(phone->getStatusCode(), drogon::k204NoContent);
    CHECK(sessionCookieLines(phone).empty());
    CHECK_EQ(h.authRepo.listSessions(mine).size(), std::size_t{1});
  }

  // The repeat carries the cookie of the session the first ended.
  for (int attempt = 0; attempt < 2; ++attempt) {
    const drogon::HttpResponsePtr own = revoke(h, "s-mine", ownId);
    CHECK_EQ(own->getStatusCode(), drogon::k204NoContent);
    checkSessionCookies(own, true, kDomain, 0);
    CHECK(h.authRepo.sessions.empty());
  }
}

TEST(auth_a_live_session_is_ended_by_its_own_account_alone_and_one_no_longer_live_is_ended_for_everyone) {
  Harness h;
  const UserId mine = h.signIn("s-mine", "sam@example.com");
  h.signIn("s-theirs", "ada@example.com");
  const std::string theirId = h.authRepo.sessions[h.tokens.digestOf("s-theirs")].id;
  const auto answered = [&h](const std::string& session, const std::string& id) {
    const drogon::HttpResponsePtr response = revoke(h, session, id);
    return std::to_string(response->getStatusCode()) + " " + std::string(response->getBody());
  };

  CHECK_EQ(answered("s-mine", theirId), std::string(R"(404 {"error":"no such session of this account"})"));
  CHECK_EQ(answered("", theirId), std::string(R"(401 {"error":"sign in to revoke a device"})"));
  CHECK_EQ(answered("s-mine", "sess-never-existed"), std::string("204 "));
  CHECK_EQ(answered("", "sess-never-existed"), std::string("204 "));
  CHECK_EQ(h.authRepo.sessions.count(h.tokens.digestOf("s-theirs")), std::size_t{1});
  CHECK_EQ(h.authRepo.listSessions(mine).size(), std::size_t{1});
}

TEST(auth_signing_out_everywhere_leaves_this_device_s_cookie_standing) {
  Harness h;
  const UserId mine = h.signIn("s-mine", "sam@example.com");
  h.authRepo.insertSession(h.tokens.digestOf("s-phone"), mine, h.clock->now + 1'000'000, "iPhone", h.clock->now);

  const drogon::HttpResponsePtr response = call(
      h, &AuthApi::signOutEverywhere, request(drogon::Delete, "/v1/sessions", "", "s-mine"));
  CHECK_EQ(response->getStatusCode(), drogon::k204NoContent);
  CHECK(sessionCookieLines(response).empty());
  CHECK_EQ(h.authRepo.sessions.count(h.tokens.digestOf("s-mine")), std::size_t{1});
  CHECK_EQ(h.authRepo.sessions.count(h.tokens.digestOf("s-phone")), std::size_t{0});
}

TEST(auth_the_device_list_is_the_caller_s_own_with_this_device_flagged) {
  Harness h;
  const UserId mine = h.signIn("s-mine", "sam@example.com");
  h.signIn("s-theirs", "ada@example.com");
  h.authRepo.insertSession(h.tokens.digestOf("s-phone"), mine, h.clock->now + 1'000'000, "iPhone", h.clock->now);

  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::listSessions, request(drogon::Get, "/v1/sessions", "", "s-mine"));

  CHECK_EQ(std::string(response->getBody()),
           std::string(R"({"sessions":[)"
                       R"({"createdMs":1700000000000,"current":true,"id":"sess1","lastSeenMs":1700000000000,"userAgent":""},)"
                       R"({"createdMs":1700000000000,"current":false,"id":"sess3","lastSeenMs":1700000000000,)"
                       R"("userAgent":"iPhone"}]})"));
}

TEST(auth_a_bearer_token_opens_the_same_door_the_cookie_does) {
  Harness h;
  h.signIn("s-live");

  CHECK_EQ(getMe(h, {"Authorization: Bearer s-live"})->getStatusCode(), drogon::k200OK);
  CHECK_EQ(getMe(h, {"Authorization: bearer s-live"})->getStatusCode(), drogon::k200OK);
  CHECK_EQ(getMe(h, {"Authorization: s-live"})->getStatusCode(), drogon::k401Unauthorized);

  // A cookie and a bearer of two accounts: every door reads them by the one rule and serves neither.
  h.signIn("s-other", "ada@example.com");
  CHECK_EQ(getMe(h, {"Cookie: wm_session=s-live", "Authorization: Bearer s-other"})->getStatusCode(), drogon::k401Unauthorized);
  auto both = request(drogon::Patch, "/v1/me", R"({"name":"Sam"})", "s-live");
  both->addHeader("authorization", "Bearer s-other");
  CHECK_EQ(call(h, &AuthApi::patchMe, both)->getStatusCode(), drogon::k401Unauthorized);
}

TEST(auth_a_blank_or_oversized_name_is_refused_and_a_good_one_comes_back_applied) {
  Harness h;
  h.signIn("s-live");

  const drogon::HttpResponsePtr renamed = call(
      h, &AuthApi::patchMe, request(drogon::Patch, "/v1/me", R"({"name":"Ada Lovelace"})", "s-live"));
  CHECK_EQ(renamed->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*renamed->getJsonObject())["user"]["name"].asString(), std::string("Ada Lovelace"));

  for (const std::string& body : {std::string(R"({"name":""})"), std::string(R"({"name":"   "})"),
                                  std::string("{}"),
                                  R"({"name":")" + std::string(81, 'a') + R"("})"}) {
    const drogon::HttpResponsePtr refused =
        call(h, &AuthApi::patchMe, request(drogon::Patch, "/v1/me", body, "s-live"));
    CHECK_EQ(refused->getStatusCode(), drogon::k400BadRequest);
    CHECK_EQ((*refused->getJsonObject())["error"].asString(),
             std::string("That name's blank, or too long — 80 characters at most."));
  }
  CHECK_EQ((*getMe(h, {"Cookie: wm_session=s-live"})->getJsonObject())["user"]["name"].asString(), std::string("Ada Lovelace"));
}

TEST(auth_a_request_with_no_address_never_reaches_the_sender) {
  Harness h;

  for (const std::string& body : {std::string("{}"), std::string(R"({"email":""})"),
                                  std::string("not json")}) {
    const drogon::HttpResponsePtr refused =
        call(h, &AuthApi::requestLink, request(drogon::Post, "/v1/auth/magic-link", body));
    CHECK_EQ(refused->getStatusCode(), drogon::k400BadRequest);
    const Json::Value out = *refused->getJsonObject();
    CHECK_EQ(out["error"].asString(),
             std::string("That address looks unfinished — check the ending."));
    CHECK_EQ(out["code"].asString(), std::string("invalid_email"));
  }
  CHECK(h.email.sent.empty());
  CHECK(h.authRepo.links.empty());

  CHECK_EQ(call(h, &AuthApi::requestLink,
                request(drogon::Post, "/v1/auth/magic-link", R"({"email":"sam@"})"))
               ->getStatusCode(),
           drogon::k400BadRequest);
  CHECK(h.email.sent.empty());

  const drogon::HttpResponsePtr sent = call(
      h, &AuthApi::requestLink,
      request(drogon::Post, "/v1/auth/magic-link", R"({"email":"sam@example.com"})"));
  CHECK_EQ(sent->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*sent->getJsonObject())["status"].asString(), std::string("sent"));
  CHECK_EQ(h.email.sent.size(), std::size_t{1});
  CHECK_EQ(h.authRepo.links.size(), std::size_t{1});
}

TEST(auth_a_send_that_could_not_reach_the_provider_is_reported_and_loses_no_link) {
  Harness h;
  h.email.failNext = true;

  auto reports = std::make_shared<Reports>();
  std::vector<WriteCompletion> writes;
  struct ResetReports {
    ~ResetReports() { installWriteReporter(nullptr); installWriteSink({}); }
  } reset;
  installWriteReporter(reports);
  installWriteSink([&](const WriteCompletion& completion) { writes.push_back(completion); });
  const auto req = request(drogon::Post, "/v1/auth/magic-link", R"({"email":"private-address@example.com","door":"app"})");
  beginWriteRequest(req, WriteRoute{"/v1/auth/magic-link", "platform.POST.v1.auth.magic.link", "platform", "rest", {drogon::Post}});
  const drogon::HttpResponsePtr response = call(h, &AuthApi::requestLink, req);
  finishWriteRequest(req, response);
  finishWriteRequest(req, response);

  CHECK_EQ(reports->failures, (std::vector<std::string>{"platform.POST.v1.auth.magic.link|platform|rest|failed"}));
  REQUIRE_EQ(writes.size(), std::size_t{1});
  CHECK_EQ(writes[0].operation, std::string("platform.POST.v1.auth.magic.link"));
  CHECK_EQ(writes[0].product, std::string("platform"));
  CHECK_EQ(writes[0].door, std::string("rest"));
  CHECK_EQ(writes[0].outcome, std::string("failed"));
  CHECK(writes[0].durationMs >= 0);
  CHECK_EQ(response->getStatusCode(), drogon::k502BadGateway);
  const Json::Value body = *response->getJsonObject();
  CHECK_EQ(body["code"].asString(), std::string("unreachable"));
  CHECK_EQ(body["detail"].asString(), std::string("Nothing you've written is lost."));
  CHECK_EQ(h.authRepo.links.size(), std::size_t{1});
}

// A fork link whose link write throws on a description worker answers the framework's 500, reported, and mails nothing.
TEST(auth_a_fork_link_whose_link_write_throws_on_a_description_worker_answers_500_and_is_reported) {
  Harness h;
  h.authRepo.failLinks = true;
  h.fork->description = ForkDescription{"Open a bakery", "12 steps"};
  WorkerPool describers{"fork-descriptions-test", 1, 1};
  h.fork->describers = &describers;

  auto reports = std::make_shared<Reports>();
  std::vector<WriteCompletion> writes;
  std::vector<std::string> mirrored;
  auto& app = drogon::app();
  auto previous = app.getExceptionHandler();
  installPrivacySafeExceptionHandler(app, [&](const std::exception& error, const drogon::HttpRequestPtr&) {
    mirrored.push_back(typeid(error).name());
  }, true);
  installWriteReporter(reports);
  installWriteSink([&](const WriteCompletion& completion) { writes.push_back(completion); });

  const drogon::HttpRequestPtr req = wm::test::DrogonLoopback::received(
      request(drogon::Post, "/v1/auth/magic-link", R"({"email":"sam@example.com","forkOf":"t_source"})"));
  beginWriteRequest(req, WriteRoute{"/v1/auth/magic-link", "platform.POST.v1.auth.magic.link", "platform", "rest",
                                    {drogon::Post}});
  std::vector<drogon::HttpResponsePtr> answers;
  std::vector<std::thread::id> answeredOn;
  h.api->requestLink(req, [&](const drogon::HttpResponsePtr& response) {
    answers.push_back(response);
    answeredOn.push_back(std::this_thread::get_id());
    finishWriteRequest(req, response);
  });
  describers.stopAndJoin();

  app.setExceptionHandler(std::move(previous));
  installWriteReporter(nullptr);
  installWriteSink({});

  REQUIRE_EQ(answers.size(), std::size_t{1});
  Json::Value body(Json::objectValue);
  body["error"] = "internal error";
  CHECK(answeredOn != (std::vector<std::thread::id>{std::this_thread::get_id()}));
  CHECK_EQ(answers[0]->getStatusCode(), drogon::k500InternalServerError);
  CHECK_EQ(std::string(answers[0]->getBody()),
           std::string(jsonResponse(body, drogon::k500InternalServerError)->getBody()));
  CHECK_EQ(mirrored, (std::vector<std::string>{typeid(std::runtime_error).name()}));
  CHECK_EQ(reports->failures, (std::vector<std::string>{"platform.POST.v1.auth.magic.link|platform|rest|failed"}));
  REQUIRE_EQ(writes.size(), std::size_t{1});
  CHECK_EQ(writes[0].operation, std::string("platform.POST.v1.auth.magic.link"));
  CHECK_EQ(writes[0].outcome, std::string("failed"));
  CHECK(h.authRepo.links.empty());
  CHECK(h.email.sent.empty());
}

TEST(auth_a_fork_link_plants_through_the_port_and_a_deployment_without_one_signs_in_plainly) {
  Harness h;
  h.fork->description = ForkDescription{"Open a bakery", "12 steps"};
  h.fork->planted = "t_planted";

  const std::string token = h.linkFor("sam@example.com", "t_source");
  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + token + "\"}"));

  CHECK_EQ(response->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*response->getJsonObject())["forkedTree"].asString(), std::string("t_planted"));
  CHECK_EQ(h.fork->plantedFor, (std::vector<std::string>{"t_source"}));
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-link-fork"));
  CHECK_EQ(h.email.sent.back().sourceTitle, std::string("Open a bakery"));

  h.fork->planted = std::nullopt;
  const std::string second = h.linkFor("ada@example.com", "t_gone");
  const drogon::HttpResponsePtr plain = call(
      h, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + second + "\"}"));
  CHECK_EQ(plain->getStatusCode(), drogon::k200OK);
  CHECK_FALSE((*plain->getJsonObject()).isMember("forkedTree"));
  checkSessionCookies(plain, true, kDomain, 7776000);

  Harness bare;
  bare.api = std::make_shared<AuthApi>(bare.auth, nullptr, true, SessionCookieScopes{kDomain, ""});
  const std::string third = bare.linkFor("sam@example.com", "t_source");
  const drogon::HttpResponsePtr noProduct = call(
      bare, &AuthApi::verify, request(drogon::Post, "/v1/auth/verify", kVerified + third + "\"}"));
  CHECK_EQ(noProduct->getStatusCode(), drogon::k200OK);
  CHECK_FALSE((*noProduct->getJsonObject()).isMember("forkedTree"));
}

TEST(auth_verify_code_signs_in_with_the_same_cookie_the_link_door_mints) {
  Harness h;
  const std::string code = h.codeFor("sam@example.com");
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-code"));

  const drogon::HttpResponsePtr response =
      call(h, &AuthApi::verifyCode,
           request(drogon::Post, "/v1/auth/verify-code",
                   R"({"email":"sam@example.com","code":")" + code + "\"}"));
  CHECK_EQ(response->getStatusCode(), drogon::k200OK);
  const Json::Value body = *response->getJsonObject();
  CHECK_EQ(body["user"]["email"].asString(), std::string("sam@example.com"));
  CHECK_FALSE(body.isMember("session"));

  const std::string session = checkSessionCookies(response, true, kDomain, 7776000);  // 90 days

  const drogon::HttpResponsePtr me = getMe(h, {"Cookie: wm_session=" + session});
  CHECK_EQ(me->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*me->getJsonObject())["user"]["email"].asString(), std::string("sam@example.com"));
}

TEST(auth_web_and_android_sign_in_keep_their_exact_body_and_cookie_bytes) {
  const std::string expected = R"({"user":{"email":"sam@example.com","id":"u1","name":"sam"}})";
  for (const bool byCode : {false, true}) {
    for (const std::string& optIn : {std::string(""), std::string(R"(,"sessionTransport":"cookie")"),
                                    std::string(R"(,"sessionTransport":true)")}) {
      Harness h;
      const std::string credential = byCode ? h.codeFor("sam@example.com") : h.linkFor("sam@example.com");
      const std::string body = (byCode ? R"({"email":"sam@example.com","code":")" : kVerified) +
                               credential + "\"" + optIn + "}";
      const auto response = call(h, byCode ? &AuthApi::verifyCode : &AuthApi::verify,
          request(drogon::Post, byCode ? "/v1/auth/verify-code" : "/v1/auth/verify", body));
      CHECK_EQ(response->getStatusCode(), drogon::k200OK);
      CHECK_EQ(std::string(response->getBody()), expected);
      CHECK_EQ(sessionCookieLines(response), std::vector<std::string>({
          "wm_session=s2; Max-Age=7776000; Domain=" + kDomain + "; Path=/; SameSite=Lax; Secure; HttpOnly",
          "wm_session=; Max-Age=0; Path=/; SameSite=Lax; Secure; HttpOnly"}));
    }
  }
}

TEST(auth_native_email_sign_in_returns_the_cookie_secret_in_the_body_and_authenticates_as_bearer) {
  for (const bool byCode : {false, true}) {
    Harness h;
    h.fork->planted = "t_new";
    const std::string credential = byCode ? h.codeFor("sam@example.com") : h.linkFor("sam@example.com", "t_source");
    const std::string body = (byCode ? R"({"email":"sam@example.com","code":")" : kVerified) +
                             credential + R"(","sessionTransport":"bearer"})";
    const auto response = call(h, byCode ? &AuthApi::verifyCode : &AuthApi::verify,
        request(drogon::Post, byCode ? "/v1/auth/verify-code" : "/v1/auth/verify", body));
    CHECK_EQ(response->getStatusCode(), drogon::k200OK);
    const auto out = *response->getJsonObject();
    const std::string session = checkSessionCookies(response, true, kDomain, 7776000);
    CHECK_EQ(out["session"].asString(), session);
    if (!byCode) CHECK_EQ(out["forkedTree"].asString(), std::string("t_new"));
    const auto me = getMe(h, {"Authorization: Bearer " + session});
    CHECK_EQ(me->getStatusCode(), drogon::k200OK);
    CHECK_EQ((*me->getJsonObject())["user"], out["user"]);
  }
}

TEST(auth_every_code_refusal_is_the_same_410_and_mints_nothing) {
  Harness h;
  const std::string code = h.codeFor("sam@example.com");

  const drogon::HttpResponsePtr wrong =
      call(h, &AuthApi::verifyCode,
           request(drogon::Post, "/v1/auth/verify-code",
                   R"({"email":"sam@example.com","code":"999999"})"));
  CHECK_EQ(wrong->getStatusCode(), drogon::k410Gone);
  const Json::Value gone = *wrong->getJsonObject();
  CHECK_EQ(gone["error"].asString(), std::string("That code didn't work"));
  CHECK_EQ(gone["detail"].asString(), std::string("Check the digits, or send a fresh one."));
  CHECK_EQ(gone["code"].asString(), std::string("expired"));
  CHECK(sessionCookieLines(wrong).empty());

  const drogon::HttpResponsePtr unknown =
      call(h, &AuthApi::verifyCode,
           request(drogon::Post, "/v1/auth/verify-code",
                   R"({"email":"nobody@example.com","code":"999999"})"));
  CHECK_EQ(unknown->getStatusCode(), drogon::k410Gone);
  CHECK_EQ(std::string(unknown->getBody()), std::string(wrong->getBody()));

  CHECK_EQ(call(h, &AuthApi::verifyCode,
                request(drogon::Post, "/v1/auth/verify-code",
                        R"({"email":"sam@example.com","code":")" + code + "\"}"))
               ->getStatusCode(),
           drogon::k200OK);
  const drogon::HttpResponsePtr replay =
      call(h, &AuthApi::verifyCode,
           request(drogon::Post, "/v1/auth/verify-code",
                   R"({"email":"sam@example.com","code":")" + code + "\"}"));
  CHECK_EQ(replay->getStatusCode(), drogon::k410Gone);
  CHECK_EQ(std::string(replay->getBody()), std::string(wrong->getBody()));

  const std::string second = h.codeFor("ada@example.com");
  for (int guess = 0; guess < 5; ++guess)
    call(h, &AuthApi::verifyCode,
         request(drogon::Post, "/v1/auth/verify-code",
                 R"({"email":"ada@example.com","code":"999999"})"));
  const drogon::HttpResponsePtr exhausted =
      call(h, &AuthApi::verifyCode,
           request(drogon::Post, "/v1/auth/verify-code",
                   R"({"email":"ada@example.com","code":")" + second + "\"}"));
  CHECK_EQ(exhausted->getStatusCode(), drogon::k410Gone);
  CHECK_EQ(std::string(exhausted->getBody()), std::string(wrong->getBody()));
}

TEST(auth_a_code_request_missing_its_email_or_code_is_a_400) {
  Harness h;
  for (const std::string& body :
       {std::string("{}"), std::string(R"({"email":"sam@example.com"})"),
        std::string(R"({"code":"123456"})"), std::string(R"({"email":"","code":""})"),
        std::string("not json")}) {
    const drogon::HttpResponsePtr refused =
        call(h, &AuthApi::verifyCode, request(drogon::Post, "/v1/auth/verify-code", body));
    CHECK_EQ(refused->getStatusCode(), drogon::k400BadRequest);
    const Json::Value out = *refused->getJsonObject();
    CHECK_EQ(out["error"].asString(), std::string("Missing code"));
    CHECK_EQ(out["code"].asString(), std::string("bad_request"));
  }
  CHECK(h.authRepo.sessions.empty());
}

TEST(auth_the_mint_door_picks_the_code_mail_and_absence_keeps_the_link) {
  Harness h;
  const drogon::HttpResponsePtr coded = call(
      h, &AuthApi::requestLink,
      request(drogon::Post, "/v1/auth/magic-link", R"({"email":"sam@example.com","door":"app"})"));
  CHECK_EQ(coded->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*coded->getJsonObject())["status"].asString(), std::string("sent"));
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-code"));
  CHECK_EQ(h.email.sent.back().code.size(), std::size_t{6});

  const drogon::HttpResponsePtr linked = call(
      h, &AuthApi::requestLink,
      request(drogon::Post, "/v1/auth/magic-link", R"({"email":"sam@example.com"})"));
  CHECK_EQ(linked->getStatusCode(), drogon::k200OK);
  CHECK_EQ(h.email.sent.back().templateId, std::string("magic-link"));
}

TEST(auth_the_apple_door_stays_shut_until_it_is_configured) {
  Harness h;

  const drogon::HttpResponsePtr unconfigured = call(
      h, &AuthApi::apple, request(drogon::Post, "/v1/auth/apple", R"({"authorizationCode":"c"})"));
  CHECK_EQ(unconfigured->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ((*unconfigured->getJsonObject())["error"].asString(),
           std::string("apple sign-in is not configured"));
  CHECK(h.authRepo.identities.empty());
}

TEST(auth_native_apple_is_off_without_a_configured_verifier_and_rejects_bad_requests) {
  Harness h;
  const std::string body = R"({"identityToken":"signed-token","nonce":"raw-nonce"})";
  CHECK_EQ(call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native", body))->getStatusCode(),
           drogon::k404NotFound);
  auto verifier = std::make_shared<FakeAppleVerifier>();
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr,
                                  kApp, nullptr, verifier);
  for (const std::string& invalid : {std::string("{}"), std::string(R"({"identityToken":"t"})"),
       std::string(R"({"identityToken":[],"nonce":"n"})"), std::string(R"({"identityToken":"t","nonce":5})"),
       std::string("not json")}) {
    CHECK_EQ(call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native", invalid))->getStatusCode(),
             drogon::k400BadRequest);
  }
  CHECK(verifier->calls.empty());
  verifier->identity.reset();
  const auto refused = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native", body));
  CHECK_EQ(refused->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ(std::string(refused->getBody()), R"({"error":"apple sign-in could not be completed"})");
  CHECK(h.authRepo.sessions.empty());
  CHECK(h.authRepo.identities.empty());
}

TEST(auth_native_apple_returns_a_bearer_session_and_uses_the_stable_identity_binding) {
  Harness h;
  auto verifier = std::make_shared<FakeAppleVerifier>();
  verifier->identity->email = Email{"relay@privaterelay.appleid.com"};
  verifier->identity->relayEmail = true;
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr,
                                  kApp, nullptr, verifier);
  const auto first = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native",
      R"({"identityToken":"signed-token","nonce":"raw-nonce","name":"Sam Gold"})"));
  CHECK_EQ(first->getStatusCode(), drogon::k200OK);
  const auto ticket = (*first->getJsonObject())["appleTicket"].asString();
  REQUIRE(!ticket.empty());
  CHECK(sessionCookieLines(first).empty());
  const auto created = call(h, &AuthApi::appleCreate, request(drogon::Post, "/v1/auth/apple/create",
      R"({"appleTicket":")" + ticket + "\"}") );
  const auto out = *created->getJsonObject();
  CHECK_EQ(out["session"].asString(), checkSessionCookies(created, true, kDomain, 7776000));
  CHECK(out["created"].asBool());
  CHECK(out["privateEmail"].asBool());
  CHECK_EQ(out["user"]["name"].asString(), std::string("Sam Gold"));
  CHECK_EQ(verifier->calls, (std::vector<std::pair<std::string, std::string>>{{"signed-token", "raw-nonce"}}));
  CHECK_EQ(h.authRepo.findIdentity(Provider::apple, "apple-subject")->str(), out["user"]["id"].asString());
  verifier->identity->email = Email{""};
  verifier->identity->emailVerified = false;
  const auto again = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native",
      R"({"identityToken":"second-token","nonce":"fresh-nonce","name":"Changed"})"));
  CHECK_EQ(again->getStatusCode(), drogon::k200OK);
  const auto returning = *again->getJsonObject();
  CHECK_EQ(returning["user"], out["user"]);
  CHECK_FALSE(returning["created"].asBool());
  CHECK(returning["privateEmail"].asBool());
  CHECK_EQ(h.authRepo.usersById.size(), std::size_t{1});
  CHECK_EQ((*getMe(h, {"Authorization: Bearer " + returning["session"].asString()})->getJsonObject())["user"], out["user"]);
}

TEST(auth_native_apple_attaches_to_the_bearer_caller_and_preserves_an_account_with_data) {
  Harness h;
  const UserId caller = h.signIn("s-caller", "web@example.com");
  auto verifier = std::make_shared<FakeAppleVerifier>();
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr,
                                  kApp, nullptr, verifier);
  auto req = request(drogon::Post, "/v1/auth/apple/native", R"({"identityToken":"t","nonce":"n"})");
  req->addHeader("Authorization", "Bearer s-caller");
  const auto attached = call(h, &AuthApi::appleNative, req);
  CHECK_EQ(attached->getStatusCode(), drogon::k200OK);
  CHECK((*attached->getJsonObject())["attached"].asBool());
  CHECK_EQ((*attached->getJsonObject())["user"]["id"].asString(), caller.str());
  CHECK_FALSE((*attached->getJsonObject()).isMember("session"));
  CHECK_EQ(h.authRepo.findIdentity(Provider::apple, "apple-subject")->str(), caller.str());
  h.footprint.withData.insert(caller.str());
  h.signIn("s-other", "other@example.com");
  auto other = request(drogon::Post, "/v1/auth/apple/native", R"({"identityToken":"t","nonce":"n"})");
  other->addHeader("Authorization", "Bearer s-other");
  const auto refused = call(h, &AuthApi::appleNative, other);
  CHECK_EQ(refused->getStatusCode(), drogon::k409Conflict);
  CHECK_EQ((*refused->getJsonObject())["code"].asString(), std::string("identity-taken"));
  CHECK_EQ(h.authRepo.findIdentity(Provider::apple, "apple-subject")->str(), caller.str());
}

// An Apple door whose takeover met its fence release moving answers a retryable 503 and moves nothing.
TEST(auth_native_apple_a_takeover_whose_fence_release_moved_answers_503_and_moves_nothing) {
  Harness h;
  const UserId first = h.signIn("s-first", "web@example.com");
  auto verifier = std::make_shared<FakeAppleVerifier>();
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr,
                                  kApp, nullptr, verifier);
  auto bind = request(drogon::Post, "/v1/auth/apple/native", R"({"identityToken":"t","nonce":"n"})");
  bind->addHeader("Authorization", "Bearer s-first");
  REQUIRE_EQ(call(h, &AuthApi::appleNative, bind)->getStatusCode(), drogon::k200OK);
  h.signIn("s-second", "other@example.com");
  h.authRepo.releaseMoved = AuthRepository::OvertakenByLink{FenceOrder{9}};

  auto takeover = request(drogon::Post, "/v1/auth/apple/native", R"({"identityToken":"t","nonce":"n"})");
  takeover->addHeader("Authorization", "Bearer s-second");
  const auto busy = call(h, &AuthApi::appleNative, takeover);

  Json::Value expected(Json::objectValue);
  expected["error"] = "a later request for the account that Apple ID opens overtook this one, so this one was rolled "
                      "back; try again in a moment";
  expected["code"] = "unavailable";
  CHECK_EQ(busy->getStatusCode(), drogon::k503ServiceUnavailable);
  CHECK_EQ(busy->getHeader("Retry-After"), std::string("1"));
  CHECK_EQ(*busy->getJsonObject(), expected);
  CHECK_EQ(h.authRepo.findIdentity(Provider::apple, "apple-subject")->str(), first.str());
  CHECK(h.authRepo.findUserById(first).has_value());
}

TEST(auth_native_apple_keeps_the_sealed_token_a_code_brings_for_the_signed_subject_and_the_newest_one_after) {
  Harness h;
  auto verifier = std::make_shared<FakeAppleVerifier>();
  auto apple = std::make_shared<FakeAppleCodes>(true);
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr, kApp, apple,
                                    verifier);

  const auto first = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native",
      R"({"identityToken":"signed-token","nonce":"raw-nonce","authorizationCode":"first-code"})"));
  const std::string ticket = (*first->getJsonObject())["appleTicket"].asString();
  const auto created = call(h, &AuthApi::appleCreate, request(drogon::Post, "/v1/auth/apple/create",
      R"({"appleTicket":")" + ticket + "\"}"));
  const auto afterCreate = h.authRepo.appleRefreshTokens;
  apple->answer.grant->refreshToken = SealedSecret{"630dcd2966c43366", "second-box"};
  const auto again = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native",
      R"({"identityToken":"second-token","nonce":"fresh-nonce","authorizationCode":"second-code"})"));

  CHECK_EQ(first->getStatusCode(), drogon::k200OK);
  CHECK_EQ(created->getStatusCode(), drogon::k200OK);
  CHECK_EQ(again->getStatusCode(), drogon::k200OK);
  CHECK_EQ(apple->codes, (std::vector<std::string>{"first-code", "second-code"}));
  CHECK_EQ(afterCreate, (std::map<std::string, SealedSecret>{{"apple-subject", {"630dcd2966c43366", "first-box"}}}));
  CHECK_EQ(h.authRepo.appleRefreshTokens,
           (std::map<std::string, SealedSecret>{{"apple-subject", {"630dcd2966c43366", "second-box"}}}));
}

TEST(auth_native_apple_a_ticketed_sign_in_that_ends_attached_by_code_keeps_the_ticket_token_and_redeems_its_code_once) {
  Harness h;
  auto verifier = std::make_shared<FakeAppleVerifier>();
  auto apple = std::make_shared<FakeAppleCodes>(true);
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr, kApp, apple,
                                    verifier);

  const auto ticketed = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native",
      R"({"identityToken":"signed-token","nonce":"raw-nonce","authorizationCode":"first-code"})"));
  const std::string ticket = (*ticketed->getJsonObject())["appleTicket"].asString();
  const UserId account = h.signIn("s-by-code", "john@example.com");
  auto attach = request(drogon::Post, "/v1/auth/apple/native",
                        R"({"identityToken":"second-token","nonce":"fresh-nonce"})");
  attach->addHeader("Authorization", "Bearer s-by-code");
  const auto attached = call(h, &AuthApi::appleNative, attach);
  const auto created = call(h, &AuthApi::appleCreate, request(drogon::Post, "/v1/auth/apple/create",
      R"({"appleTicket":")" + ticket + "\"}"));

  CHECK_EQ(ticketed->getStatusCode(), drogon::k200OK);
  CHECK_EQ(attached->getStatusCode(), drogon::k200OK);
  CHECK_EQ((*attached->getJsonObject())["attached"].asBool(), true);
  CHECK_EQ(created->getStatusCode(), drogon::k410Gone);
  CHECK_EQ(h.authRepo.findIdentity(Provider::apple, "apple-subject"), std::optional<UserId>{account});
  CHECK_EQ(h.authRepo.appleRefreshTokens,
           (std::map<std::string, SealedSecret>{{"apple-subject", {"630dcd2966c43366", "first-box"}}}));
  CHECK_EQ(apple->revoked, std::vector<SealedSecret>{});
}

TEST(auth_native_apple_a_tickets_token_fills_only_a_door_holding_none_and_a_sign_ins_own_token_still_replaces) {
  Harness h;
  const UserId account = h.signIn("s-caller", "john@example.com");
  ProviderIdentity door{Provider::apple, "apple-subject", Email{"sam@example.com"}, "", true, false};
  door.appleRefreshToken = SealedSecret{"630dcd2966c43366", "door-box"};
  REQUIRE(h.authRepo.tryBindIdentity(door, account));
  ProviderIdentity ticketed = door;
  ticketed.appleRefreshToken = SealedSecret{"630dcd2966c43366", "ticket-box"};
  auto verifier = std::make_shared<FakeAppleVerifier>();
  auto apple = std::make_shared<FakeAppleCodes>(true);
  apple->answer.grant->refreshToken = SealedSecret{"630dcd2966c43366", "fresh-box"};
  h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr, kApp, apple,
                                    verifier);

  h.authRepo.insertAppleTicket("first-ticket", StoredAppleTicket{ticketed, h.clock->now + 900'000});
  auto withoutCode = request(drogon::Post, "/v1/auth/apple/native", R"({"identityToken":"t","nonce":"n"})");
  withoutCode->addHeader("Authorization", "Bearer s-caller");
  const auto kept = call(h, &AuthApi::appleNative, withoutCode);
  const auto afterTicket = h.authRepo.appleRefreshTokens;
  h.authRepo.insertAppleTicket("second-ticket", StoredAppleTicket{ticketed, h.clock->now + 900'000});
  auto withCode = request(drogon::Post, "/v1/auth/apple/native",
                          R"({"identityToken":"t","nonce":"n","authorizationCode":"fresh-code"})");
  withCode->addHeader("Authorization", "Bearer s-caller");
  const auto replaced = call(h, &AuthApi::appleNative, withCode);

  CHECK_EQ(kept->getStatusCode(), drogon::k200OK);
  CHECK_EQ(replaced->getStatusCode(), drogon::k200OK);
  CHECK_EQ(afterTicket, (std::map<std::string, SealedSecret>{{"apple-subject", {"630dcd2966c43366", "door-box"}}}));
  CHECK_EQ(h.authRepo.appleRefreshTokens,
           (std::map<std::string, SealedSecret>{{"apple-subject", {"630dcd2966c43366", "fresh-box"}}}));
  CHECK(!h.authRepo.findAppleTicket("first-ticket", h.clock->now));
  CHECK(!h.authRepo.findAppleTicket("second-ticket", h.clock->now));
}

TEST(auth_native_apple_signs_in_as_before_keeping_no_token_for_a_refused_foreign_absent_or_unkept_code) {
  const std::string signIn = R"({"identityToken":"signed-token","nonce":"raw-nonce")";
  for (const std::string& body : {signIn + R"(,"authorizationCode":"refused-code"})",
                                  signIn + R"(,"authorizationCode":"foreign-code"})", signIn + "}",
                                  signIn + R"(,"authorizationCode":42})",
                                  signIn + R"(,"authorizationCode":")" + std::string(1025, 'c') + "\"}",
                                  signIn + R"(,"authorizationCode":"unkept-code"})"}) {
    Harness h;
    const UserId account = h.signIn("s-seed", "sam@example.com");
    CHECK(h.authRepo.tryBindIdentity(
        ProviderIdentity{Provider::apple, "apple-subject", Email{"sam@example.com"}, "", true, false}, account));
    auto verifier = std::make_shared<FakeAppleVerifier>();
    auto apple = std::make_shared<FakeAppleCodes>(body.find("unkept-code") == std::string::npos);
    if (body.find("refused-code") != std::string::npos) apple->answer = AppleCodeAnswer{std::nullopt, "invalid_grant"};
    if (body.find("foreign-code") != std::string::npos) apple->answer.grant->subject = "another-subject";
    h.api = std::make_shared<AuthApi>(h.auth, h.fork, true, SessionCookieScopes{kDomain, ""}, nullptr, kApp, apple,
                                      verifier);

    const auto signedIn = call(h, &AuthApi::appleNative, request(drogon::Post, "/v1/auth/apple/native", body));

    CHECK_EQ(signedIn->getStatusCode(), drogon::k200OK);
    CHECK_EQ((*signedIn->getJsonObject())["user"]["id"].asString(), account.str());
    CHECK(h.authRepo.appleRefreshTokens.empty());
    const bool redeemed = body.find("refused-code") != std::string::npos || body.find("foreign-code") != std::string::npos;
    CHECK_EQ(apple->codes.size(), std::size_t{redeemed ? 1u : 0u});
  }
}

TEST(auth_the_google_door_bounces_into_the_app_until_it_is_configured) {
  Harness h;

  const drogon::HttpResponsePtr start =
      call(h, &AuthApi::googleStart, request(drogon::Get, "/v1/auth/google/start"));
  CHECK_EQ(start->getStatusCode(), drogon::k302Found);
  CHECK_EQ(start->getHeader("location"), kApp + "/#/");
  CHECK_FALSE(hasCookie(start, "wm_oauth_state"));
  CHECK(sessionCookieLines(start).empty());

  const drogon::HttpResponsePtr callback =
      call(h, &AuthApi::googleCallback, request(drogon::Get, "/v1/auth/google/callback"));
  CHECK_EQ(callback->getStatusCode(), drogon::k302Found);
  CHECK_EQ(callback->getHeader("location"), kApp + "/#/");
  CHECK(sessionCookieLines(callback).empty());
}

TEST(auth_the_google_start_mints_a_state_the_callback_will_insist_on) {
  Harness h(true, {kDomain, ""},
            std::make_shared<GoogleOAuthClient>("cli", "secret", kApp + "/v1/auth/google/callback"));

  const drogon::HttpResponsePtr start =
      call(h, &AuthApi::googleStart, request(drogon::Get, "/v1/auth/google/start"));
  CHECK_EQ(start->getStatusCode(), drogon::k302Found);
  REQUIRE(hasCookie(start, "wm_oauth_state"));

  const drogon::Cookie& state = start->getCookie("wm_oauth_state");
  CHECK_EQ(state.getValue().size(), std::size_t{32});  // 16 random bytes, hex
  CHECK(state.isHttpOnly());
  CHECK(state.isSecure());
  CHECK_EQ(state.getPath(), std::string("/"));
  CHECK(state.getSameSite() == drogon::Cookie::SameSite::kLax);
  CHECK_EQ(state.getDomain(), kDomain);
  CHECK_EQ(state.getMaxAge(), std::optional<int>(600));  // ten minutes
  CHECK(start->getHeader("location").find("state=" + state.getValue()) != std::string::npos);
  CHECK(sessionCookieLines(start).empty());

  const drogon::HttpResponsePtr again =
      call(h, &AuthApi::googleStart, request(drogon::Get, "/v1/auth/google/start"));
  CHECK(again->getCookie("wm_oauth_state").getValue() != state.getValue());
}

TEST(auth_a_failed_google_callback_expires_only_the_state_and_never_the_session) {
  Harness h(true, {kDomain, ""},
            std::make_shared<GoogleOAuthClient>("cli", "secret", kApp + "/v1/auth/google/callback"));
  h.signIn("s-live");

  auto callbackWith = [&](const std::string& code, const std::string& state,
                          const std::string& cookieState) {
    auto req = request(drogon::Get, "/v1/auth/google/callback", "", "s-live");
    if (!code.empty()) req->setParameter("code", code);
    if (!state.empty()) req->setParameter("state", state);
    if (!cookieState.empty()) req->addCookie("wm_oauth_state", cookieState);
    return call(h, &AuthApi::googleCallback, req);
  };

  for (const drogon::HttpResponsePtr& bounced :
       {callbackWith("the-code", "aaaa", "bbbb"),    // a forged state
        callbackWith("the-code", "aaaa", ""),        // no cookie at all
        callbackWith("the-code", "", "aaaa"),        // no state on the query
        callbackWith("", "aaaa", "aaaa")}) {         // no code
    CHECK_EQ(bounced->getStatusCode(), drogon::k302Found);
    CHECK_EQ(bounced->getHeader("location"), kApp + "/?signin=google_failed");
    REQUIRE(hasCookie(bounced, "wm_oauth_state"));
    CHECK_EQ(bounced->getCookie("wm_oauth_state").getMaxAge(), std::optional<int>(0));
    CHECK(sessionCookieLines(bounced).empty());
  }
  CHECK_EQ(h.authRepo.sessions.count(h.tokens.digestOf("s-live")), std::size_t{1});
}

#include "platform/adapters/http/Caller.h"

#include "platform/adapters/http/AuthApi.h"
#include "platform/adapters/http/EventsApi.h"
#include "platform/adapters/http/FeedbackApi.h"
#include "platform/adapters/http/McpKeyApi.h"
#include "platform/adapters/http/OAuthApi.h"
#include "platform/application/McpKeyService.h"
#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <chrono>
#include <functional>
#include <future>
#include <iostream>
#include <map>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

// The one credential rule at every door that reads a session (Caller.h): the same header lines, sent to each door, read
// as Ann, as anonymous, as credentials the rule refuses, or as one lapsed credential, and each door answers a reading one
// way. A door that serves an account alone answers 401 to all but Ann; one that serves anonymous callers too refuses only
// the refused, and serves a lapsed credential as anonymous. A request served as Ann rolls forward the session it is
// served through, the cookie's when it sends one, and no other request writes a session. Logout ends every session it is
// sent a token of.

using namespace wm;
using namespace wm::fake;
using namespace std::chrono_literals;

namespace {

enum class Reading { ann, anonymous, refused, lapsed };

// Ann holds a browser's session (s-ann) and a phone's (s-ann-phone), Bob one (s-bob), and no session holds s-gone.
struct Accounts {
  static constexpr UnixMs kSeatedFor = 1'000'000;

  std::shared_ptr<FakeAuthRepository> repo = std::make_shared<FakeAuthRepository>();
  FakeEmail email;
  FakeTokens tokens;
  std::shared_ptr<FakeClock> clock = std::make_shared<FakeClock>();
  FakeOAuthRepository oauthRepo;
  std::shared_ptr<OAuthService> oauth = std::make_shared<OAuthService>(oauthRepo, tokens, *clock, mcpResource());
  FakeAccountFootprint footprint;
  std::shared_ptr<AuthService> auth =
      std::make_shared<AuthService>(*repo, email, tokens, *clock, footprint, "https://windmill.works");
  UserId ann = seat("ann", {"s-ann", "s-ann-phone"});
  UserId bob = seat("bob", {"s-bob"});

  UserId seat(const std::string& name, const std::vector<std::string>& secrets) {
    const User user = repo->createUser(Email{name + "@example.com"}, name);
    for (const std::string& secret : secrets)
      repo->insertSession(tokens.digestOf(secret), user.id, clock->now + kSeatedFor, "", clock->now);
    return user.id;
  }

  // The token of the live session whose id is `id`.
  std::string tokenOf(const std::string& id) const {
    for (const auto& [digest, record] : repo->sessions)
      if (record.id == id) return "s" + digest.substr(1);
    return "none";
  }

  // The sessions still alive, by token, and whether Ann's account is closed.
  std::string standing() const {
    std::string out = "sessions";
    for (const auto& [digest, record] : repo->sessions) out += " s" + digest.substr(1);
    if (repo->usersById.at(ann.str()).deletedAt) out += ", Ann's closed";
    return out;
  }

  // The sessions a request rolled forward, by token: any whose window is no longer the one it was seated with.
  std::string rolled() const {
    std::string out;
    for (const auto& [digest, record] : repo->sessions)
      if (record.expiresAt != clock->now + kSeatedFor) out += " rolled s" + digest.substr(1);
    return out;
  }
};

// The request Drogon parses from `method path`, `lines` as its field lines, and `body` as JSON.
drogon::HttpRequestPtr received(std::string_view method, const std::string& path, const HeaderOccurrences& lines,
                                const std::string& body = "") {
  std::vector<std::string> fields{"Host: caller-test", "User-Agent: caller-test"};
  for (const auto& [name, value] : lines) fields.push_back(name + ": " + value);
  if (!body.empty()) fields.push_back("Content-Type: application/json");
  return wm::test::DrogonLoopback::received(method, path, fields, body);
}

// What a door answers; one that has not answered within 10 s fails the case.
drogon::HttpResponsePtr answerOf(const std::function<void(HttpCallback&&)>& door) {
  auto replied = std::make_shared<std::promise<drogon::HttpResponsePtr>>();
  std::future<drogon::HttpResponsePtr> answer = replied->get_future();
  door([replied](const drogon::HttpResponsePtr& response) { replied->set_value(response); });
  if (answer.wait_for(10s) != std::future_status::ready) throw std::runtime_error("the door did not answer within 10 s");
  return answer.get();
}

std::string statusOf(const drogon::HttpResponsePtr& response) {
  return std::to_string(static_cast<int>(response->statusCode()));
}

struct FeedbackRows : FeedbackRepository {
  std::vector<std::optional<UserId>> authors;
  void insert(const std::string&, const std::optional<UserId>& user, const std::string&, const std::string&,
              const std::string&) override {
    authors.push_back(user);
  }
};

struct EventBatches : EventRepository {
  std::vector<std::optional<UserId>> authors;
  void append(const std::string&, const std::optional<UserId>& user, const std::vector<FunnelEvent>&) override {
    authors.push_back(user);
  }
  int countInLastDay(const std::string&) override { return 0; }
};

std::string authorOf(const std::vector<std::optional<UserId>>& authors) {
  if (authors.empty()) return "";
  return authors.front() ? " from " + authors.front()->str() : " from anonymous";
}

using Answer = std::function<std::string(Accounts&, const HeaderOccurrences&)>;

struct Door {
  std::string name;
  Answer answer;
  std::map<Reading, std::string> answers;
};

// A door that serves an account alone: Ann's answer, and `others` to every other reading.
std::map<Reading, std::string> accountDoor(const std::string& ann, const std::string& others = "401") {
  return {{Reading::ann, ann}, {Reading::anonymous, others}, {Reading::refused, others}, {Reading::lapsed, others}};
}

// A door that serves anonymous callers too: Ann's answer, the anonymous one to a lapsed credential as to none, and
// 401 to the credentials the rule refuses.
std::map<Reading, std::string> openDoor(const std::string& ann, const std::string& anonymous) {
  return {{Reading::ann, ann}, {Reading::anonymous, anonymous}, {Reading::refused, "401"}, {Reading::lapsed, anonymous}};
}

// One of AuthApi's doors: its status, and with `standing` what it left of the accounts.
Answer authDoor(const std::string& method, const std::string& path, const std::string& body,
                void (AuthApi::*door)(const drogon::HttpRequestPtr&, HttpCallback&&), bool standing = false) {
  return [method, path, body, door, standing](Accounts& accounts, const HeaderOccurrences& lines) {
    AuthApi api{accounts.auth, nullptr, false, SessionCookieScopes{"", ""}};
    const drogon::HttpRequestPtr req = received(method, path, lines, body);
    const std::string status = statusOf(answerOf([&](HttpCallback&& reply) { (api.*door)(req, std::move(reply)); }));
    return standing ? status + " " + accounts.standing() : status;
  };
}

std::vector<Door> doors() {
  const std::string everyone = "sessions s-ann s-ann-phone s-bob";
  return {
      {"GET /v1/me", authDoor("GET", "/v1/me", "", &AuthApi::me), accountDoor("200 rolled s-ann")},
      {"PATCH /v1/me", authDoor("PATCH", "/v1/me", R"({"name":"Ann"})", &AuthApi::patchMe), accountDoor("200 rolled s-ann")},
      {"DELETE /v1/me", authDoor("DELETE", "/v1/me", R"({"account":"u1"})", &AuthApi::deleteMe, true),
       accountDoor("200 sessions s-bob, Ann's closed", "401 " + everyone)},
      {"GET /v1/sessions",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         AuthApi api{accounts.auth, nullptr, false, SessionCookieScopes{"", ""}};
         const drogon::HttpRequestPtr req = received("GET", "/v1/sessions", lines);
         const drogon::HttpResponsePtr response = answerOf([&](HttpCallback&& reply) { api.listSessions(req, std::move(reply)); });
         if (response->statusCode() != drogon::k200OK) return statusOf(response);
         for (const Json::Value& session : (*response->getJsonObject())["sessions"])
           if (session["current"].asBool()) return "200 current " + accounts.tokenOf(session["id"].asString());
         return std::string("200 current none");
       },
       accountDoor("200 current s-ann rolled s-ann")},
      {"DELETE /v1/sessions", authDoor("DELETE", "/v1/sessions", "", &AuthApi::signOutEverywhere, true),
       accountDoor("204 sessions s-ann s-bob rolled s-ann", "401 " + everyone)},
      {"DELETE /v1/sessions/{Ann's phone}",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         AuthApi api{accounts.auth, nullptr, false, SessionCookieScopes{"", ""}};
         const std::string phone = accounts.repo->sessions.at("d-ann-phone").id;
         const drogon::HttpRequestPtr req = received("DELETE", "/v1/sessions/" + phone, lines);
         const drogon::HttpResponsePtr response =
             answerOf([&](HttpCallback&& reply) { api.revokeSession(req, std::move(reply), phone); });
         return statusOf(response) + " " + accounts.standing();
       },
       accountDoor("204 sessions s-ann s-bob rolled s-ann", "401 " + everyone)},
      {"POST /v1/auth/link", authDoor("POST", "/v1/auth/link", "{}", &AuthApi::link), accountDoor("400 rolled s-ann")},
      {"GET /v1/oauth/grants",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         OAuthApi api{accounts.oauth, accounts.auth, "https://api.windmill.works", "https://windmill.works", "/connect", mcpResource()};
         const drogon::HttpRequestPtr req = received("GET", "/v1/oauth/grants", lines);
         return statusOf(answerOf([&](HttpCallback&& reply) { api.listGrants(req, std::move(reply)); }));
       },
       accountDoor("200 rolled s-ann")},
      {"POST /v1/oauth/decision",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         OAuthApi api{accounts.oauth, accounts.auth, "https://api.windmill.works", "https://windmill.works", "/connect", mcpResource()};
         const drogon::HttpRequestPtr req = received("POST", "/v1/oauth/decision", lines, "{}");
         return statusOf(answerOf([&](HttpCallback&& reply) { api.decision(req, std::move(reply)); }));
       },
       accountDoor("400 rolled s-ann")},
      {"GET /v1/mcp-keys",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         FakeMcpKeyRepository keyRepo;
         McpKeyApi api{accounts.auth, std::make_shared<McpKeyService>(keyRepo, accounts.tokens, *accounts.clock, mcpResource())};
         const drogon::HttpRequestPtr req = received("GET", "/v1/mcp-keys", lines);
         return statusOf(answerOf([&](HttpCallback&& reply) { api.listKeys(req, std::move(reply)); }));
       },
       accountDoor("200 rolled s-ann")},
      {"POST /v1/feedback",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         auto rows = std::make_shared<FeedbackRows>();
         FeedbackApi api{rows, accounts.auth};
         const drogon::HttpRequestPtr req = received("POST", "/v1/feedback", lines, R"({"message":"The rule holds."})");
         const std::string status = statusOf(answerOf([&](HttpCallback&& reply) { api.submit(req, std::move(reply)); }));
         return status + authorOf(rows->authors);
       },
       openDoor("202 from u1 rolled s-ann", "202 from anonymous")},
      {"POST /v1/events",
       [](Accounts& accounts, const HeaderOccurrences& lines) {
         auto batches = std::make_shared<EventBatches>();
         EventsApi api{batches, accounts.auth};
         const drogon::HttpRequestPtr req = received(
             "POST", "/v1/events", lines, R"({"sessionKey":"browser-abc","events":[{"name":"tree_opened","clientMs":1000}]})");
         const std::string status = statusOf(answerOf([&](HttpCallback&& reply) { api.ingest(req, std::move(reply)); }));
         return status + authorOf(batches->authors);
       },
       openDoor("202 from u1 rolled s-ann", "202 from anonymous")},
  };
}

}

TEST(every_door_that_reads_a_session_reads_each_shape_of_credentials_by_the_one_rule) {
  struct Shape {
    std::string name;
    HeaderOccurrences lines;
    Reading reading;
  };
  const std::vector<Shape> shapes{
      {"no credential", {}, Reading::anonymous},
      {"Ann's cookie", {{"Cookie", "wm_session=s-ann"}}, Reading::ann},
      {"Ann's bearer", {{"Authorization", "Bearer s-ann"}}, Reading::ann},
      {"a lowercase bearer", {{"authorization", "bearer s-ann"}}, Reading::ann},
      {"an uppercase BEARER", {{"Authorization", "BEARER s-ann"}}, Reading::ann},
      {"Ann's cookie and bearer", {{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-ann"}}, Reading::ann},
      {"Ann's cookie and her phone's bearer", {{"Authorization", "Bearer s-ann-phone"}, {"Cookie", "wm_session=s-ann"}}, Reading::ann},
      {"a bare wm_session", {{"Cookie", "theme=dark; wm_session"}}, Reading::refused},
      {"an empty bearer", {{"Authorization", "Bearer "}}, Reading::refused},
      {"Ann's cookie and Bob's bearer", {{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-bob"}}, Reading::refused},
      {"cookies of Ann and Bob", {{"Cookie", "wm_session=s-ann; wm_session=s-bob"}}, Reading::refused},
      {"another scheme", {{"Authorization", "Basic s-ann"}}, Reading::refused},
      {"a lapsed cookie", {{"Cookie", "wm_session=s-gone"}}, Reading::lapsed},
      {"a lapsed bearer", {{"Authorization", "Bearer s-gone"}}, Reading::lapsed},
  };
  for (const Door& door : doors()) {
    std::string answered;
    std::string expected;
    for (const Shape& shape : shapes) {
      Accounts accounts;
      const std::string answer = door.answer(accounts, shape.lines);
      answered += shape.name + ": " + answer + accounts.rolled() + "\n";
      expected += shape.name + ": " + door.answers.at(shape.reading) + "\n";
    }
    if (answered != expected) std::cerr << door.name << " answered\n" << answered << "where the rule answers\n" << expected;
    CHECK_EQ(answered, expected);
  }
}

// Each token a logout is sent proves its session, so logout ends every one, whatever shape the credentials take, an
// expired session's row included, writes no other session, and expires the cookie however it was sent; a credential that
// carries no token ends nothing.
TEST(logout_ends_every_session_it_is_sent_a_token_of_and_always_clears_the_cookie) {
  const auto logout = [](Accounts& accounts, const HeaderOccurrences& lines) {
    AuthApi api{accounts.auth, nullptr, false, SessionCookieScopes{"", ""}};
    const drogon::HttpRequestPtr req = received("POST", "/v1/auth/logout", lines);
    const drogon::HttpResponsePtr response = answerOf([&](HttpCallback&& reply) { api.logout(req, std::move(reply)); });
    const bool clears = response->getHeader("set-cookie").starts_with("wm_session=;");
    return statusOf(response) + (clears ? " clears the cookie, " : " keeps the cookie, ") + accounts.standing() + accounts.rolled();
  };
  const auto after = [&logout](const HeaderOccurrences& lines) {
    Accounts accounts;
    return logout(accounts, lines);
  };
  const std::string everyone = "204 clears the cookie, sessions s-ann s-ann-phone s-bob";
  CHECK_EQ(after({}), everyone);
  CHECK_EQ(after({{"Cookie", "wm_session=s-ann"}}), std::string("204 clears the cookie, sessions s-ann-phone s-bob"));
  CHECK_EQ(after({{"authorization", "bearer s-ann"}}), std::string("204 clears the cookie, sessions s-ann-phone s-bob"));
  CHECK_EQ(after({{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-ann"}}),
           std::string("204 clears the cookie, sessions s-ann-phone s-bob"));
  CHECK_EQ(after({{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-ann-phone"}}),
           std::string("204 clears the cookie, sessions s-bob"));
  CHECK_EQ(after({{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-bob"}}),
           std::string("204 clears the cookie, sessions s-ann-phone"));
  CHECK_EQ(after({{"Cookie", "wm_session=s-ann; wm_session=s-bob"}}), std::string("204 clears the cookie, sessions s-ann-phone"));
  CHECK_EQ(after({{"Cookie", "theme=dark; wm_session"}}), everyone);
  CHECK_EQ(after({{"Authorization", "Bearer "}}), everyone);
  CHECK_EQ(after({{"Authorization", "Basic s-ann"}}), everyone);
  CHECK_EQ(after({{"Cookie", "wm_session=s-gone"}}), everyone);

  Accounts expired;
  expired.repo->insertSession(expired.tokens.digestOf("s-ann-old"), expired.ann, expired.clock->now - 1, "", expired.clock->now - 2);
  CHECK_EQ(logout(expired, {{"Cookie", "wm_session=s-ann-old"}}), everyone);
}

// A request whose credentials fail writes no session, though each of its digests is looked up, and one served as an
// account rolls forward and heals the one session it is served through.
TEST(only_the_session_a_request_is_served_through_is_rolled_forward_and_healed) {
  Accounts accounts;
  SentCaller::of(received("GET", "/v1/me", {{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-bob"}}), *accounts.auth,
                 SessionContext{"Attacker/1"});
  CHECK_EQ(accounts.rolled(), std::string());
  CHECK_EQ(accounts.repo->sessions.at("d-ann").userAgent, std::string());
  CHECK_EQ(accounts.repo->sessions.at("d-bob").userAgent, std::string());

  SentCaller::of(received("GET", "/v1/me", {{"Cookie", "wm_session=s-ann"}, {"Authorization", "Bearer s-ann-phone"}}), *accounts.auth,
                 SessionContext{"Browser/1"});
  CHECK_EQ(accounts.rolled(), std::string(" rolled s-ann"));
  CHECK_EQ(accounts.repo->sessions.at("d-ann").userAgent, std::string("Browser/1"));
  CHECK_EQ(accounts.repo->sessions.at("d-ann-phone").userAgent, std::string());
}

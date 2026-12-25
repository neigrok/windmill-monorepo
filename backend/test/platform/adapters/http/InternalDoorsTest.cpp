#include "platform/adapters/http/AuthApi.h"
#include "platform/adapters/http/InternalDoors.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/adapters/postgres/PgMcpKeyRepository.h"
#include "platform/adapters/postgres/PgOAuthRepository.h"
#include "platform/application/McpKeyService.h"
#include "platform/application/OAuthService.h"
#include "platform/product_services/ServiceSettings.h"

#include "test/DrogonLoopback.h"
#include "test/PgTestPool.h"
#include "test/platform/Fakes.h"
#include "test/platform/ai_consent/FakeAiConsent.h"
#include "test/testing.h"

#include <cstdlib>
#include <map>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

// The doors the product services call, over whichever stores hold the platform's sessions, keys, grants and answers, with
// the authorization server that issues OAuth tokens beside them; john.owner@example.com is one of Windmill's owners. Each
// door's answer reads as it crossed the wire: its status and its body, a JSON one with its keys in order.
struct Platform {
  Platform(AuthRepository& sessions, McpKeyRepository& keys, OAuthRepository& oauth,
           const McpResource& resource = mcpResource())
      : mcp(resource),
        auth(std::make_shared<AuthService>(sessions, email, tokens, clock, footprint,
                                           "https://windmill.works")),
        authorization(oauth, tokens, clock, mcp),
        mcpKeys(keys, tokens, clock, mcp),
        doors(std::make_shared<CredentialResolution>(
                  *auth, mcpKeys, authorization,
                  std::make_shared<Entitlements>(entitlementCopy, clock, EmailList{"john.owner@example.com"}), mcp),
              auth, std::make_shared<SignServerPass>(sessions, consent, passes, clock)) {}

  FakeEmail email;
  FakeTokens tokens;
  FakeClock clock;
  FakeAccountFootprint footprint;
  FakeEntitlementCopy entitlementCopy;
  FakeAiConsent consent;
  AiPasses passes{"nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A", "test-rfc8032", "development", R"({"gym.coach":1})"};
  McpResource mcp;
  std::shared_ptr<AuthService> auth;
  OAuthService authorization;
  McpKeyService mcpKeys;
  InternalDoorsApi doors;

  static std::string wire(const drogon::HttpResponsePtr& answer) {
    const std::string status = std::to_string(answer->statusCode());
    if (answer->body().empty()) return status;
    return status + " " + dump(parse(std::string(answer->body())));
  }

  std::string resolveBody(const std::string& body, ProductService asker = ProductService::roadmap) {
    drogon::HttpResponsePtr answer;
    doors.resolveCredential(
        test::DrogonLoopback::received("POST", "/internal/credentials/resolve",
                                       {"Host: server", "Content-Type: application/json"}, body),
        [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; }, asker);
    return wire(answer);
  }

  std::string resolve(const std::string& token, const std::string& audience,
                      ProductService asker = ProductService::roadmap) {
    Json::Value body(Json::objectValue);
    body["token"] = token;
    body["audience"] = audience;
    return resolveBody(dump(body), asker);
  }

  std::string recordReplica(const std::string& sessionId, const std::string& body,
                            ProductService asker = ProductService::roadmap) {
    drogon::HttpResponsePtr answer;
    doors.recordReplica(
        test::DrogonLoopback::received("PUT", "/internal/sessions/" + sessionId + "/replicas/" + productServiceName(asker),
                                       {"Host: server", "Content-Type: application/json"}, body),
        [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; }, asker, sessionId);
    return wire(answer);
  }

  std::string signPass(const std::string& body) {
    drogon::HttpResponsePtr answer;
    doors.signAiPass(test::DrogonLoopback::received("POST", "/internal/ai-passes",
                                                    {"Host: server", "Content-Type: application/json"}, body),
                     [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; }, ProductService::journal);
    return wire(answer);
  }

  // The tokens `clientId` is issued once `account` allows it `scope` through the session `sessionDigest` keys.
  OAuthService::Tokens connect(const std::string& clientId, const UserId& account, const std::string& sessionDigest,
                               const std::string& scope) {
    const std::string code = authorization.issueCode(clientId, "https://client.example/cb", tokens.s256Challenge("verifier"),
                                                     *mcp.grantedScope(scope), account, sessionDigest);
    const OAuthService::TokenResult issued =
        authorization.exchangeCode(code, clientId, "https://client.example/cb", "verifier");
    if (!issued.tokens) throw std::runtime_error("the authorization server issued no tokens for " + scope);
    return *issued.tokens;
  }
};

}

TEST(internal_listener_serves_its_doors_alone_and_asks_every_door_but_health_for_the_secret) {
  const auto sent = [](std::string_view method, const std::string& path, const std::vector<std::string>& authorization) {
    std::vector<std::string> fields{"Host: server:8081"};
    fields.insert(fields.end(), authorization.begin(), authorization.end());
    return test::DrogonLoopback::received(method, path, fields);
  };
  const auto admitted = [&sent](const InternalListener& listener, std::string_view method, const std::string& path,
                                const std::vector<std::string>& authorization) -> std::string {
    const drogon::HttpResponsePtr answer = listener.admit(sent(method, path, authorization));
    if (!answer) return "routed";
    return std::to_string(answer->statusCode()) + std::string(answer->body());
  };
  const std::uint16_t here = sent("GET", "/health", {})->localAddr().toPort();
  const std::uint16_t elsewhere = here == 65535 ? 65534 : here + 1;
  const std::optional<InternalListener> internal =
      InternalListener::from(("127.0.0.1:" + std::to_string(here)).c_str(), {{ProductService::roadmap, "test-secret"}}, 1);
  const std::optional<InternalListener> publicSide =
      InternalListener::from(("127.0.0.1:" + std::to_string(elsewhere)).c_str(), {{ProductService::roadmap, "test-secret"}}, 1);
  REQUIRE(internal);
  REQUIRE(publicSide);

  CHECK_EQ(admitted(*internal, "GET", "/health", {}), "routed");
  CHECK_EQ(admitted(*internal, "POST", "/internal/credentials/resolve", {"Authorization: Bearer test-secret"}), "routed");
  CHECK_EQ(admitted(*internal, "PUT", "/Internal/Sessions/sess1/replicas/roadmap", {"Authorization: bearer test-secret"}),
           "routed");

  CHECK_EQ(admitted(*internal, "POST", "/internal/credentials/resolve", {}), "401");
  CHECK_EQ(admitted(*internal, "POST", "/internal/credentials/resolve", {"Authorization: Bearer test-secreT"}), "401");
  CHECK_EQ(admitted(*internal, "POST", "/internal/credentials/resolve", {"Authorization: Bearer test-secret-too"}), "401");
  CHECK_EQ(admitted(*internal, "POST", "/internal/credentials/resolve", {"Authorization: Basic test-secret"}), "401");
  CHECK_EQ(admitted(*internal, "PUT", "/internal/sessions/sess1/replicas/roadmap",
                    {"Authorization: Bearer test-secret", "Authorization: Bearer test-secret"}),
           "401");

  CHECK_EQ(admitted(*internal, "GET", "/v1/me", {"Authorization: Bearer test-secret"}), "404");
  CHECK_EQ(admitted(*internal, "GET", "/internal", {"Authorization: Bearer test-secret"}), "404");

  CHECK_EQ(admitted(*publicSide, "GET", "/health", {}), "404");
  CHECK_EQ(admitted(*publicSide, "POST", "/internal/credentials/resolve", {"Authorization: Bearer test-secret"}), "404");
  CHECK_EQ(admitted(*publicSide, "PUT", "/INTERNAL/sessions/sess1/replicas/roadmap", {"Authorization: Bearer test-secret"}),
           "404");
  CHECK_EQ(admitted(*publicSide, "GET", "/v1/me", {}), "routed");
}

// Every door is registered behind its listener's port: a request that reached another is answered 404 and never asks
// the door, whatever admitted it.
TEST(a_guarded_door_answers_only_a_request_that_reached_its_listener_s_port) {
  struct Door {
    std::string asked;
    void record(const drogon::HttpRequestPtr&, HttpCallback&& cb, ProductService asker, const std::string& sessionId) {
      asked += productServiceName(asker) + " " + sessionId + " ";
      auto recorded = drogon::HttpResponse::newHttpResponse();
      recorded->setStatusCode(drogon::k204NoContent);
      cb(recorded);
    }
  };
  const drogon::HttpRequestPtr request = test::DrogonLoopback::received(
      "PUT", "/internal/sessions/sess1/replicas/roadmap", {"Host: server:8081", "Authorization: Bearer test-secret"});
  const std::uint16_t here = request->localAddr().toPort();
  const std::uint16_t elsewhere = here == 65535 ? 65534 : here + 1;
  const std::optional<InternalListener> internal =
      InternalListener::from(("127.0.0.1:" + std::to_string(here)).c_str(), {{ProductService::roadmap, "test-secret"}}, 1);
  const std::optional<InternalListener> other =
      InternalListener::from(("127.0.0.1:" + std::to_string(elsewhere)).c_str(), {{ProductService::roadmap, "test-secret"}}, 1);
  REQUIRE(internal);
  REQUIRE(other);
  const auto door = std::make_shared<Door>();
  const auto answered = [&request](const auto& guarded) {
    drogon::HttpResponsePtr answer;
    guarded(request, [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; }, std::string("sess1"));
    return std::to_string(answer->statusCode()) + std::string(answer->body());
  };

  CHECK_EQ(answered(other->guarded({ProductService::roadmap}, door, &Door::record)), "404");
  CHECK_EQ(door->asked, "");

  CHECK_EQ(answered(internal->guarded({ProductService::roadmap}, door, &Door::record)), "204");
  CHECK_EQ(door->asked, "roadmap sess1 ");
}

// The secret a request presents says which service asks: it opens the doors registered for that service, and one that is
// another service's answers it 401 and is never asked.
TEST(a_service_s_secret_opens_its_own_doors_and_no_other_service_s) {
  struct Door {
    std::string asked;
    void ask(const drogon::HttpRequestPtr&, HttpCallback&& cb, ProductService asker) {
      asked += productServiceName(asker) + " ";
      auto answered = drogon::HttpResponse::newHttpResponse();
      answered->setStatusCode(drogon::k204NoContent);
      cb(answered);
    }
  };
  const std::uint16_t here =
      test::DrogonLoopback::received("GET", "/health", {"Host: server:8081"})->localAddr().toPort();
  const std::optional<InternalListener> listener =
      InternalListener::from(("127.0.0.1:" + std::to_string(here)).c_str(),
                             {{ProductService::roadmap, "roadmap-secret"},
                              {ProductService::gym, "gym-secret"},
                              {ProductService::journal, "journal-secret"}},
                             1);
  REQUIRE(listener);
  const auto door = std::make_shared<Door>();
  const auto asked = [&listener, &door](const std::vector<ProductService>& askers, const std::string& secret) {
    const drogon::HttpRequestPtr request = test::DrogonLoopback::received(
        "POST", "/internal/ai-passes", {"Host: server:8081", "Authorization: Bearer " + secret});
    drogon::HttpResponsePtr answer = listener->admit(request);
    if (!answer)
      listener->guarded(askers, door, &Door::ask)(request,
                                                  [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; });
    return std::to_string(answer->statusCode()) + std::string(answer->body());
  };
  const std::vector<std::string> secrets{"roadmap-secret", "gym-secret", "journal-secret", "another-secret"};

  std::string everyService;
  for (const std::string& secret : secrets) everyService += asked(listener->askers(), secret) + " ";
  CHECK_EQ(everyService, "204 204 204 401 ");
  CHECK_EQ(door->asked, "roadmap gym journal ");

  std::string journalAlone;
  for (const std::string& secret : secrets) journalAlone += asked({ProductService::journal}, secret) + " ";
  CHECK_EQ(journalAlone, "401 401 204 401 ");
  CHECK_EQ(door->asked, "roadmap gym journal journal ");
}

TEST(internal_listener_opens_with_its_secret_and_refuses_an_address_it_cannot_listen_on) {
  const auto opened = [](const char* address, const char* secret, int publicPort) -> std::string {
    try {
      const product_services::ServiceSettings settings =
          product_services::ServiceSettings::from({{ProductService::roadmap, nullptr, nullptr, secret}});
      const std::optional<InternalListener> listener =
          InternalListener::from(address, settings.platformSecrets, publicPort);
      if (!listener) return "off";
      return listener->host() + " " + std::to_string(listener->port());
    } catch (const std::invalid_argument& refused) {
      return refused.what();
    }
  };
  const std::string notAnAddress = "WINDMILL_INTERNAL_ADDRESS must be a host and a port, such as server-internal:8081";

  CHECK_EQ(opened(nullptr, nullptr, 8080), "off");
  CHECK_EQ(opened("", "", 8080), "off");
  CHECK_EQ(opened(nullptr, "test-secret", 8080), "127.0.0.1 8081");
  CHECK_EQ(opened("127.0.0.1:9081", "test-secret", 8080), "127.0.0.1 9081");
  CHECK_EQ(opened("[::1]:9081", "test-secret", 8080), "::1 9081");
  CHECK_EQ(opened("localhost:9081", "test-secret", 8080), "127.0.0.1 9081");

  CHECK_EQ(opened("0.0.0.0:9081", nullptr, 8080),
           "ROADMAP_PLATFORM_SECRET, GYM_PLATFORM_SECRET or JOURNAL_PLATFORM_SECRET is required with "
           "WINDMILL_INTERNAL_ADDRESS: its doors take no request without a service's secret");
  CHECK_EQ(opened("no-such-host.invalid:8081", "test-secret", 8080),
           "WINDMILL_INTERNAL_ADDRESS names a host that resolves to no address to listen on");
  CHECK_EQ(opened(":8081", "test-secret", 8080), notAnAddress);
  CHECK_EQ(opened("::1:8081", "test-secret", 8080), notAnAddress);
  CHECK_EQ(opened("0.0.0.0", "test-secret", 8080), notAnAddress);
  CHECK_EQ(opened("0.0.0.0:0", "test-secret", 8080), notAnAddress);
  CHECK_EQ(opened("0.0.0.0:65536", "test-secret", 8080), notAnAddress);
  CHECK_EQ(opened(nullptr, "test-secret", 8081),
           "WINDMILL_INTERNAL_ADDRESS must name a port other than PORT, the public listener's");
  CHECK_EQ(opened(nullptr, "test secret", 8080), "ROADMAP_PLATFORM_SECRET must hold no whitespace or control characters");
}

// A session is answered to either audience; an MCP key and an OAuth token to `mcp` alone, each with the roadmap grants it
// holds, none where it was given gym alone.
TEST(resolve_door_answers_what_each_credential_is_to_each_audience) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);

  keys.insert("d-key", john.id, "Laptop", "roadmap:read roadmap:write roadmap:delete", now, "d-session");
  keys.insert("d-narrow-key", john.id, "Phone", "roadmap:read gym:write", now, "d-session");
  keys.keys.at("d-narrow-key").expiresMs = now + 5'000;
  keys.insert("d-gym-key", john.id, "Watch", "gym:read", now, "d-session");

  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  oauth.registerClient(OAuthClient{"cursor", {"https://client.example/cb"}, "Cursor"});
  const OAuthService::Tokens both =
      platform.connect("claude", john.id, "d-session", "roadmap:read roadmap:write gym:read");
  const OAuthService::Tokens gymAlone =
      platform.connect("cursor", john.id, "d-session", "gym:read gym:write gym:delete");
  const std::string unknown = R"(200 {"kind":"unknown"})";

  const std::string session = R"(200 {"account":"u1","expiresAt":1707776000000,"id":"sess1","kind":"session"})";
  CHECK_EQ(platform.resolve("s-session", "app"), session);
  CHECK_EQ(platform.resolve("s-session", "mcp"), session);

  CHECK_EQ(platform.resolve("s-key", "mcp"),
           R"(200 {"account":"u1","grants":["roadmap:read","roadmap:write","roadmap:delete"],"id":"key1","kind":"mcpKey","name":"Laptop"})");
  CHECK_EQ(platform.resolve("s-narrow-key", "mcp"),
           R"(200 {"account":"u1","expiresAt":1700000005000,"grants":["roadmap:read"],"id":"key2","kind":"mcpKey","name":"Phone"})");
  CHECK_EQ(platform.resolve("s-gym-key", "mcp"), R"(200 {"account":"u1","grants":[],"id":"key3","kind":"mcpKey","name":"Watch"})");
  CHECK_EQ(platform.resolve("s-key", "app"), unknown);

  CHECK_EQ(platform.resolve(both.accessToken, "mcp"),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["roadmap:read","roadmap:write"],"id":"grant1","kind":"oauthToken","name":"Claude"})");
  CHECK_EQ(platform.resolve(both.accessToken, "app"), unknown);
  CHECK_EQ(platform.resolve(both.refreshToken, "mcp"), unknown);
  CHECK_EQ(platform.resolve(gymAlone.accessToken, "mcp"),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":[],"id":"grant2","kind":"oauthToken","name":"Cursor"})");

  CHECK_EQ(platform.resolve("s-nobody", "mcp"), unknown);
  CHECK_EQ(platform.resolve("", "app"), unknown);
}

// A session reads the same to every service, but journal alone is told whether its account is an owner's; an MCP
// credential resolves for each service behind the MCP resource with its grants there, and for journal, which is not
// behind it, not at all.
TEST(resolve_door_answers_each_service_what_it_may_know_of_a_credential) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;
  const auto eachService = [&platform](const std::string& token, const std::string& audience) {
    std::vector<std::string> answers;
    for (const ProductService asker : kProductServices) answers.push_back(platform.resolve(token, audience, asker));
    return answers;
  };

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  const User owner = sessions.createUser(Email{"john.owner@example.com"}, "John Owner");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  sessions.insertSession("d-owner-session", owner.id, now + 1'000'000, "", now);
  const MintedKey key = *platform.mcpKeys.mint(john.id, "d-session", "Laptop");
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  oauth.registerClient(OAuthClient{"cursor", {"https://client.example/cb"}, "Cursor"});
  const OAuthService::Tokens both = platform.connect("claude", john.id, "d-session", "roadmap:read gym:read");
  const OAuthService::Tokens gymAlone =
      platform.connect("cursor", john.id, "d-session", "gym:read gym:write gym:delete");
  const std::string unknown = R"(200 {"kind":"unknown"})";

  CHECK_EQ(eachService("s-session", "app"),
           (std::vector<std::string>{
               R"(200 {"account":"u1","expiresAt":1707776000000,"id":"sess1","kind":"session"})",
               R"(200 {"account":"u1","expiresAt":1707776000000,"id":"sess1","kind":"session"})",
               R"(200 {"account":"u1","expiresAt":1707776000000,"id":"sess1","kind":"session","owner":false})"}));
  CHECK_EQ(eachService("s-owner-session", "app"),
           (std::vector<std::string>{
               R"(200 {"account":"u2","expiresAt":1707776000000,"id":"sess2","kind":"session"})",
               R"(200 {"account":"u2","expiresAt":1707776000000,"id":"sess2","kind":"session"})",
               R"(200 {"account":"u2","expiresAt":1707776000000,"id":"sess2","kind":"session","owner":true})"}));

  CHECK_EQ(eachService(key.token, "mcp"),
           (std::vector<std::string>{
               R"(200 {"account":"u1","grants":["roadmap:read","roadmap:write","roadmap:delete"],"id":"key1","kind":"mcpKey","name":"Laptop"})",
               R"(200 {"account":"u1","grants":["gym:read","gym:write","gym:delete"],"id":"key1","kind":"mcpKey","name":"Laptop"})", unknown}));
  CHECK_EQ(eachService(both.accessToken, "mcp"),
           (std::vector<std::string>{
               R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["roadmap:read"],"id":"grant1","kind":"oauthToken","name":"Claude"})",
               R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["gym:read"],"id":"grant1","kind":"oauthToken","name":"Claude"})",
               unknown}));
  CHECK_EQ(eachService(gymAlone.accessToken, "mcp"),
           (std::vector<std::string>{
               R"(200 {"account":"u1","expiresAt":1700003600000,"grants":[],"id":"grant2","kind":"oauthToken","name":"Cursor"})",
               R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["gym:read","gym:write","gym:delete"],"id":"grant2","kind":"oauthToken","name":"Cursor"})",
               unknown}));
}

// A connection from before the products' services is bound to the one resource, and the migration named what it opens
// (db/schema.sql, scopes_written_out). Its access token has run out; its refresh token brings it back without a sign-in.
TEST(resolve_door_answers_a_connection_from_before_the_services_again_once_it_is_renewed) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  const std::string everyScope = "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete";
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  REQUIRE(oauth.insertToken("d-before", "d-before-refresh",
                            StoredToken{"claude", john.id, "https://api.windmill.works/mcp", everyScope, now - 1, 0},
                            now + 1'000'000, now - 1'000'000));
  CHECK_EQ(platform.resolve("s-before", "mcp"), R"(200 {"kind":"unknown"})");

  const OAuthService::TokenResult renewed = platform.authorization.refresh("s-before-refresh", "claude");

  REQUIRE(renewed.tokens);
  CHECK_EQ(renewed.tokens->scope, everyScope);
  CHECK_EQ(platform.resolve(renewed.tokens->accessToken, "mcp", ProductService::roadmap),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["roadmap:read","roadmap:write","roadmap:delete"],"id":"grant1","kind":"oauthToken","name":"Claude"})");
  CHECK_EQ(platform.resolve(renewed.tokens->accessToken, "mcp", ProductService::gym),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["gym:read","gym:write","gym:delete"],"id":"grant1","kind":"oauthToken","name":"Claude"})");
}

// Told so as it renews, its client signs in again; a renewal that worked would keep it on tokens that open nothing.
TEST(resolve_door_answers_unknown_for_a_connection_made_at_an_address_since_closed_which_is_renewed_no_more) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  for (const std::string address : {"roadmap", "gym"}) {
    const std::string closed = "https://api.windmill.works/" + address + "/mcp";
    REQUIRE(oauth.insertToken("d-" + address, "d-" + address + "-refresh",
                              StoredToken{"claude", john.id, closed, "roadmap:read gym:read", now + 1'000, 0},
                              now + 1'000'000, now));

    for (const ProductService asker : kProductServices)
      CHECK_EQ(platform.resolve("s-" + address, "mcp", asker), R"(200 {"kind":"unknown"})");
    const OAuthService::TokenResult renewed = platform.authorization.refresh("s-" + address + "-refresh", "claude");
    CHECK(renewed.error == OAuthService::GrantError::invalidGrant);
    CHECK_FALSE(renewed.tokens.has_value());
  }
}

// One tool, signed in again: the person's last answer holds for every token it has, and none opens more than it was
// issued for.
TEST(resolve_door_answers_for_a_token_what_both_it_and_its_grant_name) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  const auto opens = [&](const std::string& token) {
    std::vector<std::string> grants;
    for (const ProductService asker : {ProductService::roadmap, ProductService::gym}) {
      const std::string answer = platform.resolve(token, "mcp", asker);
      const std::size_t from = answer.find("\"grants\":") + 9;
      grants.push_back(answer.substr(from, answer.find(']', from) + 1 - from));
    }
    return grants;
  };

  const OAuthService::Tokens everything = platform.connect("claude", john.id, "d-session", "");
  const OAuthService::Tokens gymRead = platform.connect("claude", john.id, "d-session", "gym:read");
  const std::vector<std::string> gymReadAlone{"[]", R"(["gym:read"])"};
  CHECK_EQ(opens(gymRead.accessToken), gymReadAlone);
  CHECK_EQ(opens(everything.accessToken), gymReadAlone);

  const OAuthService::TokenResult narrowed = platform.authorization.refresh(everything.refreshToken, "claude");
  REQUIRE(narrowed.tokens);
  CHECK_EQ(narrowed.tokens->scope, std::string("gym:read"));
  CHECK_EQ(opens(narrowed.tokens->accessToken), gymReadAlone);

  const OAuthService::Tokens wider = platform.connect("claude", john.id, "d-session", "roadmap:read gym:read gym:write");
  CHECK_EQ(opens(wider.accessToken), (std::vector<std::string>{R"(["roadmap:read"])", R"(["gym:read","gym:write"])"}));
  CHECK_EQ(opens(narrowed.tokens->accessToken), gymReadAlone);
  CHECK_EQ(opens(gymRead.accessToken), gymReadAlone);
}

TEST(resolve_door_answers_no_grants_for_a_token_that_shares_nothing_with_its_grant_which_is_renewed_no_more) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  const OAuthService::Tokens roadmap = platform.connect("claude", john.id, "d-session", "roadmap:read");
  const OAuthService::Tokens gym = platform.connect("claude", john.id, "d-session", "gym:read");

  CHECK_EQ(platform.resolve(roadmap.accessToken, "mcp"),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":[],"id":"grant1","kind":"oauthToken","name":"Claude"})");
  CHECK(platform.authorization.refresh(roadmap.refreshToken, "claude").error == OAuthService::GrantError::invalidGrant);
  CHECK(platform.authorization.refresh(gym.refreshToken, "claude").error == OAuthService::GrantError::ok);
}

// With journal behind the resource too, what the migration named (db/schema.sql, scopes_written_out) opens nothing of it,
// and a connection allowed and a key made since then open it with the rest.
TEST(resolve_door_keeps_a_product_that_joins_closed_to_every_scope_named_before_it) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth,
                    McpResource{"https://api.windmill.works/mcp",
                                {ProductService::roadmap, ProductService::gym, ProductService::journal}}};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  oauth.registerClient(OAuthClient{"cursor", {"https://client.example/cb"}, "Cursor"});

  const std::string everyScopeBefore = "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete";
  keys.insert("d-before-key", john.id, "Laptop", everyScopeBefore, now, "d-session");
  const OAuthService::Tokens before = platform.connect("claude", john.id, "d-session", everyScopeBefore);
  CHECK_EQ(platform.resolve("s-before-key", "mcp", ProductService::journal),
           R"(200 {"account":"u1","grants":[],"id":"key1","kind":"mcpKey","name":"Laptop"})");
  CHECK_EQ(platform.resolve(before.accessToken, "mcp", ProductService::journal),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":[],"id":"grant1","kind":"oauthToken","name":"Claude"})");

  const MintedKey key = *platform.mcpKeys.mint(john.id, "d-session", "Phone");
  const OAuthService::Tokens since = platform.connect("cursor", john.id, "d-session", "");
  CHECK_EQ(platform.resolve(key.token, "mcp", ProductService::journal),
           R"(200 {"account":"u1","grants":["journal:read","journal:write","journal:delete"],"id":"key2","kind":"mcpKey","name":"Phone"})");
  CHECK_EQ(platform.resolve(since.accessToken, "mcp", ProductService::journal),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["journal:read","journal:write","journal:delete"],"id":"grant2","kind":"oauthToken","name":"Cursor"})");
}

TEST(resolve_door_names_a_key_s_agent_by_the_key_s_name) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  const MintedKey named = *platform.mcpKeys.mint(john.id, "d-session", "Gym \"bot\"");
  const MintedKey unnamed = *platform.mcpKeys.mint(john.id, "d-session", "");

  CHECK_EQ(platform.resolve(named.token, "mcp", ProductService::gym),
           R"(200 {"account":"u1","grants":["gym:read","gym:write","gym:delete"],"id":"key1","kind":"mcpKey","name":"Gym \"bot\""})");
  CHECK_EQ(platform.resolve(unnamed.token, "mcp", ProductService::gym),
           R"(200 {"account":"u1","grants":["gym:read","gym:write","gym:delete"],"id":"key2","kind":"mcpKey","name":"MCP key"})");
}

TEST(resolve_door_names_an_oauth_token_s_agent_by_its_client_s_name_empty_where_it_has_none) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  oauth.registerClient(OAuthClient{"unnamed", {"https://client.example/cb"}, ""});
  const OAuthService::Tokens named =
      platform.connect("claude", john.id, "d-session", "gym:write");
  const OAuthService::Tokens unnamed =
      platform.connect("unnamed", john.id, "d-session", "gym:write");

  CHECK_EQ(platform.resolve(named.accessToken, "mcp", ProductService::gym),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["gym:write"],"id":"grant1","kind":"oauthToken","name":"Claude"})");
  CHECK_EQ(platform.resolve(unnamed.accessToken, "mcp", ProductService::gym),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["gym:write"],"id":"grant2","kind":"oauthToken","name":""})");

  oauth.clients.erase("claude");
  CHECK_EQ(platform.resolve(named.accessToken, "mcp", ProductService::gym),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["gym:write"],"id":"grant1","kind":"oauthToken","name":""})");
}

TEST(resolve_door_answers_unknown_for_a_credential_expired_revoked_rotated_or_of_a_closed_account) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;
  const std::string unknown = R"(200 {"kind":"unknown"})";

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  const User jane = sessions.createUser(Email{"jane.doe@example.com"}, "Jane Doe");
  sessions.insertSession("d-session", john.id, now + 3'600'000 + 1'000, "", now);
  sessions.insertSession("d-short-session", john.id, now + 1'000, "", now);
  sessions.insertSession("d-closed-session", jane.id, now + 1'000'000, "", now);
  sessions.usersById.at(jane.id.str()).deletedAt = now;

  keys.insert("d-key", john.id, "Laptop", "roadmap:read", now, "d-session");
  keys.keys.at("d-key").expiresMs = now + 1'000;

  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  oauth.registerClient(OAuthClient{"cursor", {"https://client.example/cb"}, "Cursor"});
  const OAuthService::Tokens rotating =
      platform.connect("claude", john.id, "d-session", "roadmap:read");
  const OAuthService::Tokens disconnected =
      platform.connect("cursor", john.id, "d-session", "roadmap:read");

  CHECK_EQ(platform.resolve("s-closed-session", "app"), unknown);

  const OAuthService::TokenResult rotated = platform.authorization.refresh(rotating.refreshToken, "claude");
  REQUIRE(rotated.tokens);
  CHECK_EQ(platform.resolve(rotating.accessToken, "mcp"), unknown);
  CHECK_EQ(platform.resolve(rotated.tokens->accessToken, "mcp"),
           R"(200 {"account":"u1","expiresAt":1700003600000,"grants":["roadmap:read"],"id":"grant1","kind":"oauthToken","name":"Claude"})");

  platform.authorization.disconnect(john.id, "cursor");
  CHECK_EQ(platform.resolve(disconnected.accessToken, "mcp"), unknown);

  platform.clock.now = now + 1'000;
  CHECK_EQ(platform.resolve("s-short-session", "app"), unknown);
  CHECK_EQ(platform.resolve("s-key", "mcp"), unknown);

  platform.clock.now = now + 3'600'000;
  CHECK_EQ(platform.resolve(rotated.tokens->accessToken, "mcp"), unknown);
  CHECK_EQ(platform.resolve("s-session", "mcp"),
           R"(200 {"account":"u1","expiresAt":1700003601000,"id":"sess1","kind":"session"})");
}

// A resolution is a use, by the rule each credential's own door applies: a session resolved for `app` rolls forward as
// the platform's requests roll it, and a key or a grant stamps its last use at most once a minute. A credential asked
// about for an audience it does not serve is not used.
TEST(resolve_door_counts_each_resolution_as_a_use_of_its_credential) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000, "", now);
  keys.insert("d-key", john.id, "Laptop", "roadmap:read", now, "d-session");
  oauth.registerClient(OAuthClient{"claude", {"https://client.example/cb"}, "Claude"});
  const OAuthService::Tokens connected =
      platform.connect("claude", john.id, "d-session", "roadmap:read");
  const auto used = [&sessions, &keys, &oauth, &john] {
    const std::optional<long long> keyUsed = keys.keys.at("d-key").lastUsedMs;
    return "session until " + std::to_string(sessions.sessions.at("d-session").expiresAt) + ", key at " +
           (keyUsed ? std::to_string(*keyUsed) : "never") + ", grant at " +
           std::to_string(oauth.grants.at({john.id.str(), "claude"}).lastUsedMs);
  };
  const auto resolveEach = [&platform, &connected] {
    return platform.resolve("s-session", "app") + " | " + platform.resolve("s-key", "mcp").substr(0, 3) + " | " +
           platform.resolve(connected.accessToken, "mcp").substr(0, 3);
  };
  CHECK_EQ(used(), "session until 1700000001000, key at never, grant at 1700000000000");

  platform.clock.now = now + 500;
  CHECK_EQ(resolveEach(), R"(200 {"account":"u1","expiresAt":1707776000500,"id":"sess1","kind":"session"} | 200 | 200)");
  CHECK_EQ(used(), "session until 1707776000500, key at 1700000000500, grant at 1700000000000");

  platform.clock.now = now + 30'000;
  CHECK_EQ(resolveEach(), R"(200 {"account":"u1","expiresAt":1707776030000,"id":"sess1","kind":"session"} | 200 | 200)");
  CHECK_EQ(used(), "session until 1707776030000, key at 1700000000500, grant at 1700000000000");

  platform.clock.now = now + 61'000;
  CHECK_EQ(resolveEach(), R"(200 {"account":"u1","expiresAt":1707776061000,"id":"sess1","kind":"session"} | 200 | 200)");
  CHECK_EQ(used(), "session until 1707776061000, key at 1700000061000, grant at 1700000061000");

  platform.clock.now = now + 125'000;
  CHECK_EQ(platform.resolve("s-key", "app"), R"(200 {"kind":"unknown"})");
  CHECK_EQ(platform.resolve(connected.accessToken, "app"), R"(200 {"kind":"unknown"})");
  CHECK_EQ(used(), "session until 1707776061000, key at 1700000061000, grant at 1700000061000");
}

// MCP refuses a session, and the service words that refusal from the door's answer, so a session asked about for `mcp`
// is answered as itself and only read: its expiry and its last sighting stay where they were.
TEST(resolve_door_reads_a_session_asked_about_for_mcp_without_rolling_it_forward) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  const auto stored = [&sessions] {
    const FakeAuthRepository::SessionRecord& session = sessions.sessions.at("d-session");
    return "until " + std::to_string(session.expiresAt) + ", seen at " + std::to_string(session.lastSeenMs);
  };

  platform.clock.now = now + 500;
  CHECK_EQ(platform.resolve("s-session", "mcp"),
           R"(200 {"account":"u1","expiresAt":1700001000000,"id":"sess1","kind":"session"})");
  CHECK_EQ(stored(), "until 1700001000000, seen at 1700000000000");

  CHECK_EQ(platform.resolve("s-session", "app"),
           R"(200 {"account":"u1","expiresAt":1707776000500,"id":"sess1","kind":"session"})");
  CHECK_EQ(stored(), "until 1707776000500, seen at 1700000000500");
}

TEST(internal_doors_answer_health_open_and_a_malformed_request_400_with_no_body) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, platform.clock.now + 1'000'000, "", platform.clock.now);

  drogon::HttpResponsePtr health;
  platform.doors.health(test::DrogonLoopback::received("GET", "/health", {"Host: server"}),
                        [&health](const drogon::HttpResponsePtr& sent) { health = sent; });
  CHECK_EQ(Platform::wire(health), R"(200 {"status":"serving"})");

  CHECK_EQ(platform.resolveBody(R"({"token":"s-session","audience":"app","asked":"by a newer service"})"),
           R"(200 {"account":"u1","expiresAt":1707776000000,"id":"sess1","kind":"session"})");
  CHECK_EQ(platform.resolveBody(R"({"token":"s-session","audience":"web"})"), "400");
  CHECK_EQ(platform.resolveBody(R"({"token":"s-session"})"), "400");
  CHECK_EQ(platform.resolveBody(R"({"token":7,"audience":"app"})"), "400");
  CHECK_EQ(platform.resolveBody(R"({"token":"s-session","token":"s-other","audience":"app"})"), "400");
  CHECK_EQ(platform.resolveBody(R"(["s-session","app"])"), "400");
  CHECK_EQ(platform.resolveBody("token=s-session&audience=app"), "400");

  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"rp_0123456789ABCDEF0123456789ABCDEF"})"), "400");
  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"0123456789abcdef0123456789abcdef"})"), "400");
  CHECK_EQ(platform.recordReplica("sess1", R"({})"), "400");
  CHECK_EQ(platform.recordReplica("sess1", ""), "400");
  CHECK(sessions.sessions.at("d-session").roadmapReplica == std::nullopt);
}

TEST(replica_door_records_each_service_s_replica_on_a_live_session_and_v1_me_answers_them_with_the_session_s_id) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;
  AuthApi account(platform.auth, nullptr, false, SessionCookieScopes{"", ""});
  const auto me = [&account] {
    drogon::HttpResponsePtr answer;
    account.me(test::DrogonLoopback::received("GET", "/v1/me", {"Host: server", "Cookie: wm_session=s-session"}),
               [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; });
    return Platform::wire(answer);
  };

  const User john = sessions.createUser(Email{"john.doe@example.com"}, "John Doe");
  sessions.insertSession("d-session", john.id, now + 1'000'000, "", now);
  sessions.insertSession("d-short-session", john.id, now + 1'000, "", now);

  CHECK_EQ(me(), R"(200 {"gymReplica":null,"journalReplica":null,"roadmapReplica":null,"session":"sess1",)"
                 R"("signInMethods":[{"email":"john.doe@example.com","kind":"email"}],)"
                 R"("user":{"email":"john.doe@example.com","id":"u1","name":"John Doe"}})");

  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"rp_0000000000000000000000000000000a"})"), "204");
  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"rp_0000000000000000000000000000000b","seenAt":1})"), "204");
  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"rp_0000000000000000000000000000000c"})", ProductService::gym),
           "204");
  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"rp_0000000000000000000000000000000d"})", ProductService::journal),
           "204");
  CHECK_EQ(me(), R"(200 {"gymReplica":"rp_0000000000000000000000000000000c",)"
                 R"("journalReplica":"rp_0000000000000000000000000000000d",)"
                 R"("roadmapReplica":"rp_0000000000000000000000000000000b","session":"sess1",)"
                 R"("signInMethods":[{"email":"john.doe@example.com","kind":"email"}],)"
                 R"("user":{"email":"john.doe@example.com","id":"u1","name":"John Doe"}})");

  CHECK_EQ(platform.recordReplica("sess-gone", R"({"replica":"rp_0000000000000000000000000000000e"})"), "404");
  platform.clock.now = now + 1'000;
  CHECK_EQ(platform.recordReplica("sess2", R"({"replica":"rp_0000000000000000000000000000000e"})"), "404");
  CHECK(sessions.sessions.at("d-short-session").roadmapReplica == std::nullopt);
}

// A pass is signed only for a standing account whose own answer for Echoes is on; the two answers that are not are told
// apart, and an account that ended, one closed and still in its grace among them, is simply not there.
TEST(pass_door_signs_for_an_account_whose_echoes_are_on_and_says_why_it_does_not) {
  FakeAuthRepository sessions;
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  Platform platform{sessions, keys, oauth};
  const auto stand = [&sessions](const std::string& id, std::optional<UnixMs> deletedAt) {
    sessions.usersById[id] = User{UserId{id}, Email{id + "@example.com"}, "John Doe", deletedAt, std::nullopt};
  };
  const auto passFor = [&platform](const std::string& account, const std::string& feature) {
    return platform.signPass(R"({"account":")" + account + R"(","feature":")" + feature + R"("})");
  };
  const std::string on = "a5500000-0000-4000-8000-000000000011";
  const std::string off = "a5500000-0000-4000-8000-000000000012";
  const std::string unasked = "a5500000-0000-4000-8000-000000000013";
  const std::string closed = "a5500000-0000-4000-8000-000000000014";
  stand(on, std::nullopt);
  stand(off, std::nullopt);
  stand(unasked, std::nullopt);
  stand(closed, platform.clock.now);
  platform.consent.answer(UserId{on}, AiFeature::echoes, AiAnswer::on);
  platform.consent.answer(UserId{off}, AiFeature::echoes, AiAnswer::off);
  platform.consent.answer(UserId{unasked}, AiFeature::coach, AiAnswer::on);
  platform.consent.answer(UserId{closed}, AiFeature::echoes, AiAnswer::on);

  CHECK_EQ(passFor(on, "echoes"),
           R"(200 {"expiresAt":1700000600000,"pass":")" + platform.passes.serverPass(UserId{on}, 1'700'000'000'000) +
               R"("})");
  CHECK_EQ(passFor(off, "echoes"), R"(409 {"code":"feature_off"})");
  CHECK_EQ(passFor(unasked, "echoes"), R"(409 {"code":"feature_unasked"})");
  CHECK_EQ(passFor(closed, "echoes"), "404");
  CHECK_EQ(passFor("a5500000-0000-4000-8000-0000000000ff", "echoes"), "404");
  CHECK_EQ(passFor("john", "echoes"), "404");

  CHECK_EQ(passFor(unasked, "coach"), "400");
  CHECK_EQ(passFor(on, "journal"), "400");
  CHECK_EQ(platform.signPass(R"({"account":")" + on + R"("})"), "400");
  CHECK_EQ(platform.signPass("account=" + on), "400");

  InternalDoorsApi unsigning(nullptr, platform.auth, nullptr);
  drogon::HttpResponsePtr answer;
  unsigning.signAiPass(test::DrogonLoopback::received("POST", "/internal/ai-passes", {"Host: server"},
                                                      R"({"account":")" + on + R"(","feature":"echoes"})"),
                       [&answer](const drogon::HttpResponsePtr& sent) { answer = sent; }, ProductService::journal);
  CHECK_EQ(Platform::wire(answer), "503");
}

// Over the platform's own tables: each kind is named by its row's id, an OAuth token by its grant's across a rotation,
// and each resolution stamps its use on its row. A raised OAuth generation answers the account's tokens unknown while its
// session and keys still resolve; a closed account answers all three unknown; a token no consent row stands behind
// is unknown.
TEST(pg_resolve_door_names_each_credential_by_its_row_stamps_its_use_and_fences_a_raised_generation_or_a_closed_account) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  const auto oauth = std::make_shared<PgOAuthRepository>(pgTestPool());
  const auto keys = std::make_shared<PgMcpKeyRepository>(pgTestPool());
  PgAuthRepository sessions{pgTestPool()};
  Platform platform{sessions, *keys, *oauth};
  platform.tokens.counter = 55'000;
  const UnixMs now = platform.clock.now;
  const UserId john{"a5500000-0000-4000-8000-000000000001"};
  const auto exec = [](const std::string& sql, const std::string& account) {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    const pqxx::result result = tx.exec_params(sql, account);
    tx.commit();
    return result;
  };
  const std::string unknown = R"(200 {"kind":"unknown"})";

  exec("DELETE FROM users WHERE id=$1::uuid", john.str());
  exec("DELETE FROM oauth_clients WHERE client_id=$1", "internal-doors-client");
  exec("INSERT INTO users(id,email) VALUES($1::uuid,'internal-doors-pg@example.com')", john.str());
  oauth->registerClient(OAuthClient{"internal-doors-client", {"https://client.example/cb"}, "Claude"});

  sessions.insertSession("d-internal-doors-session", john, now + 1'000'000, "", now);
  const std::optional<StoredSession> stored = sessions.findSession("d-internal-doors-session");
  REQUIRE(stored);
  const std::optional<std::string> keyId = keys->insert(
      "d-internal-doors-key", john, "Laptop", "roadmap:read roadmap:write roadmap:delete", now, "d-internal-doors-session");
  REQUIRE(keyId);
  const OAuthService::Tokens connected =
      platform.connect("internal-doors-client", john, "d-internal-doors-session", "roadmap:read");
  const std::string grantId =
      exec("SELECT id::text FROM oauth_grants WHERE user_id=$1::uuid", john.str())[0][0].as<std::string>();

  const std::string session = R"(200 {"account":")" + john.str() + R"(","expiresAt":1707776000000,"id":")" +
                              stored->id + R"(","kind":"session"})";
  const std::string key = R"(200 {"account":")" + john.str() +
                          R"(","grants":["roadmap:read","roadmap:write","roadmap:delete"],"id":")" + *keyId +
                          R"(","kind":"mcpKey","name":"Laptop"})";
  const std::string token = R"(200 {"account":")" + john.str() +
                            R"(","expiresAt":1700003600000,"grants":["roadmap:read"],"id":")" + grantId +
                            R"(","kind":"oauthToken","name":"Claude"})";
  const std::string nameless = R"(200 {"account":")" + john.str() +
                               R"(","expiresAt":1700003600000,"grants":["roadmap:read"],"id":")" + grantId +
                               R"(","kind":"oauthToken","name":""})";
  const auto used = [&exec, &john] {
    return exec("SELECT (SELECT expires_ms FROM sessions WHERE user_id=$1::uuid)::text || ' ' || "
                "coalesce((SELECT last_used_ms FROM mcp_keys WHERE user_id=$1::uuid)::text, 'never') || ' ' || "
                "(SELECT last_used_ms FROM oauth_grants WHERE user_id=$1::uuid)::text",
                john.str())[0][0]
        .as<std::string>();
  };
  exec("UPDATE oauth_grants SET last_used_ms = 0 WHERE user_id=$1::uuid", john.str());
  CHECK_EQ(used(), "1700001000000 never 0");

  CHECK_EQ(platform.resolve("s-internal-doors-session", "app"), session);
  CHECK_EQ(platform.resolve("s-internal-doors-key", "mcp"), key);
  CHECK_EQ(platform.resolve(connected.accessToken, "mcp"), token);
  CHECK_EQ(used(), "1707776000000 1700000000000 1700000000000");

  const OAuthService::TokenResult rotated = platform.authorization.refresh(connected.refreshToken, "internal-doors-client");
  REQUIRE(rotated.tokens);
  CHECK_EQ(platform.resolve(rotated.tokens->accessToken, "mcp"), token);
  CHECK_EQ(platform.resolve(connected.accessToken, "mcp"), unknown);

  exec("UPDATE users SET oauth_generation = oauth_generation + 1 WHERE id=$1::uuid", john.str());
  CHECK_EQ(platform.resolve(rotated.tokens->accessToken, "mcp"), unknown);
  CHECK_EQ(platform.resolve("s-internal-doors-key", "mcp"), key);
  CHECK_EQ(platform.resolve("s-internal-doors-session", "mcp"), session);

  const OAuthService::Tokens reconnected =
      platform.connect("internal-doors-client", john, "d-internal-doors-session", "roadmap:read");
  CHECK_EQ(platform.resolve(reconnected.accessToken, "mcp"), token);

  exec("UPDATE users SET deleted_at = now(), closes_at = now() + interval '30 days' WHERE id=$1::uuid", john.str());
  CHECK_EQ(platform.resolve("s-internal-doors-session", "app"), unknown);
  CHECK_EQ(platform.resolve("s-internal-doors-key", "mcp"), unknown);
  CHECK_EQ(platform.resolve(reconnected.accessToken, "mcp"), unknown);
  CHECK_FALSE(platform.authorization.useAccessToken(reconnected.accessToken));

  exec("UPDATE users SET deleted_at = NULL, closes_at = NULL WHERE id=$1::uuid", john.str());
  exec("DELETE FROM oauth_clients WHERE client_id=$1", "internal-doors-client");
  CHECK_EQ(platform.resolve(reconnected.accessToken, "mcp"), nameless);

  exec("DELETE FROM oauth_grants WHERE user_id=$1::uuid", john.str());
  CHECK_EQ(platform.resolve(reconnected.accessToken, "mcp"), unknown);
  CHECK_FALSE(platform.authorization.useAccessToken(reconnected.accessToken));

  exec("DELETE FROM users WHERE id=$1::uuid", john.str());
}

TEST(pg_replica_door_records_a_live_session_s_replica_in_its_service_s_own_column) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset");
  FakeMcpKeyRepository keys;
  FakeOAuthRepository oauth;
  PgAuthRepository sessions{pgTestPool()};
  Platform platform{sessions, keys, oauth};
  const UnixMs now = platform.clock.now;
  const UserId john{"a5500000-0000-4000-8000-000000000002"};
  const auto exec = [](const std::string& sql, const std::string& account) {
    PgLease connection{*pgTestPool()};
    pqxx::work tx{*connection};
    tx.exec_params(sql, account);
    tx.commit();
  };
  const auto replicas = [&platform](const std::string& digest) {
    const StoredSession session = *platform.auth->storedSession(digest);
    return session.roadmapReplica.value_or("none") + " " + session.gymReplica.value_or("none") + " " +
           session.journalReplica.value_or("none");
  };

  exec("DELETE FROM users WHERE id=$1::uuid", john.str());
  exec("INSERT INTO users(id,email) VALUES($1::uuid,'internal-replica-pg@example.com')", john.str());
  sessions.insertSession("d-internal-replica", john, now + 1'000'000, "", now);
  sessions.insertSession("d-internal-replica-ended", john, now + 1'000'000, "", now);
  sessions.insertSession("d-internal-replica-expired", john, now, "", now);
  const std::string live = sessions.findSession("d-internal-replica")->id;
  const std::string ended = sessions.findSession("d-internal-replica-ended")->id;
  const std::string expired = sessions.findSession("d-internal-replica-expired")->id;
  sessions.deleteSession("d-internal-replica-ended");

  CHECK_EQ(platform.recordReplica(live, R"({"replica":"rp_0000000000000000000000000000000a"})"), "204");
  CHECK_EQ(platform.recordReplica(live, R"({"replica":"rp_0000000000000000000000000000000a"})"), "204");
  CHECK_EQ(replicas("d-internal-replica"), "rp_0000000000000000000000000000000a none none");

  CHECK_EQ(platform.recordReplica(live, R"({"replica":"rp_0000000000000000000000000000000d"})", ProductService::gym), "204");
  CHECK_EQ(platform.recordReplica(live, R"({"replica":"rp_0000000000000000000000000000000e"})", ProductService::journal),
           "204");
  CHECK_EQ(replicas("d-internal-replica"),
           "rp_0000000000000000000000000000000a rp_0000000000000000000000000000000d rp_0000000000000000000000000000000e");

  CHECK_EQ(platform.recordReplica(ended, R"({"replica":"rp_0000000000000000000000000000000c"})"), "404");
  CHECK_EQ(platform.recordReplica(expired, R"({"replica":"rp_0000000000000000000000000000000c"})"), "404");
  CHECK_EQ(platform.recordReplica("a5500000-0000-4000-8000-0000000000ff", R"({"replica":"rp_0000000000000000000000000000000c"})"),
           "404");
  CHECK_EQ(platform.recordReplica("sess1", R"({"replica":"rp_0000000000000000000000000000000c"})"), "404");
  CHECK_EQ(replicas("d-internal-replica-expired"), "none none none");

  exec("DELETE FROM users WHERE id=$1::uuid", john.str());
}

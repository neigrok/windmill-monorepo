#include "platform/adapters/http/McpKeyApi.h"
#include "platform/adapters/http/WriteRoutes.h"

#include "test/platform/Fakes.h"
#include "test/testing.h"
#include "test/DrogonLoopback.h"

#include <json/json.h>

#include <memory>
#include <string>

using namespace wm;
using namespace wm::fake;

namespace {

struct Harness {
  FakeAuthRepository authRepo;
  FakeEmail email;
  FakeTokens tokens;
  std::shared_ptr<FakeClock> clock = std::make_shared<FakeClock>();
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  std::shared_ptr<AuthService> auth = std::make_shared<AuthService>(
      authRepo, email, tokens, *clock, footprint, revocations, "https://windmill.works");
  FakeMcpKeyRepository keyRepo;
  std::shared_ptr<McpKeyService> keys = std::make_shared<McpKeyService>(keyRepo, tokens, *clock);
  McpKeyApi api{auth, keys};

  UserId signIn(const std::string& sessionSecret, const std::string& address = "sam@example.com") {
    User user = authRepo.createUser(Email{address}, "sam");
    authRepo.insertSession(tokens.digestOf(sessionSecret), user.id, clock->now + 1'000'000, "", "",
                           clock->now);
    return user.id;
  }
};

drogon::HttpRequestPtr request(drogon::HttpMethod method, const std::string& path,
                               const std::string& body = "", const std::string& session = "") {
  auto req = drogon::HttpRequest::newHttpRequest();
  req->setMethod(method);
  req->setPath(path);
  if (!body.empty()) {
    req->setContentTypeCode(drogon::CT_APPLICATION_JSON);
    req->setBody(body);
  }
  if (!session.empty()) req->addCookie("wm_session", session);
  return wm::test::DrogonLoopback::received(req);
}

drogon::HttpResponsePtr create(Harness& h, const std::string& session, const std::string& body) {
  drogon::HttpResponsePtr captured;
  h.api.createKey(request(drogon::Post, "/v1/mcp/keys", body, session),
                  [&](const drogon::HttpResponsePtr& r) { captured = r; });
  return captured;
}

drogon::HttpResponsePtr list(Harness& h, const std::string& session) {
  drogon::HttpResponsePtr captured;
  h.api.listKeys(request(drogon::Get, "/v1/mcp/keys", "", session),
                 [&](const drogon::HttpResponsePtr& r) { captured = r; });
  return captured;
}

drogon::HttpResponsePtr revoke(Harness& h, const std::string& session, const std::string& id) {
  drogon::HttpResponsePtr captured;
  h.api.revokeKey(request(drogon::Delete, "/v1/mcp/keys/" + id, "", session),
                  [&](const drogon::HttpResponsePtr& r) { captured = r; }, id);
  return captured;
}

}

TEST(mcp_key_every_route_refuses_a_caller_with_no_session) {
  Harness h;
  h.signIn("s-live");

  CHECK_EQ(create(h, "", R"({"name":"laptop"})")->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ(list(h, "")->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ(revoke(h, "", "key1")->getStatusCode(), drogon::k401Unauthorized);
  CHECK(h.keyRepo.keys.empty());
}

TEST(mcp_key_a_mint_that_meets_a_close_or_a_sign_out_answers_as_signed_out_and_says_so_on_its_line) {
  Harness h;
  h.signIn("s-live");
  struct Lines {
    std::vector<WriteCompletion> written;
    Lines() {
      installWriteSink([this](const WriteCompletion& line) {
        if (line.operation == "platform.POST.v1.mcp.keys") written.push_back(line);
      });
    }
    ~Lines() { installWriteSink({}); }
  } lines;
  h.keyRepo.sessionEnded = true;
  const drogon::HttpRequestPtr req = request(drogon::Post, "/v1/mcp-keys", R"({"name":"laptop"})", "s-live");
  drogon::HttpResponsePtr refused;
  beginWriteRequest(req, WriteRoute{"/v1/mcp-keys", "platform.POST.v1.mcp.keys", "platform", "rest", {drogon::Post}});
  observeHttpWork(req, [&] { h.api.createKey(req, [&](const drogon::HttpResponsePtr& r) { refused = r; }); });
  finishWriteRequest(req, refused);

  const drogon::HttpResponsePtr signedOut = create(h, "", R"({"name":"laptop"})");
  CHECK_EQ(refused->getStatusCode(), drogon::k401Unauthorized);
  CHECK_EQ(*refused->getJsonObject(), *signedOut->getJsonObject());
  CHECK(h.keyRepo.keys.empty());
  REQUIRE_EQ(lines.written.size(), std::size_t{1});
  CHECK_EQ(lines.written[0].outcome, std::string("session-ended"));
  CHECK(lines.written[0].severity == WriteSeverity::warn);
}

TEST(mcp_key_the_secret_is_handed_over_once_and_never_appears_in_the_list) {
  Harness h;
  h.signIn("s-live");

  const drogon::HttpResponsePtr created = create(h, "s-live", R"({"name":"laptop"})");
  CHECK_EQ(created->getStatusCode(), drogon::k201Created);
  const Json::Value minted = *created->getJsonObject();
  CHECK_EQ(minted["name"].asString(), std::string("laptop"));
  CHECK(!minted["id"].asString().empty());
  CHECK(!minted["token"].asString().empty());
  CHECK_EQ(minted["createdMs"].asInt64(), static_cast<Json::Int64>(h.clock->now));

  const Json::Value rows = *list(h, "s-live")->getJsonObject();
  REQUIRE(rows["keys"].size() == 1u);
  CHECK_EQ(rows["keys"][0]["id"].asString(), minted["id"].asString());
  CHECK_EQ(rows["keys"][0]["name"].asString(), std::string("laptop"));
  CHECK_EQ(rows["keys"][0]["createdMs"].asInt64(), static_cast<Json::Int64>(h.clock->now));
  CHECK(rows["keys"][0]["lastUsedMs"].isNull());  // null, not absent — the client renders "never"
  CHECK_FALSE(rows["keys"][0].isMember("token"));

  h.clock->now += 5000;
  CHECK(h.keys->resolveKey(minted["token"].asString()).has_value());
  const Json::Value used = *list(h, "s-live")->getJsonObject();
  REQUIRE(used["keys"].size() == 1u);
  CHECK_EQ(used["keys"][0]["lastUsedMs"].asInt64(), static_cast<Json::Int64>(h.clock->now));
  CHECK_FALSE(used["keys"][0].isMember("token"));
}

// A name is display text from a text field, and jsoncpp's asString() throws on an array or an object.
TEST(mcp_key_a_name_of_any_shape_still_mints_a_key) {
  Harness h;
  h.signIn("s-live");

  for (const std::string& body : {std::string("{}"), std::string(R"({"name":""})"),
                                  std::string(R"({"name":7})"), std::string(R"({"name":[]})"),
                                  std::string(R"({"name":{"a":1}})"), std::string(R"({"name":null})"),
                                  std::string("")}) {
    const drogon::HttpResponsePtr created = create(h, "s-live", body);
    CHECK_EQ(created->getStatusCode(), drogon::k201Created);
    CHECK_EQ((*created->getJsonObject())["name"].asString(), std::string("MCP key"));
  }
  CHECK_EQ(h.keyRepo.keys.size(), std::size_t{7});
}

TEST(mcp_key_a_key_that_is_not_yours_is_a_404_and_never_a_403) {
  Harness h;
  h.signIn("s-mine", "sam@example.com");
  h.signIn("s-theirs", "ada@example.com");

  const std::string theirId =
      (*create(h, "s-theirs", R"({"name":"their laptop"})")->getJsonObject())["id"].asString();
  const std::string myId =
      (*create(h, "s-mine", R"({"name":"my laptop"})")->getJsonObject())["id"].asString();

  const drogon::HttpResponsePtr unknown = revoke(h, "s-mine", "key-never-existed");
  CHECK_EQ(unknown->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ((*unknown->getJsonObject())["error"].asString(), std::string("no such key"));

  const drogon::HttpResponsePtr foreign = revoke(h, "s-mine", theirId);
  CHECK_EQ(foreign->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ(std::string(foreign->getBody()), std::string(unknown->getBody()));
  CHECK_EQ((*list(h, "s-theirs")->getJsonObject())["keys"].size(), 1u);

  CHECK_EQ(revoke(h, "s-mine", myId)->getStatusCode(), drogon::k204NoContent);
  CHECK_EQ((*list(h, "s-mine")->getJsonObject())["keys"].size(), 0u);
  CHECK_EQ(revoke(h, "s-mine", myId)->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ((*list(h, "s-theirs")->getJsonObject())["keys"].size(), 1u);
}

TEST(mcp_key_the_list_is_the_caller_s_own_newest_first) {
  Harness h;
  h.signIn("s-mine", "sam@example.com");
  h.signIn("s-theirs", "ada@example.com");

  create(h, "s-mine", R"({"name":"first"})");
  h.clock->now += 1000;
  create(h, "s-mine", R"({"name":"second"})");
  create(h, "s-theirs", R"({"name":"theirs"})");

  const Json::Value mine = *list(h, "s-mine")->getJsonObject();
  REQUIRE(mine["keys"].size() == 2u);
  CHECK_EQ(mine["keys"][0]["name"].asString(), std::string("second"));
  CHECK_EQ(mine["keys"][1]["name"].asString(), std::string("first"));

  const Json::Value theirs = *list(h, "s-theirs")->getJsonObject();
  REQUIRE(theirs["keys"].size() == 1u);
  CHECK_EQ(theirs["keys"][0]["name"].asString(), std::string("theirs"));
}

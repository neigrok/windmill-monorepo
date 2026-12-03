#include "products/roadmap/adapters/http/TreeApi.h"

#include "platform/adapters/json/JsonText.h"
#include "platform/application/WriteObservation.h"
#include "platform/ports/FailureReporter.h"
#include "products/roadmap/application/EngineReadModels.h"
#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/products/roadmap/Fakes.h"
#include "test/testing.h"

#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <typeinfo>
#include <vector>

using namespace wm;
using namespace wm::fake;

namespace {

// A fork that answers what `answer` names and records each fork it is asked for: its source, id and title.
struct Forks final : TreeForks {
  Outcome answer = Outcome::forked;
  std::vector<std::string> asked;

  Result fork(const TreeId& source, const std::string& requestedId, const std::string& requestedTitle, const UserId&,
              const std::optional<std::string>&) override {
    asked.push_back(source.str() + " " + requestedId + " " + requestedTitle);
    TreeData copy;
    copy.id = TreeId{requestedId.empty() ? "t_minted0000000001" : requestedId};
    copy.title = requestedTitle.empty() ? "Learn to sail" : requestedTitle;
    return Result{.outcome = answer, .data = copy,
                  .notARoot = answer == Outcome::notARoot ? std::optional<NotARoot>(NotARoot{}) : std::nullopt};
  }
  std::optional<Description> describe(const TreeId&) override { return std::nullopt; }
};

// The routes over roadmap's records as the engine holds them, and a fork that copies what it is asked to.
struct Harness {
  FakeTokens tokens;
  FakeClock clock;
  FakeAuthRepository authRepo;
  FakeEmail email;
  FakeAccountFootprint footprint;
  FakeSessionRevocations revocations;
  std::shared_ptr<AuthService> auth =
      std::make_shared<AuthService>(authRepo, email, tokens, clock, footprint, revocations, "https://windmill.works");
  FakeRoadmapRecords records;
  FakeOpLog activity;
  std::shared_ptr<EngineReadModels> reads = std::make_shared<EngineReadModels>(records, activity, clock);
  std::shared_ptr<Forks> forks = std::make_shared<Forks>();
  TreeApi api{auth, forks, reads, nullptr};

  UserId signIn(const std::string& sessionSecret, const std::string& address = "sam@example.com") {
    User user = authRepo.createUser(Email{address}, "sam");
    authRepo.insertSession(tokens.digestOf(sessionSecret), user.id, clock.now + 1'000'000, "", "", clock.now);
    return user.id;
  }

  // A root of `owner`'s whose one step, `root`, `owner` marked complete.
  void seed(const char* id, const UserId& owner, Visibility visibility) {
    roadmap::read::TreeRecords tree = records.plant(owner, id, "Plan", visibility == Visibility::public_ ? "public" : "private");
    tree.nodes[0].id = "root";
    tree.marks.push_back(roadmap::read::Mark{.node = "root", .status = "complete", .recordedAt = 2, .stamp = Hlc{2, 0, "o"}});
    records.put(owner, tree);
  }
};

drogon::HttpRequestPtr getRequest(const std::string& session) {
  auto request = drogon::HttpRequest::newHttpRequest();
  request->setMethod(drogon::Get);
  if (!session.empty()) request->addCookie("wm_session", session);
  return wm::test::DrogonLoopback::received(request);
}

drogon::HttpResponsePtr sendGetProgress(TreeApi& api, const std::string& session, const std::string& id) {
  drogon::HttpResponsePtr captured;
  api.getProgress(getRequest(session), [&](const drogon::HttpResponsePtr& r) { captured = r; }, id);
  return captured;
}

drogon::HttpResponsePtr sendGetActivity(TreeApi& api, const std::string& session, const std::string& id) {
  drogon::HttpResponsePtr captured;
  api.getActivity(getRequest(session), [&](const drogon::HttpResponsePtr& r) { captured = r; }, id);
  return captured;
}

drogon::HttpRequestPtr forkRequest(const Json::Value& body, const std::string& session) {
  auto request = drogon::HttpRequest::newHttpRequest();
  request->setMethod(drogon::Post);
  request->setContentTypeCode(drogon::CT_APPLICATION_JSON);
  request->setBody(dump(body));
  if (!session.empty()) request->addCookie("wm_session", session);
  return wm::test::DrogonLoopback::received(request);
}

drogon::HttpResponsePtr sendFork(TreeApi& api, const drogon::HttpRequestPtr& request, const std::string& source) {
  drogon::HttpResponsePtr captured;
  api.forkTree(request, [&](const drogon::HttpResponsePtr& response) { captured = response; }, source);
  return captured;
}

Json::Value withId(const std::string& id) {
  Json::Value body(Json::objectValue);
  body["id"] = id;
  return body;
}

Json::Value bodyOf(const drogon::HttpResponsePtr& response) { return *response->getJsonObject(); }

// The single completed id in a progress body, or "" for none.
std::string soleCompleted(const drogon::HttpResponsePtr& response) {
  const Json::Value body = bodyOf(response);
  std::string found;
  for (const Json::Value& mark : body["marks"]) {
    if (mark["status"].asString() != "complete") continue;
    if (!found.empty()) return "";
    found = mark["node"].asString();
  }
  return found;
}

}

TEST(fork_asks_a_signed_out_caller_to_sign_in_and_copies_nothing) {
  Harness h;
  drogon::HttpResponsePtr response = sendFork(h.api, forkRequest(Json::Value(Json::objectValue), ""), "t_src");
  CHECK_EQ(response->getStatusCode(), drogon::k401Unauthorized);
  CHECK(h.forks->asked.empty());
}

TEST(fork_rejects_a_malformed_requested_id_before_touching_the_source) {
  Harness h;
  h.signIn("s-live");
  const std::string malformed[] = {
      "t_0123456789ABCDEF",   // uppercase hex
      "x_0123456789abcdef",   // wrong prefix
      "t_0123456789abcde",    // 15 hex chars
      "t_0123456789abcdef0",  // 17 hex chars
      "t_' OR '1'='1;--xx",   // injection junk, length-correct
  };
  for (const std::string& id : malformed) {
    drogon::HttpResponsePtr response = sendFork(h.api, forkRequest(withId(id), "s-live"), "t_src");
    CHECK_EQ(response->getStatusCode(), drogon::k400BadRequest);
    CHECK_EQ(dump(bodyOf(response)),
             std::string(R"({"code":"bad-id","error":"id must be t_ followed by 16 lowercase hex characters"})"));
  }
  CHECK(h.forks->asked.empty());
}

// A fork's request key names one fork: one that could name a part of a call, or runs past its bound, is refused before
// the source is read.
TEST(fork_refuses_a_request_key_that_could_name_a_part_and_copies_nothing) {
  Harness h;
  h.signIn("s-live");
  for (const std::string& key : {std::string("fork#1"), std::string(129, 'k')}) {
    Json::Value keyed(Json::objectValue);
    keyed["requestId"] = key;
    drogon::HttpResponsePtr response = sendFork(h.api, forkRequest(keyed, "s-live"), "t_src");
    CHECK_EQ(response->getStatusCode(), drogon::k400BadRequest);
    CHECK_EQ(dump(bodyOf(response)),
             std::string(R"({"code":"bad-request-id","error":"requestId must be at most 128 characters, holding no \"#\""})"));
  }
  CHECK(h.forks->asked.empty());
}

// The name a fork is asked to carry is held to the cap a title is, in the words a document's title is refused in.
TEST(fork_refuses_a_requested_title_past_its_cap_and_copies_nothing) {
  Harness h;
  h.signIn("s-live");
  Json::Value named(Json::objectValue);
  named["title"] = std::string(250, 'x');

  drogon::HttpResponsePtr response = sendFork(h.api, forkRequest(named, "s-live"), "t_src");
  CHECK_EQ(response->getStatusCode(), drogon::k400BadRequest);
  CHECK_EQ(dump(bodyOf(response)), std::string(R"({"error":"the title would be 250 characters, 50 over the 200 cap"})"));
  CHECK(h.forks->asked.empty());

  named["title"] = std::string(200, 'x');
  response = sendFork(h.api, forkRequest(named, "s-live"), "t_src");
  CHECK_EQ(response->getStatusCode(), drogon::k201Created);
  CHECK_EQ(bodyOf(response)["data"]["title"].asString(), std::string(200, 'x'));
}

TEST(fork_refuses_a_non_object_json_root_with_400) {
  Harness h;
  h.signIn("s-me");
  for (const char* body : {"[]", "\"hello\"", "5"}) {
    auto fork = drogon::HttpRequest::newHttpRequest();
    fork->setMethod(drogon::Post);
    fork->setContentTypeCode(drogon::CT_APPLICATION_JSON);
    fork->setBody(body);
    fork->addCookie("wm_session", "s-me");
    drogon::HttpResponsePtr forked;
    h.api.forkTree(wm::test::DrogonLoopback::received(fork), [&](const drogon::HttpResponsePtr& r) { forked = r; }, "t_src");
    CHECK_EQ(forked->getStatusCode(), drogon::k400BadRequest);
    CHECK_EQ(dump(bodyOf(forked)), std::string(R"({"error":"invalid json body"})"));
  }
  CHECK(h.forks->asked.empty());
}

// The door's answer, as the route tells it: a copy is 201 with its document at seq 0, and every refusal its own status.
TEST(fork_answers_each_outcome_of_the_door_with_its_own_status) {
  Harness h;
  h.signIn("s-live");
  const std::vector<std::pair<TreeForks::Outcome, drogon::HttpStatusCode>> outcomes{
      {TreeForks::Outcome::forked, drogon::k201Created},     {TreeForks::Outcome::noSource, drogon::k404NotFound},
      {TreeForks::Outcome::conflict, drogon::k409Conflict},  {TreeForks::Outcome::notARoot, drogon::k409Conflict},
      {TreeForks::Outcome::busy, drogon::k503ServiceUnavailable}, {TreeForks::Outcome::requestConflict, drogon::k409Conflict}};
  for (const auto& [outcome, status] : outcomes) {
    h.forks->answer = outcome;
    CHECK_EQ(sendFork(h.api, forkRequest(withId("t_0123456789abcdef"), "s-live"), "t_src")->getStatusCode(), status);
  }
  h.forks->answer = TreeForks::Outcome::forked;
  const Json::Value body = bodyOf(sendFork(h.api, forkRequest(withId("t_0123456789abcdef"), "s-live"), "t_src"));
  CHECK_EQ(body["seq"].asInt64(), 0);
  CHECK_EQ(body["data"]["id"].asString(), std::string("t_0123456789abcdef"));
  CHECK_EQ(h.forks->asked.back(), std::string("t_src t_0123456789abcdef "));
}

TEST(get_progress_of_a_private_tree_is_404_for_a_non_owner_and_200_for_its_owner) {
  Harness h;
  UserId owner = h.signIn("s-owner", "owner-acct@example.com");
  h.signIn("s-other", "other@example.com");
  h.seed("t_priv", owner, Visibility::private_);

  CHECK_EQ(sendGetProgress(h.api, "s-other", "t_priv")->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ(sendGetProgress(h.api, "", "t_priv")->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ(soleCompleted(sendGetProgress(h.api, "s-owner", "t_priv")), std::string("root"));
}

TEST(get_progress_shows_the_owners_journey_to_an_anonymous_visitor) {
  Harness h;
  h.seed("t_shared", UserId{"owner"}, Visibility::public_);

  drogon::HttpResponsePtr anon = sendGetProgress(h.api, "", "t_shared");
  CHECK_EQ(anon->getStatusCode(), drogon::k200OK);
  CHECK_EQ(soleCompleted(anon), std::string("root"));
}

TEST(get_activity_private_denial_is_404_byte_identical_to_absent) {
  Harness h;
  UserId me = h.signIn("s-me");
  h.seed("t_mine", me, Visibility::private_);
  h.seed("t_priv", UserId{"owner"}, Visibility::private_);

  CHECK_EQ(sendGetActivity(h.api, "s-me", "t_mine")->getStatusCode(), drogon::k200OK);
  drogon::HttpResponsePtr anon = sendGetActivity(h.api, "", "t_priv");
  drogon::HttpResponsePtr absent = sendGetActivity(h.api, "", "t_ghost");
  CHECK_EQ(anon->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ(absent->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ(dump(bodyOf(anon)), dump(bodyOf(absent)));
}

TEST(get_activity_public_is_readable_by_anyone) {
  Harness h;
  h.seed("t_shared", UserId{"owner"}, Visibility::public_);
  CHECK_EQ(sendGetActivity(h.api, "", "t_shared")->getStatusCode(), drogon::k200OK);
}

TEST(a_tree_read_that_fails_still_answers_404_and_files_one_issue_under_a_static_operation_per_request) {
  struct Failures : FailureReporter {
    std::vector<std::string> reports;
    void report(const std::string&, const std::string&, const std::string&) override {}
    void reportWrite(const std::string& operation, const std::string& product, const std::string& door,
                     const std::string& outcome, const std::string&, const std::string& exceptionType) override {
      reports.push_back(operation + " " + product + " " + door + " " + outcome + " " + exceptionType);
    }
  };
  struct ReporterScope {
    std::shared_ptr<Failures> failures = std::make_shared<Failures>();
    ReporterScope() { installWriteReporter(failures); }
    ~ReporterScope() { installWriteReporter(nullptr); }
  } reporter;
  Harness h;
  UserId me = h.signIn("s-me");
  h.seed("t_mine", me, Visibility::private_);

  drogon::HttpResponsePtr absent = sendGetProgress(h.api, "s-me", "t_ghost");
  CHECK(reporter.failures->reports.empty());

  h.records.failing = true;
  drogon::HttpResponsePtr failed = sendGetProgress(h.api, "s-me", "t_mine");
  REQUIRE_EQ(failed->getStatusCode(), drogon::k404NotFound);
  CHECK_EQ(dump(bodyOf(failed)), dump(bodyOf(absent)));
  CHECK_EQ(sendGetActivity(h.api, "s-me", "t_mine")->getStatusCode(), drogon::k404NotFound);

  const std::string issue = std::string("roadmap.tree.read roadmap rest failed ") + typeid(std::runtime_error).name();
  CHECK_EQ(reporter.failures->reports, (std::vector<std::string>{issue, issue}));
  for (const std::string& report : reporter.failures->reports)
    CHECK(report.find("could not be read") == std::string::npos);
}

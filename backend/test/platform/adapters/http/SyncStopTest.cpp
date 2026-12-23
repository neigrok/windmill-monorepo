#include "platform/adapters/http/SyncStop.h"
#include "platform/domain/sync/Jcs.h"

#include "test/DrogonLoopback.h"
#include "test/platform/Fakes.h"
#include "test/testing.h"

#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

using namespace wm;

TEST(sync_stop_closes_every_gym_and_journal_door_and_leaves_the_others_open) {
  fake::FakeClock clock;
  const std::shared_ptr<const SyncStop> stop =
      SyncStop::from("1", {ProductService::gym, ProductService::journal}, "/mcp", "ep_00000001", clock);
  REQUIRE(stop);
  const auto answered = [&stop](std::string_view method, const std::string& path) {
    const drogon::HttpResponsePtr refused = stop->refusal(test::DrogonLoopback::received(method, path, {"Host: server"}));
    return refused ? std::to_string(refused->statusCode()) : std::string("served");
  };
  const auto each = [&answered](const std::vector<std::string>& paths) {
    std::vector<std::string> answers;
    for (const std::string& path : paths) answers.push_back(answered("GET", path));
    return answers;
  };

  CHECK_EQ(each({"/v1/sync", "/v1/sync/live", "/v1/gym/sessions", "/V1/Gym/sessions", "/v1/journal/pages",
                 "/v1/admin/journal/echoes", "/mcp", "/MCP"}),
           std::vector<std::string>(8, "503"));
  CHECK_EQ(answered("POST", "/v1/sync"), std::string("503"));
  CHECK_EQ(answered("OPTIONS", "/v1/sync"), std::string("served"));

  CHECK_EQ(each({"/v1/me", "/v1/auth/magic-link", "/v1/account", "/v1/trees", "/v1/roadmap/sync", "/v1/admin/events",
                 "/v1/ai/consent", "/v1/gymnastics", "/v1/synced", "/roadmap/mcp", "/mcp/other", "/health"}),
           std::vector<std::string>(12, "served"));
}

// A sync client reads the engine's own envelope and waits as long as it says; a person reads the sentence.
TEST(sync_stop_says_try_later_in_the_form_each_door_s_clients_read) {
  fake::FakeClock clock;
  const std::shared_ptr<const SyncStop> stop =
      SyncStop::from("1", {ProductService::gym, ProductService::journal}, "/mcp", "ep_00000001", clock);
  REQUIRE(stop);
  const auto refused = [&stop](const std::string& path) {
    const drogon::HttpResponsePtr answer = stop->refusal(test::DrogonLoopback::received("POST", path, {"Host: server"}));
    return "retry=" + answer->getHeader("Retry-After") + " " + sync::jcs(sync::parseJson(answer->body()));
  };

  CHECK_EQ(refused("/v1/sync"),
           std::string(R"(retry=30 {"epoch":"ep_00000001","error":"unavailable","retryAfterMs":30000,)"
                       R"("serverTime":1700000000000})"));
  const std::string sentence =
      R"(retry=30 {"code":"unavailable","error":"Windmill is being updated. Try again in a few minutes."})";
  CHECK_EQ(refused("/v1/gym/sessions"), sentence);
  CHECK_EQ(refused("/v1/journal/pages"), sentence);
  CHECK_EQ(refused("/mcp"), sentence);
}

// An account erased during the stop is owed to the services configured alone, so the stop stands only with both.
TEST(sync_stop_stands_only_where_its_setting_says_1_with_gym_and_journal_configured) {
  fake::FakeClock clock;
  const auto stopped = [&clock](const char* setting, const std::vector<ProductService>& called) -> std::string {
    try {
      return SyncStop::from(setting, called, "/mcp", "ep_00000001", clock) ? "stopped" : "running";
    } catch (const std::invalid_argument& refused) {
      return refused.what();
    }
  };
  const std::string refusal = "WINDMILL_SYNC_STOPPED must be 1, which stops the sync engine, or be unset, which runs it";

  CHECK_EQ(stopped(nullptr, {}), std::string("running"));
  CHECK_EQ(stopped("", {}), std::string("running"));
  CHECK_EQ(stopped("1", {ProductService::roadmap, ProductService::gym, ProductService::journal}), std::string("stopped"));
  CHECK_EQ(stopped("1", {ProductService::gym, ProductService::journal}), std::string("stopped"));
  CHECK_EQ(stopped("0", {ProductService::gym, ProductService::journal}), refusal);
  CHECK_EQ(stopped("true", {}), refusal);

  const std::string untold = ": a service without them is never told of an account erased while the engine is stopped";
  CHECK_EQ(stopped("1", {ProductService::roadmap, ProductService::gym}),
           "WINDMILL_SYNC_STOPPED=1 requires JOURNAL_INTERNAL_URL, JOURNAL_INTERNAL_SECRET" + untold);
  CHECK_EQ(stopped("1", {ProductService::journal}),
           "WINDMILL_SYNC_STOPPED=1 requires GYM_INTERNAL_URL, GYM_INTERNAL_SECRET" + untold);
  CHECK_EQ(stopped("1", {ProductService::roadmap}),
           "WINDMILL_SYNC_STOPPED=1 requires GYM_INTERNAL_URL, GYM_INTERNAL_SECRET, JOURNAL_INTERNAL_URL, "
           "JOURNAL_INTERNAL_SECRET" + untold);
}

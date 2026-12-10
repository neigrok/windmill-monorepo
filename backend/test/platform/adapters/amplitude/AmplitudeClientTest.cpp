#include "platform/adapters/amplitude/AmplitudeClient.h"

#include "platform/adapters/json/JsonText.h"
#include "test/platform/adapters/amplitude/StubAmplitude.h"
#include "test/testing.h"

#include <chrono>
#include <future>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

using namespace wm;
using wm::test::StubAmplitude;

namespace {
struct CapturedFailures : FailureReporter {
  std::mutex mutex;
  std::vector<std::string> reported;
  void report(const std::string& kind, const std::string& where, const std::string& detail) override {
    std::lock_guard lock{mutex};
    reported.push_back(kind + " " + where + " " + detail);
  }
};
}

TEST(amplitude_native_events_keep_the_platform_identity_outcome_and_stable_dedupe_key) {
  const std::vector<FunnelEvent> events{
      {"gym_ask_started", 1000, R"({"platform":"android"})"},
      {"gym_ask_outcome", 2000,
       R"({"failure_kind":"timeout","outcome":"failed","platform":"android"})"}};

  const Json::Value payload = amplitudeEvents("session-123", UserId{"user-123"}, events);

  CHECK_EQ(dump(payload), std::string(
      R"([{"device_id":"session-123","event_properties":{"platform":"android"},)"
      R"("event_type":"gym_ask_started","insert_id":"session-123::1000:gym_ask_started:0",)"
      R"("platform":"Android","time":1000,"user_id":"user-123"},)"
      R"({"device_id":"session-123","event_properties":{"failure_kind":"timeout",)"
      R"("outcome":"failed","platform":"android"},"event_type":"gym_ask_outcome",)"
      R"("insert_id":"session-123::2000:gym_ask_outcome:1","platform":"Android",)"
      R"("time":2000,"user_id":"user-123"}])"));
  CHECK_EQ(amplitudeEvents("session-123", UserId{"user-123"}, events), payload);
}

TEST(amplitude_a_server_event_does_not_acquire_a_client_platform) {
  const Json::Value payload = amplitudeEvents(
      "server", UserId{"user-123"}, {{"subscription_renewed", 1000, R"({"store":"app_store"})"}}, "period-1");

  CHECK_EQ(dump(payload), std::string(
      R"([{"device_id":"server","event_properties":{"store":"app_store"},"event_type":"subscription_renewed",)"
      R"("insert_id":"server:period-1:1000:subscription_renewed:0","time":1000,"user_id":"user-123"}])"));
}

TEST(amplitude_event_ids_survive_a_retry_in_a_different_batch) {
  const FunnelEvent first{"gym_ask_started", 1000, R"({"platform":"android"})", "event-1"};
  const FunnelEvent second{"gym_ask_outcome", 1000, R"({"platform":"android"})", "event-2"};

  const Json::Value together = amplitudeEvents("session-123", std::nullopt, {first, second});
  const Json::Value retry = amplitudeEvents("session-123", std::nullopt, {second});

  CHECK_EQ(together[1], retry[0]);
  CHECK_EQ(dump(retry), std::string(
      R"([{"device_id":"session-123","event_properties":{"platform":"android"},)"
      R"("event_type":"gym_ask_outcome","insert_id":"session-123:event-2",)"
      R"("platform":"Android","time":1000}])"));
}

TEST(amplitude_an_event_told_under_its_account_alone_names_no_device) {
  const FunnelEvent renewed{"subscription_renewed", 1000, R"({"store":"app_store"})", "6927e7ab1d4daf287bbe9eaf1cb62da8"};

  CHECK_EQ(dump(amplitudeEvents("", UserId{"user-123"}, {renewed})), std::string(
      R"([{"event_properties":{"store":"app_store"},"event_type":"subscription_renewed",)"
      R"("insert_id":"6927e7ab1d4daf287bbe9eaf1cb62da8","time":1000,"user_id":"user-123"}])"));
}

TEST(amplitude_forward_with_callback_retries_transient_5xx_and_reports_delivered_on_200) {
  StubAmplitude server{{StubAmplitude::reply(503, "{}"), StubAmplitude::reply(200)}};
  auto failures = std::make_shared<CapturedFailures>();
  AmplitudeClient client{"test-api-key", server.url(), failures, AmplitudeTiming{3, 0.01, 2.0}};
  CHECK(client.configured());

  std::promise<ForwardOutcome> done;
  auto future = done.get_future();
  const FunnelEvent event{"subscription_started", 1796292000000,
                          R"({"environment":"production","offer_kind":"none","store":"app_store"})",
                          "6927e7ab1d4daf287bbe9eaf1cb62da8"};
  client.forwardWithCallback("", UserId{"user-123"}, {event}, [&done](ForwardOutcome outcome) { done.set_value(outcome); });

  REQUIRE(future.wait_for(std::chrono::seconds(5)) == std::future_status::ready);
  CHECK(future.get() == ForwardOutcome::Delivered);
  const std::vector<std::string> bodies = server.bodies();
  REQUIRE_EQ(bodies.size(), std::size_t{2});
  CHECK_EQ(bodies[0], bodies[1]);
  const Json::Value sent = StubAmplitude::parseJson(bodies[0]);
  CHECK_EQ(sent["api_key"].asString(), std::string("test-api-key"));
  CHECK_EQ(dump(sent["events"]), dump(amplitudeEvents("", UserId{"user-123"}, {event})));
  CHECK(failures->reported.empty());
}

TEST(amplitude_forward_with_callback_distinguishes_transient_failure_empty_key_and_4xx_rejection) {
  auto failures = std::make_shared<CapturedFailures>();
  {
    AmplitudeClient unconfigured{"", "http://127.0.0.1:1", failures, AmplitudeTiming{2, 0.01, 1.0}};
    CHECK_FALSE(unconfigured.configured());
    std::promise<ForwardOutcome> done;
    auto future = done.get_future();
    unconfigured.forwardWithCallback("", UserId{"user-123"}, {{"subscription_started", 1000, "{}", "k1"}},
                                     [&done](ForwardOutcome outcome) { done.set_value(outcome); });
    REQUIRE(future.wait_for(std::chrono::seconds(2)) == std::future_status::ready);
    CHECK(future.get() == ForwardOutcome::TransientFailure);
    CHECK(failures->reported.empty());
  }

  // Non-429 4xx returns Rejected immediately with no retries and no FailureReporter Issue.
  {
    StubAmplitude server{{StubAmplitude::reply(400, R"({"error":"bad"})")}};
    AmplitudeClient client{"test-api-key", server.url(), failures, AmplitudeTiming{3, 0.01, 2.0}};
    std::promise<ForwardOutcome> done;
    auto future = done.get_future();
    client.forwardWithCallback("", UserId{"user-123"}, {{"subscription_started", 1000, "{}", "k400"}},
                               [&done](ForwardOutcome outcome) { done.set_value(outcome); });
    REQUIRE(future.wait_for(std::chrono::seconds(5)) == std::future_status::ready);
    CHECK(future.get() == ForwardOutcome::Rejected);
    CHECK_EQ(server.bodies().size(), std::size_t{1});
    CHECK(failures->reported.empty());
  }

  // Exhausted 5xx returns TransientFailure and reports an Issue.
  StubAmplitude server{{StubAmplitude::reply(500, "{}"), StubAmplitude::reply(500, "{}")}};
  AmplitudeClient client{"test-api-key", server.url(), failures, AmplitudeTiming{2, 0.01, 2.0}};
  std::promise<ForwardOutcome> done;
  auto future = done.get_future();
  client.forwardWithCallback("", UserId{"user-123"}, {{"subscription_started", 1000, "{}", "k2"}},
                             [&done](ForwardOutcome outcome) { done.set_value(outcome); });
  REQUIRE(future.wait_for(std::chrono::seconds(5)) == std::future_status::ready);
  CHECK(future.get() == ForwardOutcome::TransientFailure);
  CHECK_EQ(server.bodies().size(), std::size_t{2});
  CHECK_EQ(failures->reported.size(), std::size_t{1});
}

TEST(amplitude_lost_response_after_ingestion_retries_with_identical_insert_id) {
  // First attempt drops connection without replying after reading body; second attempt succeeds.
  StubAmplitude server{{"", StubAmplitude::reply(200)}};
  auto failures = std::make_shared<CapturedFailures>();
  AmplitudeClient client{"test-api-key", server.url(), failures, AmplitudeTiming{1, 0.01, 2.0}};
  const FunnelEvent event{"subscription_renewed", 1798966800000,
                          R"({"environment":"production","offer_kind":"none","store":"app_store"})",
                          "43ce59fb286068f6dab570bf4feecc28"};

  std::promise<ForwardOutcome> first;
  auto firstFuture = first.get_future();
  client.forwardWithCallback("", UserId{"user-123"}, {event}, [&first](ForwardOutcome outcome) { first.set_value(outcome); });
  REQUIRE(firstFuture.wait_for(std::chrono::seconds(5)) == std::future_status::ready);
  CHECK(firstFuture.get() == ForwardOutcome::TransientFailure);

  std::promise<ForwardOutcome> resend;
  auto resendFuture = resend.get_future();
  client.forwardWithCallback("", UserId{"user-123"}, {event},
                             [&resend](ForwardOutcome outcome) { resend.set_value(outcome); });
  REQUIRE(resendFuture.wait_for(std::chrono::seconds(5)) == std::future_status::ready);
  CHECK(resendFuture.get() == ForwardOutcome::Delivered);

  const std::vector<std::string> bodies = server.bodies();
  REQUIRE_EQ(bodies.size(), std::size_t{2});
  CHECK_EQ(bodies[0], bodies[1]);
  const Json::Value parsed = StubAmplitude::parseJson(bodies[1]);
  CHECK_EQ(parsed["events"][0]["insert_id"].asString(), std::string("43ce59fb286068f6dab570bf4feecc28"));
}

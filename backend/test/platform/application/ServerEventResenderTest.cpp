#include "platform/application/ServerEventResender.h"

#include "platform/adapters/amplitude/AmplitudeClient.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/application/WriteObservation.h"
#include "test/platform/adapters/amplitude/StubAmplitude.h"
#include "test/testing.h"

#include <chrono>
#include <condition_variable>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <set>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

using namespace wm;
using wm::test::StubAmplitude;

namespace {
struct FakeServerEventStore : ServerEventStore {
  std::vector<ServerEvent> rows;
  std::set<std::string> forwarded;
  bool readFails = false;
  bool markFails = false;
  std::chrono::seconds lastMinAge{0};
  int lastLimit = 0;

  std::vector<ServerEvent> unforwardedServerEvents(std::chrono::seconds minAge, int limit) override {
    lastMinAge = minAge;
    lastLimit = limit;
    if (readFails) throw std::runtime_error("db unavailable secret-user-id");
    std::vector<ServerEvent> out;
    for (const ServerEvent& row : rows) {
      if (forwarded.count(row.event.id)) continue;
      out.push_back(row);
      if (static_cast<int>(out.size()) >= limit) break;
    }
    return out;
  }

  bool markForwarded(const std::string& serverKey) override {
    if (markFails) throw std::runtime_error("mark update failed secret-key");
    return forwarded.insert(serverKey).second;
  }
};

struct FakeForwarder : EventForwarder {
  std::deque<bool> outcomes;
  std::vector<std::string> payloads;
  bool holdCallback = false;
  std::mutex mutex;
  std::condition_variable called;
  std::function<void(bool)> held;

  void forward(const std::string& sessionKey, const std::optional<UserId>& user, const std::vector<FunnelEvent>& events,
               const std::string& idSeed) override {
    payloads.push_back(dump(amplitudeEvents(sessionKey, user, events, idSeed)));
  }

  void forwardWithCallback(const std::string& sessionKey, const std::optional<UserId>& user,
                           const std::vector<FunnelEvent>& events, std::function<void(bool)> onComplete,
                           const std::string& idSeed) override {
    {
      std::lock_guard lock{mutex};
      payloads.push_back(dump(amplitudeEvents(sessionKey, user, events, idSeed)));
      if (holdCallback) {
        held = std::move(onComplete);
        called.notify_all();
        return;
      }
    }
    bool ok = true;
    if (!outcomes.empty()) {
      ok = outcomes.front();
      outcomes.pop_front();
    }
    if (onComplete) onComplete(ok);
  }
};

struct CapturedReports : FailureReporter {
  std::mutex mutex;
  std::vector<std::string> items;
  void report(const std::string& kind, const std::string& where, const std::string& detail) override {
    std::lock_guard lock{mutex};
    items.push_back(kind + " " + where + " " + detail);
  }
  void reportWrite(const std::string& operation, const std::string&, const std::string&, const std::string& outcome,
                   const std::string&, const std::string&) override {
    std::lock_guard lock{mutex};
    items.push_back("write " + operation + " " + outcome);
  }
};

class ResendLines {
public:
  ResendLines() {
    installWriteSink([this](const WriteCompletion& line) {
      if (line.operation != "events.resend") return;
      const char* level = line.severity == WriteSeverity::error  ? "error"
                          : line.severity == WriteSeverity::warn ? "warn"
                          : line.severity == WriteSeverity::info ? "info"
                                                                 : "debug";
      std::string text = line.outcome + "/" + level;
      if (const auto it = line.metadata.find("sent"); it != line.metadata.end()) text += " sent=" + it->second;
      if (const auto it = line.metadata.find("failed"); it != line.metadata.end()) text += " failed=" + it->second;
      std::lock_guard lock{mutex_};
      lines_.push_back(std::move(text));
    });
  }
  ~ResendLines() { installWriteSink({}); }

  std::vector<std::string> taken() {
    std::lock_guard lock{mutex_};
    return std::exchange(lines_, {});
  }

private:
  std::mutex mutex_;
  std::vector<std::string> lines_;
};

ServerEvent sampleUserEvent(const std::string& key) {
  return ServerEvent{"", UserId{"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"},
                     FunnelEvent{"subscription_started", 1796292000000,
                                 R"({"environment":"production","offer_kind":"none","store":"app_store"})", key}};
}

ServerEvent sampleDeviceEvent(const std::string& key) {
  return ServerEvent{"subscription-39091790c683cbb7c60819fca412780e", std::nullopt,
                     FunnelEvent{"subscription_started", 1796472000000,
                                 R"({"environment":"production","offer_kind":"none","store":"app_store"})", key}};
}
}

TEST(server_event_resender_idle_pass_logs_nothing_and_sends_nothing) {
  ResendLines lines;
  FakeServerEventStore store;
  FakeForwarder forwarder;
  CapturedReports reports;
  ServerEventResender resender{store, forwarder, reports, ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};

  const ServerEventResendReport report = resender.pass();

  CHECK_EQ(report.found, 0);
  CHECK_EQ(report.sent, 0);
  CHECK_EQ(report.failed, 0);
  CHECK(forwarder.payloads.empty());
  CHECK(lines.taken().empty());
  CHECK(reports.items.empty());
}

TEST(server_event_resender_delivers_unforwarded_events_marks_them_and_is_idle_next_pass) {
  ResendLines lines;
  FakeServerEventStore store;
  store.rows = {sampleUserEvent("6927e7ab1d4daf287bbe9eaf1cb62da8"),
                sampleDeviceEvent("c232e42479e0a1a2a39f47246943c83b")};
  FakeForwarder forwarder;
  CapturedReports reports;
  ServerEventResender resender{store, forwarder, reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(30), .batchLimit = 25}};

  const ServerEventResendReport first = resender.pass();
  const ServerEventResendReport second = resender.pass();

  CHECK_EQ(store.lastMinAge.count(), std::chrono::seconds(30).count());
  CHECK_EQ(store.lastLimit, 25);
  CHECK_EQ(first.found, 2);
  CHECK_EQ(first.sent, 2);
  CHECK_EQ(first.failed, 0);
  CHECK_EQ(second.found, 0);
  CHECK_EQ(second.sent, 0);
  CHECK_EQ(second.failed, 0);
  CHECK_EQ(store.forwarded,
           (std::set<std::string>{"6927e7ab1d4daf287bbe9eaf1cb62da8", "c232e42479e0a1a2a39f47246943c83b"}));
  CHECK_EQ(forwarder.payloads, (std::vector<std::string>{
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"6927e7ab1d4daf287bbe9eaf1cb62da8","time":1796292000000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])",
      R"([{"device_id":"subscription-39091790c683cbb7c60819fca412780e","event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"subscription-39091790c683cbb7c60819fca412780e:c232e42479e0a1a2a39f47246943c83b","time":1796472000000}])"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"ok/info sent=2 failed=0"}));
  CHECK(reports.items.empty());
}

TEST(server_event_resender_stops_early_on_consecutive_failures_and_throttles_sustained_reports) {
  ResendLines lines;
  FakeServerEventStore store;
  store.rows = {sampleUserEvent("k1"), sampleUserEvent("k2"), sampleUserEvent("k3"), sampleUserEvent("k4")};
  FakeForwarder forwarder;
  CapturedReports reports;
  auto clockNow = std::chrono::steady_clock::now();
  ServerEventResender resender{store, forwarder, reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0),
                                                       .maxConsecutiveFailures = 2,
                                                       .sustainedFailure = std::chrono::minutes(5),
                                                       .reportWindow = std::chrono::minutes(5)},
                               [&clockNow] { return clockNow; }};

  // Initial outage at t=0: stops after 2 consecutive failures, does not report sustained failure yet.
  forwarder.outcomes = {false, false, false, false};
  const ServerEventResendReport p1 = resender.pass();
  CHECK_EQ(p1.found, 4);
  CHECK_EQ(p1.sent, 0);
  CHECK_EQ(p1.failed, 2);
  CHECK(reports.items.empty());

  // Still failing at t=6m: crosses sustainedFailure threshold -> reports once.
  clockNow += std::chrono::minutes(6);
  forwarder.outcomes = {true, false, false};
  const ServerEventResendReport p2 = resender.pass();
  CHECK_EQ(p2.sent, 1);
  CHECK_EQ(p2.failed, 2);
  CHECK_EQ(reports.items, (std::vector<std::string>{"platform events.resend.failed failed=2"}));

  // Still failing at t=7m (inside reportWindow): throttled, no second Issue.
  clockNow += std::chrono::minutes(1);
  forwarder.outcomes = {false, false};
  resender.pass();
  CHECK_EQ(reports.items.size(), std::size_t{1});

  // Recovery at t=12m: all remaining rows succeed, resetting sustained-failure tracking.
  clockNow += std::chrono::minutes(5);
  forwarder.outcomes = {true, true, true};
  const ServerEventResendReport p4 = resender.pass();
  CHECK_EQ(p4.found, 3);
  CHECK_EQ(p4.sent, 3);
  CHECK_EQ(p4.failed, 0);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{
      "unavailable/warn sent=0 failed=2", "partial/warn sent=1 failed=2",
      "unavailable/warn sent=0 failed=2", "ok/info sent=3 failed=0"}));
  CHECK_EQ(reports.items.size(), std::size_t{1});
}

TEST(server_event_resender_reports_storage_failures_without_leaking_event_or_user_data) {
  ResendLines lines;
  FakeServerEventStore store;
  store.rows = {sampleUserEvent("k1")};
  store.readFails = true;
  FakeForwarder forwarder;
  CapturedReports reports;
  ServerEventResender resender{store, forwarder, reports, ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};

  resender.pass();
  store.readFails = false;
  store.markFails = true;
  resender.pass();

  CHECK_EQ(lines.taken(), (std::vector<std::string>{"failed/error", "failed/error"}));
  CHECK_EQ(reports.items, (std::vector<std::string>{"write events.resend failed", "write events.resend failed"}));
}

TEST(server_event_resender_stop_cancels_in_flight_delivery_promptly_and_tolerates_late_callback) {
  FakeServerEventStore store;
  store.rows = {sampleUserEvent("k1")};
  FakeForwarder forwarder;
  forwarder.holdCallback = true;
  CapturedReports reports;
  std::function<void(bool)> lateCallback;
  {
    ServerEventResender resender{store, forwarder, reports,
                                 ServerEventResendTiming{.firstWait = std::chrono::milliseconds(1),
                                                         .period = std::chrono::seconds(60),
                                                         .minAge = std::chrono::seconds(0)}};
    resender.start();
    {
      std::unique_lock lock{forwarder.mutex};
      REQUIRE(forwarder.called.wait_for(lock, std::chrono::seconds(2), [&] { return static_cast<bool>(forwarder.held); }));
      lateCallback = std::move(forwarder.held);
    }
    const auto beforeStop = std::chrono::steady_clock::now();
    resender.stop();
    const auto elapsed = std::chrono::steady_clock::now() - beforeStop;
    CHECK(elapsed < std::chrono::seconds(1));
  }
  // Firing the callback after ServerEventResender is destroyed must not crash or touch store.
  lateCallback(true);
  CHECK(store.forwarded.empty());
}

TEST(server_event_resender_over_loopback_amplitude_retries_after_outage_with_identical_insert_id) {
  StubAmplitude server{{StubAmplitude::reply(503, "{}"), StubAmplitude::reply(200)}};
  auto reports = std::make_shared<CapturedReports>();
  AmplitudeClient amplitude{"test-key", server.url(), reports, AmplitudeTiming{1, 0.01, 2.0}};
  FakeServerEventStore store;
  store.rows = {sampleUserEvent("6927e7ab1d4daf287bbe9eaf1cb62da8")};
  ServerEventResender resender{store, amplitude, *reports, ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};

  const ServerEventResendReport failedPass = resender.pass();
  CHECK_EQ(failedPass.sent, 0);
  CHECK_EQ(failedPass.failed, 1);
  CHECK(store.forwarded.empty());

  const ServerEventResendReport recoveredPass = resender.pass();
  CHECK_EQ(recoveredPass.sent, 1);
  CHECK_EQ(recoveredPass.failed, 0);
  CHECK_EQ(store.forwarded, (std::set<std::string>{"6927e7ab1d4daf287bbe9eaf1cb62da8"}));

  const std::vector<std::string> bodies = server.bodies();
  REQUIRE_EQ(bodies.size(), std::size_t{2});
  CHECK_EQ(bodies[0], bodies[1]);
}

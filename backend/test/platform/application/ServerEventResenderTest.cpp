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
#include <map>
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
  struct StoredRow {
    ServerEvent event;
    int attempts = 0;
    std::chrono::steady_clock::time_point dueAt{};
  };

  std::vector<StoredRow> rows;
  std::set<std::string> forwarded;
  std::map<std::string, std::vector<std::chrono::seconds>> backoffs;
  std::chrono::steady_clock::time_point now{};
  bool readFails = false;
  bool markFails = false;
  bool backoffFails = false;
  std::chrono::seconds lastMinAge{0};
  int lastLimit = 0;

  void add(ServerEvent event) { rows.push_back(StoredRow{std::move(event), 0, {}}); }

  std::vector<PendingServerEvent> unforwardedServerEvents(std::chrono::seconds minAge, int limit) override {
    lastMinAge = minAge;
    lastLimit = limit;
    if (readFails) throw std::runtime_error("db unavailable secret-user-id");
    std::vector<PendingServerEvent> out;
    for (const StoredRow& row : rows) {
      if (forwarded.count(row.event.event.id)) continue;
      if (row.dueAt > now) continue;
      out.push_back(PendingServerEvent{row.event, row.attempts});
      if (static_cast<int>(out.size()) >= limit) break;
    }
    return out;
  }

  bool markForwarded(const std::string& serverKey) override {
    if (markFails) throw std::runtime_error("mark update failed secret-key");
    return forwarded.insert(serverKey).second;
  }

  void backoffForward(const std::string& serverKey, std::chrono::seconds delay) override {
    if (backoffFails) throw std::runtime_error("backoff update failed secret-key");
    backoffs[serverKey].push_back(delay);
    for (StoredRow& row : rows) {
      if (row.event.event.id != serverKey) continue;
      ++row.attempts;
      row.dueAt = now + delay;
    }
  }
};

struct FakeForwarder : EventForwarder {
  std::deque<ForwardOutcome> outcomes;
  std::vector<std::string> payloads;
  bool holdCallback = false;
  std::mutex mutex;
  std::condition_variable called;
  std::function<void(ForwardOutcome)> held;

  void forward(const std::string& sessionKey, const std::optional<UserId>& user, const std::vector<FunnelEvent>& events,
               const std::string& idSeed) override {
    payloads.push_back(dump(amplitudeEvents(sessionKey, user, events, idSeed)));
  }

  void forwardWithCallback(const std::string& sessionKey, const std::optional<UserId>& user,
                           const std::vector<FunnelEvent>& events, std::function<void(ForwardOutcome)> onComplete,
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
    ForwardOutcome outcome = ForwardOutcome::Delivered;
    if (!outcomes.empty()) {
      outcome = outcomes.front();
      outcomes.pop_front();
    }
    if (onComplete) onComplete(outcome);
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
      if (const auto it = line.metadata.find("rejected"); it != line.metadata.end()) text += " rejected=" + it->second;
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
  CHECK_EQ(report.rejected, 0);
  CHECK(forwarder.payloads.empty());
  CHECK(lines.taken().empty());
  CHECK(reports.items.empty());
}

TEST(server_event_resender_delivers_unforwarded_events_marks_them_and_is_idle_next_pass) {
  ResendLines lines;
  FakeServerEventStore store;
  store.add(sampleUserEvent("6927e7ab1d4daf287bbe9eaf1cb62da8"));
  store.add(sampleDeviceEvent("c232e42479e0a1a2a39f47246943c83b"));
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
  CHECK_EQ(first.rejected, 0);
  CHECK_EQ(second.found, 0);
  CHECK_EQ(second.sent, 0);
  CHECK_EQ(second.failed, 0);
  CHECK_EQ(store.forwarded,
           (std::set<std::string>{"6927e7ab1d4daf287bbe9eaf1cb62da8", "c232e42479e0a1a2a39f47246943c83b"}));
  CHECK_EQ(forwarder.payloads, (std::vector<std::string>{
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"6927e7ab1d4daf287bbe9eaf1cb62da8","time":1796292000000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])",
      R"([{"device_id":"subscription-39091790c683cbb7c60819fca412780e","event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"subscription-39091790c683cbb7c60819fca412780e:c232e42479e0a1a2a39f47246943c83b","time":1796472000000}])"}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"ok/info sent=2 failed=0 rejected=0"}));
  CHECK(reports.items.empty());
}

TEST(server_event_resender_stops_early_on_transient_failures_backs_off_and_throttles_sustained_reports) {
  ResendLines lines;
  FakeServerEventStore store;
  store.now = std::chrono::steady_clock::now();
  store.add(sampleUserEvent("k1"));
  store.add(sampleUserEvent("k2"));
  store.add(sampleUserEvent("k3"));
  store.add(sampleUserEvent("k4"));
  FakeForwarder forwarder;
  CapturedReports reports;
  ServerEventResender resender{store, forwarder, reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0),
                                                       .maxConsecutiveFailures = 2,
                                                       .transientBackoffBase = std::chrono::minutes(2),
                                                       .transientBackoffMax = std::chrono::hours(1),
                                                       .sustainedFailure = std::chrono::minutes(5),
                                                       .reportWindow = std::chrono::minutes(5)},
                               [&store] { return store.now; }};

  // t=0: k1 and k2 fail transiently -> circuit breaker stops pass after 2, both back off 2m.
  forwarder.outcomes = {ForwardOutcome::TransientFailure, ForwardOutcome::TransientFailure};
  const ServerEventResendReport p1 = resender.pass();
  CHECK_EQ(p1.found, 4);
  CHECK_EQ(p1.sent, 0);
  CHECK_EQ(p1.failed, 2);
  CHECK_EQ(store.backoffs.at("k1"), (std::vector<std::chrono::seconds>{std::chrono::minutes(2)}));
  CHECK_EQ(store.backoffs.at("k2"), (std::vector<std::chrono::seconds>{std::chrono::minutes(2)}));
  CHECK(reports.items.empty());

  // t=1m: k1/k2 are backed off; k3/k4 are due and fail transiently too.
  store.now += std::chrono::minutes(1);
  forwarder.outcomes = {ForwardOutcome::TransientFailure, ForwardOutcome::TransientFailure};
  resender.pass();
  CHECK(reports.items.empty());

  // t=2m: all 4 rows backed off until t=2m/3m; at t=2m-1s nothing is due (quiet pass must NOT reset outage streak!).
  store.now += std::chrono::seconds(59);
  CHECK_EQ(resender.pass().found, 0);

  // t=6m: all 4 rows are due again; k1 succeeds, k2 & k3 fail -> crosses 5m sustainedFailure -> reports once.
  store.now += std::chrono::minutes(4);
  forwarder.outcomes = {ForwardOutcome::Delivered, ForwardOutcome::TransientFailure, ForwardOutcome::TransientFailure};
  const ServerEventResendReport p4 = resender.pass();
  CHECK_EQ(p4.sent, 1);
  CHECK_EQ(p4.failed, 2);
  CHECK_EQ(store.backoffs.at("k2"),
           (std::vector<std::chrono::seconds>{std::chrono::minutes(2), std::chrono::minutes(4)}));
  CHECK_EQ(reports.items, (std::vector<std::string>{"platform events.resend.failed failed=2"}));

  // t=12m: all remaining rows succeed, resetting sustained-failure tracking.
  store.now += std::chrono::minutes(6);
  forwarder.outcomes = {ForwardOutcome::Delivered, ForwardOutcome::Delivered, ForwardOutcome::Delivered};
  const ServerEventResendReport p5 = resender.pass();
  CHECK_EQ(p5.found, 3);
  CHECK_EQ(p5.sent, 3);
  CHECK_EQ(p5.failed, 0);
  CHECK_EQ(lines.taken(), (std::vector<std::string>{
      "unavailable/warn sent=0 failed=2 rejected=0", "unavailable/warn sent=0 failed=2 rejected=0",
      "partial/warn sent=1 failed=2 rejected=0", "ok/info sent=3 failed=0 rejected=0"}));
  CHECK_EQ(reports.items.size(), std::size_t{1});
}

TEST(server_event_resender_4xx_rejected_rows_back_off_without_blocking_newer_healthy_events) {
  ResendLines lines;
  FakeServerEventStore store;
  store.now = std::chrono::steady_clock::now();
  store.add(sampleUserEvent("bad-1"));
  store.add(sampleUserEvent("bad-2"));
  store.add(sampleUserEvent("bad-3"));
  store.add(sampleUserEvent("bad-4"));
  store.add(sampleUserEvent("good-5"));
  FakeForwarder forwarder;
  CapturedReports reports;
  ServerEventResender resender{store, forwarder, reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0),
                                                       .maxConsecutiveFailures = 2,
                                                       .rejectedBackoffBase = std::chrono::hours(1),
                                                       .rejectedBackoffMax = std::chrono::hours(24),
                                                       .rejectedReportWindow = std::chrono::hours(1)},
                               [&store] { return store.now; }};

  // Even 4 consecutive 4xx rejections (past maxConsecutiveFailures=2) do NOT trip the breaker: good-5 delivers in
  // the very same pass, and bad-1..4 stay unforwarded with a 1h backoff.
  forwarder.outcomes = {ForwardOutcome::Rejected, ForwardOutcome::Rejected, ForwardOutcome::Rejected,
                        ForwardOutcome::Rejected, ForwardOutcome::Delivered};
  const ServerEventResendReport first = resender.pass();

  CHECK_EQ(first.found, 5);
  CHECK_EQ(first.sent, 1);
  CHECK_EQ(first.failed, 0);
  CHECK_EQ(first.rejected, 4);
  CHECK_EQ(store.forwarded, (std::set<std::string>{"good-5"}));
  CHECK_EQ(store.backoffs.at("bad-1"), (std::vector<std::chrono::seconds>{std::chrono::hours(1)}));
  CHECK_EQ(reports.items, (std::vector<std::string>{"platform events.resend.rejected rejected=4"}));

  // 1 minute later a new healthy event arrives: bad-1..4 are still backed off, so only good-6 is tried and delivered.
  store.now += std::chrono::minutes(1);
  store.add(sampleUserEvent("good-6"));
  forwarder.outcomes = {ForwardOutcome::Delivered};
  const ServerEventResendReport second = resender.pass();
  CHECK_EQ(second.found, 1);
  CHECK_EQ(second.sent, 1);
  CHECK_EQ(second.rejected, 0);
  CHECK_EQ(store.forwarded, (std::set<std::string>{"good-5", "good-6"}));

  // 2 hours later bad-1..4 are due again; rejecting again doubles their backoff to 2h.
  store.now += std::chrono::hours(2);
  forwarder.outcomes = {ForwardOutcome::Rejected, ForwardOutcome::Rejected, ForwardOutcome::Rejected,
                        ForwardOutcome::Rejected};
  const ServerEventResendReport third = resender.pass();
  CHECK_EQ(third.rejected, 4);
  CHECK_EQ(store.backoffs.at("bad-1"),
           (std::vector<std::chrono::seconds>{std::chrono::hours(1), std::chrono::hours(2)}));
  CHECK_EQ(lines.taken(), (std::vector<std::string>{
      "partial/warn sent=1 failed=0 rejected=4", "ok/info sent=1 failed=0 rejected=0",
      "rejected/warn sent=0 failed=0 rejected=4"}));
}

TEST(server_event_resender_reports_storage_failures_without_leaking_event_or_user_data) {
  ResendLines lines;
  FakeServerEventStore store;
  store.add(sampleUserEvent("k1"));
  store.readFails = true;
  FakeForwarder forwarder;
  CapturedReports reports;
  ServerEventResender resender{store, forwarder, reports, ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};

  resender.pass();
  store.readFails = false;
  store.markFails = true;
  resender.pass();
  store.markFails = false;
  store.backoffFails = true;
  forwarder.outcomes = {ForwardOutcome::TransientFailure};
  resender.pass();

  CHECK_EQ(lines.taken(), (std::vector<std::string>{"failed/error", "failed/error", "failed/error"}));
  CHECK_EQ(reports.items, (std::vector<std::string>{"write events.resend failed", "write events.resend failed",
                                                    "write events.resend failed"}));
}

TEST(server_event_resender_stop_cancels_in_flight_delivery_promptly_and_tolerates_late_callback) {
  FakeServerEventStore store;
  store.add(sampleUserEvent("k1"));
  FakeForwarder forwarder;
  forwarder.holdCallback = true;
  CapturedReports reports;
  std::function<void(ForwardOutcome)> lateCallback;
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
  lateCallback(ForwardOutcome::Delivered);
  CHECK(store.forwarded.empty());
}

TEST(server_event_resender_over_loopback_amplitude_handles_400_without_blocking_healthy_row_and_retries_503) {
  StubAmplitude server{{StubAmplitude::reply(400, R"({"error":"bad"})"), StubAmplitude::reply(200),
                        StubAmplitude::reply(503, "{}"), StubAmplitude::reply(200)}};
  auto reports = std::make_shared<CapturedReports>();
  AmplitudeClient amplitude{"test-key", server.url(), reports, AmplitudeTiming{1, 0.01, 2.0}};
  FakeServerEventStore store;
  store.now = std::chrono::steady_clock::now();
  store.add(sampleUserEvent("bad-400"));
  store.add(sampleUserEvent("good-200"));
  store.add(sampleUserEvent("retry-503"));
  ServerEventResender resender{store, amplitude, *reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0),
                                                       .transientBackoffBase = std::chrono::seconds(10)}};

  // Pass 1: bad-400 rejected (backed off 1h), good-200 delivered in the SAME pass, retry-503 fails transiently (10s).
  const ServerEventResendReport pass1 = resender.pass();
  CHECK_EQ(pass1.found, 3);
  CHECK_EQ(pass1.sent, 1);
  CHECK_EQ(pass1.failed, 1);
  CHECK_EQ(pass1.rejected, 1);
  CHECK_EQ(store.forwarded, (std::set<std::string>{"good-200"}));

  // Pass 2 after 15s: bad-400 is still backed off; retry-503 is due and succeeds with identical payload.
  store.now += std::chrono::seconds(15);
  const ServerEventResendReport pass2 = resender.pass();
  CHECK_EQ(pass2.found, 1);
  CHECK_EQ(pass2.sent, 1);
  CHECK_EQ(pass2.failed, 0);
  CHECK_EQ(pass2.rejected, 0);
  CHECK_EQ(store.forwarded, (std::set<std::string>{"good-200", "retry-503"}));

  const std::vector<std::string> bodies = server.bodies();
  REQUIRE_EQ(bodies.size(), std::size_t{4});
  CHECK_EQ(bodies[2], bodies[3]);
}

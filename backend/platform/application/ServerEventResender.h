#pragma once

#include "platform/application/FailureWindow.h"
#include "platform/ports/EventRepository.h"
#include "platform/ports/FailureReporter.h"

#include <chrono>
#include <condition_variable>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <thread>

namespace wm {

struct ServerEventResendTiming {
  std::chrono::milliseconds firstWait = std::chrono::seconds(30);
  std::chrono::milliseconds period = std::chrono::seconds(60);
  std::chrono::seconds minAge = std::chrono::seconds(30);
  int batchLimit = 50;
  int maxConsecutiveFailures = 3;
  std::chrono::milliseconds sustainedFailure = std::chrono::minutes(5);
  std::chrono::milliseconds reportWindow = std::chrono::minutes(5);
};

struct ServerEventResendReport {
  int found = 0;
  int sent = 0;
  int failed = 0;
};

// Periodically resends server-origin events stored in `events` whose delivery to Amplitude was never confirmed
// (`server_key IS NOT NULL AND forwarded_at IS NULL`), using the exact same `insert_id` so Amplitude deduplicates.
// Runs only while Amplitude is configured; stops promptly on shutdown without waiting on a stalled HTTP call.
class ServerEventResender {
public:
  using Now = std::function<std::chrono::steady_clock::time_point()>;

  ServerEventResender(ServerEventStore& store, EventForwarder& forwarder, FailureReporter& failures,
                      ServerEventResendTiming timing = {},
                      Now now = [] { return std::chrono::steady_clock::now(); });
  ~ServerEventResender() { stop(); }
  ServerEventResender(const ServerEventResender&) = delete;
  ServerEventResender& operator=(const ServerEventResender&) = delete;

  void start();
  void stop();

  // Resends up to `batchLimit` unforwarded server events at least `minAge` old, marking each confirmed row forwarded.
  ServerEventResendReport pass();

private:
  struct WaitState {
    std::mutex mutex;
    std::condition_variable done;
    std::optional<bool> delivered;
    bool cancelled = false;
  };

  void run();
  std::optional<bool> deliverOne(const ServerEvent& event);
  void watchForSustainedFailure(int failed);

  ServerEventStore& store_;
  EventForwarder& forwarder_;
  FailureReporter& failures_;
  const ServerEventResendTiming timing_;
  const Now now_;
  FailureWindow sustainedFailures_;
  std::optional<std::chrono::steady_clock::time_point> firstFailedAt_;

  std::mutex mutex_;
  std::condition_variable wake_;
  bool stopping_ = false;
  std::shared_ptr<WaitState> inFlight_;
  std::thread thread_;
};

}

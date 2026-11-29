#pragma once

#include <atomic>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <vector>

#include "platform/domain/Ids.h"
#include "platform/ports/EventRepository.h"
#include "platform/ports/FailureReporter.h"

#include <json/json.h>
#include <trantor/net/EventLoopThread.h>

namespace wm {

Json::Value amplitudeEvents(const std::string& sessionKey, const std::optional<UserId>& user,
                            const std::vector<FunnelEvent>& events, const std::string& idSeed = "");

struct AmplitudeTiming {
  int attempts = 3;
  double retryBaseSeconds = 1.0;
  double timeoutSeconds = 10.0;
};

// Forwards each stored event to Amplitude's HTTP V2 API over a private event-loop thread, so its
// caller never blocks. The session key is the device_id and the attributed user (nullopt for a
// ghost) is the user_id. An empty API key makes every forward a no-op. Transient delivery failures
// retry up to three attempts, then report an Issue. The host defaults to US ingestion — pass
// api.eu.amplitude.com for an EU-region project, since the wrong region silently drops events.
class AmplitudeClient : public EventForwarder {
public:
  ~AmplitudeClient() { stop(); }
  void stop() {
    std::call_once(stopped_, [this] {
      stopping_.store(true);
      loop_.run();
      auto* loop = loop_.getLoop();
      loop->queueInLoop([loop] { loop->quit(); });
      loop_.wait();
    });
  }

  explicit AmplitudeClient(std::string apiKey, std::string host = "api2.amplitude.com",
                           std::shared_ptr<FailureReporter> failures = nullptr,
                           AmplitudeTiming timing = {});

  bool configured() const { return !apiKey_.empty(); }

  // `idSeed` disambiguates the dedupe key. Amplitude drops two events sharing an insert_id, built
  // from device_id + time + name + index — so server-side events that all share one device_id would
  // collide within a millisecond. Empty keeps the original key exactly.
  void forward(const std::string& sessionKey, const std::optional<UserId>& user,
               const std::vector<FunnelEvent>& events, const std::string& idSeed = "") override;
  void forwardWithCallback(const std::string& sessionKey, const std::optional<UserId>& user,
                           const std::vector<FunnelEvent>& events,
                           std::function<void(ForwardOutcome)> onComplete,
                           const std::string& idSeed = "") override;

private:
  std::string apiKey_;
  std::string host_;
  std::shared_ptr<FailureReporter> failures_;
  AmplitudeTiming timing_;
  std::atomic<bool> stopping_{false};
  std::once_flag stopped_;
  trantor::EventLoopThread loop_;
};

}

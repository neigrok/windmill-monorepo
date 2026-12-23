#pragma once

#include "platform/application/Heartbeat.h"
#include "platform/domain/ProductService.h"
#include "platform/ports/Clock.h"
#include "platform/product_services/CallAttempts.h"
#include "platform/product_services/OwedCalls.h"

#include <atomic>
#include <memory>
#include <set>
#include <string>

namespace wm::product_services {

// The one worker of the calls owed to one product service (roadmap-service.md §8.5, journal-service.md §8.4), from start,
// so a call owed before a restart is called after it. Each service has a sweep of its own, so one that does not answer
// never holds up another's calls. It runs the lanes the service takes calls of, each on a thread of its own: the prompt
// lane's names, answers and revocations, 2 s each, never wait behind the plant lane's 5 s or the erasure lane's 30 s.
// Each second a lane takes up to kPerPass of its due calls, earliest first, and attempts each over the version it read: a
// claim lost to another backend or a sign-in is skipped. A call of a kind this backend does not call on the service is
// left for the backend that owes it, its kind reported once.
class CallSweep {
public:
  CallSweep(ProductService service, OwedCalls& calls, CallAttempts& attempts, Clock& clock);

  void start();
  // No pass takes a call after it; the call in flight runs on.
  void close();
  // Closed, then every lane joined after its call in flight.
  void stop();

  // Every due call of `lane` attempted once: what the lane's heartbeat repeats and a test drives. A store that fails ends
  // the pass, in one line naming why; the call it held is due again once its lease ends.
  void pass(Lane lane);

  static constexpr int kPerPass = 20;
  static constexpr double kPeriodSeconds = 1;

private:
  ProductService service_;
  OwedCalls& calls_;
  CallAttempts& attempts_;
  Clock& clock_;
  std::atomic<bool> stopping_{false};
  // The kinds this backend does not call that it reported, each once: only the prompt lane reads and writes it.
  std::set<std::string> reportedKinds_;
  // Last, so they destruct first — the rule Heartbeat asks of its callers.
  Heartbeat prompt_;
  // None for a service that takes no plant.
  std::unique_ptr<Heartbeat> plants_;
  Heartbeat erasures_;
};

}

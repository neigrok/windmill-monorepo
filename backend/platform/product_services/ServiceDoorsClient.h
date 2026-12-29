#pragma once

#include "platform/domain/ProductService.h"
#include "platform/product_services/OwedCalls.h"
#include "platform/product_services/ServiceSettings.h"

#include <atomic>
#include <string>

namespace wm::product_services {

// The backend's client of one product service's doors, each exchange bounded whole by its deadline (roadmap-service.md
// §8.5): 2 s, 5 s for a plant, 30 s for an erasure. No line or fault word carries a body, an id or the secret.
class ServiceDoorsClient final : public ServiceDoors, public SignupForkDoor {
public:
  ServiceDoorsClient(ProductService service, const ServiceAddress& address);

  DoorAnswer call(const OwedCall& owed) override;
  DoorAnswer describe(const std::string& source) override;

  // Ends the call in flight at once and answers every later one `stopping`.
  void stop() { stopping_ = true; }

  static constexpr long kConnectMs = 1'000;
  static constexpr long kDescribeDeadlineMs = 2'000;

private:
  // One request to `path` under the service's origin, its body JSON or none, answered within `deadlineMs` whole.
  DoorAnswer send(const char* method, const std::string& path, const std::string& body, long deadlineMs) const;

  ProductService service_;
  std::string url_;
  std::string secret_;
  std::atomic<bool> stopping_{false};
};

}

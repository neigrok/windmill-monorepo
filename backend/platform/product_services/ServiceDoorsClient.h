#pragma once

#include "platform/domain/ProductService.h"
#include "platform/ports/AccountFootprint.h"
#include "platform/product_services/OwedCalls.h"
#include "platform/product_services/ServiceSettings.h"

#include <atomic>
#include <string>

namespace wm::product_services {

// The backend's client of one product service's doors, each exchange bounded whole by its deadline (roadmap-service.md
// §8.5): 2 s, 5 s for a plant, 30 s for an erasure. No line or fault word carries a body, an id or the secret. Its
// footprint and fence doors answer for the service's product in an account's footprint, asked inside a link's request and
// never owed: each throws where the door gave no `200` with an answer, which fails the link, so a footprint that did not
// answer is never read as holding nothing; FootprintUnanswered where it gave no answer at all.
class ServiceDoorsClient final : public ServiceDoors, public SignupForkDoor, public ServiceFootprint {
public:
  ServiceDoorsClient(ProductService service, const ServiceAddress& address);

  DoorAnswer call(const OwedCall& owed) override;
  DoorAnswer describe(const std::string& source) override;
  ProductService service() const override { return service_; }
  bool anyData(const UserId& account) override;
  // One line an ask, `<service> call=fence-account order=<n> answer=<status or fault>
  // outcome=<holds|fenced|unanswered|superseded|failed> <ms>ms`; a `409 fence-superseded` answers superseded.
  FenceAnswer fenceUnlessHolding(const UserId& account, FenceOrder order) override;

  // Ends the call in flight at once and answers every later one `stopping`.
  void stop() { stopping_ = true; }

  static constexpr long kConnectMs = 1'000;
  static constexpr long kFootprintDeadlineMs = 2'000;
  static constexpr long kFenceDeadlineMs = 2'000;
  static constexpr long kDescribeDeadlineMs = 2'000;

private:
  // One request to `path` under the service's origin, its body JSON or none, answered within `deadlineMs` whole.
  DoorAnswer send(const char* method, const std::string& path, const std::string& body, long deadlineMs) const;
  // Whether the account holds anything, read from what the `door` (footprint or fence) answered: only a whole `200` with
  // a boolean `holds` answers, and anything else throws, naming the door and what it answered.
  bool holdsIn(const DoorAnswer& answer, const std::string& door) const;

  ProductService service_;
  std::string url_;
  std::string secret_;
  std::atomic<bool> stopping_{false};
};

}

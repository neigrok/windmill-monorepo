#pragma once

#include "platform/ports/AccountFootprint.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <atomic>
#include <optional>
#include <string>

namespace wm::roadmap_service {

// Where the backend reaches the roadmap service's internal doors, and the secret they ask for (roadmap-service.md §8.5).
// Its presence is the switch: with no roadmap service configured the platform owes it nothing and deletes every
// credential at once.
struct RoadmapServiceAddress {
  std::string url;
  std::string secret;

  // ROADMAP_INTERNAL_URL, an http(s) origin, and ROADMAP_INTERNAL_SECRET, both or neither, set but empty counting as unset.
  // A refusal names the variable, never a value: one without the other, a URL that is no origin, or a secret holding
  // whitespace or a control character.
  static std::optional<RoadmapServiceAddress> from(const char* url, const char* secret);
};

// The backend's client of the roadmap service's doors, each exchange bounded whole by its deadline (§8.5): 2 s, 5 s for a
// plant, 30 s for an erasure. No line or fault word carries a body, an id or the secret. Its footprint and fence doors
// answer for roadmap in an account's footprint, asked inside a link's request and never owed: each throws where the door
// gave no `200` with an answer, which fails the link, so a footprint that did not answer is never read as holding
// nothing; FootprintUnanswered where it gave no answer at all.
class RoadmapDoorsClient final : public RoadmapDoors, public ServiceFootprint {
public:
  explicit RoadmapDoorsClient(const RoadmapServiceAddress& address);

  DoorAnswer call(const OwedRoadmapCall& owed) override;
  DoorAnswer describe(const std::string& source) override;
  bool anyData(const UserId& account) override;
  // One line an ask, `roadmap call=fence-account order=<n> answer=<status or fault>
  // outcome=<holds|fenced|unanswered|superseded|failed> <ms>ms`; a `409 fence-superseded` answers superseded.
  LockedFootprint fenceUnlessHolding(const UserId& account, FenceOrder order) override;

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
  static bool holdsIn(const DoorAnswer& answer, const std::string& door);

  std::string url_;
  std::string secret_;
  std::atomic<bool> stopping_{false};
};

}

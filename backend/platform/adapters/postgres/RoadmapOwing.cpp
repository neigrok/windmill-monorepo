#include "platform/adapters/postgres/RoadmapOwing.h"

#include <stdexcept>

namespace wm {

RoadmapOwing::Ending OwingNothing::credentialsEnded(pqxx::work&, const std::vector<std::string>&) { return Ending::now; }

void OwingNothing::accountNamed(pqxx::work&, const UserId&, const std::string&) {}

void OwingNothing::forkFollowed(pqxx::work&, const UserId&, const std::string&, UnixMs) {}

RoadmapOwing::Erasure OwingNothing::accountEnded(pqxx::work&, const UserId&) { return Erasure::now; }

RoadmapOwing::HeldRelease OwingNothing::fenceAsked(const UserId&, UnixMs) { return NoFence{}; }

void OwingNothing::accountKept(const UserId&, const HeldRelease&) {}

std::optional<AuthRepository::ReleaseMoved> OwingNothing::accountDropped(pqxx::work&, const UserId&,
                                                                         const HeldRelease&) {
  return std::nullopt;
}

std::optional<AuthRepository::ReleaseMoved> OwingNothing::releaseMoved(pqxx::work&, const UserId&, const HeldRelease&) {
  return std::nullopt;
}

AuthRepository::ReleaseMoved OwingNothing::fenceSuperseded(pqxx::work&, const UserId&, const HeldRelease&) {
  throw std::logic_error("no fence is asked with no roadmap service, so none comes back superseded");
}

bool OwingNothing::erasureOwed(pqxx::work&, const UserId&) { return false; }

std::vector<UserId> OwingNothing::erasuresOwed(pqxx::work&) { return {}; }

}

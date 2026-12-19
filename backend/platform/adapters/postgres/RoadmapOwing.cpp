#include "platform/adapters/postgres/RoadmapOwing.h"

namespace wm {

RoadmapOwing::Ending OwingNothing::credentialsEnded(pqxx::work&, const std::vector<std::string>&) { return Ending::now; }

void OwingNothing::accountNamed(pqxx::work&, const UserId&, const std::string&) {}

void OwingNothing::forkFollowed(pqxx::work&, const UserId&, const std::string&, UnixMs) {}

RoadmapOwing::Erasure OwingNothing::accountEnded(pqxx::work&, const UserId&) { return Erasure::now; }

std::optional<RoadmapOwing::FenceRelease> OwingNothing::fenceAsked(const UserId&, UnixMs) { return FenceRelease{}; }

void OwingNothing::accountKept(const UserId&) {}

bool OwingNothing::accountDropped(pqxx::work&, const UserId&, const FenceRelease&) { return true; }

std::vector<UserId> OwingNothing::erasuresOwed(pqxx::work&) { return {}; }

}

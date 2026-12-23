#include "platform/adapters/postgres/ServiceOwing.h"

#include <stdexcept>

namespace wm {

ServiceOwing::Ending OwingNothing::credentialsEnded(pqxx::work&, const std::vector<std::string>&) { return Ending::now; }

void OwingNothing::accountNamed(pqxx::work&, const UserId&, const std::string&) {}

void OwingNothing::forkFollowed(pqxx::work&, const UserId&, const std::string&, UnixMs) {}

void OwingNothing::echoesAnswered(pqxx::work&, const UserId&, const FeatureAnswer&) {}

ServiceOwing::Erasure OwingNothing::accountEnded(pqxx::work&, const UserId&) { return Erasure::now; }

ServiceOwing::HeldReleases OwingNothing::fencesAsked(const UserId&, UnixMs) { return NoFence{}; }

void OwingNothing::accountKept(const UserId&, const HeldReleases&) {}

std::optional<AuthRepository::ReleaseMoved> OwingNothing::accountDropped(pqxx::work&, const UserId&,
                                                                         const HeldReleases&) {
  return std::nullopt;
}

std::optional<AuthRepository::ReleaseMoved> OwingNothing::releaseMoved(pqxx::work&, const UserId&, const HeldReleases&) {
  return std::nullopt;
}

AuthRepository::ReleaseMoved OwingNothing::fenceSuperseded(pqxx::work&, const UserId&, const HeldReleases&,
                                                          ProductService) {
  throw std::logic_error("no fence is asked with no product service, so none comes back superseded");
}

bool OwingNothing::erasureOwed(pqxx::work&, const UserId&) { return false; }

std::vector<UserId> OwingNothing::erasuresOwed(pqxx::work&) { return {}; }

}

#include "platform/adapters/postgres/ServiceOwing.h"

namespace wm {

ServiceOwing::Ending OwingNothing::credentialsEnded(pqxx::work&, const std::vector<std::string>&) { return Ending::now; }

void OwingNothing::accountNamed(pqxx::work&, const UserId&, const std::string&) {}

void OwingNothing::forkFollowed(pqxx::work&, const UserId&, const std::string&, UnixMs) {}

void OwingNothing::echoesAnswered(pqxx::work&, const UserId&, const FeatureAnswer&) {}

ServiceOwing::Erasure OwingNothing::accountEnded(pqxx::work&, const UserId&) { return Erasure::now; }

bool OwingNothing::erasureOwed(pqxx::work&, const UserId&) { return false; }

std::vector<UserId> OwingNothing::erasuresOwed(pqxx::work&) { return {}; }

}

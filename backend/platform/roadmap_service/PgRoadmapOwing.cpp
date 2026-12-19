#include "platform/roadmap_service/PgRoadmapOwing.h"

#include <utility>

namespace wm::roadmap_service {

PgRoadmapOwing::PgRoadmapOwing(std::shared_ptr<PgRoadmapCalls> calls) : calls_(std::move(calls)) {}

RoadmapOwing::Ending PgRoadmapOwing::credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) {
  calls_->oweRevokes(txn, ids);
  return Ending::marked;
}

void PgRoadmapOwing::accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) {
  calls_->owePut(txn, account, name);
}

void PgRoadmapOwing::forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) {
  calls_->owePlant(txn, account, source, static_cast<std::int64_t>(now));
}

RoadmapOwing::Erasure PgRoadmapOwing::accountEnded(pqxx::work& txn, const UserId& account) {
  calls_->oweErasure(txn, account);
  return Erasure::owed;
}

std::vector<UserId> PgRoadmapOwing::erasuresOwed(pqxx::work& txn) { return calls_->erasuresOwed(txn); }

}

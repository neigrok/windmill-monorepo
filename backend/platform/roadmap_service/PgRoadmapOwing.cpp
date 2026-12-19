#include "platform/roadmap_service/PgRoadmapOwing.h"

#include <trantor/utils/Logger.h>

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

std::optional<RoadmapOwing::FenceRelease> PgRoadmapOwing::fenceAsked(const UserId& account, UnixMs now) {
  const std::optional<OwedRoadmapCall> held = calls_->oweHeldRelease(account, static_cast<std::int64_t>(now));
  if (!held) {
    LOG_WARN << "roadmap call=release-fence owed=busy";
    return std::nullopt;
  }

  LOG_INFO << "roadmap call=release-fence owed=held";
  return FenceRelease{held->id, held->version};
}

void PgRoadmapOwing::accountKept(const UserId& account) {
  calls_->oweReleaseNow(account);
  LOG_INFO << "roadmap call=release-fence owed=now";
}

bool PgRoadmapOwing::accountDropped(pqxx::work& txn, const UserId& account, const FenceRelease& release) {
  if (!calls_->removeRelease(txn, release.id, release.version)) {
    LOG_WARN << "roadmap call=release-fence owed=moved";
    return false;
  }

  calls_->oweErasure(txn, account);
  return true;
}

std::vector<UserId> PgRoadmapOwing::erasuresOwed(pqxx::work& txn) { return calls_->erasuresOwed(txn); }

}

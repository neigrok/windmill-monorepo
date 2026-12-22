#include "platform/roadmap_service/PgRoadmapOwing.h"

#include "platform/domain/Overloaded.h"

#include <trantor/utils/Logger.h>

#include <stdexcept>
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

RoadmapOwing::HeldRelease PgRoadmapOwing::fenceAsked(const UserId& account, UnixMs now) {
  const OwedRoadmapCall held = calls_->oweHeldRelease(account, static_cast<std::int64_t>(now));
  const FenceOrder order = held.fenceOrder();

  LOG_INFO << "roadmap call=release-fence owed=held order=" << order.value;
  return FenceRelease{held.id, held.version, order};
}

void PgRoadmapOwing::accountKept(const UserId& account, const HeldRelease& held) {
  std::visit(overloaded{
                 [&](const FenceRelease& release) {
                   calls_->oweReleaseNow(account, release.order);
                   LOG_INFO << "roadmap call=release-fence owed=now order=" << release.order.value;
                 },
                 [](const NoFence&) { throw std::logic_error("a roadmap service owes every fence it asks a release"); },
             },
             held);
}

std::optional<AuthRepository::ReleaseMoved> PgRoadmapOwing::accountDropped(pqxx::work& txn, const UserId& account,
                                                                           const HeldRelease& held) {
  return std::visit(
      overloaded{
          [&](const FenceRelease& release) -> std::optional<AuthRepository::ReleaseMoved> {
            if (!calls_->removeRelease(txn, release.id, release.version)) return releaseMoved(txn, account, held);

            calls_->oweErasure(txn, account);
            return std::nullopt;
          },
          [](const NoFence&) -> std::optional<AuthRepository::ReleaseMoved> {
            throw std::logic_error("a roadmap service owes every fence it asks a release");
          },
      },
      held);
}

AuthRepository::ReleaseMoved PgRoadmapOwing::releaseMoved(pqxx::work& txn, const UserId& account,
                                                          const HeldRelease& held) {
  return std::visit(
      overloaded{
          [&](const FenceRelease& release) -> AuthRepository::ReleaseMoved {
            const std::optional<OwedRoadmapCall> owed = calls_->owedRelease(txn, account);
            const std::string order = " order=" + std::to_string(release.order.value);

            if (!owed || owed->id != release.id) {
              LOG_WARN << "roadmap call=release-fence owed=answered" << order;
              return AuthRepository::ReleaseAnswered{};
            }

            const FenceOrder owedOrder = owed->fenceOrder();
            if (owedOrder.value > release.order.value) {
              LOG_WARN << "roadmap call=release-fence owed=overtaken" << order << " by=" << owedOrder.value;
              return AuthRepository::OvertakenByLink{owedOrder};
            }

            if (owed->version != release.version) {
              LOG_WARN << "roadmap call=release-fence owed=outlasted" << order
                       << " hold=" << OwedRoadmapCall::kFenceHoldMs << "ms";
              return AuthRepository::HoldOutlasted{OwedRoadmapCall::kFenceHoldMs};
            }

            LOG_ERROR << "roadmap call=release-fence owed=unmoved" << order;
            throw std::runtime_error("the roadmap service keeps a fence of the account at order " +
                                     std::to_string(release.order.value) +
                                     " or above, though no link here owed its release since: roadmap_fence_orders is "
                                     "behind the service's orders (RUNNING.md, restoring a database)");
          },
          [](const NoFence&) -> AuthRepository::ReleaseMoved {
            throw std::logic_error("a roadmap service owes every fence it asks a release");
          },
      },
      held);
}

std::vector<UserId> PgRoadmapOwing::erasuresOwed(pqxx::work& txn) { return calls_->erasuresOwed(txn); }

}

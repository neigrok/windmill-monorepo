#include "platform/roadmap_service/PgRoadmapOwing.h"

#include "platform/domain/Overloaded.h"

#include <trantor/utils/Logger.h>

#include <stdexcept>
#include <utility>

namespace wm::roadmap_service {

namespace {
// The release a link asked its fence under: one that owes none, its account's erasure owed, asks no fence.
const RoadmapOwing::FenceRelease& askedRelease(const RoadmapOwing::HeldRelease& held) {
  return std::visit(overloaded{
                        [](const RoadmapOwing::FenceRelease& release) -> const RoadmapOwing::FenceRelease& {
                          return release;
                        },
                        [](const RoadmapOwing::NoFence&) -> const RoadmapOwing::FenceRelease& {
                          throw std::logic_error("a link that owes no release asked a fence");
                        },
                    },
                    held);
}
}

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
  const std::optional<OwedRoadmapCall> held = calls_->oweHeldRelease(account, static_cast<std::int64_t>(now));
  if (!held) {
    LOG_INFO << "roadmap call=release-fence owed=none erasure=owed";
    return NoFence{};
  }

  const FenceOrder order = held->fenceOrder();
  LOG_INFO << "roadmap call=release-fence owed=held order=" << order.value;
  return FenceRelease{held->id, held->version, order};
}

void PgRoadmapOwing::accountKept(const UserId& account, const HeldRelease& held) {
  std::visit(overloaded{
                 [&](const FenceRelease& release) {
                   if (!calls_->oweReleaseNow(account, release.order)) return;
                   LOG_INFO << "roadmap call=release-fence owed=now order=" << release.order.value;
                 },
                 // The account's erasure is owed, and it ends the account's fence.
                 [](const NoFence&) {},
             },
             held);
}

std::optional<AuthRepository::ReleaseMoved> PgRoadmapOwing::accountDropped(pqxx::work& txn, const UserId& account,
                                                                           const HeldRelease& held) {
  const FenceRelease& release = askedRelease(held);
  if (calls_->removeRelease(txn, account, release.id, release.version)) {
    calls_->oweErasure(txn, account);
    return std::nullopt;
  }

  const std::optional<AuthRepository::ReleaseMoved> moved = releaseMoved(txn, account, held);
  if (!moved) throw std::logic_error("a release that would not go at the version its link owed it reads as unmoved");
  return moved;
}

std::optional<AuthRepository::ReleaseMoved> PgRoadmapOwing::releaseMoved(pqxx::work& txn, const UserId& account,
                                                                         const HeldRelease& held) {
  if (calls_->erasureOwed(txn, account)) {
    LOG_WARN << "roadmap call=release-fence owed=erasure";
    return AuthRepository::ErasureOwed{};
  }

  return std::visit(
      overloaded{
          [&](const FenceRelease& release) -> std::optional<AuthRepository::ReleaseMoved> {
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

            return std::nullopt;
          },
          [](const NoFence&) -> std::optional<AuthRepository::ReleaseMoved> {
            throw std::logic_error("the erasure owed when the link owed no release went while the link held the row");
          },
      },
      held);
}

AuthRepository::ReleaseMoved PgRoadmapOwing::fenceSuperseded(pqxx::work& txn, const UserId& account,
                                                             const HeldRelease& held) {
  if (const std::optional<AuthRepository::ReleaseMoved> moved = releaseMoved(txn, account, held)) return *moved;

  const FenceRelease& release = askedRelease(held);
  LOG_ERROR << "roadmap call=release-fence owed=unmoved order=" << release.order.value;
  throw std::runtime_error("the roadmap service keeps a fence of the account at order " +
                           std::to_string(release.order.value) +
                           " or above, though no link here owed its release since: roadmap_fence_orders is behind the "
                           "service's orders (RUNNING.md, restoring a database)");
}

std::vector<UserId> PgRoadmapOwing::erasuresOwed(pqxx::work& txn) { return calls_->erasuresOwed(txn); }

}

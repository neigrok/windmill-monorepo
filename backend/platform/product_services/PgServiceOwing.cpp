#include "platform/product_services/PgServiceOwing.h"

#include "platform/domain/Overloaded.h"

#include <trantor/utils/Logger.h>

#include <stdexcept>
#include <utility>

namespace wm::product_services {

namespace {
// The releases a link asked its fences under: one that owes none, its account's erasure owed, asks no fence.
const ServiceOwing::FenceReleases& askedReleases(const ServiceOwing::HeldReleases& held) {
  return std::visit(overloaded{
                        [](const ServiceOwing::FenceReleases& releases) -> const ServiceOwing::FenceReleases& {
                          return releases;
                        },
                        [](const ServiceOwing::NoFence&) -> const ServiceOwing::FenceReleases& {
                          throw std::logic_error("a link that owes no release asked a fence");
                        },
                    },
                    held);
}

std::string releaseLine(const std::string& service, const std::string& outcome) {
  return service + " call=release-fence " + outcome;
}
}

PgServiceOwing::PgServiceOwing(std::shared_ptr<PgOwedCalls> calls) : calls_(std::move(calls)) {}

ServiceOwing::Ending PgServiceOwing::credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) {
  calls_->oweRevokes(txn, ids);
  return Ending::marked;
}

void PgServiceOwing::accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) {
  calls_->owePut(txn, account, name);
}

void PgServiceOwing::forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) {
  calls_->owePlant(txn, account, source, static_cast<std::int64_t>(now));
}

void PgServiceOwing::echoesAnswered(pqxx::work& txn, const UserId& account, const FeatureAnswer& answer) {
  calls_->oweEchoes(txn, account, answer.answer == AiAnswer::on, answer.answeredAtMs);
}

ServiceOwing::Erasure PgServiceOwing::accountEnded(pqxx::work& txn, const UserId& account) {
  calls_->oweErasure(txn, account);
  return Erasure::owed;
}

ServiceOwing::HeldReleases PgServiceOwing::fencesAsked(const UserId& account, UnixMs now) {
  const std::vector<OwedCall> held = calls_->oweHeldReleases(account, static_cast<std::int64_t>(now));
  if (held.empty()) {
    LOG_INFO << releaseLine(everyService(), "owed=none erasure=owed");
    return NoFence{};
  }

  FenceReleases releases{held.front().fenceOrder(), {}};
  for (const OwedCall& release : held) {
    LOG_INFO << releaseLine(productServiceName(release.service),
                            "owed=held order=" + std::to_string(releases.order.value));
    releases.each.push_back(FenceRelease{release.service, release.id, release.version});
  }
  return releases;
}

void PgServiceOwing::accountKept(const UserId& account, const HeldReleases& held) {
  std::visit(overloaded{
                 [&](const FenceReleases& releases) {
                   for (const ProductService service : calls_->oweReleasesNow(account, releases.order))
                     LOG_INFO << releaseLine(productServiceName(service),
                                             "owed=now order=" + std::to_string(releases.order.value));
                 },
                 // The account's erasure is owed, and it ends the account's fences.
                 [](const NoFence&) {},
             },
             held);
}

std::optional<AuthRepository::ReleaseMoved> PgServiceOwing::accountDropped(pqxx::work& txn, const UserId& account,
                                                                           const HeldReleases& held) {
  const FenceReleases& releases = askedReleases(held);
  for (const FenceRelease& release : releases.each) {
    if (calls_->removeRelease(txn, account, release.id, release.version)) continue;

    const std::optional<AuthRepository::ReleaseMoved> how = moved(txn, account, releases.order, release);
    if (!how) throw std::logic_error("a release that would not go at the version its link owed it reads as unmoved");
    return how;
  }

  calls_->oweErasure(txn, account);
  return std::nullopt;
}

std::optional<AuthRepository::ReleaseMoved> PgServiceOwing::releaseMoved(pqxx::work& txn, const UserId& account,
                                                                         const HeldReleases& held) {
  // A link that owed no release found the erasure owed, and answers so even where the services answered that erasure since
  // and the account's row still stands: it holds no release to drop the account in place of.
  const FenceReleases* releases = std::get_if<FenceReleases>(&held);
  if (!releases) {
    LOG_WARN << releaseLine(everyService(), "owed=erasure");
    return AuthRepository::ErasureOwed{};
  }

  for (const FenceRelease& release : releases->each)
    if (const std::optional<AuthRepository::ReleaseMoved> how = moved(txn, account, releases->order, release)) return how;
  return std::nullopt;
}

AuthRepository::ReleaseMoved PgServiceOwing::fenceSuperseded(pqxx::work& txn, const UserId& account,
                                                             const HeldReleases& held, ProductService service) {
  if (const std::optional<AuthRepository::ReleaseMoved> how = releaseMoved(txn, account, held)) return *how;

  const std::string order = std::to_string(askedReleases(held).order.value);
  const std::string name = productServiceName(service);
  LOG_ERROR << releaseLine(name, "owed=unmoved order=" + order);
  throw std::runtime_error("the " + name + " service keeps a fence of the account at order " + order +
                           " or above, though no link here owed its release since: roadmap_fence_orders is behind the "
                           "service's orders (RUNNING.md, restoring a database)");
}

bool PgServiceOwing::erasureOwed(pqxx::work& txn, const UserId& account) { return calls_->erasureOwed(txn, account); }

std::vector<UserId> PgServiceOwing::erasuresOwed(pqxx::work& txn) { return calls_->erasuresOwed(txn); }

std::optional<AuthRepository::ReleaseMoved> PgServiceOwing::moved(pqxx::work& txn, const UserId& account,
                                                                  FenceOrder order, const FenceRelease& release) {
  if (calls_->erasureOwed(txn, account)) {
    LOG_WARN << releaseLine(everyService(), "owed=erasure");
    return AuthRepository::ErasureOwed{};
  }

  const std::string service = productServiceName(release.service);
  const std::string orderField = " order=" + std::to_string(order.value);
  const std::optional<OwedCall> owed = calls_->owedRelease(txn, release.service, account);
  if (!owed || owed->id != release.id) {
    LOG_WARN << releaseLine(service, "owed=answered" + orderField);
    return AuthRepository::ReleaseAnswered{release.service};
  }

  const FenceOrder owedOrder = owed->fenceOrder();
  if (owedOrder.value > order.value) {
    LOG_WARN << releaseLine(service, "owed=overtaken" + orderField + " by=" + std::to_string(owedOrder.value));
    return AuthRepository::OvertakenByLink{owedOrder};
  }

  if (owed->version != release.version) {
    LOG_WARN << releaseLine(service, "owed=outlasted" + orderField + " hold=" +
                                         std::to_string(OwedCall::kFenceHoldMs) + "ms");
    return AuthRepository::HoldOutlasted{OwedCall::kFenceHoldMs};
  }

  return std::nullopt;
}

std::string PgServiceOwing::everyService() const {
  std::string names;
  for (const ProductService service : calls_->services()) {
    if (!names.empty()) names += ",";
    names += productServiceName(service);
  }
  return names;
}

}

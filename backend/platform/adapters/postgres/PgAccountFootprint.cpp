#include "platform/adapters/postgres/PgAccountFootprint.h"

#include "platform/adapters/postgres/PgPool.h"
#include "platform/domain/Overloaded.h"

#include <pqxx/pqxx>
#include <algorithm>
#include <stdexcept>

namespace wm {

namespace {
bool isIdentifier(const std::string& name) {
  if (name.empty() || !(name[0] == '_' || (name[0] >= 'a' && name[0] <= 'z'))) return false;
  for (const char c : name)
    if (!(c == '_' || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9'))) return false;
  return true;
}
}

PgAccountFootprint::PgAccountFootprint(std::shared_ptr<PgPool> pool, std::vector<OwnedTable> probes,
                                       std::vector<std::shared_ptr<ServiceFootprint>> elsewhere)
    : pool_(std::move(pool)), elsewhere_(std::move(elsewhere)) {
  if (probes.empty())
    throw std::invalid_argument("account footprint needs at least one probe — an unprobed deploy "
                                "would report every account empty");
  for (const OwnedTable& probe : probes) {
    if (!isIdentifier(probe.table) || !isIdentifier(probe.ownerColumn))
      throw std::invalid_argument("account footprint probe is not a plain identifier: " + probe.table +
                                  "." + probe.ownerColumn);
    if (!query_.empty()) query_ += " UNION ALL ";
    // Each branch is PARENTHESISED: a bare LIMIT inside a UNION arm is a Postgres syntax error.
    query_ += "(SELECT 1 FROM " + probe.table + " WHERE " + probe.ownerColumn + (probe.textOwner ? " = $1::uuid::text LIMIT 1)" : " = $1::uuid LIMIT 1)");
  }
  query_ = "SELECT 1 FROM (" + query_ + ") AS footprint LIMIT 1";
}

LockedFootprint PgAccountFootprint::lockAndCheck(pqxx::transaction_base& txn, const UserId& userId,
                                                 const ServiceOwing::HeldReleases& held) {
  txn.exec_params("SELECT id FROM users WHERE id=$1::uuid FOR UPDATE", userId.str());
  if (!txn.exec_params(query_, userId.str()).empty()) return AccountHolds{};

  // No worker can carry the link's transaction and row locks, so a service that hangs holds its IO thread, transaction
  // and locks 2 s.
  return std::visit(overloaded{
                        [&](const ServiceOwing::FenceReleases& releases) -> LockedFootprint {
                          if (elsewhere_.empty())
                            throw std::logic_error("a fence's release is owed with no service to fence");
                          for (const std::shared_ptr<ServiceFootprint>& service : elsewhere_)
                            switch (service->fenceUnlessHolding(userId, releases.order)) {
                              case FenceAnswer::holds: return AccountHolds{};
                              case FenceAnswer::superseded: return FenceSuperseded{service->service()};
                              case FenceAnswer::fenced: break;
                            }
                          return AccountEmpty{};
                        },
                        [&](const ServiceOwing::NoFence&) -> LockedFootprint {
                          if (!elsewhere_.empty())
                            throw std::logic_error("a link whose account's erasure is owed asked the footprint");
                          return AccountEmpty{};
                        },
                    },
                    held);
}

bool PgAccountFootprint::anyData(const UserId& userId) {
  {
    PgLease conn{*pool_};
    pqxx::work txn{*conn};
    if (!txn.exec_params(query_, userId.str()).empty()) return true;
  }
  return std::any_of(elsewhere_.begin(), elsewhere_.end(),
                     [&userId](const std::shared_ptr<ServiceFootprint>& service) { return service->anyData(userId); });
}

}

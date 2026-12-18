#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <pqxx/pqxx>

#include <memory>
#include <string>

namespace wm::roadmap_service {

// owed_roadmap_calls (db/schema.sql). The owing writes run in the caller's transaction, the change that owes the call, so
// the call is owed exactly when that change commits; the sweep's reads and writes run in short transactions of their own.
// A call is owed due at once, `next_at_ms` 0, so whether it is due never weighs the database's clock against the sweep's.
class PgRoadmapCalls final : public OwedRoadmapCalls {
public:
  explicit PgRoadmapCalls(std::shared_ptr<PgPool> pool);

  // The account's name owed in `txn`: a PUT not yet acknowledged takes this name, its attempts start over, and it moves
  // to a new version, so a sweep calling the name before finishes nothing. It comes due at once, or once a claim's lease
  // or a wait already set ends, so two names are never in flight together and the latest lands last.
  static void owePut(pqxx::transaction_base& txn, const UserId& account, const std::string& name);
  // The account's erasure owed in `txn`, once however often it is owed.
  static void oweErasure(pqxx::transaction_base& txn, const UserId& account);
  // The credential's revocation owed in `txn`, once however often it is owed.
  static void oweRevoke(pqxx::transaction_base& txn, const std::string& credentialId);

  std::vector<OwedRoadmapCall> due(std::int64_t nowMs, int limit) override;
  std::optional<OwedRoadmapCall> update(const OwedRoadmapCall& call) override;
  bool remove(const OwedRoadmapCall& call) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}

#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <pqxx/pqxx>

#include <memory>
#include <string>
#include <vector>

namespace wm::roadmap_service {

// owed_roadmap_calls (db/schema.sql), and its only writer. The owing writes run in the caller's transaction, the change
// that owes the call, so the call is owed exactly when that change commits; the sweep's reads and writes run in short
// transactions of their own. A call is owed due at once, `next_at_ms` 0, or a plant held by its sign-in until a lease on
// the backend's clock ends, so whether it is due never weighs the database's clock against the sweep's.
class PgRoadmapCalls final : public OwedRoadmapCalls {
public:
  explicit PgRoadmapCalls(std::shared_ptr<PgPool> pool);

  // The account's name owed in `txn`: a PUT not yet acknowledged takes this name, its attempts start over, and it moves
  // to a new version, so a sweep calling the name before finishes nothing. It comes due at once, or once a claim's lease
  // or a wait already set ends, so two names are never in flight together from this backend.
  void owePut(pqxx::work& txn, const UserId& account, const std::string& name);
  // The account's erasure owed in `txn`, once however often it is owed; a PUT of its name and every plant into it not yet
  // acknowledged go.
  void oweErasure(pqxx::work& txn, const UserId& account);
  // The plant owed in `txn` at `nowMs`, once an account and source, held by its sign-in until the claim's lease ends.
  void owePlant(pqxx::work& txn, const UserId& account, const std::string& source, std::int64_t nowMs);
  // One revocation owed in `txn` for each credential id, once however often it is owed.
  void oweRevokes(pqxx::work& txn, const std::vector<std::string>& credentialIds);
  // The accounts whose erasure is owed, read in `txn`.
  std::vector<UserId> erasuresOwed(pqxx::work& txn);

  std::vector<OwedRoadmapCall> due(Lane lane, std::int64_t nowMs, int limit) override;
  std::vector<std::string> otherKindsDue(std::int64_t nowMs) override;
  std::optional<OwedRoadmapCall> claimUnclaimedPlant(const UserId& account, const std::string& source,
                                                     std::int64_t nowMs) override;
  std::optional<OwedRoadmapCall> update(const OwedRoadmapCall& call) override;
  bool remove(const OwedRoadmapCall& call) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}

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
  // or a wait already set ends, so two names are never in flight together from this backend. Its body carries an order
  // drawn anew from roadmap_name_orders each time a name is owed, so every later name of the account outranks it at the
  // service, whichever lands first.
  void owePut(pqxx::work& txn, const UserId& account, const std::string& name);
  // Each owing of an account's release or erasure below, and the removal of its release, takes the account's release
  // lock before it touches the account's rows here. So each reads what the one before it committed, and no release is
  // ever owed beside an owed erasure; and none holds a row another holds the lock to reach, so a fold and a later link
  // of its account never wait for each other.

  // The account's erasure owed in `txn`, once however often it is owed; a PUT of its name, every plant into it and its
  // fence's release not yet acknowledged go.
  void oweErasure(pqxx::work& txn, const UserId& account);
  // The release of the account's fence owed at `nowMs` in a transaction of its own, due once kFenceHoldMs has passed, at
  // a new version. Its order is drawn from roadmap_fence_orders once every owing of the account's release before it has
  // committed, so it is above all of theirs and no two links of an account share one. It takes over whatever release of
  // the account is owed, held, claimed or waiting. None, with nothing written, while the account's erasure is owed.
  std::optional<OwedRoadmapCall> oweHeldRelease(const UserId& account, std::int64_t nowMs);
  // The release of the account's fence at `order` owed due at once in a transaction of its own, its row made again where
  // it is gone; false, with nothing written, where the row owes a greater order, a later link's, or the account's
  // erasure is owed.
  bool oweReleaseNow(const UserId& account, FenceOrder order);
  // The account's release `id` deleted in `txn` while it is at `version`; false, with nothing deleted, where it moved
  // or is gone.
  bool removeRelease(pqxx::work& txn, const UserId& account, std::int64_t id, std::int64_t version);
  // The release of the account's fence owed now, read in `txn`.
  std::optional<OwedRoadmapCall> owedRelease(pqxx::work& txn, const UserId& account);
  // Whether the account's erasure is owed, read in `txn`.
  bool erasureOwed(pqxx::work& txn, const UserId& account);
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

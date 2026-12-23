#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/product_services/OwedCalls.h"

#include <pqxx/pqxx>

#include <memory>
#include <string>
#include <vector>

namespace wm::product_services {

// owed_service_calls (db/schema.sql), and its only writer. What it owes, it owes to every service of `services` that takes
// the call, one row each. The owing writes run in the caller's transaction, the change that owes the calls, so they are
// owed exactly when that change commits; the sweeps' reads and writes run in short transactions of their own. A call is
// owed due at once, `next_at_ms` 0, or a plant held by its sign-in until a lease on the backend's clock ends, so whether
// it is due never weighs the database's clock against a sweep's.
class PgOwedCalls final : public OwedCalls {
public:
  // `services` are the configured ones, in kProductServices' order.
  PgOwedCalls(std::shared_ptr<PgPool> pool, std::vector<ProductService> services);

  const std::vector<ProductService>& services() const { return services_; }

  // The calls an image before owed_service_calls left in owed_roadmap_calls, moved here in one transaction as roadmap's,
  // and how many. Of a call owed in both, the one whose body carries the later order stands. Asked at the start of a
  // backend with roadmap configured, before anything is owed.
  int adoptRoadmapCalls();

  // The account's name owed in `txn`: a PUT not yet acknowledged takes this name, its attempts start over, and it moves
  // to a new version, so a sweep calling the name before finishes nothing. It comes due at once, or once a claim's lease
  // or a wait already set ends, so two names are never in flight together from this backend. Its body carries an order
  // drawn anew from roadmap_name_orders each time a name is owed, one for every service, so every later name of the
  // account outranks it at each, whichever lands first.
  void owePut(pqxx::work& txn, const UserId& account, const std::string& name);
  // The account's answer about Echoes owed to journal in `txn`, which holds the account's row, as a name is owed: a later
  // answer in place of one not yet acknowledged. Nothing where journal is not configured or the account's erasure is owed.
  void oweEchoes(pqxx::work& txn, const UserId& account, bool on, UnixMs answeredAtMs);
  // Each owing of an account's release or erasure, and the removal of its releases, takes the account's release lock
  // before it touches the account's rows here. So each reads what the one before it committed, and no release is ever
  // owed beside an owed erasure; and none holds a row another holds the lock to reach, so a fold and a later link of its
  // account never wait for each other.

  // The account's erasure owed in `txn`, once a service however often it is owed; a PUT of its name, its answer about
  // Echoes, every plant into it and its fence's releases not yet acknowledged go.
  void oweErasure(pqxx::work& txn, const UserId& account);
  // The release of the account's fence at each service owed at `nowMs` in one transaction of their own, due once
  // kFenceHoldMs has passed, each at a new version. They share one order, drawn from roadmap_fence_orders once every owing
  // of the account's releases before it has committed, so it is above all of theirs and no two links of an account share
  // one. They take over whatever releases of the account are owed, held, claimed or waiting. None, with nothing written,
  // while the account's erasure is owed.
  std::vector<OwedCall> oweHeldReleases(const UserId& account, std::int64_t nowMs);
  // The release of the account's fence at `order` owed to each service due at once, in one transaction of their own, a
  // row made again where it is gone; answers the services it was owed to: none where the account's erasure is owed, and
  // not one whose row owes a greater order, a later link's.
  std::vector<ProductService> oweReleasesNow(const UserId& account, FenceOrder order);
  // The account's release `id` deleted in `txn` while it is at `version`; false, with nothing deleted, where it moved
  // or is gone.
  bool removeRelease(pqxx::work& txn, const UserId& account, std::int64_t id, std::int64_t version);
  // The release of the account's fence owed to `service` now, read in `txn`.
  std::optional<OwedCall> owedRelease(pqxx::work& txn, ProductService service, const UserId& account);
  // Whether the account's erasure is owed, a service's call of it acknowledged or not, read in `txn`.
  bool erasureOwed(pqxx::work& txn, const UserId& account);
  // The plant owed to roadmap in `txn` at `nowMs`, once an account and source, held by its sign-in until the claim's lease
  // ends; nothing where roadmap is not configured.
  void owePlant(pqxx::work& txn, const UserId& account, const std::string& source, std::int64_t nowMs);
  // One revocation owed in `txn` to each service for each credential id, once however often it is owed.
  void oweRevokes(pqxx::work& txn, const std::vector<std::string>& credentialIds);
  // The accounts whose erasure is owed, read in `txn`.
  std::vector<UserId> erasuresOwed(pqxx::work& txn);

  std::vector<OwedCall> due(ProductService service, Lane lane, std::int64_t nowMs, int limit) override;
  std::vector<std::string> otherKindsDue(ProductService service, std::int64_t nowMs) override;
  std::optional<OwedCall> claimUnclaimedPlant(const UserId& account, const std::string& source,
                                              std::int64_t nowMs) override;
  std::optional<OwedCall> update(const OwedCall& call) override;
  bool remove(const OwedCall& call) override;
  Acknowledgement acknowledge(const OwedCall& call) override;
  bool removeEnding(const OwedCall& call) override;

private:
  bool configured(ProductService service) const;

  std::shared_ptr<PgPool> pool_;
  std::vector<ProductService> services_;
  // `services_` as a JSON array of their names, which the owing statements expand into one row a service.
  std::string serviceNames_;
};

}

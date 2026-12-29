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

  // The account's name owed in `txn`: a PUT not yet acknowledged takes this name, its attempts start over, and it moves
  // to a new version, so a sweep calling the name before finishes nothing. It comes due at once, or once a claim's lease
  // or a wait already set ends, so two names are never in flight together from this backend. Its body carries an order
  // drawn anew from roadmap_name_orders each time a name is owed, one for every service, so every later name of the
  // account outranks it at each, whichever lands first.
  void owePut(pqxx::work& txn, const UserId& account, const std::string& name);
  // The account's answer about Echoes owed to journal in `txn`, which holds the account's row, as a name is owed: a later
  // answer in place of one not yet acknowledged. Nothing where journal is not configured or the account's erasure is owed.
  void oweEchoes(pqxx::work& txn, const UserId& account, bool on, UnixMs answeredAtMs);
  // The account's erasure owed in `txn`, once a service however often it is owed; a PUT of its name, its answer about
  // Echoes and every plant into it not yet acknowledged go.
  void oweErasure(pqxx::work& txn, const UserId& account);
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

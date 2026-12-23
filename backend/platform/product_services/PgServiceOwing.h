#pragma once

#include "platform/adapters/postgres/ServiceOwing.h"
#include "platform/product_services/PgOwedCalls.h"

#include <memory>
#include <string>
#include <vector>

namespace wm::product_services {

// What the platform owes the product services once one is configured (roadmap-service.md §8.2, §8.5; journal-service.md
// §8.4), each owed through PgOwedCalls in the change's own transaction, to every configured service the call is for. An
// ended session, MCP key or OAuth grant is owed its revocation and stays marked unusable, its row going once every
// service acknowledged it; an account's name and its erasure are owed the same way, the plant of a fork its sign-in
// followed to roadmap alone and its answer about Echoes to journal alone. A link's fence releases are owed in
// transactions of their own, one line each it writes, `<service> call=release-fence owed=<held|now> order=<n>`, or
// `owed=none erasure=owed` where the account's erasure is owed. A link that met one moved logs one WARN line naming how,
// `owed=erasure`, `owed=answered order=<n>`, `owed=overtaken order=<n> by=<m>` or `owed=outlasted order=<n> hold=<ms>ms`,
// or one ERROR line `owed=unmoved order=<n>` where a fence came back superseded over a release nobody moved. A line about
// the account's erasure, owed to every service, names them all, comma-separated; no line names the account.
class PgServiceOwing final : public ServiceOwing {
public:
  explicit PgServiceOwing(std::shared_ptr<PgOwedCalls> calls);

  Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) override;
  void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) override;
  void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) override;
  void echoesAnswered(pqxx::work& txn, const UserId& account, const FeatureAnswer& answer) override;
  Erasure accountEnded(pqxx::work& txn, const UserId& account) override;
  HeldReleases fencesAsked(const UserId& account, UnixMs now) override;
  void accountKept(const UserId& account, const HeldReleases& held) override;
  std::optional<AuthRepository::ReleaseMoved> accountDropped(pqxx::work& txn, const UserId& account,
                                                             const HeldReleases& held) override;
  std::optional<AuthRepository::ReleaseMoved> releaseMoved(pqxx::work& txn, const UserId& account,
                                                           const HeldReleases& held) override;
  AuthRepository::ReleaseMoved fenceSuperseded(pqxx::work& txn, const UserId& account, const HeldReleases& held,
                                               ProductService service) override;
  bool erasureOwed(pqxx::work& txn, const UserId& account) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;

private:
  // How `release` moved since its link owed it at `order`, in one line; none where it is as the link owed it.
  std::optional<AuthRepository::ReleaseMoved> moved(pqxx::work& txn, const UserId& account, FenceOrder order,
                                                    const FenceRelease& release);
  // The configured services' names as a line about every one of them begins.
  std::string everyService() const;

  std::shared_ptr<PgOwedCalls> calls_;
};

}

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
// followed to roadmap alone and its answer about Echoes to journal alone.
class PgServiceOwing final : public ServiceOwing {
public:
  explicit PgServiceOwing(std::shared_ptr<PgOwedCalls> calls);

  Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) override;
  void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) override;
  void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) override;
  void echoesAnswered(pqxx::work& txn, const UserId& account, const FeatureAnswer& answer) override;
  Erasure accountEnded(pqxx::work& txn, const UserId& account) override;
  bool erasureOwed(pqxx::work& txn, const UserId& account) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;

private:
  std::shared_ptr<PgOwedCalls> calls_;
};

}

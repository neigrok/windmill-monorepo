#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/RoadmapOwing.h"
#include "platform/roadmap_service/PgRoadmapCalls.h"

#include <memory>
#include <string>

namespace wm::roadmap_service {

// What the platform owes the roadmap service once one is configured (roadmap-service.md §8.2, §8.5). An ended session,
// MCP key or OAuth grant is marked unusable in its caller's transaction, which owes the service its revocation, and its
// row goes once the service acknowledged it: from the mark on every reader takes it for gone and no refresh revives it.
// A grant's tokens stay with the marked grant, refused by it, and go with it. An account's name and its erasure are owed
// the same way; the calls themselves are PgRoadmapCalls' to write.
class PgRoadmapOwing final : public RoadmapOwing {
public:
  PgRoadmapOwing(std::shared_ptr<PgPool> pool, std::shared_ptr<PgRoadmapCalls> calls);

  void endCredentials(pqxx::work& txn, Credential kind, const pqxx::result& selected) override;
  void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) override;
  Erasure accountEnded(pqxx::work& txn, const UserId& account) override;
  void credentialRevoked(const std::string& id) override;

private:
  std::shared_ptr<PgPool> pool_;
  std::shared_ptr<PgRoadmapCalls> calls_;
};

}

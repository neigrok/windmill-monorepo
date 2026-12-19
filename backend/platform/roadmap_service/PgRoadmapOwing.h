#pragma once

#include "platform/adapters/postgres/RoadmapOwing.h"
#include "platform/roadmap_service/PgRoadmapCalls.h"

#include <memory>
#include <string>
#include <vector>

namespace wm::roadmap_service {

// What the platform owes the roadmap service once one is configured (roadmap-service.md §8.2, §8.5), each owed through
// PgRoadmapCalls in the change's own transaction. An ended session, MCP key or OAuth grant is owed its revocation and
// stays marked unusable, its row going once the service acknowledged it; an account's name, its erasure and the plant of
// a fork its sign-in followed are owed the same way. A link's fence release is owed in transactions of its own, one line
// each, `roadmap call=release-fence owed=<held|busy|now|moved>`, naming no account.
class PgRoadmapOwing final : public RoadmapOwing {
public:
  explicit PgRoadmapOwing(std::shared_ptr<PgRoadmapCalls> calls);

  Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) override;
  void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) override;
  void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) override;
  Erasure accountEnded(pqxx::work& txn, const UserId& account) override;
  std::optional<FenceRelease> fenceAsked(const UserId& account, UnixMs now) override;
  void accountKept(const UserId& account) override;
  bool accountDropped(pqxx::work& txn, const UserId& account, const FenceRelease& release) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;

private:
  std::shared_ptr<PgRoadmapCalls> calls_;
};

}

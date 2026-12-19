#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"

#include <pqxx/pqxx>

#include <string>
#include <vector>

namespace wm {

// What a change to an account or a credential owes the roadmap service (roadmap-service.md §8.5), written in the change's
// own transaction. main chooses it once: OwingNothing with no roadmap service configured, roadmap_service::PgRoadmapOwing
// with one. The repositories tell it what changed and act on their own rows by its answer; it writes no table of theirs
// and they never ask which it is.
class RoadmapOwing {
public:
  // Whether ended credentials' rows go at once, or stay marked unusable until the service acknowledged each revocation.
  enum class Ending { now, marked };
  // Whether an ended account's rows go at once, or once the service erased it.
  enum class Erasure { now, owed };

  virtual ~RoadmapOwing() = default;

  // The sessions, MCP keys or OAuth grants `ids` names end.
  virtual Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) = 0;
  // The account's name, new or changed.
  virtual void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) = 0;
  // A sign-in of the account at `now` followed a fork link of `source`.
  virtual void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) = 0;
  // The account ends; a name not yet sent is owed no more.
  virtual Erasure accountEnded(pqxx::work& txn, const UserId& account) = 0;
  // The accounts whose erasure is owed and not yet acknowledged.
  virtual std::vector<UserId> erasuresOwed(pqxx::work& txn) = 0;
};

// With no roadmap service configured: every credential and every account goes at once, and nothing is owed.
class OwingNothing final : public RoadmapOwing {
public:
  Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) override;
  void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) override;
  void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) override;
  Erasure accountEnded(pqxx::work& txn, const UserId& account) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;
};

}

#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"

#include <pqxx/pqxx>

#include <cstdint>
#include <optional>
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
  // The release of an account's fence a link owed before it asked the fence, as the row and the version it was owed at:
  // handed back by that link alone, to drop the account in its place.
  struct FenceRelease {
    std::int64_t id = 0;
    std::int64_t version = 0;
  };

  virtual ~RoadmapOwing() = default;

  // The sessions, MCP keys or OAuth grants `ids` names end.
  virtual Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) = 0;
  // The account's name, new or changed.
  virtual void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) = 0;
  // A sign-in of the account at `now` followed a fork link of `source`.
  virtual void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) = 0;
  // The account ends; a name not yet sent is owed no more.
  virtual Erasure accountEnded(pqxx::work& txn, const UserId& account) = 0;
  // A link at `now` is about to ask the account's fence: its release owed first, in a transaction of its own committed
  // before the fence is asked, due once the link has had time to commit. Nullopt, with nothing owed, while another
  // release of the account is held or on its way to the service: the link answers that it is busy and asks nothing.
  virtual std::optional<FenceRelease> fenceAsked(const UserId& account, UnixMs now) = 0;
  // The link that owed the release ended without dropping the account: the release owed due at once, in a transaction
  // of its own, whether or not its row is still there.
  virtual void accountKept(const UserId& account) = 0;
  // The link drops the account in `txn`: its end owed in place of the release the link owed, deleted only at the version
  // it was owed at. False, with nothing written, where a sweep claimed the release since.
  virtual bool accountDropped(pqxx::work& txn, const UserId& account, const FenceRelease& release) = 0;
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
  std::optional<FenceRelease> fenceAsked(const UserId& account, UnixMs now) override;
  void accountKept(const UserId& account) override;
  bool accountDropped(pqxx::work& txn, const UserId& account, const FenceRelease& release) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;
};

}

#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"
#include "platform/ports/AccountFootprint.h"
#include "platform/ports/AuthRepository.h"

#include <pqxx/pqxx>

#include <cstdint>
#include <optional>
#include <string>
#include <variant>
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
  // The release of an account's fence a link owed before it asked the fence: the row and the version it was owed at,
  // handed back by that link alone to drop the account in its place, and the order its fence and release both carry.
  struct FenceRelease {
    std::int64_t id = 0;
    std::int64_t version = 0;
    FenceOrder order;
  };
  // The link owes no release and asks no fence: no roadmap service is configured, or the account's erasure is owed
  // already, which ends whatever fence it has there.
  struct NoFence {};
  using HeldRelease = std::variant<FenceRelease, NoFence>;

  virtual ~RoadmapOwing() = default;

  // The sessions, MCP keys or OAuth grants `ids` names end.
  virtual Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) = 0;
  // The account's name, new or changed.
  virtual void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) = 0;
  // A sign-in of the account at `now` followed a fork link of `source`.
  virtual void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) = 0;
  // The account ends; a name not yet sent is owed no more.
  virtual Erasure accountEnded(pqxx::work& txn, const UserId& account) = 0;
  // A link at `now` is about to ask the account's fence: its release owed first under an order drawn for this link, in a
  // transaction of its own committed before the fence is asked, due once the link has had time to commit. It takes over
  // whatever release of the account is owed, which carries a lower order. NoFence where the account's erasure is owed.
  virtual HeldRelease fenceAsked(const UserId& account, UnixMs now) = 0;
  // The link that owed `held` ended without dropping the account: its release owed due at once, in a transaction of its
  // own, whether or not its row is still there, unless a later link owes the account's release at a greater order or
  // the account's erasure is owed.
  virtual void accountKept(const UserId& account, const HeldRelease& held) = 0;
  // The link drops the account in `txn`: its end owed in place of the release the link owed, deleted only at the version
  // it was owed at. Where that release moved since, nothing is written and how it moved is answered.
  virtual std::optional<AuthRepository::ReleaseMoved> accountDropped(pqxx::work& txn, const UserId& account,
                                                                     const HeldRelease& held) = 0;
  // How the release the link owed moved since, read from the account's rows in `txn` once the link holds the account's
  // row and before it asks the fence; none where the release is as the link owed it. A link that owed none, its
  // account's erasure owed already, has none to drop the account in place of: ErasureOwed, whatever came of the erasure.
  virtual std::optional<AuthRepository::ReleaseMoved> releaseMoved(pqxx::work& txn, const UserId& account,
                                                                   const HeldRelease& held) = 0;
  // The same, for a fence the service answered superseded. It throws where the release is as the link owed it: no later
  // link here owes or sent one, so the service keeps an order the platform's sequence has not reached, which went back.
  virtual AuthRepository::ReleaseMoved fenceSuperseded(pqxx::work& txn, const UserId& account,
                                                       const HeldRelease& held) = 0;
  // Whether the account's erasure is owed and not yet acknowledged, read in `txn` once it holds the account's row, as
  // every owing of an erasure does: the answer stands until `txn` ends. It takes no lock and waits for none.
  virtual bool erasureOwed(pqxx::work& txn, const UserId& account) = 0;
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
  HeldRelease fenceAsked(const UserId& account, UnixMs now) override;
  void accountKept(const UserId& account, const HeldRelease& held) override;
  std::optional<AuthRepository::ReleaseMoved> accountDropped(pqxx::work& txn, const UserId& account,
                                                             const HeldRelease& held) override;
  std::optional<AuthRepository::ReleaseMoved> releaseMoved(pqxx::work& txn, const UserId& account,
                                                           const HeldRelease& held) override;
  AuthRepository::ReleaseMoved fenceSuperseded(pqxx::work& txn, const UserId& account,
                                               const HeldRelease& held) override;
  bool erasureOwed(pqxx::work& txn, const UserId& account) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;
};

}

#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"
#include "platform/domain/ProductService.h"
#include "platform/ports/AccountFootprint.h"
#include "platform/ports/AuthRepository.h"

#include <pqxx/pqxx>

#include <cstdint>
#include <optional>
#include <string>
#include <variant>
#include <vector>

namespace wm {

// What a change to an account, a credential or an answer owes the product services (roadmap-service.md §8.5,
// journal-service.md §8.4), written in the change's own transaction. main chooses it once: OwingNothing with no service
// configured, product_services::PgServiceOwing with one or more. The repositories tell it what changed and act on their
// own rows by its answer; it writes no table of theirs and they never ask which it is.
class ServiceOwing {
public:
  // Whether ended credentials' rows go at once, or stay marked unusable until every service acknowledged each revocation.
  enum class Ending { now, marked };
  // Whether an ended account's rows go at once, or once every service erased it.
  enum class Erasure { now, owed };
  // The release of an account's fence at `service` a link owed before it asked the fence: the row and the version it was
  // owed at.
  struct FenceRelease {
    ProductService service = ProductService::roadmap;
    std::int64_t id = 0;
    std::int64_t version = 0;
  };
  // A link's releases, one a configured service, handed back by that link alone to drop the account in their place, and
  // the one order its fences and their releases carry.
  struct FenceReleases {
    FenceOrder order;
    std::vector<FenceRelease> each;
  };
  // The link owes no release and asks no fence: no service is configured, or the account's erasure is owed already, which
  // ends whatever fence it has.
  struct NoFence {};
  using HeldReleases = std::variant<FenceReleases, NoFence>;

  virtual ~ServiceOwing() = default;

  // The sessions, MCP keys or OAuth grants `ids` names end.
  virtual Ending credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) = 0;
  // The account's name, new or changed.
  virtual void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) = 0;
  // A sign-in of the account at `now` followed a fork link of `source`.
  virtual void forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) = 0;
  // The account's answer about Echoes was recorded, later than every one before it.
  virtual void echoesAnswered(pqxx::work& txn, const UserId& account, const FeatureAnswer& answer) = 0;
  // The account ends; a name or an answer not yet sent is owed no more.
  virtual Erasure accountEnded(pqxx::work& txn, const UserId& account) = 0;
  // A link at `now` is about to ask the account's fences: their releases owed first under an order drawn for this link,
  // in a transaction of their own committed before any fence is asked, due once the link has had time to commit. They
  // take over whatever releases of the account are owed, which carry a lower order. NoFence where the account's erasure
  // is owed.
  virtual HeldReleases fencesAsked(const UserId& account, UnixMs now) = 0;
  // The link that owed `held` ended without dropping the account, whichever of its fences stood: its releases owed due at
  // once, in a transaction of their own, whether or not their rows are still there, unless a later link owes the
  // account's release at a greater order or the account's erasure is owed.
  virtual void accountKept(const UserId& account, const HeldReleases& held) = 0;
  // The link drops the account in `txn`: its end owed in place of the releases the link owed, each deleted only at the
  // version it was owed at. Where one moved since, how it moved is answered and `txn` must not commit.
  virtual std::optional<AuthRepository::ReleaseMoved> accountDropped(pqxx::work& txn, const UserId& account,
                                                                     const HeldReleases& held) = 0;
  // How the first release the link owed that moved since did, read from the account's rows in `txn` once the link holds
  // the account's row and before it asks a fence; none where each is as the link owed it. A link that owed none, its
  // account's erasure owed already, has none to drop the account in place of: ErasureOwed, whatever came of the erasure.
  virtual std::optional<AuthRepository::ReleaseMoved> releaseMoved(pqxx::work& txn, const UserId& account,
                                                                   const HeldReleases& held) = 0;
  // The same, for a fence `service` answered superseded. It throws where the releases are as the link owed them: no later
  // link here owes or sent one, so the service keeps an order the platform's sequence has not reached, which went back.
  virtual AuthRepository::ReleaseMoved fenceSuperseded(pqxx::work& txn, const UserId& account, const HeldReleases& held,
                                                       ProductService service) = 0;
  // Whether the account's erasure is owed and not yet acknowledged by every service, read in `txn` once it holds the
  // account's row, as every owing of an erasure does: the answer stands until `txn` ends. It takes no lock and waits for
  // none.
  virtual bool erasureOwed(pqxx::work& txn, const UserId& account) = 0;
  // The accounts whose erasure is owed and not yet acknowledged by every service.
  virtual std::vector<UserId> erasuresOwed(pqxx::work& txn) = 0;
};

// With no product service configured: every credential and every account goes at once, and nothing is owed.
class OwingNothing final : public ServiceOwing {
public:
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
};

}

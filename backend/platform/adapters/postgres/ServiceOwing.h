#pragma once

#include "platform/ai_consent/AiConsent.h"
#include "platform/domain/Auth.h"
#include "platform/domain/Ids.h"

#include <pqxx/pqxx>

#include <string>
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
  bool erasureOwed(pqxx::work& txn, const UserId& account) override;
  std::vector<UserId> erasuresOwed(pqxx::work& txn) override;
};

}

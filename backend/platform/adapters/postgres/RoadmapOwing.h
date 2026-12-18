#pragma once

#include "platform/domain/Ids.h"

#include <pqxx/pqxx>

#include <string>

namespace wm {

// What a change to an account or a credential owes the roadmap service (roadmap-service.md §8.5), written in the change's
// own transaction. main chooses it once: OwingNothing with no roadmap service configured, roadmap_service::PgRoadmapOwing
// with one. The repositories call it and never ask which it is.
class RoadmapOwing {
public:
  enum class Credential { session, mcpKey, oauthGrant };
  // Whether an ended account's rows here go at once, or once the service erased it.
  enum class Erasure { now, owed };

  virtual ~RoadmapOwing() = default;

  // The credentials of `kind` its caller selected and holds, each row of `selected` carrying its `id`: gone at once, or
  // marked unusable, one revocation owed each, and gone once the service acknowledged it. A grant's tokens go with it.
  virtual void endCredentials(pqxx::work& txn, Credential kind, const pqxx::result& selected) = 0;
  // The account's name, new or changed.
  virtual void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) = 0;
  // The account ends; a name not yet sent is owed no more.
  virtual Erasure accountEnded(pqxx::work& txn, const UserId& account) = 0;
  // The service acknowledged the revocation of the credential `id` names: its marked row goes, a grant's tokens with it.
  virtual void credentialRevoked(const std::string& id) = 0;

  // `selected`'s ids as the JSON array the statements below read as `$1::jsonb`.
  static std::string idsOf(const pqxx::result& selected);
  // The `id` condition matching the ids `idsOf` lists.
  static constexpr const char* kAmongIds = "id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)";
  static const char* tableOf(Credential kind);
};

// With no roadmap service configured: every credential goes at once, an account's rows with it, and nothing is owed.
class OwingNothing final : public RoadmapOwing {
public:
  void endCredentials(pqxx::work& txn, Credential kind, const pqxx::result& selected) override;
  void accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) override;
  Erasure accountEnded(pqxx::work& txn, const UserId& account) override;
  void credentialRevoked(const std::string& id) override;
};

}

#pragma once

#include "platform/adapters/postgres/PgPool.h"

#include <pqxx/pqxx>

#include <memory>
#include <string>
#include <vector>

namespace wm::roadmap_service {

// The one path every session, MCP key and OAuth grant ends by (roadmap-service.md §8.2). With no roadmap service
// configured the credentials go at once. With one, they are marked revoked in the caller's transaction, which owes the
// service one revocation per id, and each row goes once the service acknowledged it: from the mark on, every reader
// takes the credential for gone and no refresh revives it. A grant's codes and tokens are its caller's to delete.
class PgCredentialEnds {
public:
  enum class Kind { session, mcpKey, oauthGrant };

  // `owed`: a roadmap service is configured, and the credentials it may hold are revoked there before they go here.
  PgCredentialEnds(std::shared_ptr<PgPool> pool, bool owed);

  bool owed() const { return owed_; }

  // The credentials of `kind` the caller selected, each row of `selected` carrying its `id`, ended in its transaction. One
  // already marked is left as it is, still owed.
  void end(pqxx::transaction_base& txn, Kind kind, const pqxx::result& selected) const;

  // The revoked credential the id names deleted, of whichever kind: the service acknowledged its revocation. A credential
  // that is gone, or one never revoked, is left as it is.
  void dropRevoked(const std::string& id);

private:
  std::shared_ptr<PgPool> pool_;
  bool owed_;
};

}

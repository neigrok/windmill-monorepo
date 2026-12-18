#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ports/AccountFootprint.h"
#include "platform/roadmap_service/RoadmapCalls.h"

#include <memory>
#include <string>
#include <vector>

namespace wm {

// One product's answer to "does this account hold anything": the table its rows live in and the
// column that owns them.
struct OwnedTable {
  std::string table;
  std::string ownerColumn;
  bool textOwner = false;
};

// Every probe in one statement: a UNION ALL of bounded existence checks, so the whole question
// costs a single round trip and stops at the first row anything returns. With a roadmap service configured, an account
// the probes find empty is asked of the service too; a service that gives no answer fails the check, never reads as
// holding nothing.
class PgAccountFootprint : public AccountFootprint {
public:
  // Identifiers cannot be bound as parameters, so they are spliced — and validated here at
  // construction against [a-z_][a-z0-9_]*. A malformed probe takes the server down at boot.
  PgAccountFootprint(std::shared_ptr<PgPool> pool, std::vector<OwnedTable> probes,
                     roadmap_service::RoadmapFootprints* roadmap = nullptr);

  bool anyData(const UserId& userId) override;
  bool lockAndCheck(pqxx::transaction_base& txn, const UserId& userId);

private:
  std::shared_ptr<PgPool> pool_;
  std::string query_;
  roadmap_service::RoadmapFootprints* roadmap_;
};

}

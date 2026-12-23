#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/RoadmapOwing.h"
#include "platform/ports/AccountFootprint.h"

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
// costs a single round trip and stops at the first row anything returns. A product whose rows live elsewhere (roadmap,
// once the roadmap service is configured) answers after the probes find the account empty; one that gives no answer
// throws, failing the check, and never reads as holding nothing.
class PgAccountFootprint : public AccountFootprint {
public:
  // Identifiers cannot be bound as parameters, so they are spliced — and validated here at
  // construction against [a-z_][a-z0-9_]*. A malformed probe takes the server down at boot.
  PgAccountFootprint(std::shared_ptr<PgPool> pool, std::vector<OwnedTable> probes,
                     std::shared_ptr<ServiceFootprint> elsewhere = nullptr);

  // Unlocked: a link's pre-check, before it spends anything, which fences nothing.
  bool anyData(const UserId& userId) override;
  // The account's row locked in `txn` first, so nothing of its own is written here before `txn` ends; only an account the
  // probes find empty is asked of `elsewhere`, under that lock and the order of the release its link holds, which fences
  // it there where it holds nothing.
  LockedFootprint lockAndCheck(pqxx::transaction_base& txn, const UserId& userId,
                               const RoadmapOwing::HeldRelease& held);

private:
  std::shared_ptr<PgPool> pool_;
  std::string query_;
  std::shared_ptr<ServiceFootprint> elsewhere_;
};

}

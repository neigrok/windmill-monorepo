#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/adapters/postgres/ServiceOwing.h"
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
// costs a single round trip and stops at the first row anything returns. A product whose rows live elsewhere, in a
// product service that is configured, answers after the probes find the account empty; one that gives no answer throws,
// failing the check, and never reads as holding nothing.
class PgAccountFootprint : public AccountFootprint {
public:
  // Identifiers cannot be bound as parameters, so they are spliced — and validated here at
  // construction against [a-z_][a-z0-9_]*. A malformed probe takes the server down at boot.
  PgAccountFootprint(std::shared_ptr<PgPool> pool, std::vector<OwnedTable> probes,
                     std::vector<std::shared_ptr<ServiceFootprint>> elsewhere = {});

  // Unlocked: a link's pre-check, before it spends anything, which fences nothing.
  bool anyData(const UserId& userId) override;
  // The account's row locked in `txn` first, so nothing of its own is written here before `txn` ends; only an account the
  // probes find empty is asked of each service of `elsewhere` in turn, under that lock and the order of the releases its
  // link holds, which fences it there where it holds nothing. The first that does not fence it is the answer, and the
  // rest are not asked: the link's releases are owed to them all.
  LockedFootprint lockAndCheck(pqxx::transaction_base& txn, const UserId& userId,
                               const ServiceOwing::HeldReleases& held);

private:
  std::shared_ptr<PgPool> pool_;
  std::string query_;
  std::vector<std::shared_ptr<ServiceFootprint>> elsewhere_;
};

}

#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/subscriptions/PeriodGrants.h"

#include <memory>

namespace wm::subscriptions {

// period_grants (db/schema.sql) on Postgres: the page's grants through its transaction, the sweep's in short ones of its
// own. A row goes with its account's users row, so an erasure takes every grant the account was owed.
class PgPeriodGrants final : public PeriodGrants {
public:
  explicit PgPeriodGrants(std::shared_ptr<PgPool> pool);

  std::optional<PeriodGrant> find(PageTxn& page, const std::string& periodId) override;
  void write(PageTxn& page, const PeriodGrant& grant) override;
  std::vector<PeriodGrant> due(std::int64_t nowMs, int limit) override;
  std::vector<PeriodGrant> settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) override;
  bool attempted(const PeriodGrant& grant) override;

private:
  std::shared_ptr<PgPool> pool_;
};

}

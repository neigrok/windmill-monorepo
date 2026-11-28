#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/subscriptions/PeriodGrants.h"

#include <chrono>
#include <memory>

namespace wm::subscriptions {

// period_grants (db/schema.sql) on Postgres: the page's grants through its transaction, the sweep's in short ones.
class PgPeriodGrants final : public PeriodGrants {
public:
  explicit PgPeriodGrants(std::shared_ptr<PgPool> pool);

  std::optional<PeriodGrant> find(PageTxn& page, const std::string& periodId) override;
  void write(PageTxn& page, const PeriodGrant& grant) override;
  std::vector<PeriodGrant> due(std::int64_t nowMs, int limit) override;
  std::vector<PeriodGrant> settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) override;
  Rewrite rewrite(const std::string& periodId, const std::function<PeriodGrant(const PeriodGrant&)>& change,
                  std::int64_t nowMs) override;
  int owedSince(std::int64_t sinceMs) override;

  // How long the sweep waits for a row a page holds before it leaves the grant to its next pass.
  static constexpr std::chrono::milliseconds kRowWait{1000};

private:
  std::shared_ptr<PgPool> pool_;
};

}

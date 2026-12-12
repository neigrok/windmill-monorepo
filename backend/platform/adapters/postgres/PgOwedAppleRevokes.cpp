#include "platform/adapters/postgres/PgOwedAppleRevokes.h"

#include <utility>

namespace wm {

PgOwedAppleRevokes::PgOwedAppleRevokes(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

std::vector<OwedAppleRevoke> PgOwedAppleRevokes::due(std::int64_t nowMs, int limit) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT id, seal_key, refresh_token_sealed, owed_since_ms, attempts, next_attempt_ms, reported_at_ms "
      "FROM owed_apple_revokes WHERE next_attempt_ms IS NULL OR next_attempt_ms <= $1 ORDER BY owed_since_ms, id "
      "LIMIT $2",
      pqxx::params{nowMs, limit});
  std::vector<OwedAppleRevoke> due;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at) {
    const auto instant = [&](int column) -> std::optional<std::int64_t> {
      if (rows[at][column].is_null()) return std::nullopt;
      return rows[at][column].as<std::int64_t>();
    };
    due.push_back(OwedAppleRevoke{rows[at][0].as<std::int64_t>(),
                                  SealedSecret{rows[at][1].as<std::string>(), rows[at][2].as<std::string>()},
                                  Owed{rows[at][3].as<std::int64_t>(), rows[at][4].as<int>(), instant(5), instant(6)}});
  }
  return due;
}

void PgOwedAppleRevokes::keep(const OwedAppleRevoke& owed) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  txn.exec("UPDATE owed_apple_revokes SET attempts = $2, next_attempt_ms = $3, reported_at_ms = $4 WHERE id = $1",
           pqxx::params{owed.id, owed.owed.attempts, owed.owed.nextAttemptMs, owed.owed.reportedAtMs});
  txn.commit();
}

void PgOwedAppleRevokes::settle(std::int64_t id) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM owed_apple_revokes WHERE id = $1", pqxx::params{id});
  txn.commit();
}

}

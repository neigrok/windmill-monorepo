#include "platform/subscriptions/PgPeriodGrants.h"

#include "platform/subscriptions/PgEntitlementCopy.h"

#include <stdexcept>
#include <utility>

namespace wm::subscriptions {

namespace {
constexpr const char* kColumns =
    "SELECT period_id::text, account_id::text, period_start_ms, period_end_ms, refunded_at_ms, statement_epoch, "
    "statement_seq, owed_since_ms, attempts, next_attempt_ms, reported_at_ms, answer, answered_at_ms, "
    "answered_refunded_at_ms FROM period_grants ";

std::vector<PeriodGrant> grantsIn(const pqxx::result& rows) {
  std::vector<PeriodGrant> grants;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at) {
    const auto instant = [&](int column) -> std::optional<std::int64_t> {
      if (rows[at][column].is_null()) return std::nullopt;
      return rows[at][column].as<std::int64_t>();
    };
    std::optional<Owed> owed;
    if (const auto since = instant(7)) owed = Owed{*since, rows[at][8].as<int>(), instant(9), instant(10)};
    std::optional<Settlement> settled;
    if (!rows[at][11].is_null()) {
      const std::optional<Settled> answer = settledFrom(rows[at][11].as<std::string>());
      if (!answer) throw std::logic_error("period_grants holds an answer db/schema.sql does not name");
      settled = Settlement{*answer, rows[at][12].as<std::int64_t>(), instant(13)};
    }
    grants.emplace_back(rows[at][0].as<std::string>(), UserId{rows[at][1].as<std::string>()},
                        rows[at][2].as<std::int64_t>(), rows[at][3].as<std::int64_t>(), instant(4),
                        PeriodStatement{rows[at][5].as<std::string>(), static_cast<Seq>(rows[at][6].as<std::int64_t>())},
                        std::move(owed), std::move(settled));
  }
  return grants;
}

std::optional<std::int64_t> owedSince(const PeriodGrant& grant) {
  return grant.owed ? std::optional{grant.owed->sinceMs} : std::nullopt;
}
}

PgPeriodGrants::PgPeriodGrants(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

std::optional<PeriodGrant> PgPeriodGrants::find(PageTxn& page, const std::string& periodId) {
  if (!isUuid(periodId)) return std::nullopt;
  pqxx::work& sql = sqlOf(page);
  sql.exec("SELECT 1 FROM users WHERE id = (SELECT account_id FROM period_grants WHERE period_id = $1::uuid) "
           "FOR KEY SHARE",
           pqxx::params{periodId});
  std::vector<PeriodGrant> found =
      grantsIn(sql.exec(std::string(kColumns) + "WHERE period_id = $1::uuid FOR UPDATE", pqxx::params{periodId}));
  if (found.empty()) return std::nullopt;
  return std::move(found.front());
}

void PgPeriodGrants::write(PageTxn& page, const PeriodGrant& grant) {
  const std::optional<Owed>& owed = grant.owed;
  sqlOf(page).exec(
      "INSERT INTO period_grants (period_id, account_id, period_start_ms, period_end_ms, refunded_at_ms, "
      "statement_epoch, statement_seq, owed_since_ms, attempts, next_attempt_ms, reported_at_ms) "
      "VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6, $7, $8, $9, $10, $11) "
      "ON CONFLICT (period_id) DO UPDATE SET refunded_at_ms = excluded.refunded_at_ms, "
      "statement_epoch = excluded.statement_epoch, statement_seq = excluded.statement_seq, "
      "owed_since_ms = excluded.owed_since_ms, attempts = excluded.attempts, "
      "next_attempt_ms = excluded.next_attempt_ms, reported_at_ms = excluded.reported_at_ms",
      pqxx::params{grant.periodId, grant.account.str(), grant.startMs, grant.endMs, grant.refundedAtMs,
                   grant.statement.epoch, static_cast<std::int64_t>(grant.statement.seq), owedSince(grant),
                   owed ? owed->attempts : 0, owed ? owed->nextAttemptMs : std::nullopt,
                   owed ? owed->reportedAtMs : std::nullopt});
}

std::vector<PeriodGrant> PgPeriodGrants::due(std::int64_t nowMs, int limit) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  return grantsIn(txn.exec(std::string(kColumns) +
                               "WHERE owed_since_ms IS NOT NULL AND (next_attempt_ms IS NULL OR next_attempt_ms <= $1) "
                               "ORDER BY period_start_ms, statement_seq, period_id LIMIT $2",
                           pqxx::params{nowMs, limit}));
}

std::vector<PeriodGrant> PgPeriodGrants::settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  return grantsIn(txn.exec(std::string(kColumns) +
                               "WHERE owed_since_ms IS NULL AND answer IN ('funded', 'closed') AND answered_at_ms <= $1 "
                               "AND period_end_ms > $2 ORDER BY period_start_ms, statement_seq, period_id LIMIT $3",
                           pqxx::params{settledByMs, nowMs, limit}));
}

bool PgPeriodGrants::attempted(const PeriodGrant& grant) {
  const std::optional<Owed>& owed = grant.owed;
  const std::optional<Settlement>& settled = grant.settled;
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result written = txn.exec(
      "UPDATE period_grants SET owed_since_ms = $4, attempts = $5, next_attempt_ms = $6, reported_at_ms = $7, "
      "answer = $8, answered_at_ms = $9, answered_refunded_at_ms = $10 "
      "WHERE period_id = $1::uuid AND statement_epoch = $2 AND statement_seq = $3",
      pqxx::params{grant.periodId, grant.statement.epoch, static_cast<std::int64_t>(grant.statement.seq),
                   owedSince(grant), owed ? owed->attempts : 0, owed ? owed->nextAttemptMs : std::nullopt,
                   owed ? owed->reportedAtMs : std::nullopt,
                   settled ? std::optional{std::string(settledName(settled->answer))} : std::nullopt,
                   settled ? std::optional{settled->atMs} : std::nullopt,
                   settled ? settled->refundedAtMs : std::nullopt});
  txn.commit();
  return written.affected_rows() == 1;
}

}

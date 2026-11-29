#include "platform/subscriptions/PgPeriodGrants.h"

#include "platform/subscriptions/PgEntitlementCopy.h"

#include <stdexcept>
#include <utility>

namespace wm::subscriptions {

namespace {
constexpr const char* kColumns =
    "SELECT period_id::text, account_id::text, period_start_ms, period_end_ms, recorded_seq, refunded_at_ms, "
    "erased_at_ms, statement_epoch, statement_seq, owed_since_ms, attempts, next_attempt_ms, reported_at_ms, answer, "
    "answered_at_ms, answered_closed_at_ms FROM period_grants ";

// The order a pass delivers in (PeriodGrant::deliveredBefore), so a limit keeps the grants a pass takes first.
constexpr const char* kDeliveryOrder =
    " ORDER BY (refunded_at_ms IS NULL AND erased_at_ms IS NULL), period_start_ms, recorded_seq, period_id ";

std::vector<PeriodGrant> grantsIn(const pqxx::result& rows) {
  std::vector<PeriodGrant> grants;
  for (pqxx::result::size_type at = 0; at < rows.size(); ++at) {
    const auto instant = [&](int column) -> std::optional<std::int64_t> {
      if (rows[at][column].is_null()) return std::nullopt;
      return rows[at][column].as<std::int64_t>();
    };
    std::optional<UserId> account;
    if (!rows[at][1].is_null()) account = UserId{rows[at][1].as<std::string>()};
    std::optional<Owed> owed;
    if (const auto since = instant(9)) owed = Owed{*since, rows[at][10].as<int>(), instant(11), instant(12)};
    std::optional<Known> known;
    if (!rows[at][13].is_null()) {
      const std::optional<Settled> answer = settledFrom(rows[at][13].as<std::string>());
      if (!answer) throw std::logic_error("period_grants holds an answer db/schema.sql does not name");
      known = Known{*answer, rows[at][14].as<std::int64_t>(), instant(15)};
    }
    grants.emplace_back(rows[at][0].as<std::string>(), std::move(account), rows[at][2].as<std::int64_t>(),
                        rows[at][3].as<std::int64_t>(), static_cast<Seq>(rows[at][4].as<std::int64_t>()), instant(5),
                        instant(6),
                        PeriodStatement{rows[at][7].as<std::string>(), static_cast<Seq>(rows[at][8].as<std::int64_t>())},
                        std::move(owed), std::move(known));
  }
  return grants;
}
}

PgPeriodGrants::PgPeriodGrants(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

std::optional<PeriodGrant> PgPeriodGrants::find(PageTxn& page, const std::string& periodId) {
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
      "INSERT INTO period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, refunded_at_ms, "
      "statement_epoch, statement_seq, owed_since_ms, attempts, next_attempt_ms, reported_at_ms) "
      "VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) "
      "ON CONFLICT (period_id) DO UPDATE SET refunded_at_ms = excluded.refunded_at_ms, "
      "statement_epoch = excluded.statement_epoch, statement_seq = excluded.statement_seq, "
      "owed_since_ms = excluded.owed_since_ms, attempts = excluded.attempts, "
      "next_attempt_ms = excluded.next_attempt_ms, reported_at_ms = excluded.reported_at_ms",
      pqxx::params{grant.periodId, grant.account ? std::optional{grant.account->str()} : std::nullopt, grant.startMs,
                   grant.endMs, static_cast<std::int64_t>(grant.recordedSeq), grant.refundedAtMs,
                   grant.statement.epoch, static_cast<std::int64_t>(grant.statement.seq),
                   owed ? std::optional{owed->sinceMs} : std::nullopt, owed ? owed->attempts : 0,
                   owed ? owed->nextAttemptMs : std::nullopt, owed ? owed->reportedAtMs : std::nullopt});
}

std::vector<PeriodGrant> PgPeriodGrants::due(std::int64_t nowMs, int limit) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  return grantsIn(txn.exec(std::string(kColumns) +
                               "WHERE owed_since_ms IS NOT NULL AND (next_attempt_ms IS NULL OR next_attempt_ms <= $1)" +
                               kDeliveryOrder + "LIMIT $2",
                           pqxx::params{nowMs, limit}));
}

std::vector<PeriodGrant> PgPeriodGrants::settledBefore(std::int64_t settledByMs, std::int64_t nowMs, int limit) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  return grantsIn(txn.exec(std::string(kColumns) +
                               "WHERE owed_since_ms IS NULL AND answer IS NOT NULL "
                               "AND answered_at_ms <= $1 AND period_end_ms > $2" +
                               kDeliveryOrder + "LIMIT $3",
                           pqxx::params{settledByMs, nowMs, limit}));
}

PeriodGrants::Rewrite PgPeriodGrants::rewrite(const std::string& periodId,
                                              const std::function<PeriodGrant(const PeriodGrant&)>& change,
                                              std::int64_t nowMs) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  try {
    txn.exec("SET LOCAL lock_timeout = '" + std::to_string(kRowWait.count()) + "ms'");
    const std::vector<PeriodGrant> found =
        grantsIn(txn.exec(std::string(kColumns) + "WHERE period_id = $1::uuid FOR UPDATE", pqxx::params{periodId}));
    if (found.empty()) return Rewrite::gone;
    const PeriodGrant grant = change(found.front());
    const std::optional<Owed>& owed = grant.owed;
    const std::optional<Known>& known = grant.known;
    if (grant.forgotten()) {
      txn.exec("DELETE FROM period_grants WHERE period_id = $1::uuid", pqxx::params{periodId});
    } else {
      txn.exec("UPDATE period_grants SET owed_since_ms = $2, attempts = $3, next_attempt_ms = $4, reported_at_ms = $5, "
               "answer = $6, answered_at_ms = $7, answered_closed_at_ms = $8 WHERE period_id = $1::uuid",
               pqxx::params{periodId, owed ? std::optional{owed->sinceMs} : std::nullopt, owed ? owed->attempts : 0,
                            owed ? owed->nextAttemptMs : std::nullopt, owed ? owed->reportedAtMs : std::nullopt,
                            known ? std::optional{std::string(settledName(known->answer))} : std::nullopt,
                            known ? std::optional{known->atMs} : std::nullopt,
                            known ? known->closedAtMs : std::nullopt});
    }
    if (grant.owesTheAccountsGrantsAgain())
      txn.exec("UPDATE period_grants SET owed_since_ms = $2, attempts = 0, next_attempt_ms = NULL, reported_at_ms = NULL "
               "WHERE account_id = $1::uuid AND answer IN ('funded', 'conflict') AND owed_since_ms IS NULL "
               "AND period_end_ms > $2",
               pqxx::params{grant.account->str(), nowMs});
    txn.commit();
    return Rewrite::written;
  } catch (const pqxx::sql_error& error) {
    const std::string state{error.sqlstate()};
    if (state == "55P03" || state == "40P01") return Rewrite::held;
    throw;
  }
}

int PgPeriodGrants::owedSince(std::int64_t sinceMs) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  return txn.exec("SELECT count(*) FROM period_grants WHERE owed_since_ms IS NOT NULL AND owed_since_ms <= $1",
                  pqxx::params{sinceMs})[0][0]
      .as<int>();
}

}

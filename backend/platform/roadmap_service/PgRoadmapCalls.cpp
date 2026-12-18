#include "platform/roadmap_service/PgRoadmapCalls.h"

#include "platform/adapters/json/JsonText.h"

#include <stdexcept>
#include <utility>

namespace wm::roadmap_service {

namespace {
const char* kCallColumns = "id, kind, target, body, attempts, next_at_ms, last_outcome, version";

OwedRoadmapCall callFrom(const auto& row) {
  const std::optional<CallKind> kind = kindFrom(row["kind"].template as<std::string>());
  if (!kind) throw std::runtime_error("owed_roadmap_calls holds a kind the backend does not call");
  return OwedRoadmapCall{row["id"].template as<std::int64_t>(),
                         *kind,
                         row["target"].template as<std::string>(),
                         row["body"].template as<std::string>(),
                         row["attempts"].template as<int>(),
                         row["next_at_ms"].is_null() ? std::nullopt
                                                     : std::optional(row["next_at_ms"].template as<std::int64_t>()),
                         row["last_outcome"].template as<std::string>(),
                         row["version"].template as<std::int64_t>()};
}
}

PgRoadmapCalls::PgRoadmapCalls(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

void PgRoadmapCalls::owePut(pqxx::transaction_base& txn, const UserId& account, const std::string& name) {
  Json::Value body(Json::objectValue);
  body["name"] = name;

  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, body, next_at_ms) VALUES ('put-account', $1, $2, 0) "
           "ON CONFLICT (kind, target) DO UPDATE SET body = excluded.body, attempts = 0, last_outcome = '', "
           "next_at_ms = greatest(owed_roadmap_calls.next_at_ms, excluded.next_at_ms), "
           "version = owed_roadmap_calls.version + 1",
           pqxx::params{account.str(), dump(body)});
}

void PgRoadmapCalls::oweErasure(pqxx::transaction_base& txn, const UserId& account) {
  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, next_at_ms) VALUES ('erase-account', $1, 0) "
           "ON CONFLICT (kind, target) DO NOTHING",
           pqxx::params{account.str()});
}

void PgRoadmapCalls::oweRevoke(pqxx::transaction_base& txn, const std::string& credentialId) {
  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, next_at_ms) VALUES ('revoke-credential', $1, 0) "
           "ON CONFLICT (kind, target) DO NOTHING",
           pqxx::params{credentialId});
}

std::vector<OwedRoadmapCall> PgRoadmapCalls::due(std::int64_t nowMs, int limit) {
  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec("SELECT " + std::string(kCallColumns) +
                                         " FROM owed_roadmap_calls WHERE next_at_ms <= $1 ORDER BY next_at_ms, id LIMIT $2",
                                     pqxx::params{nowMs, limit});

  std::vector<OwedRoadmapCall> calls;
  for (const auto& row : rows) calls.push_back(callFrom(row));
  return calls;
}

std::optional<OwedRoadmapCall> PgRoadmapCalls::update(const OwedRoadmapCall& call) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result rows =
      txn.exec("UPDATE owed_roadmap_calls SET attempts = $3, next_at_ms = $4, last_outcome = $5, version = version + 1 "
               "WHERE id = $1 AND version = $2 RETURNING " + std::string(kCallColumns),
               pqxx::params{call.id, call.version, call.attempts, call.nextAtMs, call.lastOutcome});
  txn.commit();
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
}

bool PgRoadmapCalls::remove(const OwedRoadmapCall& call) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result removed =
      txn.exec("DELETE FROM owed_roadmap_calls WHERE id = $1 AND version = $2", pqxx::params{call.id, call.version});
  txn.commit();
  return removed.affected_rows() != 0;
}

}

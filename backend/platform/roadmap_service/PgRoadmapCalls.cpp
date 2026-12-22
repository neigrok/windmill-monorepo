#include "platform/roadmap_service/PgRoadmapCalls.h"

#include "platform/adapters/json/JsonText.h"

#include <stdexcept>
#include <utility>

namespace wm::roadmap_service {

namespace {
const char* kCallColumns = "id, kind, target, body, attempts, next_at_ms, last_outcome, version";
// Whether the erasure of the account `$1` names is owed.
const std::string kErasureOwed =
    "EXISTS (SELECT 1 FROM owed_roadmap_calls WHERE kind = 'erase-account' AND target = $1)";

// The account's release lock, held to the end of `txn`: every owing of its release or its erasure takes it first, so
// each reads what the one before it committed.
void lockReleases(pqxx::work& txn, const UserId& account) {
  txn.exec("SELECT pg_advisory_xact_lock(hashtext('release-fence'), hashtext($1))", pqxx::params{account.str()});
}

// A row a read or a claim returned, whose kind it named, so one this backend calls.
OwedRoadmapCall callFrom(const auto& row) {
  const std::optional<CallKind> kind = kindFrom(row["kind"].template as<std::string>());
  if (!kind) throw std::logic_error("owed_roadmap_calls answered a kind its read did not name");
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

void PgRoadmapCalls::owePut(pqxx::work& txn, const UserId& account, const std::string& name) {
  const std::int64_t order = txn.exec("SELECT nextval('roadmap_name_orders')")[0][0].as<std::int64_t>();
  Json::Value body(Json::objectValue);
  body["name"] = name;
  body["order"] = Json::Int64{order};

  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, body, next_at_ms) VALUES ('put-account', $1, $2, 0) "
           "ON CONFLICT (kind, target) DO UPDATE SET body = excluded.body, attempts = 0, last_outcome = '', "
           "next_at_ms = greatest(owed_roadmap_calls.next_at_ms, excluded.next_at_ms), "
           "version = owed_roadmap_calls.version + 1",
           pqxx::params{account.str(), dump(body)});
}

void PgRoadmapCalls::oweErasure(pqxx::work& txn, const UserId& account) {
  lockReleases(txn, account);
  txn.exec("DELETE FROM owed_roadmap_calls WHERE kind = 'put-account' AND target = $1", pqxx::params{account.str()});
  txn.exec("DELETE FROM owed_roadmap_calls WHERE kind = 'plant-signup-fork' AND starts_with(target, $1)",
           pqxx::params{OwedRoadmapCall::plantTargetPrefix(account)});
  txn.exec("DELETE FROM owed_roadmap_calls WHERE kind = 'release-fence' AND target = $1", pqxx::params{account.str()});
  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, next_at_ms) VALUES ('erase-account', $1, 0) "
           "ON CONFLICT (kind, target) DO NOTHING",
           pqxx::params{account.str()});
}

std::optional<OwedRoadmapCall> PgRoadmapCalls::oweHeldRelease(const UserId& account, std::int64_t nowMs) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  lockReleases(txn, account);
  const FenceOrder order{txn.exec("SELECT nextval('roadmap_fence_orders')")[0][0].as<std::int64_t>()};

  const pqxx::result rows = txn.exec(
      "INSERT INTO owed_roadmap_calls (kind, target, body, next_at_ms) SELECT 'release-fence', $1, $2, $3::bigint "
      "WHERE NOT " + kErasureOwed +
          " ON CONFLICT (kind, target) DO UPDATE SET body = excluded.body, next_at_ms = excluded.next_at_ms, "
          "attempts = 0, last_outcome = '', version = owed_roadmap_calls.version + 1 RETURNING " + kCallColumns,
      pqxx::params{account.str(), OwedRoadmapCall::fenceBody(order), nowMs + OwedRoadmapCall::kFenceHoldMs});
  txn.commit();
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
}

bool PgRoadmapCalls::oweReleaseNow(const UserId& account, FenceOrder order) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  lockReleases(txn, account);

  const pqxx::result owed = txn.exec(
      "INSERT INTO owed_roadmap_calls (kind, target, body, next_at_ms) SELECT 'release-fence', $1, $2, 0 "
      "WHERE NOT " + kErasureOwed +
          " ON CONFLICT (kind, target) DO UPDATE SET body = excluded.body, next_at_ms = 0, attempts = 0, "
          "last_outcome = '', version = owed_roadmap_calls.version + 1 "
          "WHERE (owed_roadmap_calls.body::jsonb->>'order')::bigint <= (excluded.body::jsonb->>'order')::bigint",
      pqxx::params{account.str(), OwedRoadmapCall::fenceBody(order)});
  txn.commit();
  return owed.affected_rows() != 0;
}

bool PgRoadmapCalls::removeRelease(pqxx::work& txn, const UserId& account, std::int64_t id, std::int64_t version) {
  lockReleases(txn, account);

  const pqxx::result removed =
      txn.exec("DELETE FROM owed_roadmap_calls WHERE id = $1 AND version = $2 AND kind = 'release-fence'",
               pqxx::params{id, version});
  return removed.affected_rows() != 0;
}

bool PgRoadmapCalls::erasureOwed(pqxx::work& txn, const UserId& account) {
  return txn.exec("SELECT " + kErasureOwed, pqxx::params{account.str()})[0][0].as<bool>();
}

std::optional<OwedRoadmapCall> PgRoadmapCalls::owedRelease(pqxx::work& txn, const UserId& account) {
  const pqxx::result rows = txn.exec("SELECT " + std::string(kCallColumns) +
                                         " FROM owed_roadmap_calls WHERE kind = 'release-fence' AND target = $1",
                                     pqxx::params{account.str()});
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
}

void PgRoadmapCalls::owePlant(pqxx::work& txn, const UserId& account, const std::string& source, std::int64_t nowMs) {
  Json::Value body(Json::objectValue);
  body["source"] = source;
  body["account"] = account.str();
  const OwedRoadmapCall plant{0, CallKind::plantSignupFork, OwedRoadmapCall::plantTarget(account, source), dump(body)};
  const OwedRoadmapCall heldBySignIn = plant.claimed(nowMs);

  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, body, next_at_ms) VALUES ('plant-signup-fork', $1, $2, $3) "
           "ON CONFLICT (kind, target) DO NOTHING",
           pqxx::params{heldBySignIn.target, heldBySignIn.body, heldBySignIn.nextAtMs});
}

void PgRoadmapCalls::oweRevokes(pqxx::work& txn, const std::vector<std::string>& credentialIds) {
  if (credentialIds.empty()) return;
  Json::Value ids(Json::arrayValue);
  for (const std::string& id : credentialIds) ids.append(id);

  txn.exec("INSERT INTO owed_roadmap_calls (kind, target, next_at_ms) "
           "SELECT 'revoke-credential', id, 0 FROM jsonb_array_elements_text($1::jsonb) AS id "
           "ON CONFLICT (kind, target) DO NOTHING",
           pqxx::params{dump(ids)});
}

std::vector<OwedRoadmapCall> PgRoadmapCalls::due(Lane lane, std::int64_t nowMs, int limit) {
  Json::Value kinds(Json::arrayValue);
  for (const CallKind kind : kindsOf(lane)) kinds.append(std::string(kindName(kind)));

  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec("SELECT " + std::string(kCallColumns) +
                                         " FROM owed_roadmap_calls WHERE next_at_ms <= $1 "
                                         "AND kind IN (SELECT jsonb_array_elements_text($3::jsonb)) "
                                         "ORDER BY next_at_ms, id LIMIT $2",
                                     pqxx::params{nowMs, limit, dump(kinds)});

  std::vector<OwedRoadmapCall> calls;
  for (const auto& row : rows) calls.push_back(callFrom(row));
  return calls;
}

std::vector<UserId> PgRoadmapCalls::erasuresOwed(pqxx::work& txn) {
  const pqxx::result rows = txn.exec("SELECT target FROM owed_roadmap_calls WHERE kind = 'erase-account'");

  std::vector<UserId> accounts;
  for (const auto& row : rows) accounts.push_back(UserId{row["target"].as<std::string>()});
  return accounts;
}

std::vector<std::string> PgRoadmapCalls::otherKindsDue(std::int64_t nowMs) {
  Json::Value kinds(Json::arrayValue);
  for (const Lane lane : {Lane::prompt, Lane::plants, Lane::erasures})
    for (const CallKind kind : kindsOf(lane)) kinds.append(std::string(kindName(kind)));

  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec("SELECT DISTINCT kind FROM owed_roadmap_calls WHERE next_at_ms <= $1 "
                                     "AND kind NOT IN (SELECT jsonb_array_elements_text($2::jsonb)) ORDER BY kind",
                                     pqxx::params{nowMs, dump(kinds)});

  std::vector<std::string> others;
  for (const auto& row : rows) others.push_back(row["kind"].as<std::string>());
  return others;
}

std::optional<OwedRoadmapCall> PgRoadmapCalls::claimUnclaimedPlant(const UserId& account, const std::string& source,
                                                                   std::int64_t nowMs) {
  const OwedRoadmapCall plant{0, CallKind::plantSignupFork, OwedRoadmapCall::plantTarget(account, source)};
  const OwedRoadmapCall claim = plant.claimed(nowMs);

  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result rows =
      txn.exec("UPDATE owed_roadmap_calls SET next_at_ms = $2, version = version + 1 "
               "WHERE kind = 'plant-signup-fork' AND target = $1 AND version = 0 RETURNING " + std::string(kCallColumns),
               pqxx::params{claim.target, claim.nextAtMs});
  txn.commit();
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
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

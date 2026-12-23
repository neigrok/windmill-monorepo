#include "platform/product_services/PgOwedCalls.h"

#include "platform/adapters/json/JsonText.h"

#include <algorithm>
#include <stdexcept>
#include <utility>

namespace wm::product_services {

namespace {
const char* kCallColumns =
    "id, service, kind, target, body, attempts, next_at_ms, last_outcome, version, acknowledged";
// Whether the erasure of the account `$1` names is owed.
const std::string kErasureOwed =
    "EXISTS (SELECT 1 FROM owed_service_calls WHERE kind = 'erase-account' AND target = $1)";

// The account's release lock, held to the end of `txn`: every owing of its releases or its erasure takes it first, so each
// reads what the one before it committed.
void lockReleases(pqxx::work& txn, const UserId& account) {
  txn.exec("SELECT pg_advisory_xact_lock(hashtext('release-fence'), hashtext($1))", pqxx::params{account.str()});
}

// A row a read or a claim returned, whose service and kind it named, so one this backend calls.
OwedCall callFrom(const auto& row) {
  const std::optional<ProductService> service = parseProductService(row["service"].template as<std::string>());
  const std::optional<CallKind> kind = kindFrom(row["kind"].template as<std::string>());
  if (!service || !kind) throw std::logic_error("owed_service_calls answered a call its read did not name");
  return OwedCall{row["id"].template as<std::int64_t>(),
                  *service,
                  *kind,
                  row["target"].template as<std::string>(),
                  row["body"].template as<std::string>(),
                  row["attempts"].template as<int>(),
                  row["next_at_ms"].is_null() ? std::nullopt
                                              : std::optional(row["next_at_ms"].template as<std::int64_t>()),
                  row["last_outcome"].template as<std::string>(),
                  row["version"].template as<std::int64_t>(),
                  row["acknowledged"].template as<bool>()};
}

// Every service's call of the ending `call` is of, each held in `txn` in one order, so two acknowledgements of an ending
// take their turns.
std::vector<OwedCall> lockEnding(pqxx::work& txn, const OwedCall& call) {
  const pqxx::result rows = txn.exec("SELECT " + std::string(kCallColumns) +
                                         " FROM owed_service_calls WHERE kind = $1 AND target = $2 "
                                         "ORDER BY service FOR UPDATE",
                                     pqxx::params{std::string(kindName(call.kind)), call.target});

  std::vector<OwedCall> ending;
  for (const auto& row : rows) ending.push_back(callFrom(row));
  return ending;
}
}

PgOwedCalls::PgOwedCalls(std::shared_ptr<PgPool> pool, std::vector<ProductService> services)
    : pool_(std::move(pool)), services_(std::move(services)) {
  Json::Value names(Json::arrayValue);
  for (const ProductService service : services_) names.append(productServiceName(service));
  serviceNames_ = dump(names);
}

bool PgOwedCalls::configured(ProductService service) const {
  return std::find(services_.begin(), services_.end(), service) != services_.end();
}

int PgOwedCalls::adoptRoadmapCalls() {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result adopted = txn.exec(
      "WITH left_over AS (DELETE FROM owed_roadmap_calls RETURNING *) "
      "INSERT INTO owed_service_calls (service, kind, target, body, attempts, next_at_ms, last_outcome, version) "
      "SELECT 'roadmap', kind, target, body, attempts, next_at_ms, last_outcome, version FROM left_over ORDER BY id "
      "ON CONFLICT (service, kind, target) DO UPDATE SET body = excluded.body, attempts = excluded.attempts, "
      "next_at_ms = excluded.next_at_ms, last_outcome = excluded.last_outcome, version = owed_service_calls.version + 1 "
      "WHERE (nullif(owed_service_calls.body, '')::jsonb->>'order')::bigint "
      "< (nullif(excluded.body, '')::jsonb->>'order')::bigint");
  txn.commit();
  return static_cast<int>(adopted.affected_rows());
}

void PgOwedCalls::owePut(pqxx::work& txn, const UserId& account, const std::string& name) {
  const std::int64_t order = txn.exec("SELECT nextval('roadmap_name_orders')")[0][0].as<std::int64_t>();
  Json::Value body(Json::objectValue);
  body["name"] = name;
  body["order"] = Json::Int64{order};

  txn.exec("INSERT INTO owed_service_calls (service, kind, target, body, next_at_ms) "
           "SELECT service, 'put-account', $1, $2, 0 FROM jsonb_array_elements_text($3::jsonb) AS service "
           "ON CONFLICT (service, kind, target) DO UPDATE SET body = excluded.body, attempts = 0, last_outcome = '', "
           "next_at_ms = greatest(owed_service_calls.next_at_ms, excluded.next_at_ms), "
           "version = owed_service_calls.version + 1",
           pqxx::params{account.str(), dump(body), serviceNames_});
}

void PgOwedCalls::oweEchoes(pqxx::work& txn, const UserId& account, bool on, UnixMs answeredAtMs) {
  if (!configured(ProductService::journal)) return;

  txn.exec("INSERT INTO owed_service_calls (service, kind, target, body, next_at_ms) "
           "SELECT 'journal', 'put-echoes', $1, $2, 0 WHERE NOT " + kErasureOwed +
               " ON CONFLICT (service, kind, target) DO UPDATE SET body = excluded.body, attempts = 0, last_outcome = '', "
               "next_at_ms = greatest(owed_service_calls.next_at_ms, excluded.next_at_ms), "
               "version = owed_service_calls.version + 1",
           pqxx::params{account.str(), OwedCall::echoesBody(on, answeredAtMs)});
}

void PgOwedCalls::oweErasure(pqxx::work& txn, const UserId& account) {
  lockReleases(txn, account);
  txn.exec("DELETE FROM owed_service_calls WHERE kind IN ('put-account', 'put-echoes', 'release-fence') AND target = $1",
           pqxx::params{account.str()});
  txn.exec("DELETE FROM owed_service_calls WHERE kind = 'plant-signup-fork' AND starts_with(target, $1)",
           pqxx::params{OwedCall::plantTargetPrefix(account)});
  txn.exec("INSERT INTO owed_service_calls (service, kind, target, next_at_ms) "
           "SELECT service, 'erase-account', $1, 0 FROM jsonb_array_elements_text($2::jsonb) AS service "
           "ON CONFLICT (service, kind, target) DO NOTHING",
           pqxx::params{account.str(), serviceNames_});
}

std::vector<OwedCall> PgOwedCalls::oweHeldReleases(const UserId& account, std::int64_t nowMs) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  lockReleases(txn, account);
  const FenceOrder order{txn.exec("SELECT nextval('roadmap_fence_orders')")[0][0].as<std::int64_t>()};

  const pqxx::result rows = txn.exec(
      "INSERT INTO owed_service_calls (service, kind, target, body, next_at_ms) "
      "SELECT service, 'release-fence', $1, $2, $3::bigint FROM jsonb_array_elements_text($4::jsonb) AS service "
      "WHERE NOT " + kErasureOwed +
          " ON CONFLICT (service, kind, target) DO UPDATE SET body = excluded.body, next_at_ms = excluded.next_at_ms, "
          "attempts = 0, last_outcome = '', version = owed_service_calls.version + 1 RETURNING " + kCallColumns,
      pqxx::params{account.str(), OwedCall::fenceBody(order), nowMs + OwedCall::kFenceHoldMs, serviceNames_});
  txn.commit();

  std::vector<OwedCall> releases;
  for (const auto& row : rows) releases.push_back(callFrom(row));
  return releases;
}

std::vector<ProductService> PgOwedCalls::oweReleasesNow(const UserId& account, FenceOrder order) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  lockReleases(txn, account);

  const pqxx::result rows = txn.exec(
      "INSERT INTO owed_service_calls (service, kind, target, body, next_at_ms) "
      "SELECT service, 'release-fence', $1, $2, 0 FROM jsonb_array_elements_text($3::jsonb) AS service "
      "WHERE NOT " + kErasureOwed +
          " ON CONFLICT (service, kind, target) DO UPDATE SET body = excluded.body, next_at_ms = 0, attempts = 0, "
          "last_outcome = '', version = owed_service_calls.version + 1 "
          "WHERE (owed_service_calls.body::jsonb->>'order')::bigint <= (excluded.body::jsonb->>'order')::bigint "
          "RETURNING " + kCallColumns,
      pqxx::params{account.str(), OwedCall::fenceBody(order), serviceNames_});
  txn.commit();

  std::vector<ProductService> owed;
  for (const auto& row : rows) owed.push_back(callFrom(row).service);
  return owed;
}

bool PgOwedCalls::removeRelease(pqxx::work& txn, const UserId& account, std::int64_t id, std::int64_t version) {
  lockReleases(txn, account);

  const pqxx::result removed =
      txn.exec("DELETE FROM owed_service_calls WHERE id = $1 AND version = $2 AND kind = 'release-fence'",
               pqxx::params{id, version});
  return removed.affected_rows() != 0;
}

bool PgOwedCalls::erasureOwed(pqxx::work& txn, const UserId& account) {
  return txn.exec("SELECT " + kErasureOwed, pqxx::params{account.str()})[0][0].as<bool>();
}

std::optional<OwedCall> PgOwedCalls::owedRelease(pqxx::work& txn, ProductService service, const UserId& account) {
  const pqxx::result rows =
      txn.exec("SELECT " + std::string(kCallColumns) +
                   " FROM owed_service_calls WHERE service = $1 AND kind = 'release-fence' AND target = $2",
               pqxx::params{productServiceName(service), account.str()});
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
}

void PgOwedCalls::owePlant(pqxx::work& txn, const UserId& account, const std::string& source, std::int64_t nowMs) {
  if (!configured(ProductService::roadmap)) return;
  Json::Value body(Json::objectValue);
  body["source"] = source;
  body["account"] = account.str();
  const OwedCall plant{0, ProductService::roadmap, CallKind::plantSignupFork, OwedCall::plantTarget(account, source),
                       dump(body)};
  const OwedCall heldBySignIn = plant.claimed(nowMs);

  txn.exec("INSERT INTO owed_service_calls (service, kind, target, body, next_at_ms) "
           "VALUES ('roadmap', 'plant-signup-fork', $1, $2, $3) ON CONFLICT (service, kind, target) DO NOTHING",
           pqxx::params{heldBySignIn.target, heldBySignIn.body, heldBySignIn.nextAtMs});
}

void PgOwedCalls::oweRevokes(pqxx::work& txn, const std::vector<std::string>& credentialIds) {
  if (credentialIds.empty()) return;
  Json::Value ids(Json::arrayValue);
  for (const std::string& id : credentialIds) ids.append(id);

  txn.exec("INSERT INTO owed_service_calls (service, kind, target, next_at_ms) "
           "SELECT service, 'revoke-credential', id, 0 FROM jsonb_array_elements_text($1::jsonb) AS id "
           "CROSS JOIN jsonb_array_elements_text($2::jsonb) AS service "
           "ON CONFLICT (service, kind, target) DO NOTHING",
           pqxx::params{dump(ids), serviceNames_});
}

std::vector<OwedCall> PgOwedCalls::due(ProductService service, Lane lane, std::int64_t nowMs, int limit) {
  Json::Value kinds(Json::arrayValue);
  for (const CallKind kind : calledKinds(service, lane)) kinds.append(std::string(kindName(kind)));

  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT " + std::string(kCallColumns) +
          " FROM owed_service_calls owed WHERE service = $1 AND next_at_ms <= $2 "
          "AND kind IN (SELECT jsonb_array_elements_text($3::jsonb)) "
          "AND NOT (kind = 'put-echoes' AND EXISTS (SELECT 1 FROM owed_service_calls named "
          "WHERE named.service = owed.service AND named.kind = 'put-account' AND named.target = owed.target)) "
          "ORDER BY next_at_ms, id LIMIT $4",
      pqxx::params{productServiceName(service), nowMs, dump(kinds), limit});

  std::vector<OwedCall> calls;
  for (const auto& row : rows) calls.push_back(callFrom(row));
  return calls;
}

std::vector<UserId> PgOwedCalls::erasuresOwed(pqxx::work& txn) {
  const pqxx::result rows =
      txn.exec("SELECT DISTINCT target FROM owed_service_calls WHERE kind = 'erase-account'");

  std::vector<UserId> accounts;
  for (const auto& row : rows) accounts.push_back(UserId{row["target"].as<std::string>()});
  return accounts;
}

std::vector<std::string> PgOwedCalls::otherKindsDue(ProductService service, std::int64_t nowMs) {
  Json::Value kinds(Json::arrayValue);
  for (const Lane lane : kLanes)
    for (const CallKind kind : calledKinds(service, lane)) kinds.append(std::string(kindName(kind)));

  PgLease lease{*pool_};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows =
      txn.exec("SELECT DISTINCT kind FROM owed_service_calls WHERE service = $1 AND next_at_ms <= $2 "
               "AND kind NOT IN (SELECT jsonb_array_elements_text($3::jsonb)) ORDER BY kind",
               pqxx::params{productServiceName(service), nowMs, dump(kinds)});

  std::vector<std::string> others;
  for (const auto& row : rows) others.push_back(row["kind"].as<std::string>());
  return others;
}

std::optional<OwedCall> PgOwedCalls::claimUnclaimedPlant(const UserId& account, const std::string& source,
                                                         std::int64_t nowMs) {
  const OwedCall plant{0, ProductService::roadmap, CallKind::plantSignupFork, OwedCall::plantTarget(account, source)};
  const OwedCall claim = plant.claimed(nowMs);

  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result rows =
      txn.exec("UPDATE owed_service_calls SET next_at_ms = $2, version = version + 1 "
               "WHERE service = 'roadmap' AND kind = 'plant-signup-fork' AND target = $1 AND version = 0 RETURNING " +
                   std::string(kCallColumns),
               pqxx::params{claim.target, claim.nextAtMs});
  txn.commit();
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
}

std::optional<OwedCall> PgOwedCalls::update(const OwedCall& call) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result rows =
      txn.exec("UPDATE owed_service_calls SET attempts = $3, next_at_ms = $4, last_outcome = $5, version = version + 1 "
               "WHERE id = $1 AND version = $2 RETURNING " + std::string(kCallColumns),
               pqxx::params{call.id, call.version, call.attempts, call.nextAtMs, call.lastOutcome});
  txn.commit();
  if (rows.empty()) return std::nullopt;
  return callFrom(rows[0]);
}

bool PgOwedCalls::remove(const OwedCall& call) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result removed =
      txn.exec("DELETE FROM owed_service_calls WHERE id = $1 AND version = $2", pqxx::params{call.id, call.version});
  txn.commit();
  return removed.affected_rows() != 0;
}

Acknowledgement PgOwedCalls::acknowledge(const OwedCall& call) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  // The account's lock ahead of its rows, as every owing of its erasure takes them.
  if (call.kind == CallKind::eraseAccount) lockReleases(txn, UserId{call.target});
  const std::vector<OwedCall> standing = lockEnding(txn, call);
  const bool moved = std::none_of(standing.begin(), standing.end(), [&call](const OwedCall& owed) {
    return owed.id == call.id && owed.version == call.version;
  });
  if (moved) return Acknowledgement::moved;

  switch (call.kind) {
    case CallKind::eraseAccount:
      oweErasure(txn, UserId{call.target});
      break;
    case CallKind::revokeCredential:
      oweRevokes(txn, {call.target});
      break;
    case CallKind::putAccount:
    case CallKind::plantSignupFork:
    case CallKind::releaseFence:
    case CallKind::putEchoes:
      throw std::logic_error("a " + std::string(kindName(call.kind)) + " call ends nothing here, so no service's "
                             "acknowledgement of it waits for another's");
  }
  if (call.completes(lockEnding(txn, call))) {
    txn.commit();
    return Acknowledgement::last;
  }

  txn.exec("UPDATE owed_service_calls SET acknowledged = true, next_at_ms = null, last_outcome = '204', "
           "version = version + 1 WHERE id = $1",
           pqxx::params{call.id});
  txn.commit();
  return Acknowledgement::awaited;
}

bool PgOwedCalls::removeEnding(const OwedCall& call) {
  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  const pqxx::result removed =
      txn.exec("DELETE FROM owed_service_calls WHERE kind = $3 AND target = $4 AND (acknowledged OR id = $1) "
               "AND EXISTS (SELECT 1 FROM owed_service_calls WHERE id = $1 AND version = $2)",
               pqxx::params{call.id, call.version, std::string(kindName(call.kind)), call.target});
  txn.commit();
  return removed.affected_rows() != 0;
}

}

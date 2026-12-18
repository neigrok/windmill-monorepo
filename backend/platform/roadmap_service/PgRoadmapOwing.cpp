#include "platform/roadmap_service/PgRoadmapOwing.h"

#include "platform/adapters/json/JsonText.h"

#include <json/json.h>

#include <utility>
#include <vector>

namespace wm::roadmap_service {

PgRoadmapOwing::PgRoadmapOwing(std::shared_ptr<PgPool> pool, std::shared_ptr<PgRoadmapCalls> calls)
    : pool_(std::move(pool)), calls_(std::move(calls)) {}

void PgRoadmapOwing::endCredentials(pqxx::work& txn, Credential kind, const pqxx::result& selected) {
  if (selected.empty()) return;

  const pqxx::result marked = txn.exec("UPDATE " + std::string(tableOf(kind)) +
                                           " SET revoked_ms = (extract(epoch from clock_timestamp()) * 1000)::bigint "
                                           "WHERE " + kAmongIds + " AND revoked_ms IS NULL RETURNING id::text",
                                       pqxx::params{idsOf(selected)});

  std::vector<std::string> ids;
  for (const auto& row : marked) ids.push_back(row["id"].as<std::string>());
  calls_->oweRevokes(txn, ids);
}

void PgRoadmapOwing::accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) {
  calls_->owePut(txn, account, name);
}

RoadmapOwing::Erasure PgRoadmapOwing::accountEnded(pqxx::work& txn, const UserId& account) {
  calls_->oweErasure(txn, account);
  return Erasure::owed;
}

void PgRoadmapOwing::credentialRevoked(const std::string& id) {
  Json::Value ids(Json::arrayValue);
  ids.append(id);
  const std::string listed = dump(ids);

  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM sessions WHERE " + std::string(kAmongIds) + " AND revoked_ms IS NOT NULL", pqxx::params{listed});
  txn.exec("DELETE FROM mcp_keys WHERE " + std::string(kAmongIds) + " AND revoked_ms IS NOT NULL", pqxx::params{listed});
  txn.exec("WITH dropped AS (DELETE FROM oauth_grants WHERE " + std::string(kAmongIds) +
               " AND revoked_ms IS NOT NULL RETURNING user_id, client_id) "
               "DELETE FROM oauth_tokens t USING dropped WHERE t.user_id = dropped.user_id AND t.client_id = dropped.client_id",
           pqxx::params{listed});
  txn.commit();
}

}

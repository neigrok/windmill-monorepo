#include "platform/roadmap_service/PgCredentialEnds.h"

#include "platform/adapters/json/JsonText.h"

#include <json/json.h>

#include <utility>

namespace wm::roadmap_service {

namespace {
const char* table(PgCredentialEnds::Kind kind) {
  switch (kind) {
    case PgCredentialEnds::Kind::session: return "sessions";
    case PgCredentialEnds::Kind::mcpKey: return "mcp_keys";
    case PgCredentialEnds::Kind::oauthGrant: return "oauth_grants";
  }
  return "";
}

const char* kAmongIds = " id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)";
}

PgCredentialEnds::PgCredentialEnds(std::shared_ptr<PgPool> pool, bool owed) : pool_(std::move(pool)), owed_(owed) {}

void PgCredentialEnds::end(pqxx::transaction_base& txn, Kind kind, const pqxx::result& selected) const {
  if (selected.empty()) return;
  Json::Value among(Json::arrayValue);
  for (const auto& row : selected) among.append(row["id"].as<std::string>());
  const std::string listed = dump(among);

  if (!owed_) {
    txn.exec("DELETE FROM " + std::string(table(kind)) + " WHERE" + kAmongIds, pqxx::params{listed});
    return;
  }

  txn.exec("WITH marked AS (UPDATE " + std::string(table(kind)) +
               " SET revoked_ms = (extract(epoch from clock_timestamp()) * 1000)::bigint WHERE" + kAmongIds +
               " AND revoked_ms IS NULL RETURNING id) "
               "INSERT INTO owed_roadmap_calls (kind, target, next_at_ms) "
               "SELECT 'revoke-credential', id::text, 0 FROM marked "
               "ON CONFLICT (kind, target) DO NOTHING",
           pqxx::params{listed});
}

void PgCredentialEnds::dropRevoked(const std::string& id) {
  Json::Value among(Json::arrayValue);
  among.append(id);
  const std::string listed = dump(among);

  PgLease lease{*pool_};
  pqxx::work txn{*lease};
  for (const Kind kind : {Kind::session, Kind::mcpKey, Kind::oauthGrant})
    txn.exec("DELETE FROM " + std::string(table(kind)) + " WHERE" + kAmongIds + " AND revoked_ms IS NOT NULL",
             pqxx::params{listed});
  txn.commit();
}

}

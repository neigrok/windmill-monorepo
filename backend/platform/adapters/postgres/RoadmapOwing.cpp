#include "platform/adapters/postgres/RoadmapOwing.h"

#include "platform/adapters/json/JsonText.h"

#include <json/json.h>

namespace wm {

std::string RoadmapOwing::idsOf(const pqxx::result& selected) {
  Json::Value ids(Json::arrayValue);
  for (const auto& row : selected) ids.append(row["id"].as<std::string>());
  return dump(ids);
}

const char* RoadmapOwing::tableOf(Credential kind) {
  switch (kind) {
    case Credential::session: return "sessions";
    case Credential::mcpKey: return "mcp_keys";
    case Credential::oauthGrant: return "oauth_grants";
  }
  return "";
}

void OwingNothing::endCredentials(pqxx::work& txn, Credential kind, const pqxx::result& selected) {
  if (selected.empty()) return;
  const std::string ids = idsOf(selected);

  if (kind == Credential::oauthGrant)
    txn.exec("DELETE FROM oauth_tokens t USING oauth_grants g WHERE g." + std::string(kAmongIds) +
                 " AND t.user_id = g.user_id AND t.client_id = g.client_id",
             pqxx::params{ids});
  txn.exec("DELETE FROM " + std::string(tableOf(kind)) + " WHERE " + kAmongIds, pqxx::params{ids});
}

void OwingNothing::accountNamed(pqxx::work&, const UserId&, const std::string&) {}

RoadmapOwing::Erasure OwingNothing::accountEnded(pqxx::work&, const UserId&) { return Erasure::now; }

void OwingNothing::credentialRevoked(const std::string&) {}

}

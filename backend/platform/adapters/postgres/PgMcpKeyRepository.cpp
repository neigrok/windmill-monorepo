#include "platform/adapters/postgres/PgMcpKeyRepository.h"

#include "platform/adapters/postgres/PgPool.h"

#include <pqxx/pqxx>

namespace wm {

using roadmap_service::PgCredentialEnds;

PgMcpKeyRepository::PgMcpKeyRepository(std::shared_ptr<PgPool> pool, std::shared_ptr<PgCredentialEnds> ends)
    : pool_(std::move(pool)), ends_(ends ? std::move(ends) : std::make_shared<PgCredentialEnds>(pool_, false)) {}

std::optional<std::string> PgMcpKeyRepository::insert(const std::string& tokenDigest, const UserId& user,
    const std::string& name, long long createdMs, const std::string& sessionDigest) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // The account first, as both closes lock it first: a close holding it is waited out and read again once it commits.
  if (txn.exec_params("SELECT 1 FROM users WHERE id = $1::uuid AND deleted_at IS NULL FOR SHARE", user.str()).empty())
    return std::nullopt;
  if (txn.exec_params("SELECT 1 FROM sessions WHERE token_hash = $1 AND user_id = $2::uuid AND expires_ms > $3 AND revoked_ms IS NULL "
                      "FOR SHARE",
                      sessionDigest, user.str(), createdMs).empty())
    return std::nullopt;
  pqxx::result rows = txn.exec_params(
      "INSERT INTO mcp_keys (token_hash, user_id, name, created_ms) "
      "VALUES ($1, $2::uuid, $3, $4) RETURNING id::text",
      tokenDigest, user.str(), name, createdMs);
  txn.commit();
  return rows[0]["id"].as<std::string>();
}

std::vector<McpKeyRow> PgMcpKeyRepository::list(const UserId& user) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT id::text, name, created_ms, last_used_ms FROM mcp_keys "
      "WHERE user_id = $1::uuid AND revoked_ms IS NULL ORDER BY created_ms DESC",
      user.str());

  std::vector<McpKeyRow> keys;
  keys.reserve(rows.size());
  for (const auto& row : rows) {
    std::optional<long long> lastUsed;
    if (!row["last_used_ms"].is_null()) lastUsed = row["last_used_ms"].as<long long>();
    keys.push_back(McpKeyRow{row["id"].as<std::string>(), row["name"].as<std::string>(),
                             row["created_ms"].as<long long>(), lastUsed});
  }
  return keys;
}

bool PgMcpKeyRepository::revoke(const UserId& user, const std::string& id) {
  // Compare id::text (not $1::uuid) so a malformed path id matches nothing instead of raising.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const pqxx::result rows = txn.exec_params(
      "SELECT id::text FROM mcp_keys WHERE id::text = $1 AND user_id = $2::uuid AND revoked_ms IS NULL FOR UPDATE",
      id, user.str());
  if (rows.empty()) return false;

  ends_->end(txn, PgCredentialEnds::Kind::mcpKey, rows);
  txn.commit();
  return true;
}

std::size_t PgMcpKeyRepository::revokeAll(pqxx::work& txn, const UserId& user) {
  const pqxx::result rows = txn.exec_params(
      "SELECT id::text FROM mcp_keys WHERE user_id = $1::uuid AND revoked_ms IS NULL ORDER BY id FOR UPDATE", user.str());
  ends_->end(txn, PgCredentialEnds::Kind::mcpKey, rows);
  return rows.size();
}

std::optional<ActiveKey> PgMcpKeyRepository::findActiveKey(const std::string& tokenDigest, long long nowMs) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT k.user_id::text, k.scope, k.id::text, k.name, k.expires_ms FROM mcp_keys k JOIN users u ON u.id = k.user_id "
      "WHERE k.token_hash = $1 AND u.deleted_at IS NULL AND k.revoked_ms IS NULL "
      "AND (k.expires_ms IS NULL OR k.expires_ms > $2)",
      tokenDigest, nowMs);
  if (rows.empty()) return std::nullopt;
  const auto& row = rows[0];
  const auto expires = row["expires_ms"];
  return ActiveKey{UserId{row["user_id"].as<std::string>()}, row["scope"].as<std::string>(),
                   row["id"].as<std::string>(), row["name"].as<std::string>(),
                   expires.is_null() ? std::nullopt : std::optional(expires.as<long long>())};
}

void PgMcpKeyRepository::touchUsed(const std::string& tokenDigest, long long nowMs, long long throttleMs) {
  // A no-op inside the throttle window, so a busy client does not write on every key check.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(
      // $2 - $3 alone is unknown-minus-unknown to Postgres (bind params are untyped) and won't
      // resolve; cast so the throttle threshold (now - window) is unambiguous bigint arithmetic.
      "UPDATE mcp_keys SET last_used_ms = $2 "
      "WHERE token_hash = $1 AND revoked_ms IS NULL AND (last_used_ms IS NULL OR last_used_ms < $2::bigint - $3::bigint)",
      tokenDigest, nowMs, throttleMs);
  txn.commit();
}

}

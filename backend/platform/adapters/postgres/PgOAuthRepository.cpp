#include "platform/adapters/postgres/PgOAuthRepository.h"

#include "platform/adapters/postgres/PgPool.h"

#include <pqxx/pqxx>

namespace wm {

namespace {
// A Postgres text[] literal, each element double-quoted with quotes/backslashes escaped.
std::string arrayLiteral(const std::vector<std::string>& items) {
  std::string out = "{";
  for (std::size_t i = 0; i < items.size(); ++i) {
    if (i) out += ',';
    out += '"';
    for (char c : items[i]) {
      if (c == '"' || c == '\\') out += '\\';
      out += c;
    }
    out += '"';
  }
  out += '}';
  return out;
}

// Parse a Postgres text[] literal ({"a","b"}) back into its elements.
std::vector<std::string> parseArrayLiteral(const std::string& literal) {
  std::vector<std::string> out;
  std::size_t i = literal.find('{');
  if (i == std::string::npos) return out;
  ++i;
  while (i < literal.size() && literal[i] != '}') {
    if (literal[i] == ',') { ++i; continue; }
    std::string value;
    if (literal[i] == '"') {
      for (++i; i < literal.size() && literal[i] != '"'; ++i) {
        if (literal[i] == '\\' && i + 1 < literal.size()) ++i;
        value += literal[i];
      }
      ++i;  // closing quote
    } else {
      for (; i < literal.size() && literal[i] != ',' && literal[i] != '}'; ++i) value += literal[i];
    }
    out.push_back(std::move(value));
  }
  return out;
}

// The token whose `digestColumn` holds `digest`.
std::optional<ActingToken> actingToken(PgPool& pool, const std::string& digestColumn, const std::string& digest) {
  PgLease conn{pool};
  pqxx::work txn{*conn};
  const pqxx::result rows = txn.exec_params(
      "SELECT t.client_id, t.user_id::text, t.resource, t.scope, t.expires_ms, t.account_generation, "
      "coalesce(c.client_name, '') AS client_name, g.id::text AS grant_id, g.scope AS grant_scope "
      "FROM oauth_tokens t JOIN users u ON u.id = t.user_id "
      "JOIN oauth_grants g ON g.user_id = t.user_id AND g.client_id = t.client_id "
      "LEFT JOIN oauth_clients c ON c.client_id = t.client_id "
      "WHERE t." + digestColumn + " = $1 AND u.deleted_at IS NULL AND u.oauth_generation = t.account_generation "
      "AND g.revoked_ms IS NULL",
      digest);
  if (rows.empty()) return std::nullopt;
  const auto& row = rows[0];
  return ActingToken{StoredToken{row["client_id"].as<std::string>(), UserId{row["user_id"].as<std::string>()},
                                 row["resource"].as<std::string>(), row["scope"].as<std::string>(),
                                 static_cast<UnixMs>(row["expires_ms"].as<long long>()),
                                 row["account_generation"].as<std::uint64_t>()},
                     row["client_name"].as<std::string>(),
                     StandingGrant{row["grant_id"].as<std::string>(), row["grant_scope"].as<std::string>()}};
}
}

PgOAuthRepository::PgOAuthRepository(std::shared_ptr<PgPool> pool, std::shared_ptr<ServiceOwing> owing)
    : pool_(std::move(pool)), owing_(owing ? std::move(owing) : std::make_shared<OwingNothing>()) {}

void PgOAuthRepository::registerClient(const OAuthClient& client) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(
      "INSERT INTO oauth_clients (client_id, redirect_uris, client_name) VALUES ($1, $2::text[], $3)",
      client.clientId, arrayLiteral(client.redirectUris), client.name);
  txn.commit();
}

int PgOAuthRepository::unattachedClientsSince(UnixMs sinceMs) {
  // One hour of registrations, by the created_at index — the window keeps it an index range scan.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  return txn
      .exec_params("SELECT count(*)::int FROM oauth_clients c "
                   "WHERE c.created_at > to_timestamp($1::bigint / 1000.0) AND NOT EXISTS "
                   "(SELECT 1 FROM oauth_grants g WHERE g.client_id = c.client_id)",
                   static_cast<long long>(sinceMs))[0][0]
      .as<int>();
}

std::optional<OAuthClient> PgOAuthRepository::findClient(const std::string& clientId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT redirect_uris::text, client_name FROM oauth_clients WHERE client_id = $1", clientId);
  if (rows.empty()) return std::nullopt;
  return OAuthClient{clientId, parseArrayLiteral(rows[0]["redirect_uris"].as<std::string>()),
                     rows[0]["client_name"].as<std::string>()};
}

bool PgOAuthRepository::insertCode(const std::string& codeDigest, const StoredCode& code,
                                   const std::string& sessionDigest, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto account = txn.exec_params(
      "SELECT oauth_generation FROM users WHERE id = $1::uuid AND deleted_at IS NULL FOR UPDATE", code.user.str());
  if (account.empty()) return false;
  const auto session = txn.exec_params(
      "SELECT 1 FROM sessions WHERE token_hash = $1 AND user_id = $2::uuid AND expires_ms > $3 AND revoked_ms IS NULL "
      "FOR UPDATE",
      sessionDigest, code.user.str(), now);
  if (session.empty()) return false;
  txn.exec_params(
      "INSERT INTO oauth_codes (code_hash, client_id, user_id, redirect_uri, code_challenge, "
      "resource, scope, expires_ms, account_generation, session_hash) VALUES ($1, $2, $3::uuid, $4, $5, $6, $7, $8, $9, $10)",
      codeDigest, code.clientId, code.user.str(), code.redirectUri, code.codeChallenge, code.resource,
      code.scope, static_cast<long long>(code.expiresAt), account[0][0].as<std::uint64_t>(), sessionDigest);
  txn.commit();
  return true;
}

std::optional<StoredCode> PgOAuthRepository::takeCode(const std::string& codeDigest, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // The code is spent whatever its session's state; the session is read in the statement that spends it. A code from
  // before codes named their session names none, and is spent for nothing.
  pqxx::result rows = txn.exec_params(
      "DELETE FROM oauth_codes c WHERE c.code_hash = $1 "
      "RETURNING c.client_id, c.user_id::text, c.redirect_uri, c.code_challenge, c.resource, c.scope, c.expires_ms, "
      "c.account_generation, EXISTS (SELECT 1 FROM sessions s WHERE s.token_hash = c.session_hash "
      "AND s.user_id = c.user_id AND s.expires_ms > $2 AND s.revoked_ms IS NULL) AS session_live",
      codeDigest, static_cast<long long>(now));
  txn.commit();
  if (rows.empty() || !rows[0]["session_live"].as<bool>()) return std::nullopt;
  const auto& row = rows[0];
  return StoredCode{row["client_id"].as<std::string>(), UserId{row["user_id"].as<std::string>()},
                    row["redirect_uri"].as<std::string>(), row["code_challenge"].as<std::string>(),
                    row["resource"].as<std::string>(), row["scope"].as<std::string>(),
                    static_cast<UnixMs>(row["expires_ms"].as<long long>()), row["account_generation"].as<std::uint64_t>()};
}

bool PgOAuthRepository::insertToken(const std::string& accessDigest, const std::string& refreshDigest,
                                    const StoredToken& token, UnixMs refreshExpiresAt, UnixMs grantAt) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  const auto account = txn.exec_params(
      "SELECT 1 FROM users WHERE id = $1::uuid AND deleted_at IS NULL AND oauth_generation = $2 FOR UPDATE",
      token.user.str(), token.accountGeneration);
  if (account.empty()) return false;

  // The grant's row is held whatever it reads, as a revocation and a refresh hold it, so a revocation commits wholly
  // before or after this. A consent revoked and not yet forgotten is given anew: the tokens it kept, refused since the
  // revocation, go now.
  const pqxx::result grant = txn.exec_params(
      "SELECT revoked_ms IS NULL AS live FROM oauth_grants WHERE user_id = $1::uuid AND client_id = $2 FOR UPDATE",
      token.user.str(), token.clientId);
  if (!grant.empty() && !grant[0]["live"].as<bool>())
    txn.exec_params("DELETE FROM oauth_tokens WHERE user_id = $1::uuid AND client_id = $2", token.user.str(), token.clientId);

  txn.exec_params(
      "INSERT INTO oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, scope, "
      "expires_ms, refresh_expires_ms, account_generation) VALUES ($1, $2, $3, $4::uuid, $5, $6, $7, $8, $9)",
      accessDigest, refreshDigest, token.clientId, token.user.str(), token.resource, token.scope,
      static_cast<long long>(token.expiresAt), static_cast<long long>(refreshExpiresAt), token.accountGeneration);
  txn.exec_params(
      "INSERT INTO oauth_grants (user_id, client_id, granted_ms, last_used_ms, scope) "
      "VALUES ($1::uuid, $2, $3, $3, $4) ON CONFLICT (user_id, client_id) DO UPDATE SET "
      "id = CASE WHEN oauth_grants.revoked_ms IS NULL THEN oauth_grants.id ELSE gen_random_uuid() END, "
      "granted_ms = CASE WHEN oauth_grants.revoked_ms IS NULL THEN least(oauth_grants.granted_ms, excluded.granted_ms) "
      "ELSE excluded.granted_ms END, "
      "last_used_ms = excluded.last_used_ms, scope = excluded.scope, revoked_ms = NULL",
      token.user.str(), token.clientId, grantAt, token.scope);
  txn.commit();
  return true;
}

std::optional<ActingToken> PgOAuthRepository::findAccessToken(const std::string& accessDigest) {
  return actingToken(*pool_, "token_hash", accessDigest);
}

std::optional<ActingToken> PgOAuthRepository::findRefreshToken(const std::string& refreshDigest) {
  return actingToken(*pool_, "refresh_hash", refreshDigest);
}

RefreshRotation PgOAuthRepository::refresh(const std::string& refreshDigest, const std::string& clientId,
                                           const RefreshedPair& pair, UnixMs now) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};

  // The account's row, then the token's grant, held before the token is spent: the order a close and a revocation take
  // them in. A token no grant stands behind, issued before they were kept, is refreshed no more.
  const pqxx::result presented =
      txn.exec_params("SELECT user_id::text, client_id FROM oauth_tokens WHERE refresh_hash = $1", refreshDigest);
  if (presented.empty()) return RefreshRotation{RefreshOutcome::unknown, std::nullopt};
  const std::string user = presented[0]["user_id"].as<std::string>();
  const std::string client = presented[0]["client_id"].as<std::string>();
  txn.exec_params("SELECT 1 FROM users WHERE id = $1::uuid FOR UPDATE", user);
  const pqxx::result grant = txn.exec_params(
      "SELECT revoked_ms IS NULL AS live FROM oauth_grants WHERE user_id = $1::uuid AND client_id = $2 FOR UPDATE", user,
      client);
  if (grant.empty() || !grant[0]["live"].as<bool>()) return RefreshRotation{RefreshOutcome::unknown, std::nullopt};

  // The row is SPENT, not deleted: one UPDATE stamps rotated_ms and expires the access token that
  // shared the row, leaving a tombstone that makes a second presentation recognisable as reuse.
  pqxx::result rotated = txn.exec_params(
      "UPDATE oauth_tokens SET rotated_ms = $2, expires_ms = 0 "
      "WHERE refresh_hash = $1 AND rotated_ms IS NULL AND refresh_expires_ms > $2 "
      "AND EXISTS (SELECT 1 FROM users u WHERE u.id = oauth_tokens.user_id "
      "AND u.deleted_at IS NULL AND u.oauth_generation = oauth_tokens.account_generation) "
      "RETURNING client_id, user_id::text, resource, scope, account_generation",
      refreshDigest, static_cast<long long>(now));
  if (rotated.empty()) {
    // Nothing to rotate: either this was never a refresh token here, or it was one and is spent —
    // and only the second is a breach signal, which the tombstone is what tells the two apart.
    pqxx::result spent = txn.exec_params(
        "SELECT t.client_id, t.user_id::text, t.resource, t.scope, t.rotated_ms, t.account_generation "
        "FROM oauth_tokens t JOIN users u ON u.id = t.user_id WHERE t.refresh_hash = $1 "
        "AND t.rotated_ms IS NOT NULL AND u.deleted_at IS NULL AND u.oauth_generation = t.account_generation",
        refreshDigest);
    txn.commit();
    if (spent.empty()) return RefreshRotation{RefreshOutcome::unknown, std::nullopt};
    const auto& row = spent[0];
    // The stamp rides along: whether a second presentation is a thief or a retry is a question about
    // HOW LONG AGO the first one landed, and only the caller holds the policy.
    return RefreshRotation{RefreshOutcome::reused,
                           StoredToken{row["client_id"].as<std::string>(), UserId{row["user_id"].as<std::string>()},
                                       row["resource"].as<std::string>(), row["scope"].as<std::string>(), 0,
                                       row["account_generation"].as<std::uint64_t>()},
                           static_cast<UnixMs>(row["rotated_ms"].as<long long>())};
  }

  const auto& row = rotated[0];
  // Expiry is not among the columns: this row is freshly spent.
  const StoredToken spent{row["client_id"].as<std::string>(), UserId{row["user_id"].as<std::string>()},
                          row["resource"].as<std::string>(), row["scope"].as<std::string>(), 0,
                          row["account_generation"].as<std::uint64_t>()};
  if (spent.clientId != clientId) {
    txn.commit();
    return RefreshRotation{RefreshOutcome::foreignClient, spent, now};
  }

  txn.exec_params(
      "INSERT INTO oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, scope, "
      "expires_ms, refresh_expires_ms, account_generation) VALUES ($1, $2, $3, $4::uuid, $5, $6, $7, $8, $9)",
      pair.accessDigest, pair.refreshDigest, spent.clientId, spent.user.str(), spent.resource, pair.scope,
      static_cast<long long>(pair.accessExpiresAt), static_cast<long long>(pair.refreshExpiresAt),
      spent.accountGeneration);
  txn.commit();
  return RefreshRotation{RefreshOutcome::rotated, spent, now};
}

void PgOAuthRepository::touchGrantUsed(const UserId& user, const std::string& clientId, UnixMs now,
                                       UnixMs minIntervalMs) {
  // A no-op inside the throttle window, so a busy client does not write on every token check.
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  txn.exec_params(
      "UPDATE oauth_grants SET last_used_ms = $3 "
      "WHERE user_id = $1::uuid AND client_id = $2 AND revoked_ms IS NULL AND $3 - last_used_ms > $4",
      user.str(), clientId, static_cast<long long>(now), static_cast<long long>(minIntervalMs));
  txn.commit();
}

std::vector<GrantView> PgOAuthRepository::listGrants(const UserId& user) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // A token past its refresh expiry is swept (PgRetentionStore), so one still here and unspent stands for a live sign-in.
  pqxx::result rows = txn.exec_params(
      "SELECT g.client_id, coalesce(c.client_name, '') AS client_name, g.granted_ms, g.last_used_ms, g.scope, "
      "ARRAY(SELECT DISTINCT t.resource FROM oauth_tokens t WHERE t.user_id = g.user_id AND t.client_id = g.client_id "
      "AND t.rotated_ms IS NULL ORDER BY t.resource)::text AS resources "
      "FROM oauth_grants g LEFT JOIN oauth_clients c ON c.client_id = g.client_id "
      "WHERE g.user_id = $1::uuid AND g.revoked_ms IS NULL ORDER BY g.last_used_ms DESC, g.granted_ms DESC",
      user.str());

  std::vector<GrantView> grants;
  grants.reserve(rows.size());
  for (const auto& row : rows)
    grants.push_back(GrantView{row["client_id"].as<std::string>(), row["client_name"].as<std::string>(),
                               static_cast<UnixMs>(row["granted_ms"].as<long long>()),
                               static_cast<UnixMs>(row["last_used_ms"].as<long long>()),
                               row["scope"].as<std::string>(), parseArrayLiteral(row["resources"].as<std::string>())});
  return grants;
}

void PgOAuthRepository::revokeGrant(const UserId& user, const std::string& clientId) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  // The grant's row is held before anything of it goes, as a refresh holds it before it spends a token.
  const pqxx::result grants = txn.exec_params(
      "SELECT id::text, revoked_ms IS NULL AS live FROM oauth_grants WHERE user_id = $1::uuid AND client_id = $2 "
      "FOR UPDATE",
      user.str(), clientId);
  txn.exec_params("DELETE FROM oauth_codes WHERE user_id = $1::uuid AND client_id = $2", user.str(), clientId);

  if (grants.empty()) {
    // Tokens from before grants were kept have no grant to end with.
    txn.exec_params("DELETE FROM oauth_tokens WHERE user_id = $1::uuid AND client_id = $2", user.str(), clientId);
    txn.commit();
    return;
  }

  if (grants[0]["live"].as<bool>()) endGrants(txn, grants);
  txn.commit();
}

void PgOAuthRepository::revokeAllGrants(pqxx::work& txn, const UserId& user) {
  const pqxx::result grants = txn.exec_params(
      "SELECT id::text FROM oauth_grants WHERE user_id = $1::uuid AND revoked_ms IS NULL ORDER BY client_id FOR UPDATE",
      user.str());
  txn.exec_params("DELETE FROM oauth_codes WHERE user_id = $1::uuid", user.str());
  // Tokens from before grants were kept have no grant to end with.
  txn.exec_params("DELETE FROM oauth_tokens t WHERE t.user_id = $1::uuid AND NOT EXISTS (SELECT 1 FROM oauth_grants g "
                  "WHERE g.user_id = t.user_id AND g.client_id = t.client_id)",
                  user.str());
  endGrants(txn, grants);
}

void PgOAuthRepository::dropRevoked(pqxx::work& txn, const std::string& id) {
  txn.exec_params("WITH dropped AS (DELETE FROM oauth_grants WHERE id = $1::uuid AND revoked_ms IS NOT NULL "
                  "RETURNING user_id, client_id) "
                  "DELETE FROM oauth_tokens t USING dropped WHERE t.user_id = dropped.user_id AND t.client_id = dropped.client_id",
                  id);
}

void PgOAuthRepository::endGrants(pqxx::work& txn, const pqxx::result& selected) {
  std::vector<std::string> ids;
  for (const auto& row : selected) ids.push_back(row["id"].as<std::string>());

  switch (owing_->credentialsEnded(txn, ids)) {
    case ServiceOwing::Ending::now:
      for (const std::string& id : ids) {
        txn.exec_params("DELETE FROM oauth_tokens t USING oauth_grants g WHERE g.id = $1::uuid "
                        "AND t.user_id = g.user_id AND t.client_id = g.client_id",
                        id);
        txn.exec_params("DELETE FROM oauth_grants WHERE id = $1::uuid", id);
      }
      return;
    case ServiceOwing::Ending::marked:
      // Its tokens stay, refused by the mark, and go with it.
      for (const std::string& id : ids)
        txn.exec_params("UPDATE oauth_grants SET revoked_ms = (extract(epoch from clock_timestamp()) * 1000)::bigint "
                        "WHERE id = $1::uuid",
                        id);
      return;
  }
}

}

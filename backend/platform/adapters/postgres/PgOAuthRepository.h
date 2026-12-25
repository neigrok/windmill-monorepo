#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ports/OAuthRepository.h"
#include "platform/adapters/postgres/ServiceOwing.h"

#include <memory>
#include <string>

namespace wm {

// OAuth clients, authorization codes, and tokens in Postgres. A code is redeemed with
// DELETE ... RETURNING and a refresh token with UPDATE ... RETURNING, so either way exactly one
// caller spends a row; the refresh row stays behind as a tombstone so its reuse is recognisable. A revoked grant's codes
// go at once, and the grant ends with its tokens as `owing` answers: gone at once, or marked, serving and refreshing no
// token, and dropped once every product service acknowledged its revocation. A grant approved again is a new one. Every
// writer of a grant's tokens holds the grant's row, after the account's, so a refresh and a revocation never interleave.
class PgOAuthRepository : public OAuthRepository {
public:
  explicit PgOAuthRepository(std::shared_ptr<PgPool> pool, std::shared_ptr<ServiceOwing> owing = nullptr);

  void registerClient(const OAuthClient& client) override;
  std::optional<OAuthClient> findClient(const std::string& clientId) override;
  int unattachedClientsSince(UnixMs sinceMs) override;
  bool insertCode(const std::string& codeDigest, const StoredCode& code,
                  const std::string& sessionDigest, UnixMs now) override;
  std::optional<StoredCode> takeCode(const std::string& codeDigest, UnixMs now) override;
  bool insertToken(const std::string& accessDigest, const std::string& refreshDigest,
                   const StoredToken& token, UnixMs refreshExpiresAt, UnixMs grantAt) override;
  std::optional<ActingToken> findAccessToken(const std::string& accessDigest) override;
  std::optional<ActingToken> findRefreshToken(const std::string& refreshDigest) override;
  RefreshRotation refresh(const std::string& refreshDigest, const std::string& clientId, const RefreshedPair& pair,
                          UnixMs now) override;

  void touchGrantUsed(const UserId& user, const std::string& clientId, UnixMs now,
                      UnixMs minIntervalMs) override;
  std::vector<GrantView> listGrants(const UserId& user) override;
  void revokeGrant(const UserId& user, const std::string& clientId) override;
  // Every grant of the account with its codes and tokens, in the caller's transaction: an account close's.
  void revokeAllGrants(pqxx::work& transaction, const UserId& user);
  // The marked grant `id` names dropped in `transaction` with its tokens, its revocation acknowledged; nothing where no
  // marked grant has it.
  void dropRevoked(pqxx::work& transaction, const std::string& id);

private:
  // The grants `selected` holds, ended in `txn` with their tokens as `owing` answers.
  void endGrants(pqxx::work& txn, const pqxx::result& selected);

  std::shared_ptr<PgPool> pool_;
  std::shared_ptr<ServiceOwing> owing_;
};

}

#pragma once

#include "platform/adapters/postgres/PgPool.h"
#include "platform/ports/OAuthRepository.h"
#include "platform/roadmap_service/PgCredentialEnds.h"

#include <memory>
#include <string>

namespace wm {

// OAuth clients, authorization codes, and tokens in Postgres. A code is redeemed with
// DELETE ... RETURNING and a refresh token with UPDATE ... RETURNING, so either way exactly one
// caller spends a row; the refresh row stays behind as a tombstone so its reuse is recognisable. A revoked grant ends by
// `ends`, its codes and tokens with it: gone at once, or marked, serving no token, until the roadmap service acknowledged
// its revocation; a grant approved again is a new row.
class PgOAuthRepository : public OAuthRepository {
public:
  explicit PgOAuthRepository(std::shared_ptr<PgPool> pool,
                             std::shared_ptr<roadmap_service::PgCredentialEnds> ends = nullptr);

  void registerClient(const OAuthClient& client) override;
  std::optional<OAuthClient> findClient(const std::string& clientId) override;
  int unattachedClientsSince(UnixMs sinceMs) override;
  bool insertCode(const std::string& codeDigest, const StoredCode& code,
                  const std::string& sessionDigest, UnixMs now) override;
  std::optional<StoredCode> takeCode(const std::string& codeDigest, UnixMs now) override;
  bool insertToken(const std::string& accessDigest, const std::string& refreshDigest,
                   const StoredToken& token, UnixMs refreshExpiresAt,
                   std::optional<UnixMs> grantAt = std::nullopt) override;
  std::optional<AccessToken> findAccessToken(const std::string& accessDigest) override;
  RefreshRotation rotateRefreshToken(const std::string& refreshDigest, UnixMs now) override;

  void touchGrantUsed(const UserId& user, const std::string& clientId, UnixMs now,
                      UnixMs minIntervalMs) override;
  std::vector<GrantView> listGrants(const UserId& user) override;
  void revokeGrant(const UserId& user, const std::string& clientId) override;
  // Every grant of the account with its codes and tokens, in the caller's transaction: an account close's.
  void revokeAllGrants(pqxx::work& transaction, const UserId& user);

private:
  std::shared_ptr<PgPool> pool_;
  std::shared_ptr<roadmap_service::PgCredentialEnds> ends_;
};

}

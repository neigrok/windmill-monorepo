#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"

#include <optional>
#include <string>
#include <vector>

namespace wm {

// RFC 7591. Public clients only, so no secret is stored — pinned by exact redirect URIs.
struct OAuthClient {
  std::string clientId;
  std::vector<std::string> redirectUris;
  std::string name;
};

// Addressed by the code's digest; the raw code is never at rest.
struct StoredCode {
  std::string clientId;
  UserId user;
  std::string redirectUri;
  std::string codeChallenge;
  std::string resource;
  std::string scope;
  UnixMs expiresAt = 0;
  std::uint64_t accountGeneration = 0;
};

// `resource` is the audience the token is valid for.
struct StoredToken {
  std::string clientId;
  UserId user;
  std::string resource;
  std::string scope;
  UnixMs expiresAt = 0;
  std::uint64_t accountGeneration = 0;
};

// An access token as it acts: the token as issued, and the id of its grant, the consent it acts under, which outlives
// every rotation of the grant's tokens. No id for a token no consent row stands behind, as one issued before they were
// kept.
struct AccessToken {
  StoredToken token;
  std::optional<std::string> grantId;
};

// `unknown`: never a refresh token here, or its window has closed. `reused`: already spent, and
// the grant it names is the one to revoke.
enum class RefreshOutcome { rotated, unknown, reused };
struct RefreshRotation {
  RefreshOutcome outcome = RefreshOutcome::unknown;
  std::optional<StoredToken> grant;  // present for rotated and reused alike
  UnixMs spentMs = 0;                // when the tombstone was stamped; only meaningful for reused
};

// A client the user has authorized; granted/last-used/scope are stable across token rotation.
struct GrantView {
  std::string clientId;
  std::string clientName;
  UnixMs grantedMs = 0;
  UnixMs lastUsedMs = 0;
  std::string scope;
};

// Digests, not secrets, are the keys throughout.
struct OAuthRepository {
  virtual ~OAuthRepository() = default;

  virtual void registerClient(const OAuthClient& client) = 0;
  virtual std::optional<OAuthClient> findClient(const std::string& clientId) = 0;
  // Clients registered since `sinceMs` that never completed an authorization.
  virtual int unattachedClientsSince(UnixMs sinceMs) = 0;

  // The code is bound to the live session `sessionDigest` keys, the one its consent was given through.
  virtual bool insertCode(const std::string& codeDigest, const StoredCode& code,
                          const std::string& sessionDigest, UnixMs now) = 0;
  // Atomic: returns the grant only to the caller that removed the row, so a code works once, and only while the session it
  // is bound to is live at `now`. A code whose session has ended is spent for nothing.
  virtual std::optional<StoredCode> takeCode(const std::string& codeDigest, UnixMs now) = 0;

  // The token and optional initial consent commit only while this account generation is live.
  virtual bool insertToken(const std::string& accessDigest, const std::string& refreshDigest,
                           const StoredToken& token, UnixMs refreshExpiresAt,
                           std::optional<UnixMs> grantAt = std::nullopt) = 0;
  // The one read of an access token, for every door that accepts one: nullopt once its account has closed or its OAuth
  // generation was raised. Expiry and audience are the caller's to judge.
  virtual std::optional<AccessToken> findAccessToken(const std::string& accessDigest) = 0;
  // Atomically spends the presented token (if unexpired and unspent) and returns its grant.
  // A spent token leaves a tombstone so reuse stays distinguishable from an invalid string; it
  // lives as long as the refresh token would have (OAuthPolicy::spentRefreshTombstoneMs).
  virtual RefreshRotation rotateRefreshToken(const std::string& refreshDigest, UnixMs now) = 0;

  // touchGrantUsed advances last_used only past minIntervalMs.
  virtual void touchGrantUsed(const UserId& user, const std::string& clientId, UnixMs now,
                              UnixMs minIntervalMs) = 0;
  virtual std::vector<GrantView> listGrants(const UserId& user) = 0;
  // Drops its tokens, codes, and grant for this user, never its content.
  virtual void revokeGrant(const UserId& user, const std::string& clientId) = 0;
};

}

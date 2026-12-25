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

// The consent a token acts under. Its id outlives every rotation of the grant's tokens, and its scope is the one the
// person allowed last, which a later sign-in of the same client may have made another than the token's.
struct StandingGrant {
  std::string id;
  std::string scope;
};

// A token as it acts: as issued, with the name its client registered and its grant. A client that gave no name, or whose
// row is gone, has the empty one.
struct ActingToken {
  StoredToken token;
  std::string clientName;
  StandingGrant grant;
};

// `unknown`: never a refresh token here, its window has closed, or its grant is revoked. `reused`: already spent, and
// the grant it names is the one to revoke. `foreignClient`: presented by a client it was not issued to, live or spent,
// which changes nothing and reads as no reuse: whoever holds the token can name its own client too, so spending it would
// end a healthy sign-in and stop nobody.
enum class RefreshOutcome { rotated, unknown, reused, foreignClient };
// The pair a refresh minted to take the presented token's place, and the scope it carries on.
struct RefreshedPair {
  std::string accessDigest;
  std::string refreshDigest;
  std::string scope;
  UnixMs accessExpiresAt = 0;
  UnixMs refreshExpiresAt = 0;
};

struct RefreshRotation {
  RefreshOutcome outcome = RefreshOutcome::unknown;
  std::optional<StoredToken> grant;  // present for rotated and reused alike
  UnixMs spentMs = 0;                // when the tombstone was stamped; only meaningful for reused
};

// A client the user has authorized; granted/last-used/scope are stable across token rotation. `resources` are the
// audiences its unspent tokens are bound to, each once: several for a client that signed in to several servers under one
// id, none for one whose sign-in ran out.
struct GrantView {
  std::string clientId;
  std::string clientName;
  UnixMs grantedMs = 0;
  UnixMs lastUsedMs = 0;
  std::string scope;
  std::vector<std::string> resources;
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

  // A code's exchange: the token and its consent commit only while this account generation is live. A consent revoked
  // and not yet forgotten is given anew: its tokens go, and the grant is a new one.
  virtual bool insertToken(const std::string& accessDigest, const std::string& refreshDigest,
                           const StoredToken& token, UnixMs refreshExpiresAt, UnixMs grantAt) = 0;
  // The one read of a token, by either digest: nullopt once its account has closed, its OAuth generation was raised or its
  // grant was revoked, and for one no grant stands behind. Expiry, audience and scope are the caller's to judge, and
  // whether a refresh token is spent is `refresh`'s.
  virtual std::optional<ActingToken> findAccessToken(const std::string& accessDigest) = 0;
  virtual std::optional<ActingToken> findRefreshToken(const std::string& refreshDigest) = 0;
  // A refresh by the client the token was issued to, in one transaction that holds the account and the token's grant:
  // spends the presented token (if unexpired and unspent) and stores `pair` in its place. A revoked grant refreshes
  // nothing, so a revocation either comes first and the refresh finds the grant revoked, or comes after and ends the new
  // pair with the grant's other tokens. A spent token leaves a tombstone so reuse stays distinguishable from an invalid
  // string; it lives as long as the refresh token would have (OAuthPolicy::spentRefreshTombstoneMs).
  virtual RefreshRotation refresh(const std::string& refreshDigest, const std::string& clientId,
                                  const RefreshedPair& pair, UnixMs now) = 0;

  // touchGrantUsed advances last_used only past minIntervalMs.
  virtual void touchGrantUsed(const UserId& user, const std::string& clientId, UnixMs now,
                              UnixMs minIntervalMs) = 0;
  virtual std::vector<GrantView> listGrants(const UserId& user) = 0;
  // Drops its tokens, codes, and grant for this user, never its content.
  virtual void revokeGrant(const UserId& user, const std::string& clientId) = 0;
};

}

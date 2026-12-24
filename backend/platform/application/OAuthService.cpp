#include "platform/application/OAuthService.h"

#include <utility>

namespace wm {

OAuthService::OAuthService(OAuthRepository& repo, TokenGenerator& tokens, Clock& clock, McpResource mcp)
    : repo_(repo), tokens_(tokens), clock_(clock), mcp_(std::move(mcp)) {}

OAuthService::Registration OAuthService::registerClient(std::vector<std::string> redirectUris,
                                                        std::string name) {
  if (redirectUris.empty()) return {RegisterError::invalidMetadata, std::nullopt, 0};
  if (redirectUris.size() > OAuthPolicy::maxRedirectUris)
    return {RegisterError::invalidMetadata, std::nullopt, 0};
  for (const std::string& uri : redirectUris) {
    if (uri.size() > OAuthPolicy::maxRedirectUriChars)
      return {RegisterError::invalidMetadata, std::nullopt, 0};
    if (!redirectSchemeAllowed(uri)) return {RegisterError::invalidMetadata, std::nullopt, 0};
  }
  // Counts only clients that never completed an authorization inside the rolling window.
  const UnixMs now = clock_.nowMs();
  const int unattached = repo_.unattachedClientsSince(now - OAuthPolicy::unattachedClientWindowMs);
  if (unattached >= OAuthPolicy::maxUnattachedClients)
    return {RegisterError::atCapacity, std::nullopt, unattached};

  // This name becomes the consent screen's headline and anyone may register one: clamp the length
  // and drop control characters.
  std::string safeName;
  for (char c : name) {
    if (static_cast<unsigned char>(c) < 0x20 || c == 0x7F) continue;
    safeName.push_back(c);
    if (safeName.size() >= 64) break;
  }

  OAuthClient client{tokens_.mint().secret, std::move(redirectUris), std::move(safeName)};
  repo_.registerClient(client);
  return {RegisterError::ok, client, unattached};
}

OAuthService::AuthorizeCheck OAuthService::checkAuthorize(const std::string& clientId,
                                                          const std::string& redirectUri,
                                                          const std::string& codeChallenge,
                                                          const std::string& codeChallengeMethod) {
  std::optional<OAuthClient> client = repo_.findClient(clientId);
  if (!client) return {AuthorizeError::unknownClient, std::nullopt};
  if (!redirectRegistered(client->redirectUris, redirectUri)) return {AuthorizeError::badRedirect, client};
  if (codeChallengeMethod != "S256" || codeChallenge.empty())
    return {AuthorizeError::unsupportedChallenge, client};
  return {AuthorizeError::ok, client};
}

std::optional<OAuthClient> OAuthService::describeClient(const std::string& clientId) {
  return repo_.findClient(clientId);
}

std::string OAuthService::issueCode(const std::string& clientId, const std::string& redirectUri,
                                    const std::string& codeChallenge, const GrantedScope& scope, const UserId& user,
                                    const std::string& sessionDigest) {
  const MintedToken code = tokens_.mint();
  const UnixMs now = clock_.nowMs();
  if (!repo_.insertCode(code.digest, StoredCode{clientId, user, redirectUri, codeChallenge, mcp_.uri(),
                         scope.words(), codeExpiry(now)}, sessionDigest, now)) return "";
  return code.secret;
}

OAuthService::TokenResult OAuthService::exchangeCode(const std::string& code, const std::string& clientId,
                                                     const std::string& redirectUri,
                                                     const std::string& codeVerifier) {
  const UnixMs now = clock_.nowMs();
  const std::optional<StoredCode> stored = repo_.takeCode(tokens_.digestOf(code), now);
  if (!stored || stored->expiresAt <= now) return {GrantError::invalidGrant, std::nullopt};
  if (stored->clientId != clientId) return {GrantError::invalidClient, std::nullopt};
  if (stored->redirectUri != redirectUri) return {GrantError::badRedirect, std::nullopt};
  if (tokens_.s256Challenge(codeVerifier) != stored->codeChallenge) return {GrantError::pkceMismatch, std::nullopt};
  const MintedToken access = tokens_.mint();
  const MintedToken refresh = tokens_.mint();
  const StoredToken token{stored->clientId, stored->user, stored->resource, stored->scope, accessExpiry(now),
                          stored->accountGeneration};
  if (!repo_.insertToken(access.digest, refresh.digest, token, refreshExpiry(now), now))
    return {GrantError::invalidGrant, std::nullopt};
  return {GrantError::ok, Tokens{access.secret, refresh.secret, OAuthPolicy::accessLifetimeMs, token.scope}};
}

OAuthService::TokenResult OAuthService::refresh(const std::string& refreshToken, const std::string& clientId) {
  const std::string digest = tokens_.digestOf(refreshToken);
  const std::optional<ActingToken> presented = repo_.findRefreshToken(digest);
  if (!presented) return {GrantError::invalidGrant, std::nullopt};

  // One that opens nothing here is refused, spent or not, so its client signs in again: a renewed pair would open nothing
  // either.
  if (!audienceMatches(presented->token.resource, mcp_.uri())) return {GrantError::invalidGrant, std::nullopt};
  const ToolScope opened = parseToolScope(presented->token.scope).under(parseToolScope(presented->grant.scope));
  const std::optional<GrantedScope> scope = mcp_.writtenScope(opened);
  if (!scope) return {GrantError::invalidGrant, std::nullopt};

  const UnixMs now = clock_.nowMs();
  const MintedToken access = tokens_.mint();
  const MintedToken refresh = tokens_.mint();
  const RefreshedPair pair{access.digest, refresh.digest, scope->words(), accessExpiry(now), refreshExpiry(now)};
  const RefreshRotation rotation = repo_.refresh(digest, clientId, pair, now);

  switch (rotation.outcome) {
    case RefreshOutcome::rotated:
      return {GrantError::ok, Tokens{access.secret, refresh.secret, OAuthPolicy::accessLifetimeMs, scope->words()}};
    case RefreshOutcome::foreignClient:
      return {GrantError::invalidClient, std::nullopt};
    case RefreshOutcome::unknown:
      return {GrantError::invalidGrant, std::nullopt};
    case RefreshOutcome::reused: {
      // A refresh token presented twice revokes the whole grant and forces re-consent (OAuth 2.1 §4.14.2) — unless the
      // same client presents it again inside the rotation grace, where a retry after a lost response cannot be told from
      // theft.
      const bool ownRetry = rotation.grant && rotation.grant->clientId == clientId &&
                            now - rotation.spentMs <= OAuthPolicy::refreshReplayGraceMs;
      if (!ownRetry && rotation.grant) repo_.revokeGrant(rotation.grant->user, rotation.grant->clientId);
      return {GrantError::invalidGrant, std::nullopt};
    }
  }
  return {GrantError::invalidGrant, std::nullopt};
}

std::optional<ActingToken> OAuthService::useAccessToken(const std::string& accessToken) {
  if (accessToken.empty()) return std::nullopt;
  const UnixMs now = clock_.nowMs();
  const std::optional<ActingToken> access = repo_.findAccessToken(tokens_.digestOf(accessToken));
  if (!access) return std::nullopt;
  const StoredToken& token = access->token;
  if (!accessServes(token.expiresAt, token.resource, mcp_.uri(), now)) return std::nullopt;

  repo_.touchGrantUsed(token.user, token.clientId, now, OAuthPolicy::grantTouchThrottleMs);
  return access;
}

std::vector<GrantView> OAuthService::listGrants(const UserId& user) { return repo_.listGrants(user); }

void OAuthService::disconnect(const UserId& user, const std::string& clientId) {
  repo_.revokeGrant(user, clientId);
}

}

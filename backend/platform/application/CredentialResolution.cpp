#include "platform/application/CredentialResolution.h"

#include <utility>

namespace wm {

CredentialResolution::CredentialResolution(AuthService& sessions, McpKeyService& keys, OAuthService& oauth,
                                           std::string mcpResource)
    : sessions_(sessions), keys_(keys), oauth_(oauth), mcpResource_(std::move(mcpResource)) {}

std::optional<ResolvedCredential> CredentialResolution::resolve(const std::string& token, Audience audience) {
  if (token.empty()) return std::nullopt;

  if (const std::optional<LiveSession> session = sessions_.revalidate(sessions_.digestOf(token)))
    return ResolvedCredential{ResolvedCredential::Kind::session, session->id, session->user.id, ToolScope{},
                              session->expiresAt};

  switch (audience) {
    case Audience::app:
      return std::nullopt;
    case Audience::mcp:
      break;
  }

  if (const std::optional<ActiveKey> key = keys_.useKey(token)) {
    const std::optional<UnixMs> expiresAt =
        key->expiresMs ? std::optional(static_cast<UnixMs>(*key->expiresMs)) : std::nullopt;
    return ResolvedCredential{ResolvedCredential::Kind::mcpKey, key->id, key->user, parseToolScope(key->scope),
                              expiresAt};
  }

  const std::optional<AccessToken> access = oauth_.useAccessToken(token, mcpResource_);
  if (!access || !access->grantId) return std::nullopt;
  const StoredToken& grant = access->grant;
  return ResolvedCredential{ResolvedCredential::Kind::oauthToken, *access->grantId, grant.user,
                            parseToolScope(grant.scope), grant.expiresAt};
}

}

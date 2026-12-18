#include "platform/application/CredentialResolution.h"

#include <utility>

namespace wm {

CredentialResolution::CredentialResolution(AuthService& sessions, McpKeyService& keys, OAuthService& oauth,
                                           std::string mcpResource)
    : sessions_(sessions), keys_(keys), oauth_(oauth), mcpResource_(std::move(mcpResource)) {}

std::optional<ResolvedCredential> CredentialResolution::resolve(const std::string& token, Audience audience) {
  if (token.empty()) return std::nullopt;

  const std::string sessionDigest = sessions_.digestOf(token);
  std::optional<LiveSession> session;
  switch (audience) {
    case Audience::app:
      session = sessions_.revalidate(sessionDigest);
      break;
    case Audience::mcp:
      session = sessions_.liveSession(sessionDigest);
      break;
  }
  if (session)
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
  const StoredToken& issued = access->token;
  return ResolvedCredential{ResolvedCredential::Kind::oauthToken, *access->grantId, issued.user,
                            parseToolScope(issued.scope), issued.expiresAt};
}

}

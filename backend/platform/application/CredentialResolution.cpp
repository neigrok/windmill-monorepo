#include "platform/application/CredentialResolution.h"

#include "platform/domain/OAuth.h"

#include <utility>

namespace wm {

CredentialResolution::CredentialResolution(AuthService& sessions, McpKeyRepository& keys, OAuthRepository& oauth,
                                           TokenGenerator& tokens, Clock& clock, std::string mcpResource)
    : sessions_(sessions), keys_(keys), oauth_(oauth), tokens_(tokens), clock_(clock),
      mcpResource_(std::move(mcpResource)) {}

std::optional<ResolvedCredential> CredentialResolution::resolve(const std::string& token, Audience audience) {
  if (token.empty()) return std::nullopt;
  const std::string digest = tokens_.digestOf(token);

  if (const std::optional<LiveSession> session = sessions_.liveSession(digest))
    return ResolvedCredential{ResolvedCredential::Kind::session, session->id, session->user.id, ToolScope{},
                              session->expiresAt};

  switch (audience) {
    case Audience::app:
      return std::nullopt;
    case Audience::mcp:
      break;
  }

  const UnixMs now = clock_.nowMs();
  if (const std::optional<ActiveKey> key = keys_.findActiveKey(digest, static_cast<long long>(now))) {
    const std::optional<UnixMs> expiresAt =
        key->expiresMs ? std::optional(static_cast<UnixMs>(*key->expiresMs)) : std::nullopt;
    return ResolvedCredential{ResolvedCredential::Kind::mcpKey, key->id, key->user, parseToolScope(key->scope),
                              expiresAt};
  }

  const std::optional<GrantedToken> granted = oauth_.findGrantedToken(digest);
  if (!granted) return std::nullopt;
  const StoredToken& access = granted->token;
  if (!accessServes(access.expiresAt, access.resource, mcpResource_, now)) return std::nullopt;
  return ResolvedCredential{ResolvedCredential::Kind::oauthToken, granted->grantId, access.user,
                            parseToolScope(access.scope), access.expiresAt};
}

}

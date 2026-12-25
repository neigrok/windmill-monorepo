#include "platform/application/CredentialResolution.h"

#include <utility>

namespace wm {

CredentialResolution::CredentialResolution(AuthService& sessions, McpKeyService& keys, OAuthService& oauth,
                                           std::shared_ptr<Entitlements> entitlements,
                                           std::map<ProductService, std::string> mcpResources)
    : sessions_(sessions), keys_(keys), oauth_(oauth), entitlements_(std::move(entitlements)),
      mcpResources_(std::move(mcpResources)) {}

std::optional<ResolvedCredential> CredentialResolution::resolve(ProductService asker, const std::string& token,
                                                                Audience audience) {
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
  if (session) {
    const std::optional<bool> owner = asker == ProductService::journal
                                          ? std::optional(entitlements_->isOwner(session->user.email.value))
                                          : std::nullopt;
    return ResolvedCredential{ResolvedCredential::Kind::session, session->id, session->user.id, ToolScope{}, "",
                              session->expiresAt, owner};
  }

  switch (audience) {
    case Audience::app:
      return std::nullopt;
    case Audience::mcp:
      break;
  }

  const auto mcpResource = mcpResources_.find(asker);
  if (mcpResource == mcpResources_.end()) return std::nullopt;

  if (const std::optional<ActiveKey> key = keys_.useKey(token)) {
    const std::optional<UnixMs> expiresAt =
        key->expiresMs ? std::optional(static_cast<UnixMs>(*key->expiresMs)) : std::nullopt;
    return ResolvedCredential{ResolvedCredential::Kind::mcpKey, key->id, key->user, parseToolScope(key->scope),
                              key->name, expiresAt, std::nullopt};
  }

  const std::optional<AccessToken> access = oauth_.useAccessToken(token, mcpResource->second);
  if (!access || !access->grantId) return std::nullopt;
  const StoredToken& issued = access->token;
  return ResolvedCredential{ResolvedCredential::Kind::oauthToken, *access->grantId, issued.user,
                            parseToolScope(issued.scope), access->clientName, issued.expiresAt, std::nullopt};
}

}

#include "platform/application/CredentialResolution.h"

#include <utility>

namespace wm {

CredentialResolution::CredentialResolution(AuthService& sessions, McpKeyService& keys, OAuthService& oauth,
                                           std::shared_ptr<Entitlements> entitlements, McpResource mcp)
    : sessions_(sessions), keys_(keys), oauth_(oauth), entitlements_(std::move(entitlements)),
      mcp_(std::move(mcp)) {}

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

  if (!mcp_.products().contains(asker)) return std::nullopt;

  if (const std::optional<ActiveKey> key = keys_.useKey(token)) {
    const std::optional<UnixMs> expiresAt =
        key->expiresMs ? std::optional(static_cast<UnixMs>(*key->expiresMs)) : std::nullopt;
    return ResolvedCredential{ResolvedCredential::Kind::mcpKey, key->id, key->user, parseToolScope(key->scope),
                              key->name, expiresAt, std::nullopt};
  }

  const std::optional<ActingToken> access = oauth_.useAccessToken(token);
  if (!access) return std::nullopt;
  const StoredToken& issued = access->token;
  const ToolScope opened = parseToolScope(issued.scope).under(parseToolScope(access->grant.scope));
  return ResolvedCredential{ResolvedCredential::Kind::oauthToken, access->grant.id, issued.user, opened,
                            access->clientName, issued.expiresAt, std::nullopt};
}

}

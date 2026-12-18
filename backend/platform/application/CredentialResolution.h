#pragma once

#include "platform/application/AuthService.h"
#include "platform/application/McpKeyService.h"
#include "platform/application/OAuthService.h"
#include "platform/domain/ResolvedCredential.h"

#include <optional>
#include <string>

namespace wm {

// What a token is to the audience that asks, for a service that resolves the platform's credentials through the
// internal listener (roadmap-service.md §8.2, §8.5). A resolution is a use, by the rule each credential's own door
// applies: a session resolved for `app` rolls forward as the platform's requests roll it, and a key or grant stamps its
// last use under its throttle. A live session resolves for either audience, but for `mcp` it is only read: MCP refuses
// a session, and the answer is how the service words that refusal. A personal MCP key, and an OAuth token whose grant
// stands and whose audience is `mcpResource`, resolve for `mcp` alone.
class CredentialResolution {
public:
  CredentialResolution(AuthService& sessions, McpKeyService& keys, OAuthService& oauth, std::string mcpResource);

  // nullopt is unknown to `audience`: no such token, one expired, revoked or rotated away, one whose account is closed
  // or whose OAuth generation was raised, an OAuth token bound to another resource or with no consent row behind it, or
  // an MCP credential asked about for `app`. Nothing is used that resolves unknown.
  std::optional<ResolvedCredential> resolve(const std::string& token, Audience audience);

private:
  AuthService& sessions_;
  McpKeyService& keys_;
  OAuthService& oauth_;
  std::string mcpResource_;
};

}

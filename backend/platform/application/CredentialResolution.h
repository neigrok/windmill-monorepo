#pragma once

#include "platform/application/AuthService.h"
#include "platform/domain/ResolvedCredential.h"
#include "platform/ports/Clock.h"
#include "platform/ports/McpKeyRepository.h"
#include "platform/ports/OAuthRepository.h"
#include "platform/ports/TokenGenerator.h"

#include <optional>
#include <string>

namespace wm {

// What a token is to the audience that asks, for a service that resolves the platform's credentials through the
// internal listener (roadmap-service.md §8.2, §8.5). It reads and writes nothing more: no session rolls forward and no
// last-used stamp moves. A live session resolves for either audience; a personal MCP key, and an OAuth token whose grant
// stands and whose audience is `mcpResource`, resolve for `mcp` alone.
class CredentialResolution {
public:
  CredentialResolution(AuthService& sessions, McpKeyRepository& keys, OAuthRepository& oauth, TokenGenerator& tokens,
                       Clock& clock, std::string mcpResource);

  // nullopt is unknown to `audience`: no such token, one expired, revoked or rotated away, one whose account is closed
  // or whose OAuth generation was raised, an OAuth token bound to another resource, or an MCP credential asked about
  // for `app`.
  std::optional<ResolvedCredential> resolve(const std::string& token, Audience audience);

private:
  AuthService& sessions_;
  McpKeyRepository& keys_;
  OAuthRepository& oauth_;
  TokenGenerator& tokens_;
  Clock& clock_;
  std::string mcpResource_;
};

}

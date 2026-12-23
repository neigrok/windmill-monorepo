#pragma once

#include "platform/domain/Auth.h"  // UnixMs
#include "platform/domain/Ids.h"
#include "platform/domain/ToolScope.h"

#include <optional>
#include <string>

namespace wm {

// Who asks what a token is (roadmap-service.md §8.2): the sync doors and REST routes, or MCP.
enum class Audience { app, mcp };

// What a token is to the audience that asked (§8.5). `id` is the credential's in the one id space every kind shares: a
// session's, an MCP key's, or an OAuth grant's, so the grant's revocation names every token it rotated through.
// `grants` and `agent` are an MCP credential's own; a session carries neither. `agent` is what a person called the agent
// that holds it, the key's name or the OAuth client's, and may be empty: it is said in the answer and in no log line.
// `expiresAt` is absent for a credential that never expires.
struct ResolvedCredential {
  enum class Kind { session, mcpKey, oauthToken };

  Kind kind = Kind::session;
  std::string id;
  UserId account;
  ToolScope grants;
  std::string agent;
  std::optional<UnixMs> expiresAt;
  // Whether a session's account is an owner's (WINDMILL_OWNER_EMAILS), for a service whose rules ask it: journal's.
  std::optional<bool> owner;
};

}

#pragma once

#include "platform/domain/Origin.h"

#include <cstdlib>
#include <string>

namespace wm {

// The app's public origin, which every link a person opens starts with: WINDMILL_APP_URL, or the local web app — the
// origin packages/api-contract/roadmap-addresses.json names, whose port web/vite.config.js pins its dev server to —
// with any '/' it ends with dropped. The server reads it here, so every address it and its MCP endpoint hand out
// starts the same, and no link built on it doubles a '/'.
inline std::string appOriginFromEnvironment() {
  const char* configured = std::getenv("WINDMILL_APP_URL");
  return normalizedOrigin(configured ? configured : "http://localhost:5173");
}

}

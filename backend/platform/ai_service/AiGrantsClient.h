#pragma once

#include "platform/ai_service/AiGrants.h"

#include <atomic>
#include <optional>
#include <string>

namespace wm {

// Where the backend reaches the AI service's internal listener, and the funding secret its grants door asks for.
struct AiGrantsAddress {
  std::string url;
  std::string secret;

  // AI_INTERNAL_URL, an http(s) origin, and AI_FUNDING_SECRET, both or neither; a refusal names the variable, never a value.
  static std::optional<AiGrantsAddress> from(const char* url, const char* secret);
};

// The backend's client of the grants door (ai-service.md §6.5), logging no body, reference, account or secret.
class AiGrantsClient : public AiGrantDoor {
public:
  explicit AiGrantsClient(const AiGrantsAddress& address);

  GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t startMs,
                   std::int64_t endMs) override;
  GrantAnswer close(const std::string& reference, std::int64_t closedAtMs) override;
  GrantAnswer reopen(const std::string& reference) override;
  void stop() override { stopping_ = true; }

  static constexpr long kConnectSeconds = 5;
  static constexpr long kTimeoutSeconds = 10;

private:
  // One request to the reference's grant, at `suffix` past it, its body JSON or none, and what its answer comes to.
  GrantAnswer send(const char* method, const std::string& reference, const std::string& suffix,
                   const std::string& body) const;

  std::string url_;
  std::string secret_;
  std::atomic<bool> stopping_{false};
};

}

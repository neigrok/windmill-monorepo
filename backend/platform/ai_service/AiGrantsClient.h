#pragma once

#include "platform/ai_service/AiGrants.h"

#include <optional>
#include <string>

namespace wm {

// Where the backend reaches the AI service's internal listener, and the funding secret its grants door asks for.
struct AiGrantsAddress {
  std::string url;
  std::string secret;

  // AI_INTERNAL_URL and AI_FUNDING_SECRET, set but empty counting as unset: neither set is no address; one without the
  // other, or a URL that is not http or https, throws std::invalid_argument naming the variable, never a value.
  static std::optional<AiGrantsAddress> from(const char* url, const char* secret);
};

// The backend's client of the AI service's grants door (ai-service.md §6.5), on the deployment's network and never
// through the proxy. Each call blocks its caller until the door answers: it connects within kConnectSeconds and gives up
// kTimeoutSeconds after it began, past the 5 s the door takes to answer `accounting_unavailable`. The reference travels
// only in the request's path. No body, reference, account or secret reaches a log.
class AiGrantsClient : public AiGrantDoor {
public:
  explicit AiGrantsClient(const AiGrantsAddress& address);

  GrantAnswer fund(const std::string& reference, const UserId& account, std::int64_t startMs,
                   std::int64_t endMs) override;
  GrantAnswer close(const std::string& reference, std::int64_t closedAtMs) override;
  GrantAnswer reopen(const std::string& reference) override;

  static constexpr long kConnectSeconds = 5;
  static constexpr long kTimeoutSeconds = 10;

private:
  // One request to the reference's grant, at `suffix` past it, its body JSON or none, and what its answer comes to.
  GrantAnswer send(const char* method, const std::string& reference, const std::string& suffix,
                   const std::string& body) const;

  std::string url_;
  std::string secret_;
};

}

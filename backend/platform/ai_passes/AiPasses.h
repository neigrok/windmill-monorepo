#pragma once

#include "platform/domain/Ids.h"
#include "platform/subscriptions/WindmillOne.h"
#include <json/json.h>
#include <map>
#include <memory>
#include <optional>
#include <string>

struct evp_pkey_st;

namespace wm {

inline constexpr long long kAiPassLifetimeMs = 600'000;

struct AiPassRequest {
  std::string client;
  std::string use;
  int version;
  static std::optional<AiPassRequest> parse(std::string_view text);
};

// Who a pass speaks for: an account, `one` when it holds Windmill One and owner-granted when that is funded as an owner's
// is (subscriptions.md §6.2), or an installation no one has signed in on, which holds no plan.
struct AiPassPrincipal {
  enum class Kind { Account, Installation };
  Kind kind = Kind::Account;
  std::string id;
  bool windmillOne = false;
  bool ownerGrant = false;

  static AiPassPrincipal account(const UserId& account, const subscriptions::Standing& standing) {
    return {Kind::Account, account.str(), standing.hasWindmillOne(), standing.fundedAsOwner()};
  }
  static AiPassPrincipal installation(std::string id) { return {Kind::Installation, std::move(id)}; }
};

class AiPasses {
public:
  AiPasses(const std::string& seed, std::string kid, std::string environment,
           const std::string& minimumVersions);
  ~AiPasses();
  AiPasses(const AiPasses&) = delete;
  AiPasses& operator=(const AiPasses&) = delete;
  std::string refusal(const AiPassRequest& request) const;
  Json::Value claims(const AiPassPrincipal& principal, const std::optional<std::string>& installation,
                     const std::string& client, long long now) const;
  // The backend's own pass for an account's background work (ai-service.md §3): `client` `server`, `plan` `none` and
  // nothing else. The pass door never reaches it: its request refuses `server`, and claims() throws for it.
  std::string serverPass(const UserId& account, long long now) const;
  std::string signPayload(const std::string& payload) const;
  std::string sign(const Json::Value& claims) const;

private:
  evp_pkey_st* key_ = nullptr;
  std::string kid_;
  std::string environment_;
  std::map<std::string, int> minimumVersions_;
};

}

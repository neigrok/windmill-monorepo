#pragma once

#include "platform/domain/Ids.h"
#include "platform/ports/Clock.h"
#include "platform/subscriptions/EntitlementCopy.h"
#include "platform/subscriptions/WindmillOne.h"

#include <string>
#include <string_view>
#include <vector>

namespace wm {

// Addresses a person types into a deploy variable, comma-separated: matched lowercased, with blanks ignored. No address
// contains a comma.
class EmailList {
public:
  EmailList() = default;
  explicit EmailList(std::string_view listed);

  bool contains(std::string_view email) const;

private:
  std::vector<std::string> addresses_;
};

// The one seam every product asks about Windmill One. It is read from the backend's own copy of each account's
// entitlement (subscriptions.md §6.1), never from a store or the subscription service. Owners hold it without paying
// (WINDMILL_OWNER_EMAILS).
class Entitlements {
public:
  Entitlements(subscriptions::EntitlementReader& copy, Clock& clock, EmailList owners = {});

  // The account's hold on Windmill One now, as GET /v1/subscription shows it.
  subscriptions::Standing standingOf(const UserId& user, const std::string& email) const;
  // The hold every gate decides on: an owner's is answered without the copy being read, so no failure to read it ever
  // takes an owner's access.
  subscriptions::Standing accessOf(const UserId& user, const std::string& email) const;
  bool hasWindmillOne(const UserId& user, const std::string& email) const;

  // Asked apart from the plan: a surface can need this without inheriting anything about payment.
  bool isOwner(const std::string& email) const;

private:
  subscriptions::EntitlementReader& copy_;
  Clock& clock_;
  EmailList owners_;
};

}

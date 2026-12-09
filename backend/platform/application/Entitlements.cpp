#include "platform/application/Entitlements.h"

#include <algorithm>
#include <cstddef>
#include <string>
#include <utility>

namespace wm {

namespace {
std::string folded(std::string_view text) {
  std::string out;
  for (const char c : text) {
    if (c == ' ' || c == '\t') continue;
    out.push_back(c >= 'A' && c <= 'Z' ? static_cast<char>(c + ('a' - 'A')) : c);
  }
  return out;
}
}

EmailList::EmailList(std::string_view listed) {
  std::size_t at = 0;
  while (at <= listed.size()) {
    const std::size_t end = std::min(listed.find(',', at), listed.size());
    std::string address = folded(listed.substr(at, end - at));
    if (!address.empty()) addresses_.push_back(std::move(address));
    at = end + 1;
  }
}

bool EmailList::contains(std::string_view email) const {
  const std::string wanted = folded(email);
  return !wanted.empty() && std::find(addresses_.begin(), addresses_.end(), wanted) != addresses_.end();
}

Entitlements::Entitlements(subscriptions::EntitlementReader& copy, Clock& clock, Allowlists lists)
    : copy_(copy), clock_(clock), lists_(std::move(lists)) {}

bool Entitlements::isOwner(const std::string& email) const {
  return lists_.owners.contains(email);
}

subscriptions::Standing Entitlements::standingOf(const UserId& user, const std::string& email) const {
  return {isOwner(email), lists_.sandboxTesters.contains(email), copy_.find(user),
          static_cast<std::int64_t>(clock_.nowMs())};
}

subscriptions::Standing Entitlements::accessOf(const UserId& user, const std::string& email) const {
  if (isOwner(email))
    return {true, lists_.sandboxTesters.contains(email), std::nullopt, static_cast<std::int64_t>(clock_.nowMs())};
  return standingOf(user, email);
}

bool Entitlements::hasWindmillOne(const UserId& user, const std::string& email) const {
  return accessOf(user, email).hasWindmillOne();
}

}

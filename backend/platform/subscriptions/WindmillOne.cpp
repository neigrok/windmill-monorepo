#include "platform/subscriptions/WindmillOne.h"

#include "platform/ai_service/AiTiers.h"

#include <algorithm>
#include <array>
#include <set>
#include <utility>

namespace wm::subscriptions {

namespace {
// D-1's stores in order, each with the page where its customer manages what it sold them, linked only for a store that
// sells Windmill One, and whether the paid line may open it. The Play Store's page
// (play.google.com/store/account/subscriptions) waits until Play sells it, and Paddle has no page at a fixed address, so a
// subscription either sold shows no manage link. No surface holds a Paddle checkout, so the paid line never opens Paddle.
struct Store {
  const char* name;
  const char* managePage;
  bool purchasable;
};
constexpr std::array<Store, 3> kStores{{{"app_store", "https://apps.apple.com/account/subscriptions", true},
                                         {"play_store", nullptr, true},
                                         {"paddle", nullptr, false}}};

const char* nameOf(Environment environment) {
  return environment == Environment::Production ? "production" : "sandbox";
}

// The Entitlement of an environment where the account holds no subscription (§5.2).
const Json::Value& noSubscription() {
  static const Json::Value block = [] {
    Json::Value empty(Json::objectValue);
    empty["plan"] = Json::Value(Json::nullValue);
    empty["accessUntil"] = Json::Value(Json::nullValue);
    empty["governing"] = Json::Value(Json::nullValue);
    empty["others"] = Json::Value(Json::arrayValue);
    return empty;
  }();
  return block;
}

// A subscription that has not ended: a word the contract does not name yet counts as live, so no account is offered a
// second subscription beside one the backend cannot read.
bool live(const Json::Value& subscription) {
  return subscription.isObject() && subscription["state"] != "expired" && subscription["state"] != "revoked";
}

Json::Value manageOf(const Json::Value& governing) {
  if (!governing.isObject()) return Json::Value(Json::nullValue);
  for (const Store& store : kStores) {
    if (governing["store"] != store.name || !store.managePage) continue;
    Json::Value manage(Json::objectValue);
    manage["store"] = store.name;
    manage["url"] = store.managePage;
    return manage;
  }
  return Json::Value(Json::nullValue);
}

// USD written with its minor units (`7.00`); a digit past them is kept, never rounded away (§3.1).
std::string usd(long long nanos) {
  std::string amount = formatAiUsd(nanos);
  const std::size_t cents = amount.find('.') + 3;
  while (amount.size() > cents && amount.back() == '0') amount.pop_back();
  return amount;
}
}

bool Standing::grants(Environment environment) const {
  if (!entitlement) return false;
  const std::optional<std::int64_t>& until = environment == Environment::Production
      ? entitlement->productionAccessUntil : entitlement->sandboxAccessUntil;
  return until && now < *until;
}

bool Standing::holdsLive(Environment environment) const {
  if (!entitlement) return false;
  const Json::Value& held = entitlement->body[nameOf(environment)];
  bool holds = live(held["governing"]);
  for (const Json::Value& other : held["others"]) holds = holds || live(other);
  return holds;
}

bool Standing::hasWindmillOne() const {
  return owner || grants(Environment::Production) || grants(Environment::Sandbox);
}

Environment Standing::shown() const {
  const bool sandboxAlone = grants(Environment::Sandbox) && !grants(Environment::Production);
  return sandboxAlone && !holdsLive(Environment::Production) ? Environment::Sandbox : Environment::Production;
}

bool Standing::fundedAsOwner() const {
  return owner || (grants(Environment::Sandbox) && !grants(Environment::Production));
}

PaidLine::PaidLine(std::string_view purchasableStores) {
  std::set<std::string> named;
  std::size_t at = 0;
  while (at <= purchasableStores.size()) {
    const std::size_t end = std::min(purchasableStores.find(',', at), purchasableStores.size());
    std::string word;
    for (const char c : purchasableStores.substr(at, end - at))
      if (c != ' ' && c != '\t') word.push_back(c);
    if (!word.empty()) named.insert(std::move(word));
    at = end + 1;
  }
  for (const Store& store : kStores)
    if (store.purchasable && named.count(store.name)) openStores.emplace_back(store.name);
  namesUnknownStore = openStores.size() < named.size();
}

SubscriptionResponse::SubscriptionResponse(const Standing& standing, const PaidLine& line) : body(Json::objectValue) {
  const bool windmillOne = standing.hasWindmillOne();
  const Environment environment = standing.shown();
  const Json::Value& shown = standing.entitlement ? standing.entitlement->body[nameOf(environment)] : noSubscription();
  body["windmillOne"] = windmillOne;
  body["environment"] = nameOf(environment);
  // Always true, kept only for iPhone builds that still decode it (§5.3); removed once none is in testers' hands.
  body["allowlisted"] = true;
  for (const char* field : {"plan", "accessUntil", "governing", "others"}) body[field] = shown[field];
  body["manage"] = manageOf(shown["governing"]);

  Json::Value purchasable(Json::arrayValue);
  if (!windmillOne && !standing.holdsLive(environment) && !standing.recordedClaim)
    for (const std::string& store : line.openStores) purchasable.append(store);
  body["purchasable"] = purchasable;

  if (purchasable.empty()) {
    body["offer"] = Json::Value(Json::nullValue);
    return;
  }
  body["offer"]["aiAllowance"]["amount"] = usd(kWindmillOneAiAllowanceNanos);
  body["offer"]["aiAllowance"]["currency"] = "USD";
}

}

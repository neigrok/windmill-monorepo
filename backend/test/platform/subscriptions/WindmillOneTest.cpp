#include "platform/subscriptions/WindmillOne.h"

#include "platform/adapters/json/JsonText.h"
#include "test/platform/subscriptions/FeedFixture.h"
#include "test/testing.h"

#include <string>
#include <vector>

using namespace wm;
using namespace wm::subscriptions;
using namespace wm::subscriptions::test;

namespace {

// The stores a line opens in order, and whether it was given a name it does not know.
std::string stores(const PaidLine& line) {
  std::string listed;
  for (const std::string& store : line.openStores) listed += (listed.empty() ? "" : ",") + store;
  return "[" + listed + "]" + (line.namesUnknownStore ? " unknown" : "");
}

// The parts of a SubscriptionResponse INV-12 rules, and the hold on Windmill One it rules on, on one line.
std::string offered(const Json::Value& body) {
  return "windmillOne=" + dump(body["windmillOne"]) + " purchasable=" + dump(body["purchasable"]) + " offer=" +
         dump(body["offer"]) + " manage=" + dump(body["manage"]);
}

}

// A name the backend does not know, and Paddle, which no surface sells through, opens nothing and is flagged, so a typo
// leaves its store closed and the server serving: the line opens only what it can sell.
TEST(the_paid_line_opens_the_stores_its_variable_names_in_d1_order_and_keeps_an_unknown_one_closed) {
  std::vector<std::string> lines;
  for (const char* typed : {"", " , ", "app_store", " play_store ,app_store, app_store", "play_store,paddle,app_store",
                            "paddle", "appstore", "App_Store", "app_store,google_play", "play_store;app_store"})
    lines.push_back(stores(PaidLine{typed}));
  CHECK(lines == (std::vector<std::string>{"[]", "[]", "[app_store]", "[app_store,play_store]",
                                           "[app_store,play_store] unknown", "[] unknown", "[] unknown", "[] unknown",
                                           "[app_store] unknown", "[] unknown"}));
}

// INV-12: nothing to buy while the account has Windmill One, owners included, while the Entitlement shown holds a
// subscription that has not ended, or while a claim the service recorded has not reached the copy; otherwise every store
// configuration opens, with the offer beside them.
TEST(a_subscription_response_offers_the_open_stores_only_to_an_account_with_nothing_live) {
  const PaidLine open{"app_store"};
  const EntitlementResponse never{entitlementExample("never_subscribed")};
  const EntitlementResponse onHold{entitlementExample("on_hold")};
  const EntitlementResponse expired{entitlementExample("expired")};
  const std::int64_t later = 1'806'667'200'000;

  CHECK_EQ(offered(SubscriptionResponse{Standing{false, never, later}, open}.body),
           std::string(R"(windmillOne=false purchasable=["app_store"] offer={"aiAllowance":{"amount":"7.00","currency":"USD"}} manage=null)"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{false, std::nullopt, later}, open}.body),
           std::string(R"(windmillOne=false purchasable=["app_store"] offer={"aiAllowance":{"amount":"7.00","currency":"USD"}} manage=null)"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{true, never, later}, open}.body),
           std::string("windmillOne=true purchasable=[] offer=null manage=null"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{true, expired, later}, open}.body),
           std::string(R"(windmillOne=true purchasable=[] offer=null manage={"store":"app_store","url":"https://apps.apple.com/account/subscriptions"})"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{false, onHold, later}, open}.body),
           std::string(R"(windmillOne=false purchasable=[] offer=null manage={"store":"app_store","url":"https://apps.apple.com/account/subscriptions"})"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{false, expired, later}, PaidLine{""}}.body),
           std::string(R"(windmillOne=false purchasable=[] offer=null manage={"store":"app_store","url":"https://apps.apple.com/account/subscriptions"})"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{false, std::nullopt, later, true}, open}.body),
           std::string("windmillOne=false purchasable=[] offer=null manage=null"));
  CHECK_EQ(offered(SubscriptionResponse{Standing{false, expired, later, true}, open}.body),
           std::string(R"(windmillOne=false purchasable=[] offer=null manage={"store":"app_store","url":"https://apps.apple.com/account/subscriptions"})"));
}

// A word the contract does not name yet reads as live, so no account is offered a second subscription beside one the
// backend cannot read; a store with no manage page at a fixed address shows no manage link.
TEST(a_subscription_response_reads_an_unknown_state_as_live_and_links_only_a_store_with_a_manage_page) {
  Json::Value entitlement = entitlementExample("expired");
  entitlement["production"]["governing"]["state"] = "suspended";
  entitlement["production"]["governing"]["store"] = "play_store";
  const Json::Value body = SubscriptionResponse{
      Standing{false, EntitlementResponse{entitlement}, 1'806'667'200'000}, PaidLine{"app_store,play_store"}}.body;
  CHECK_EQ(offered(body), std::string("windmillOne=false purchasable=[] offer=null manage=null"));
}

// A sandbox purchase counts for every account (§6.2): one only sandbox entitles holds Windmill One and is shown its
// sandbox Entitlement, and the response still says `allowlisted`, always true, to the iPhone builds that decode it.
TEST(a_subscription_response_shows_any_account_only_sandbox_entitles_its_sandbox_entitlement) {
  const EntitlementResponse sandboxAlone{entitlementExample("sandbox_active_production_expired")};
  const Standing standing{false, sandboxAlone, 1'799'766'120'000};

  const Json::Value body = SubscriptionResponse{standing, PaidLine{"app_store"}}.body;

  CHECK_EQ(dump(body), dump(contractExample("subscription.json", "sandbox_active_production_expired")["body"]));
}

// A sandbox Entitlement never hides a production subscription that can still charge: beside one on hold, the account
// holds Windmill One through sandbox alone and is funded as owner access is, yet it is shown the subscription on hold,
// as on_hold's example shows it, so Close account still warns of it.
TEST(a_subscription_response_shows_a_production_subscription_on_hold_over_a_sandbox_one_that_grants) {
  Json::Value onHoldBesideSandbox = entitlementExample("sandbox_active_production_expired");
  onHoldBesideSandbox["production"] = entitlementExample("on_hold")["production"];
  const Standing standing{false, EntitlementResponse{onHoldBesideSandbox}, 1'799'766'120'000};

  const Json::Value body = SubscriptionResponse{standing, PaidLine{"app_store"}}.body;

  Json::Value expected = contractExample("subscription.json", "on_hold")["body"];
  expected["windmillOne"] = true;
  CHECK_EQ(dump(body), dump(expected));
  CHECK(standing.fundedAsOwner());
}

#include "platform/subscriptions/PgLifecycleEvents.h"

#include "platform/adapters/amplitude/AmplitudeClient.h"
#include "platform/adapters/json/JsonText.h"
#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/application/ServerEventResender.h"
#include "platform/subscriptions/FeedFollower.h"
#include "platform/subscriptions/PgEntitlementCopy.h"
#include "test/PgTestPool.h"
#include "test/platform/adapters/amplitude/StubAmplitude.h"
#include "test/platform/subscriptions/FeedFixture.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

// Opt-in integration cases: a live Postgres built by db/schema.sql and WM_PG_TEST set (RUNNING.md §7); otherwise each
// reports skip. The fake feed serves the golden pages of packages/api-contract/subscriptions/feed.json.
using namespace wm;
using namespace wm::subscriptions;
using namespace wm::subscriptions::test;

namespace {
// An empty copy that never read the feed and no event the server recorded, beside the accounts this backend holds.
void freshLedger(const std::vector<std::string>& heldAccounts) {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM account_entitlements");
  txn.exec("UPDATE subscription_feed_cursor SET epoch = NULL, seq = 0");
  txn.exec("DELETE FROM server_event_keys");
  txn.exec("DELETE FROM events WHERE name LIKE 'subscription\\_%' OR session_key = 'resend-client-session'");
  txn.exec("DELETE FROM users WHERE id IN ('3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61', '9387ec65-ab17-4b8c-b145-fd0d622966db', "
           "'c806aea4-76c0-4868-acbc-3aa7db2b8dd0')");
  for (const std::string& account : heldAccounts)
    txn.exec("INSERT INTO users (id, email) VALUES ($1::uuid, $2)",
             pqxx::params{account, "lifecycle-" + account + "@example.com"});
  txn.commit();
}

// Every event the server recorded, as the events table holds it: name, time, device key, account and properties.
std::string recordedEvents() {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(
      "SELECT name, client_ms, coalesce(session_key, '-'), coalesce(user_id::text, '-'), props::text FROM events "
      "WHERE name LIKE 'subscription\\_%' ORDER BY id");
  std::string text;
  for (const auto row : rows)
    text += row[0].as<std::string>() + " " + row[1].as<std::string>() + " " + row[2].as<std::string>() + " " +
            row[3].as<std::string>() + " " + row[4].as<std::string>() + "\n";
  return text;
}

// The forwarder, holding what Amplitude would be sent: each forward's batch, as the client builds it.
struct AmplitudeBatches : EventForwarder {
  std::vector<std::string> sent;
  void forward(const std::string& sessionKey, const std::optional<UserId>& user, const std::vector<FunnelEvent>& events,
               const std::string& idSeed) override {
    sent.push_back(dump(amplitudeEvents(sessionKey, user, events, idSeed)));
  }
};

// Every `subscription.record` completion line, as outcome/level, for as long as it lives.
class RecordLines {
public:
  RecordLines() {
    installWriteSink([this](const WriteCompletion& line) {
      if (line.operation != "subscription.record") return;
      const char* level = line.severity == WriteSeverity::error  ? "error"
                          : line.severity == WriteSeverity::warn ? "warn"
                          : line.severity == WriteSeverity::info ? "info"
                                                                 : "debug";
      std::lock_guard lock{mutex_};
      lines_.push_back(line.outcome + "/" + level);
    });
  }
  ~RecordLines() { installWriteSink({}); }

  std::vector<std::string> taken() {
    std::lock_guard lock{mutex_};
    return lines_;
  }

private:
  std::mutex mutex_;
  std::vector<std::string> lines_;
};

struct Reports : FailureReporter {
  std::mutex mutex;
  std::vector<std::string> lines;
  void report(const std::string& kind, const std::string& where, const std::string& detail) override {
    std::lock_guard lock{mutex};
    lines.push_back(kind + " " + where + " " + detail);
  }
  std::size_t count() {
    std::lock_guard lock{mutex};
    return lines.size();
  }
};
}

TEST(pg_subscription_lifecycle_the_fixture_ledger_records_each_lifecycle_event_once_and_forwards_it) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61", "9387ec65-ab17-4b8c-b145-fd0d622966db",
               "c806aea4-76c0-4868-acbc-3aa7db2b8dd0"});
  FakeFeed feed;
  feed.serve({"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble", "older_period_refunded",
              "account_erased", "caught_up"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  AmplitudeBatches amplitude;
  PgLifecycleEvents lifecycle{events, amplitude};
  Reports reports;
  RecordLines lines;
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};

  while (follower.follow() == FollowStep::applied) {}

  // Ten of the ledger's 27 events are lifecycle events; the bound, period, updated, recovered and unbound ones are not.
  // The refund that revokes the claimant's subscription also turns its renewal off, and the ledger records both.
  CHECK_EQ(recordedEvents(), std::string(
      "subscription_started 1796292000000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_started 1796472000000 subscription-39091790c683cbb7c60819fca412780e "
      "- {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_started 1796742000000 - "
      "c806aea4-76c0-4868-acbc-3aa7db2b8dd0 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"sandbox\"}\n"
      "subscription_renewed 1796742300000 - "
      "c806aea4-76c0-4868-acbc-3aa7db2b8dd0 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"sandbox\"}\n"
      "subscription_renewal_turned_off 1797780600000 - "
      "9387ec65-ab17-4b8c-b145-fd0d622966db {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_revoked 1797780600000 - "
      "9387ec65-ab17-4b8c-b145-fd0d622966db {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_renewed 1798966800000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_payment_failed 1801648800000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_renewal_turned_off 1804708800000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_expired 1805724000000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"));
  // What Amplitude is sent: the account the entry names, or the subscription's device for the start no account held yet,
  // never both; the event's own time; and an insert_id that is the same however often the event is told.
  CHECK_EQ(amplitude.sent, (std::vector<std::string>{
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"6927e7ab1d4daf287bbe9eaf1cb62da8","time":1796292000000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])",
      R"([{"device_id":"subscription-39091790c683cbb7c60819fca412780e","event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"subscription-39091790c683cbb7c60819fca412780e:c232e42479e0a1a2a39f47246943c83b","time":1796472000000}])",
      R"([{"event_properties":{"environment":"sandbox","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"6d76e73f40024fe6eadff23b76e16bae","time":1796742000000,"user_id":"c806aea4-76c0-4868-acbc-3aa7db2b8dd0"}])",
      R"([{"event_properties":{"environment":"sandbox","offer_kind":"none","store":"app_store"},"event_type":"subscription_renewed","insert_id":"e5b39f4ee3f9f9e9971b73a582b8df4c","time":1796742300000,"user_id":"c806aea4-76c0-4868-acbc-3aa7db2b8dd0"}])",
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_renewal_turned_off","insert_id":"767994f166c075ce8cd8ada4d7488423","time":1797780600000,"user_id":"9387ec65-ab17-4b8c-b145-fd0d622966db"}])",
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_revoked","insert_id":"c5b3aeac3e3136bd5d0f0a09a5f7b568","time":1797780600000,"user_id":"9387ec65-ab17-4b8c-b145-fd0d622966db"}])",
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_renewed","insert_id":"43ce59fb286068f6dab570bf4feecc28","time":1798966800000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])",
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_payment_failed","insert_id":"90bc45a9d76a91ec898b2e9b7ac7ed36","time":1801648800000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])",
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_renewal_turned_off","insert_id":"6b093a3650ef70accda7819875633eb9","time":1804708800000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])",
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_expired","insert_id":"b8f85d1339d30e9f91880df02046bb3e","time":1805724000000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])"}));
  CHECK_EQ(lines.taken(), std::vector<std::string>(10, "ok/debug"));
  CHECK(reports.lines.empty());

  // Each row carries the key it was recorded once under, and every name it records is one the intake refuses a client.
  {
    PgLease lease{*pgTestPool()};
    pqxx::read_transaction txn{*lease};
    std::string keys;
    for (const auto row : txn.exec("SELECT e.name, e.server_key FROM events e JOIN server_event_keys k ON k.key = "
                                   "e.server_key WHERE e.name LIKE 'subscription\\_%' ORDER BY e.id")) {
      keys += row[1].as<std::string>() + " ";
      CHECK(kServerOriginEvents.count(row[0].as<std::string>()));
    }
    CHECK_EQ(keys, std::string(
        "6927e7ab1d4daf287bbe9eaf1cb62da8 c232e42479e0a1a2a39f47246943c83b 6d76e73f40024fe6eadff23b76e16bae "
        "e5b39f4ee3f9f9e9971b73a582b8df4c 767994f166c075ce8cd8ada4d7488423 c5b3aeac3e3136bd5d0f0a09a5f7b568 "
        "43ce59fb286068f6dab570bf4feecc28 "
        "90bc45a9d76a91ec898b2e9b7ac7ed36 6b093a3650ef70accda7819875633eb9 b8f85d1339d30e9f91880df02046bb3e "));
  }
}

TEST(pg_subscription_lifecycle_a_page_read_again_records_and_forwards_nothing_twice) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61", "9387ec65-ab17-4b8c-b145-fd0d622966db"});
  FakeFeed feed;
  feed.serve({"from_zero"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  AmplitudeBatches amplitude;
  PgLifecycleEvents lifecycle{events, amplitude};

  // A consumer after this one fails once at seq 5: the page rolls back with the two starts it had recorded, and tells
  // Amplitude of neither.
  struct FailsOnce : FeedEntryConsumer {
    bool failed = false;
    void consume(PageTxn&, const FeedEntry& entry) override {
      if (entry.seq == 5 && !std::exchange(failed, true)) throw std::runtime_error("PRIVATE_CONSUMER_DETAIL");
    }
  } later;
  Reports reports;
  RecordLines lines;
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle, later}}, reports};

  CHECK_EQ(follower.follow(), FollowStep::failed);
  CHECK_EQ(recordedEvents(), std::string());
  CHECK(amplitude.sent.empty());

  // Read again, the page records each once and tells Amplitude once it commits.
  CHECK_EQ(follower.follow(), FollowStep::applied);
  const std::string applied = recordedEvents();
  CHECK_EQ(applied, std::string(
      "subscription_started 1796292000000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_started 1796472000000 subscription-39091790c683cbb7c60819fca412780e "
      "- {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"));
  CHECK_EQ(amplitude.sent.size(), std::size_t{2});

  // The committed page's entries through the copy and the recorder again, as a page the service serves twice would be.
  {
    const auto txn = copy.begin(FeedCursor{"c09a3ab3-2732-4415-ba88-825ff868cf13", 6}, false);
    for (const FeedEntry& entry : FeedPage{contractExample("feed.json", "from_zero")["body"]}.entries) {
      copy.consume(*txn, entry);
      lifecycle.consume(*txn, entry);
    }
    txn->commit();
  }
  CHECK_EQ(recordedEvents(), applied);
  CHECK_EQ(amplitude.sent.size(), std::size_t{2});
  CHECK_EQ(lines.taken(), (std::vector<std::string>{"ok/debug", "ok/debug", "ok/debug", "ok/debug", "unchanged/info",
                                                    "unchanged/info"}));
}

TEST(pg_subscription_lifecycle_a_restored_ledger_rebuilds_the_copy_and_records_nothing_twice) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61", "9387ec65-ab17-4b8c-b145-fd0d622966db",
               "c806aea4-76c0-4868-acbc-3aa7db2b8dd0"});
  FakeFeed feed;
  feed.serve({"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble", "older_period_refunded",
              "account_erased", "caught_up"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  AmplitudeBatches amplitude;
  PgLifecycleEvents lifecycle{events, amplitude};
  Reports reports;
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};
  while (follower.follow() == FollowStep::applied) {}
  const std::string followed = recordedEvents();
  REQUIRE_EQ(amplitude.sent.size(), std::size_t{10});

  // A backup taken at seq 22 is restored: the follower reads its ledger whole under the new epoch and rebuilds the copy.
  feed.serve({"ledger_restored"});
  feed.serve(0, restored("from_zero", 22));
  feed.serve(6, restored("claimed_then_sandbox", 22));
  feed.serve(13, restored("refunded_then_renewed", 22));
  feed.serve(18, restored("payment_trouble", 22));
  CHECK_EQ(follower.follow(), FollowStep::rebuilt);
  CHECK_EQ(recordedEvents(), followed);
  CHECK_EQ(amplitude.sent.size(), std::size_t{10});

  // The service hears the store again and the restored ledger grows past 22 with the same two events under other seqs:
  // each is the event already recorded.
  Json::Value regrown = restored("older_period_refunded", 24);
  Json::Value entries(Json::arrayValue);
  for (const Json::Value& entry : regrown["entries"])
    if (entry["type"] == "renewal_turned_off" || entry["type"] == "expired") entries.append(entry);
  entries[0]["seq"] = 23;
  entries[1]["seq"] = 24;
  regrown["entries"] = entries;
  feed.serve(22, regrown);
  CHECK_EQ(follower.follow(), FollowStep::applied);
  CHECK_EQ(copy.cursor(), (FeedCursor{"2dd74022-4cb9-42f8-8746-0a186269b54e", 24}));
  CHECK_EQ(recordedEvents(), followed);
  CHECK_EQ(amplitude.sent.size(), std::size_t{10});
}

TEST(pg_subscription_lifecycle_an_event_retention_or_erasure_took_is_not_recorded_again_by_a_rebuild) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61", "9387ec65-ab17-4b8c-b145-fd0d622966db",
               "c806aea4-76c0-4868-acbc-3aa7db2b8dd0"});
  FakeFeed feed;
  feed.serve({"from_zero", "claimed_then_sandbox", "refunded_then_renewed"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  AmplitudeBatches amplitude;
  PgLifecycleEvents lifecycle{events, amplitude};
  Reports reports;
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};
  for (int read = 0; read < 3; ++read) CHECK_EQ(follower.follow(), FollowStep::applied);
  REQUIRE_EQ(amplitude.sent.size(), std::size_t{7});

  // Retention ages out the first start, and 9387ec65 is erased with its events, as the account's erasure does.
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("DELETE FROM events WHERE name = 'subscription_started' AND client_ms = 1796292000000");
    txn.exec("DELETE FROM events WHERE user_id = '9387ec65-ab17-4b8c-b145-fd0d622966db'");
    txn.exec("DELETE FROM users WHERE id = '9387ec65-ab17-4b8c-b145-fd0d622966db'");
    txn.commit();
  }
  const std::string kept = recordedEvents();
  CHECK_EQ(kept, std::string(
      "subscription_started 1796472000000 subscription-39091790c683cbb7c60819fca412780e "
      "- {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_started 1796742000000 - "
      "c806aea4-76c0-4868-acbc-3aa7db2b8dd0 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"sandbox\"}\n"
      "subscription_renewed 1796742300000 - "
      "c806aea4-76c0-4868-acbc-3aa7db2b8dd0 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"sandbox\"}\n"
      "subscription_renewed 1798966800000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"));

  // The ledger is restored whole, to 27, under a new epoch: the rebuild records the three events the copy had not read,
  // and none of those already recorded, whether their rows are still here or not.
  for (const char* name : {"from_zero", "claimed_then_sandbox", "refunded_then_renewed", "payment_trouble",
                           "older_period_refunded", "account_erased", "caught_up"})
    feed.serve(contractExample("feed.json", name)["request"]["after"].asUInt64(), restored(name, 27));
  CHECK_EQ(follower.follow(), FollowStep::rebuilt);
  CHECK_EQ(recordedEvents(), kept + std::string(
      "subscription_payment_failed 1801648800000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_renewal_turned_off 1804708800000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"
      "subscription_expired 1805724000000 - "
      "3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61 {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"));
  CHECK_EQ(amplitude.sent.size(), std::size_t{10});
}

TEST(pg_subscription_lifecycle_records_only_the_allowlist_and_unknown_words_as_unknown) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  // 3f6c2a1e is not an account this backend holds: its events are recorded as no one's.
  freshLedger({"9387ec65-ab17-4b8c-b145-fd0d622966db"});
  Json::Value page = contractExample("feed.json", "from_zero")["body"];
  page["entries"][0]["offerKind"] = "half_price";
  page["entries"][3]["store"] = "Galaxy Store";
  page["entries"][3]["offerKind"] = "free_trial";
  page["entries"][5]["type"] = "gifted";
  page["entries"][5]["offerKind"] = "win_back";
  FakeFeed feed;
  feed.serve(0, page);
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  AmplitudeBatches amplitude;
  PgLifecycleEvents lifecycle{events, amplitude};
  Reports reports;
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};

  CHECK_EQ(follower.follow(), FollowStep::applied);
  CHECK_EQ(recordedEvents(), std::string(
      "subscription_started 1796292000000 subscription-3060389043f8b1972136c93d7e63ae88 "
      "- {\"store\": \"app_store\", \"offer_kind\": \"unknown\", \"environment\": \"production\"}\n"
      "subscription_started 1796472000000 subscription-39091790c683cbb7c60819fca412780e "
      "- {\"store\": \"unknown\", \"offer_kind\": \"free_trial\", \"environment\": \"production\"}\n"));
  CHECK_EQ(amplitude.sent, (std::vector<std::string>{
      R"([{"device_id":"subscription-3060389043f8b1972136c93d7e63ae88","event_properties":{"environment":"production","offer_kind":"unknown","store":"app_store"},"event_type":"subscription_started","insert_id":"subscription-3060389043f8b1972136c93d7e63ae88:6927e7ab1d4daf287bbe9eaf1cb62da8","time":1796292000000}])",
      R"([{"device_id":"subscription-39091790c683cbb7c60819fca412780e","event_properties":{"environment":"production","offer_kind":"free_trial","store":"unknown"},"event_type":"subscription_started","insert_id":"subscription-39091790c683cbb7c60819fca412780e:c232e42479e0a1a2a39f47246943c83b","time":1796472000000}])"}));
}

TEST(pg_subscription_lifecycle_a_page_and_the_final_erasure_of_its_account_both_complete) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"});
  FakeFeed feed;
  feed.serve({"from_zero"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  AmplitudeBatches amplitude;
  PgLifecycleEvents lifecycle{events, amplitude};
  Reports reports;
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};
  REQUIRE_EQ(follower.follow(), FollowStep::applied);
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE users SET deleted_at = now() - interval '40 days', closes_at = now() - interval '1 day' "
             "WHERE id = '3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61'");
    txn.commit();
  }

  // 3f6c2a1e's renewal reaches the page while its account's erasure begins: the copy has written the account's row,
  // the erasure asks for the account, and the renewal is recorded after. Both complete, the erasure last.
  Json::Value renewal = contractExample("feed.json", "from_zero")["body"]["entries"][0];
  renewal["seq"] = 7;
  renewal["type"] = "renewed";
  renewal["occurredAt"] = Json::Int64{1798966800000};
  const FeedEntry renewed{renewal};
  PgAuthRepository accounts{pgTestPool()};
  std::string erased = "not run";
  {
    const auto txn = copy.begin(FeedCursor{"c09a3ab3-2732-4415-ba88-825ff868cf13", 7}, false);
    copy.consume(*txn, renewed);
    std::thread eraser([&] {
      const auto now = std::chrono::system_clock::now().time_since_epoch();
      try {
        erased = accounts.eraseAccount(UserId{"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"},
                                       std::chrono::duration_cast<std::chrono::milliseconds>(now).count())
                     ? "erased"
                     : "nothing to erase";
      } catch (const std::exception& error) {
        erased = std::string("threw: ") + error.what();
      }
    });
    bool waiting = false;
    for (int look = 0; look < 100 && !waiting; ++look) {
      PgLease lease{*pgTestPool()};
      pqxx::read_transaction probe{*lease};
      waiting = probe.exec("SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() "
                              "AND wait_event_type = 'Lock'")[0][0].as<int>() > 0;
      if (!waiting) std::this_thread::sleep_for(std::chrono::milliseconds(50));
    }
    CHECK(waiting);
    lifecycle.consume(*txn, renewed);
    txn->commit();
    eraser.join();
  }

  CHECK_EQ(erased, std::string("erased"));
  // The erasure took every event the account was named in, the renewal recorded before it included.
  CHECK_EQ(recordedEvents(), std::string(
      "subscription_started 1796472000000 subscription-39091790c683cbb7c60819fca412780e "
      "- {\"store\": \"app_store\", \"offer_kind\": \"none\", \"environment\": \"production\"}\n"));
  CHECK_EQ(amplitude.sent.size(), std::size_t{3});
}

namespace {
int unusedLoopbackPort() {
  const int sock = ::socket(AF_INET, SOCK_STREAM, 0);
  sockaddr_in address{};
  address.sin_family = AF_INET;
  address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  if (sock < 0 || ::bind(sock, reinterpret_cast<const sockaddr*>(&address), sizeof address) != 0)
    throw std::runtime_error("could not bind probe socket");
  socklen_t size = sizeof address;
  ::getsockname(sock, reinterpret_cast<sockaddr*>(&address), &size);
  const int port = ntohs(address.sin_port);
  ::close(sock);
  return port;
}

int countForwarded(bool isForwarded) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  return txn.exec(std::string("SELECT count(*)::int FROM events WHERE server_key IS NOT NULL AND forwarded_at IS ") +
                  (isForwarded ? "NOT NULL" : "NULL"))[0][0].as<int>();
}

struct FailingForwarder : EventForwarder {
  ForwardOutcome outcome = ForwardOutcome::TransientFailure;
  std::vector<std::string> sent;
  void forward(const std::string& sessionKey, const std::optional<UserId>& user, const std::vector<FunnelEvent>& events,
               const std::string& idSeed) override {
    sent.push_back(dump(amplitudeEvents(sessionKey, user, events, idSeed)));
  }
  void forwardWithCallback(const std::string& sessionKey, const std::optional<UserId>& user,
                           const std::vector<FunnelEvent>& events, std::function<void(ForwardOutcome)> onComplete,
                           const std::string& idSeed) override {
    sent.push_back(dump(amplitudeEvents(sessionKey, user, events, idSeed)));
    if (onComplete) onComplete(outcome);
  }
};
}

TEST(pg_subscription_lifecycle_unreachable_amplitude_resends_with_identical_payload_when_amplitude_recovers) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  // Client events have server_key IS NULL and must never be picked up or marked by the resend pass.
  events.append("resend-client-session", UserId{"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"},
                {FunnelEvent{"gym_setup_step", 1796292000000, R"({"action":"shown"})", "client-1"}});

  FakeFeed feed;
  feed.serve({"from_zero"});
  auto reports = std::make_shared<Reports>();
  const std::string deadUrl = "http://127.0.0.1:" + std::to_string(unusedLoopbackPort());
  {
    AmplitudeClient unreachable{"test-key", deadUrl, reports, AmplitudeTiming{1, 0.01, 1.0}};
    PgLifecycleEvents lifecycle{events, unreachable};
    FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, *reports};
    REQUIRE_EQ(follower.follow(), FollowStep::applied);
    // Wait until both initial forwards finish failing against the closed port.
    for (int wait = 0; wait < 100 && reports->count() < 2; ++wait)
      std::this_thread::sleep_for(std::chrono::milliseconds(20));
    unreachable.stop();
  }

  CHECK_EQ(countForwarded(false), 2);
  CHECK_EQ(countForwarded(true), 0);
  // Fresh rows are skipped by a 30s min-age guard and returned when min-age is 0s.
  CHECK(events.unforwardedServerEvents(std::chrono::seconds(30), 50).empty());
  CHECK_EQ(events.unforwardedServerEvents(std::chrono::seconds(0), 50).size(), std::size_t{2});

  // Amplitude comes back: resend delivers both events with the exact same insert_id and payload, marks forwarded_at,
  // and a subsequent resend pass finds 0 rows and sends nothing.
  wm::test::StubAmplitude server{{wm::test::StubAmplitude::reply(200), wm::test::StubAmplitude::reply(200)}};
  AmplitudeClient recovered{"test-key", server.url(), reports, AmplitudeTiming{2, 0.01, 2.0}};
  ServerEventResender resender{events, recovered, *reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};

  const ServerEventResendReport firstPass = resender.pass();
  const ServerEventResendReport secondPass = resender.pass();
  recovered.stop();

  CHECK_EQ(firstPass.found, 2);
  CHECK_EQ(firstPass.sent, 2);
  CHECK_EQ(firstPass.failed, 0);
  CHECK_EQ(secondPass.found, 0);
  CHECK_EQ(secondPass.sent, 0);
  CHECK_EQ(secondPass.failed, 0);
  CHECK_EQ(countForwarded(false), 0);
  CHECK_EQ(countForwarded(true), 2);

  const std::vector<std::string> bodies = server.bodies();
  REQUIRE_EQ(bodies.size(), std::size_t{2});
  CHECK_EQ(dump(wm::test::StubAmplitude::parseJson(bodies[0])["events"]), std::string(
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"6927e7ab1d4daf287bbe9eaf1cb62da8","time":1796292000000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])"));
  CHECK_EQ(dump(wm::test::StubAmplitude::parseJson(bodies[1])["events"]), std::string(
      R"([{"device_id":"subscription-39091790c683cbb7c60819fca412780e","event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"subscription-39091790c683cbb7c60819fca412780e:c232e42479e0a1a2a39f47246943c83b","time":1796472000000}])"));
}

TEST(pg_subscription_lifecycle_lost_response_after_amplitude_ingested_resends_same_insert_id) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  FakeFeed feed;
  feed.serve({"from_zero"});
  auto reports = std::make_shared<Reports>();

  // First 2 requests: Amplitude receives the full body and closes before responding. Next 2: 200 OK.
  wm::test::StubAmplitude server{{"", "", wm::test::StubAmplitude::reply(200), wm::test::StubAmplitude::reply(200)}};
  AmplitudeClient amplitude{"test-key", server.url(), reports, AmplitudeTiming{1, 0.01, 2.0}};
  PgLifecycleEvents lifecycle{events, amplitude};
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, *reports};

  REQUIRE_EQ(follower.follow(), FollowStep::applied);
  REQUIRE(server.waitForCount(2));
  // Wait for both failed observations to complete so initial forward is completely done.
  for (int wait = 0; wait < 100 && reports->count() < 2; ++wait)
    std::this_thread::sleep_for(std::chrono::milliseconds(20));

  CHECK_EQ(countForwarded(false), 2);
  CHECK_EQ(countForwarded(true), 0);

  ServerEventResender resender{events, amplitude, *reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};
  const ServerEventResendReport resent = resender.pass();
  amplitude.stop();

  CHECK_EQ(resent.found, 2);
  CHECK_EQ(resent.sent, 2);
  CHECK_EQ(resent.failed, 0);
  CHECK_EQ(countForwarded(false), 0);
  CHECK_EQ(countForwarded(true), 2);

  const std::vector<std::string> bodies = server.bodies();
  REQUIRE_EQ(bodies.size(), std::size_t{4});
  // Initial two requests may arrive in either order on the async loop; compare sorted so exact match is proven.
  std::vector<std::string> initial{bodies[0], bodies[1]};
  std::vector<std::string> retried{bodies[2], bodies[3]};
  std::sort(initial.begin(), initial.end());
  std::sort(retried.begin(), retried.end());
  CHECK_EQ(initial, retried);
}

TEST(pg_subscription_lifecycle_erasure_deletes_unforwarded_events_and_prevents_resend_and_rerecording) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  FailingForwarder forwarder;
  forwarder.outcome = ForwardOutcome::TransientFailure;
  PgLifecycleEvents lifecycle{events, forwarder};
  Reports reports;
  FakeFeed feed;
  feed.serve({"from_zero"});
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};

  REQUIRE_EQ(follower.follow(), FollowStep::applied);
  CHECK_EQ(countForwarded(false), 2);
  CHECK_EQ(forwarder.sent.size(), std::size_t{2});

  // Erase the account past its close grace: its unforwarded event must be deleted while server_event_keys stays.
  {
    PgLease lease{*pgTestPool()};
    pqxx::work txn{*lease};
    txn.exec("UPDATE users SET deleted_at = now() - interval '40 days', closes_at = now() - interval '1 day' "
             "WHERE id = '3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61'");
    txn.commit();
  }
  PgAuthRepository accounts{pgTestPool()};
  const auto nowMs = std::chrono::duration_cast<std::chrono::milliseconds>(
                         std::chrono::system_clock::now().time_since_epoch())
                         .count();
  CHECK(accounts.eraseAccount(UserId{"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}, nowMs));

  // Resend now delivers ONLY the unbound subscription event; the erased account's event is gone and never resent.
  forwarder.sent.clear();
  forwarder.outcome = ForwardOutcome::Delivered;
  ServerEventResender resender{events, forwarder, reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};
  const ServerEventResendReport resent = resender.pass();
  CHECK_EQ(resent.found, 1);
  CHECK_EQ(resent.sent, 1);
  CHECK_EQ(resent.failed, 0);
  CHECK_EQ(forwarder.sent, (std::vector<std::string>{
      R"([{"device_id":"subscription-39091790c683cbb7c60819fca412780e","event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"subscription-39091790c683cbb7c60819fca412780e:c232e42479e0a1a2a39f47246943c83b","time":1796472000000}])"}));

  // A restored ledger replaying from_zero records neither event again, because server_event_keys kept both keys.
  feed.serve(6, restored("caught_up", 6));
  feed.serve(0, restored("from_zero", 6));
  CHECK_EQ(follower.follow(), FollowStep::rebuilt);
  CHECK_EQ(resender.pass().found, 0);
  CHECK_EQ(forwarder.sent.size(), std::size_t{1});
}

TEST(pg_subscription_lifecycle_4xx_rejected_row_backs_off_in_postgres_without_blocking_newer_row) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};
  FailingForwarder initial;
  initial.outcome = ForwardOutcome::TransientFailure;
  PgLifecycleEvents lifecycle{events, initial};
  Reports reports;
  FakeFeed feed;
  feed.serve({"from_zero"});
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};
  REQUIRE_EQ(follower.follow(), FollowStep::applied);
  CHECK_EQ(countForwarded(false), 2);

  // First event gets HTTP 400 from Amplitude; second gets HTTP 200 in the VERY SAME resend pass.
  wm::test::StubAmplitude server{{wm::test::StubAmplitude::reply(400, R"({"error":"bad"})"),
                                  wm::test::StubAmplitude::reply(200)}};
  auto ampReports = std::make_shared<Reports>();
  AmplitudeClient amplitude{"test-key", server.url(), ampReports, AmplitudeTiming{1, 0.01, 2.0}};
  ServerEventResender resender{events, amplitude, *ampReports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0),
                                                       .maxConsecutiveFailures = 1,
                                                       .rejectedBackoffBase = std::chrono::hours(1)}};

  const ServerEventResendReport firstPass = resender.pass();
  // Immediate second pass skips the backed-off 400 row.
  const ServerEventResendReport secondPass = resender.pass();
  amplitude.stop();

  CHECK_EQ(firstPass.found, 2);
  CHECK_EQ(firstPass.sent, 1);
  CHECK_EQ(firstPass.failed, 0);
  CHECK_EQ(firstPass.rejected, 1);
  CHECK_EQ(secondPass.found, 0);
  CHECK_EQ(countForwarded(true), 1);
  CHECK_EQ(countForwarded(false), 1);

  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result backoff = txn.exec(
      "SELECT forward_attempts, next_forward_at > now() + interval '50 minutes' "
      "FROM events WHERE server_key IS NOT NULL AND forwarded_at IS NULL");
  REQUIRE_EQ(backoff.size(), pqxx::result::size_type{1});
  CHECK_EQ(backoff[0][0].as<int>(), 1);
  CHECK(backoff[0][1].as<bool>());
}

TEST(pg_subscription_lifecycle_mark_forwarded_lock_timeout_fails_fast_logs_error_and_recovers_on_resend) {
  if (!std::getenv("WM_PG_TEST")) SKIP("WM_PG_TEST unset — needs a live Postgres, see RUNNING.md §7");
  freshLedger({"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"});
  PgEntitlementCopy copy{pgTestPool()};
  PgEventRepository events{pgTestPool()};

  std::mutex sinkMutex;
  std::vector<std::string> markLines;
  installWriteSink([&](const WriteCompletion& line) {
    if (line.operation != "events.mark_forwarded") return;
    std::lock_guard lock{sinkMutex};
    markLines.push_back(line.outcome + (line.severity == WriteSeverity::error ? "/error" : "/other"));
  });
  struct ClearSink {
    ~ClearSink() { installWriteSink({}); }
  } clearSink;

  // Hold a FOR UPDATE lock on the row when initial Amplitude delivery succeeds so tryMarkForwarded hits its tight
  // 250ms lock_timeout instead of stalling for 5s/30s.
  struct LockingForwarder : EventForwarder {
    std::chrono::milliseconds markElapsed{0};
    void forward(const std::string&, const std::optional<UserId>&, const std::vector<FunnelEvent>&,
                 const std::string&) override {}
    void forwardWithCallback(const std::string&, const std::optional<UserId>&, const std::vector<FunnelEvent>& batch,
                             std::function<void(ForwardOutcome)> onComplete, const std::string&) override {
      if (batch.size() == 1 && batch[0].id == "6927e7ab1d4daf287bbe9eaf1cb62da8") {
        PgLease blocker{*pgTestPool()};
        pqxx::work lockTxn{*blocker};
        lockTxn.exec("SELECT 1 FROM events WHERE server_key = $1 FOR UPDATE", pqxx::params{batch[0].id});
        const auto start = std::chrono::steady_clock::now();
        onComplete(ForwardOutcome::Delivered);
        markElapsed = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - start);
        return;
      }
      onComplete(ForwardOutcome::Delivered);
    }
  } lockingForwarder;

  PgLifecycleEvents lifecycle{events, lockingForwarder};
  Reports reports;
  FakeFeed feed;
  feed.serve({"from_zero"});
  FeedFollower follower{feed, copy, FurtherConsumers{.inPage = {lifecycle}}, reports};
  REQUIRE_EQ(follower.follow(), FollowStep::applied);

  CHECK(lockingForwarder.markElapsed < std::chrono::seconds(2));
  CHECK_EQ(markLines, (std::vector<std::string>{"failed/error"}));
  // One row marked, the locked row left unforwarded for ServerEventResender to recover cleanly.
  CHECK_EQ(countForwarded(true), 1);
  CHECK_EQ(countForwarded(false), 1);

  FailingForwarder recovery;
  recovery.outcome = ForwardOutcome::Delivered;
  ServerEventResender resender{events, recovery, reports,
                               ServerEventResendTiming{.minAge = std::chrono::seconds(0)}};
  const ServerEventResendReport resent = resender.pass();
  CHECK_EQ(resent.found, 1);
  CHECK_EQ(resent.sent, 1);
  CHECK_EQ(countForwarded(true), 2);
  CHECK_EQ(countForwarded(false), 0);
  CHECK_EQ(recovery.sent, (std::vector<std::string>{
      R"([{"event_properties":{"environment":"production","offer_kind":"none","store":"app_store"},"event_type":"subscription_started","insert_id":"6927e7ab1d4daf287bbe9eaf1cb62da8","time":1796292000000,"user_id":"3f6c2a1e-9b7d-4e2a-8c51-0d4f7b2e9a61"}])"}));
}

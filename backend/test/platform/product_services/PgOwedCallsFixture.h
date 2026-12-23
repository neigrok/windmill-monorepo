#pragma once

#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/domain/Overloaded.h"
#include "platform/product_services/PgOwedCalls.h"
#include "platform/product_services/PgServiceOwing.h"

#include "test/PgTestPool.h"

#include <pqxx/pqxx>

#include <chrono>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <string>
#include <thread>
#include <utility>
#include <variant>
#include <vector>

// What the cases of the owed calls share under WM_PG_TEST: a service played over its doors and its footprint, the calls
// read back as text, and a table left as clean as it was found.
namespace wm::product_services::fixture {

inline std::int64_t wallMs() {
  return std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::system_clock::now().time_since_epoch())
      .count();
}

struct WallClock : Clock {
  std::uint64_t now = static_cast<std::uint64_t>(wallMs());
  std::uint64_t nowMs() override { return now; }
};

// A service in a queue of answers, keeping each call's kind, target and body; `meanwhile` runs inside the first call.
struct FakeDoors : ServiceDoors {
  std::deque<DoorAnswer> answers;
  std::vector<std::string> asked;
  std::vector<std::string> bodies;
  std::function<void()> meanwhile;
  DoorAnswer call(const OwedCall& owed) override {
    asked.push_back(std::string(kindName(owed.kind)) + " " + owed.target);
    bodies.push_back(owed.body);
    if (meanwhile) std::exchange(meanwhile, {})();
    DoorAnswer answer = answers.front();
    answers.pop_front();
    return answer;
  }
};

// A service's footprint, answering as `answer` does each time it is asked, and keeping which door each ask took and
// the order each fence carried. A fence asked while `wentFirst` is set plays what reached the service before it, once,
// and answers superseded.
struct PlayedFootprint : ServiceFootprint {
  ProductService played = ProductService::roadmap;
  std::function<bool()> answer;
  std::function<void()> wentFirst;
  std::vector<std::string> asked;
  ProductService service() const override { return played; }
  bool anyData(const UserId&) override {
    asked.push_back("footprint");
    return answer();
  }
  FenceAnswer fenceUnlessHolding(const UserId&, FenceOrder order) override {
    asked.push_back("fence " + std::to_string(order.value));
    if (wentFirst) {
      std::exchange(wentFirst, {})();
      return FenceAnswer::superseded;
    }
    return answer() ? FenceAnswer::holds : FenceAnswer::fenced;
  }
};

struct NoAcknowledgements : ServiceAcknowledgements {
  void accountErased(const UserId&, UnixMs) override {}
  void credentialRevoked(const std::string&) override {}
};

// Nothing owed and no account of these cases, so each begins and ends on a clean table: only these cases owe calls. The
// orders of the names and fences they owe start again at 1.
inline void fresh() {
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  txn.exec("DELETE FROM owed_service_calls");
  txn.exec("DELETE FROM owed_roadmap_calls");
  txn.exec("SELECT setval('roadmap_name_orders', 1, false)");
  txn.exec("SELECT setval('roadmap_fence_orders', 1, false)");
  txn.exec("DELETE FROM user_identities WHERE subject LIKE 'pg-owed-calls-%'");
  txn.exec("DELETE FROM users WHERE email LIKE 'pg-owed-calls-%'");
  txn.exec("DELETE FROM magic_links WHERE token_hash LIKE 'pg-owed-calls-%' OR email LIKE 'pg-owed-calls-%'");
  txn.exec("DELETE FROM apple_tickets WHERE token_hash LIKE 'pg-owed-calls-%'");
  txn.exec("DELETE FROM trees WHERE id LIKE 'pg-owed-calls-%'");
  txn.commit();
}

// The owing of a backend with `services` configured, roadmap's alone unless a case says otherwise.
inline std::shared_ptr<PgServiceOwing> owing(const std::vector<ProductService>& services = {ProductService::roadmap}) {
  return std::make_shared<PgServiceOwing>(std::make_shared<PgOwedCalls>(pgTestPool(), services));
}

inline void owe(const std::function<void(PgOwedCalls&, pqxx::work&)>& calls) {
  PgOwedCalls owed{pgTestPool(), {ProductService::roadmap}};
  PgLease lease{*pgTestPool()};
  pqxx::work txn{*lease};
  calls(owed, txn);
  txn.commit();
}

inline std::string scalar(const std::string& statement) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  const pqxx::result rows = txn.exec(statement);
  return rows.empty() || rows[0][0].is_null() ? "" : rows[0][0].as<std::string>();
}

// Waits until `backends` of them wait on a lock, each running a statement that starts with `prefix`.
inline bool blockedOn(const std::string& prefix, int backends = 1) {
  for (int tries = 0; tries < 100; ++tries) {
    const std::string waiting = scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND query LIKE '" + prefix + "%'");
    if (std::stoi(waiting) >= backends) return true;
    std::this_thread::sleep_for(std::chrono::milliseconds(20));
  }
  return false;
}

// Every owed call, as kind, whose target, its body where it has one and its attempts, in the order they were owed.
inline std::vector<std::string> owedAsText(const std::map<std::string, std::string>& names) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  std::vector<std::string> text;
  for (const auto& row : txn.exec("SELECT kind, target, body, attempts FROM owed_service_calls ORDER BY id")) {
    const std::string target = row["target"].as<std::string>();
    const auto named = names.find(target);
    const std::string body = row["body"].as<std::string>();
    text.push_back(row["kind"].as<std::string>() + " " + (named == names.end() ? target : named->second) +
                   (body.empty() ? "" : " " + body) + " attempts=" + row["attempts"].as<std::string>());
  }
  return text;
}

// The rows of `table` the account holds, each as whether it is revoked.
inline std::vector<std::string> marks(const std::string& table, const UserId& account) {
  PgLease lease{*pgTestPool()};
  pqxx::read_transaction txn{*lease};
  std::vector<std::string> text;
  for (const auto& row : txn.exec("SELECT revoked_ms IS NOT NULL AS revoked FROM " + table +
                                      " WHERE user_id = $1::uuid ORDER BY id",
                                  pqxx::params{account.str()}))
    text.push_back(row["revoked"].as<bool>() ? "revoked" : "usable");
  return text;
}

inline std::string sessionId(PgAuthRepository& repo, const std::string& digest) { return repo.findSession(digest)->id; }

// How the release a link owed moved before its drop committed, as `outlasted <ms>`, `overtaken by <order>`, `answered`
// or `erasure owed`.
inline std::string movedText(const AuthRepository::ReleaseMoved& moved) {
  return std::visit(overloaded{
                        [](const AuthRepository::HoldOutlasted& outlasted) {
                          return "outlasted " + std::to_string(outlasted.holdMs);
                        },
                        [](const AuthRepository::OvertakenByLink& overtaken) {
                          return "overtaken by " + std::to_string(overtaken.order.value);
                        },
                        [](const AuthRepository::ReleaseAnswered&) { return std::string("answered"); },
                        [](const AuthRepository::ErasureOwed&) { return std::string("erasure owed"); },
                    },
                    moved);
}

// How a link's drop ended, as `folded`, `refused`, `gone`, `spent` or how its release moved.
template <typename Outcome>
std::string outcomeText(const Outcome& outcome) {
  return std::visit(overloaded{
                        [](const AuthRepository::Folded&) { return std::string("folded"); },
                        [](const AuthRepository::FoldRefused&) { return std::string("refused"); },
                        [](const AuthRepository::FoldedAccountGone&) { return std::string("gone"); },
                        [](const AuthRepository::FoldLinkSpent&) { return std::string("spent"); },
                        [](const AuthRepository::ReleaseMoved& moved) { return movedText(moved); },
                    },
                    outcome);
}

}

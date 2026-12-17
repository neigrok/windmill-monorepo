#pragma once

#include "platform/application/WorkerPool.h"
#include "platform/application/sync/Admission.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"
#include "test/platform/application/sync/SyncCorpusRunners.h"

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <functional>
#include <future>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

// A server whose admission can be held before any of its statements, while another server of the same database runs.

namespace wm::sync::test {

// The statements one admission makes, by name, and the one it waits before. A feed is one only where `feeds` says so:
// the reads a builder makes are, and the admissions that step no feed keep the numbers they were written with.
class Steps {
public:
  void clear() {
    std::lock_guard lock(mutex_);
    names_.clear();
    held_.reset();
    arrived_ = false;
  }

  void holdBefore(std::size_t nth) {
    clear();
    std::lock_guard lock(mutex_);
    held_ = nth;
  }

  void enter(const std::string& name) {
    std::unique_lock lock(mutex_);
    names_.push_back(name);
    const std::size_t nth = names_.size() - 1;
    if (held_ != nth) return;
    arrived_ = true;
    changed_.notify_all();
    changed_.wait(lock, [this, nth] { return held_ != nth; });
  }

  bool arrives(std::chrono::milliseconds within = std::chrono::seconds(20)) {
    std::unique_lock lock(mutex_);
    return changed_.wait_for(lock, within, [this] { return arrived_; });
  }

  void release() {
    std::lock_guard lock(mutex_);
    held_.reset();
    changed_.notify_all();
  }

  // Lets the held statement go and holds the one after it.
  void holdNext() {
    std::lock_guard lock(mutex_);
    held_ = *held_ + 1;
    arrived_ = false;
    changed_.notify_all();
  }

  std::vector<std::string> names() {
    std::lock_guard lock(mutex_);
    return names_;
  }

  bool feeds = false;

private:
  std::mutex mutex_;
  std::condition_variable changed_;
  std::vector<std::string> names_;
  std::optional<std::size_t> held_;
  bool arrived_ = false;
};

class SteppedStore final : public fake::ForwardingStore {
public:
  SteppedStore(SyncStore& inner, Steps& steps) : ForwardingStore(inner), steps_(steps) {}

  std::unique_ptr<SyncTxn> begin(TxnMode mode) override {
    std::unique_ptr<SyncTxn> txn = ForwardingStore::begin(mode);
    ++begun;
    auto& pg = dynamic_cast<PgSyncTxn&>(*txn);
    pg.beforeCommit([this, &pg] {
      locksAtCommit = pg.sql().exec("select count(*) from pg_locks where locktype = 'advisory' and pid = pg_backend_pid()")[0][0].as<int>();
      steps_.enter("commit");
    });
    return txn;
  }
  bool insertScope(SyncTxn& txn, const ScopeKey& key, const UserId& owner, const std::optional<std::string>& governedBy) override {
    steps_.enter("insertScope");
    return ForwardingStore::insertScope(txn, key, owner, governedBy);
  }
  std::map<ScopeKey, ScopeRow> scopes(SyncTxn& txn, const std::set<ScopeKey>& keys) override {
    steps_.enter("scopes");
    return ForwardingStore::scopes(txn, keys);
  }
  std::optional<ScopeRow> lockScope(SyncTxn& txn, const ScopeLock& lock) override {
    steps_.enter("lockScope");
    return ForwardingStore::lockScope(txn, lock);
  }
  void saveScope(SyncTxn& txn, const ScopeRow& row) override {
    steps_.enter("saveScope");
    ForwardingStore::saveScope(txn, row);
  }
  std::vector<ScopeKey> killTrees(SyncTxn& txn, const std::set<ScopeKey>& trees, Ms now) override {
    steps_.enter("killTrees");
    return ForwardingStore::killTrees(txn, trees, now);
  }
  std::map<std::string, Row> spentIn(SyncTxn& txn, const ScopeKey& scope, const TypeDef& type, const std::vector<RecordId>& ids) override {
    steps_.enter("spentIn");
    return ForwardingStore::spentIn(txn, scope, type, ids);
  }
  std::set<std::string> spentElsewhere(SyncTxn& txn, const ScopeKey& scope, const TypeDef& type, const std::vector<RecordId>& ids) override {
    steps_.enter("spentElsewhere");
    return ForwardingStore::spentElsewhere(txn, scope, type, ids);
  }
  void addSpent(SyncTxn& txn, const ScopeKey& scope, const Row& thin) override {
    steps_.enter("addSpent");
    ForwardingStore::addSpent(txn, scope, thin);
  }
  void lockIds(SyncTxn& txn, const std::vector<std::pair<std::string, std::string>>& typeIds) override {
    steps_.enter("lockIds");
    ForwardingStore::lockIds(txn, typeIds);
  }

  std::atomic<int> locksAtCommit = 0;
  std::atomic<int> begun = 0;

private:
  Steps& steps_;
};

class SteppedType final : public TypeStore {
public:
  SteppedType(TypeStore& inner, Steps& steps) : inner_(inner), steps_(steps) {}

  const TypeDef& def() const override { return inner_.def(); }
  std::map<std::string, Row> rows(SyncTxn& txn, const ScopeKey& scope, const std::vector<RecordId>& ids, RowLock lock) override {
    steps_.enter("rows");
    return inner_.rows(txn, scope, ids, lock);
  }
  std::set<std::string> elsewhere(SyncTxn& txn, const ScopeKey& scope, const std::vector<RecordId>& ids) override {
    steps_.enter("elsewhere");
    return inner_.elsewhere(txn, scope, ids);
  }
  void apply(SyncTxn& txn, const ScopeKey& scope, const std::vector<RowWrite>& writes) override {
    steps_.enter("apply");
    inner_.apply(txn, scope, writes);
  }
  std::vector<Row> feed(SyncTxn& txn, const ScopeKey& scope, const FeedQuery& query) override {
    if (steps_.feeds) steps_.enter("feed");
    return inner_.feed(txn, scope, query);
  }
  std::uint64_t count(SyncTxn& txn, const ScopeKey& scope, const FeedQuery& query) override { return inner_.count(txn, scope, query); }
  Tally tally(SyncTxn& txn, const ScopeKey& scope) override { return inner_.tally(txn, scope); }
  std::optional<std::int64_t> maxSerial(SyncTxn& txn, const ScopeKey& scope, const std::string& field, const std::map<std::string, Json::Value>& match) override {
    return inner_.maxSerial(txn, scope, field, match);
  }
  std::optional<std::string> revisionText(SyncTxn& txn, const ScopeKey& scope, const RecordId& id, const std::string& field, Seq rev) override {
    return inner_.revisionText(txn, scope, id, field, rev);
  }
  void purge(SyncTxn& txn, const ScopeKey& scope) override { inner_.purge(txn, scope); }

private:
  TypeStore& inner_;
  Steps& steps_;
};

// One server process over a world's database: it shares no mutex and no clock with another.
class Server {
public:
  explicit Server(PgWorld& world, const std::map<std::string, TypeRules*>& rules = {})
      : store(world.store(), steps), world_(world), catalog_(world.catalog().registry()), admission_(catalog_, store, feed_, clock_, failures) {
    for (const TypeDef& type : catalog_.registry().types()) {
      types_.push_back(std::make_unique<SteppedType>(world.catalog().store(type.name), steps));
      const auto own = rules.find(type.name);
      catalog_.bindType(*types_.back(), own == rules.end() ? world.catalog().rules(type.name) : own->second);
    }
    for (const CommandDef& command : catalog_.registry().commands()) {
      if (!command.engine) catalog_.bindCommand(command.name, world.catalog().command(command.name));
    }
    catalog_.seal();
  }

  AdmitOutcome admit(const Origin& origin, const Json::Value& intent) {
    BlockingThread::Mark blocking;
    return admission_.admit(origin, intent, now_);
  }

  // `ok`, the code that refused the intent, or `retry`. A `reserved` run is spent by a builder that writes nothing else.
  std::string admits(const std::string& account, const std::string& wire) {
    BlockingThread::Mark blocking;
    const ServerOrigin origin{world_.account(account), std::nullopt};
    const Json::Value intent = parseJson(wire);
    const std::string reserved = intent["reserved"].asString();
    const AdmitOutcome outcome = reserved.empty()
        ? admission_.admit(origin, intent, now_)
        : admission_.admitBuilt(origin, parseJson(R"({"scope":"self/probe","cmd":{"name":"probe.tick","args":{}}})"), now_, [&](LockedBuild& build) {
            SyncTxn& txn = build.txn();
            txn.reserveSpent("run", RecordId(reserved));
            return std::optional<Json::Value>();
          });
    if (std::holds_alternative<Retry>(outcome)) return "retry";
    const Json::Value& result = std::get<Admitted>(outcome).result;
    return result["s"] == "ok" ? "ok" : result["code"].asString();
  }

  const SyncCatalog& catalog() const { return catalog_; }
  ChangeFeed& feed() { return feed_; }
  ServerClock& clock() { return clock_; }

  Steps steps;
  SteppedStore store;
  fake::RecordingFailures failures;

private:
  static constexpr Ms now_ = 1'000'000;

  PgWorld& world_;
  SyncCatalog catalog_;
  std::vector<std::unique_ptr<SteppedType>> types_;
  fake::RecordingChangeFeed feed_;
  ServerClock clock_;
  Admission admission_;
};

inline int countOf(const std::string& query) {
  PgLease connection{*pgTestPool()};
  pqxx::work txn{*connection};
  return txn.exec(query)[0][0].as<int>();
}

inline int waiting() {
  return countOf("select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'");
}

// Two calls' answers, and whether the one that ran while the other was held waited for a lock.
struct Passed {
  std::string held;
  std::string passing;
  bool waited;
};

// `held`, a call of `server`, stands before its `nth` statement while `passing` runs until it ends or waits for a lock.
inline Passed pass(Server& server, std::size_t nth, std::function<std::string()> held, std::function<std::string()> passing) {
  server.steps.holdBefore(nth);
  std::future<std::string> first = std::async(std::launch::async, std::move(held));
  if (!server.steps.arrives()) throw std::runtime_error("a call that makes no statement " + std::to_string(nth) + " answered " + first.get());

  std::future<std::string> second = std::async(std::launch::async, std::move(passing));
  bool waited = false;
  while (!waited && second.wait_for(std::chrono::milliseconds(1)) == std::future_status::timeout) waited = waiting() > 0;
  server.steps.release();
  return Passed{first.get(), second.get(), waited};
}

}

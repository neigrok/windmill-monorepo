#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/application/WorkerPool.h"
#include "platform/application/sync/Admission.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"
#include "test/platform/application/sync/SyncCorpusRunners.h"
#include "test/testing.h"

#include <algorithm>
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
#include <string>
#include <thread>
#include <vector>

// §4.2 over Postgres: a global id is locked only where the intent's scope does not hold it, and still no two scopes
// ever own one. One server's admission is held before each of its statements in turn while another server runs.

using namespace wm;
using namespace wm::sync;

namespace {

constexpr Ms kNow = 1'000'000;

test::PgWorld& world() {
  static test::PgWorld pg;
  return pg;
}

// The statements one admission makes, by name, and the one it waits before.
class Steps {
public:
  void clear() {
    std::lock_guard lock(mutex_);
    names_.clear();
    held_.reset();
    arrived_ = released_ = false;
  }

  void holdBefore(std::size_t nth) {
    clear();
    std::lock_guard lock(mutex_);
    held_ = nth;
  }

  void enter(const std::string& name) {
    std::unique_lock lock(mutex_);
    names_.push_back(name);
    if (held_ != names_.size() - 1) return;
    arrived_ = true;
    changed_.notify_all();
    changed_.wait(lock, [this] { return released_; });
  }

  bool arrives() {
    std::unique_lock lock(mutex_);
    return changed_.wait_for(lock, std::chrono::seconds(20), [this] { return arrived_; });
  }

  void release() {
    std::lock_guard lock(mutex_);
    released_ = true;
    changed_.notify_all();
  }

  std::vector<std::string> names() {
    std::lock_guard lock(mutex_);
    return names_;
  }

private:
  std::mutex mutex_;
  std::condition_variable changed_;
  std::vector<std::string> names_;
  std::optional<std::size_t> held_;
  bool arrived_ = false;
  bool released_ = false;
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
  std::optional<ScopeRow> scope(SyncTxn& txn, const ScopeKey& key, RowLock lock) override {
    steps_.enter("scope");
    return ForwardingStore::scope(txn, key, lock);
  }
  void saveScope(SyncTxn& txn, const ScopeRow& row) override {
    steps_.enter("saveScope");
    ForwardingStore::saveScope(txn, row);
  }
  std::vector<ScopeKey> killTree(SyncTxn& txn, const ScopeKey& tree, Ms now) override {
    steps_.enter("killTree");
    return ForwardingStore::killTree(txn, tree, now);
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
  std::vector<Row> feed(SyncTxn& txn, const ScopeKey& scope, const FeedQuery& query) override { return inner_.feed(txn, scope, query); }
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

// One server process over the world's database: it shares no mutex and no clock with another.
class Server {
public:
  Server() : store(world().store(), steps), catalog_(world().catalog().registry()), admission_(catalog_, store, feed_, clock_, failures) {
    for (const TypeDef& type : catalog_.registry().types()) {
      types_.push_back(std::make_unique<SteppedType>(world().catalog().store(type.name), steps));
      catalog_.bindType(*types_.back(), world().catalog().rules(type.name));
    }
    for (const CommandDef& command : catalog_.registry().commands()) {
      if (!command.engine) catalog_.bindCommand(command.name, world().catalog().command(command.name));
    }
    catalog_.seal();
  }

  // `ok`, the code that refused the intent, or `retry`. A `reserved` run is spent by a builder that writes nothing else.
  std::string admits(const std::string& account, const std::string& wire) {
    BlockingThread::Mark blocking;
    const ServerOrigin origin{world().account(account), std::nullopt};
    const Json::Value intent = parseJson(wire);
    const std::string reserved = intent["reserved"].asString();
    const AdmitOutcome outcome = reserved.empty()
        ? admission_.admit(origin, intent, kNow)
        : admission_.admitBuilt(origin, parseJson(R"({"scope":"self/probe","cmd":{"name":"probe.tick","args":{}}})"), kNow, [&](SyncTxn& txn) {
            txn.reserveSpent("run", RecordId(reserved));
            return std::optional<Json::Value>();
          });
    if (std::holds_alternative<Retry>(outcome)) return "retry";
    const Json::Value& result = std::get<Admitted>(outcome).result;
    return result["s"] == "ok" ? "ok" : result["code"].asString();
  }

  Steps steps;
  SteppedStore store;
  fake::RecordingFailures failures;

private:
  SyncCatalog catalog_;
  std::vector<std::unique_ptr<SteppedType>> types_;
  fake::RecordingChangeFeed feed_;
  ServerClock clock_;
  Admission admission_;
};

// What one account sends to one server.
struct Side {
  Server& server;
  std::string account;
  std::string wire;

  std::string admitted() const { return server.admits(account, wire); }
};

int countOf(const std::string& query) {
  PgLease connection{*pgTestPool()};
  pqxx::work txn{*connection};
  return txn.exec(query)[0][0].as<int>();
}

// Global ids two scopes own: alive in one, and alive or spent in another.
int ownedTwice() {
  return countOf(
      "select count(*) from (select t, id from (select 'board' as t, id from probe_boards union all select 'card', id from probe_cards "
      "union all select 'run', id from probe_runs union all select 'lap', id from probe_laps "
      "union all select type, id from sync_spent where type in ('board', 'card', 'run', 'lap')) as owned group by t, id having count(*) > 1) as twice");
}

int waiting() {
  return countOf("select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'");
}

// `act` started on its own thread: whether it waits for a lock before it ends.
std::pair<std::future<std::string>, bool> started(std::function<std::string()> act) {
  std::future<std::string> running = std::async(std::launch::async, std::move(act));
  while (running.wait_for(std::chrono::milliseconds(1)) == std::future_status::timeout) {
    if (waiting() > 0) return {std::move(running), true};
  }
  return {std::move(running), false};
}

// A round for each statement of `held`: from one state, it waits before that statement while `passing` runs until it
// ends or waits for a lock. The answers, each with the statements it came out at.
std::vector<std::string> race(const Json::Value& state, const Side& held, const std::function<std::string()>& passing) {
  world().seed(state);
  held.server.steps.clear();
  held.admitted();
  const std::vector<std::string> statements = held.server.steps.names();

  std::vector<std::string> raced;
  std::string answers;
  for (std::size_t nth = 0; nth < statements.size(); ++nth) {
    world().seed(state);
    held.server.steps.holdBefore(nth);
    std::future<std::string> first = std::async(std::launch::async, [&] { return held.admitted(); });
    if (!held.server.steps.arrives()) return {"never reached " + statements[nth]};
    auto [second, waits] = started(passing);
    held.server.steps.release();

    const std::string answered = first.get() + " while the other is " + second.get() + (waits ? " after a wait" : "");
    if (answered != answers) raced.push_back(answered + ": from " + statements[nth] + " to ");
    else raced.back().resize(raced.back().rfind(' ') + 1);
    raced.back() += statements[nth];
    answers = answered;
    CHECK_EQ(ownedTwice(), 0);
    test::checkDigests(world().dump());
  }
  return raced;
}

const std::string kCreateCard = R"({"scope":"self/probe","d":[{"t":"card","id":"card0001","born":null,"life":["alive",null],"f":{"title":["Big task",null]}}]})";
const std::string kDeleteCard = R"({"scope":"self/probe","d":[{"t":"card","id":"card0001","born":"900:0:srv","life":["dead",null]}]})";
const std::string kRestoreCard = R"({"scope":"self/probe","cmd":{"name":"probe.restore","args":{"expectedEpoch":"ep-1","operations":[
    {"kind":"createRecord","t":"card","id":"card0001","values":{"f":{"title":"Big task"}}}]}}})";
const std::string kStartRun = R"({"scope":"self/probe","cmd":{"name":"probe.start","args":{"id":"run00001","startedAt":1000,"join":false}}})";
const std::string kSpendRun = R"({"reserved":"run00001"})";
const std::string kDeleteRun = R"({"scope":"self/probe","d":[{"t":"run","id":"run00001","born":"900:0:srv","life":["dead",null]}]})";
const std::string kCreateLap = R"({"scope":"self/probe","d":[{"t":"lap","id":"lap00001","born":null,"life":["alive",null],"f":{"runId":["run00001",null],"at":[2000,null]}}]})";
const std::string kCreateBoard = R"({"scope":"self/probe","d":[{"t":"board","id":"b_00000001","born":null,"life":["alive",null]}]})";
const std::string kDeleteBoard = R"({"scope":"self/probe","d":[{"t":"board","id":"b_00000001","born":"900:0:srv","life":["dead",null]}]})";
const std::string kSproutBoard = R"({"scope":"self/probe","cmd":{"name":"probe.sprout","args":{"board":"b_000000aa","tag":"oak","child":"b_00000001"}}})";

Json::Value strangers() {
  return parseJson(R"({"epoch":"ep-1","clock":{"ms":0,"counter":0},"accounts":{"Jane":{"name":"Jane Doe"},"John":{"name":"John Doe"}}})");
}

// John holds a card, a run with its lap and a board with its tree; Jane holds nothing.
Json::Value holder() {
  Json::Value rows(Json::arrayValue);
  for (const char* wire : {R"({"t":"board","id":"b_00000001"})", R"({"t":"card","id":"card0001","f":{"title":["Big task","900:0:srv"]}})",
                           R"({"t":"run","id":"run00001","f":{"startedAt":[900,"900:0:srv"]}})",
                           R"({"t":"lap","id":"lap00001","f":{"runId":["run00001","900:0:srv"],"at":[900,"900:0:srv"]},"v":{"no":1}})"}) {
    Json::Value row = parseJson(wire);
    row["life"] = parseJson(R"(["alive","900:0:srv"])");
    row["born"] = "900:0:srv";
    for (const char* member : {"seq", "rc", "ru"}) row[member] = member == std::string("seq") ? 1 : 900;
    rows.append(row);
  }
  Json::Value state = strangers();
  state["scopes"]["acct:John/probe"] = parseJson(R"({"kind":"product","owner":"John","state":"alive","seq":1,"counters":{"card":1}})");
  state["scopes"]["acct:John/probe"]["digest"] = scopeDigest({rows.begin(), rows.end()}).hex();
  state["scopes"]["tree:b_00000001"] = parseJson(R"({"kind":"tree","owner":"John","state":"alive","seq":0,"counters":{},"governedBy":"acct:John/probe#board#b_00000001"})");
  state["scopes"]["tree:b_00000001"]["digest"] = scopeDigest({}).hex();
  state["rows"]["acct:John/probe"] = rows;
  return state;
}

}

TEST(two_scopes_claiming_one_fresh_id_give_it_to_one_of_them_wherever_the_other_is_held) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  Server janes;
  Server johns;
  struct Claims {
    std::string name;
    std::string held;
    std::string passing;
  };
  const std::vector<Claims> pairs = {
      {"two creates", kCreateCard, kCreateCard},
      {"a create while the other deletes", kCreateCard, kDeleteCard},
      {"a delete while the other creates", kDeleteCard, kCreateCard},
      {"a restore while the other creates", kRestoreCard, kCreateCard},
      {"two commands that create", kStartRun, kStartRun},
      {"a reservation while the other's command creates", kSpendRun, kStartRun},
      {"two trees", kCreateBoard, kCreateBoard},
      {"two commands' trees", kSproutBoard, kSproutBoard},
      {"a command's tree while the other creates", kSproutBoard, kCreateBoard},
  };
  std::vector<std::string> raced;
  for (const Claims& pair : pairs) {
    const Side jane{janes, "Jane", pair.held};
    const Side john{johns, "John", pair.passing};
    for (const std::string& answered : race(strangers(), jane, [&john] { return john.admitted(); })) raced.push_back(pair.name + ": " + answered);
  }
  const std::vector<std::string> expected = {
      "two creates: id-taken while the other is ok: from scope to lockIds",
      "two creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a create while the other deletes: id-taken while the other is ok: from scope to lockIds",
      "a create while the other deletes: ok while the other is ok after a wait: from elsewhere to commit",
      "a delete while the other creates: ok while the other is ok: from scope to lockIds",
      "a delete while the other creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a restore while the other creates: ok while the other is ok: from scope to lockIds",
      "a restore while the other creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "two commands that create: id-taken while the other is ok: from scope to lockIds",
      "two commands that create: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a reservation while the other's command creates: id-taken while the other is ok: from scope to lockIds",
      "a reservation while the other's command creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "two trees: id-taken while the other is ok: from scope to lockIds",
      "two trees: ok while the other is id-taken after a wait: from elsewhere to commit",
      "two commands' trees: id-taken while the other is ok: from scope to lockIds",
      "two commands' trees: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a command's tree while the other creates: id-taken while the other is ok: from scope to lockIds",
      "a command's tree while the other creates: ok while the other is id-taken after a wait: from elsewhere to commit",
  };
  CHECK_EQ(raced, expected);
  CHECK(janes.failures.reports.empty());
  CHECK(johns.failures.reports.empty());
}

TEST(a_claim_never_wins_an_id_its_holder_deletes_meanwhile_and_neither_waits_for_the_other) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  Server janes;
  Server johns;
  struct Pair {
    std::string name;
    std::string claim;
    std::string death;
  };
  const std::vector<Pair> pairs = {
      {"a card created", kCreateCard, kDeleteCard},         {"a card deleted", kDeleteCard, kDeleteCard},
      {"a lap created", kCreateLap, kDeleteRun},            {"a run reserved", kSpendRun, kDeleteRun},
      {"a tree created", kCreateBoard, kDeleteBoard},       {"a command's tree", kSproutBoard, kDeleteBoard},
  };
  std::vector<std::string> raced;
  for (const Pair& pair : pairs) {
    const Side jane{janes, "Jane", pair.claim};
    const Side john{johns, "John", pair.death};
    for (const std::string& answered : race(holder(), jane, [&john] { return john.admitted(); })) raced.push_back(pair.name + ": " + answered);
    for (const std::string& answered : race(holder(), john, [&jane] { return jane.admitted(); })) raced.push_back(pair.name + ", the death held: " + answered);
  }
  const std::vector<std::string> expected = {
      "a card created: id-taken while the other is ok: from scope to spentElsewhere",
      "a card created, the death held: ok while the other is id-taken: from scope to commit",
      "a card deleted: ok while the other is ok: from scope to commit",
      "a card deleted, the death held: ok while the other is ok: from scope to commit",
      "a lap created: id-taken while the other is ok: from scope to spentElsewhere",
      "a lap created, the death held: ok while the other is id-taken: from scope to commit",
      "a run reserved: id-taken while the other is ok: from scope to spentElsewhere",
      "a run reserved, the death held: ok while the other is id-taken: from scope to commit",
      "a tree created: id-taken while the other is ok: from scope to scope",
      "a tree created, the death held: ok while the other is id-taken: from scope to commit",
      "a command's tree: id-taken while the other is ok: from scope to scope",
      "a command's tree, the death held: ok while the other is id-taken: from scope to commit",
  };
  CHECK_EQ(raced, expected);
  CHECK(janes.failures.reports.empty());
  CHECK(johns.failures.reports.empty());
}

TEST(an_erased_accounts_ids_are_free_once_the_erasure_commits_and_taken_until_then) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  Server janes;
  PgAuthRepository auth{pgTestPool()};
  const auto erase = [&auth] {
    {
      PgLease connection{*pgTestPool()};
      pqxx::work txn{*connection};
      txn.exec("update users set deleted_at = to_timestamp(0), closes_at = to_timestamp(0) where id = $1::uuid",
               pqxx::params{world().account("John").str()});
      txn.commit();
    }
    return std::string(auth.eraseAccount(world().account("John"), kNow) ? "erased" : "kept");
  };
  std::vector<std::string> raced;
  for (const std::string& claim : {kCreateCard, kDeleteCard, kCreateBoard}) {
    for (const std::string& answered : race(holder(), Side{janes, "Jane", claim}, erase)) raced.push_back(answered);
  }
  const std::vector<std::string> expected = {
      "ok while the other is erased: from scope to elsewhere",
      "id-taken while the other is erased: from spentElsewhere to spentElsewhere",
      "ok while the other is erased: from scope to commit",
      "ok while the other is erased: from scope to elsewhere",
      "id-taken while the other is erased: from scope to scope",
  };
  CHECK_EQ(raced, expected);
  CHECK(janes.failures.reports.empty());
}

// The claim rests on it: an id that could go from spent back to live would slip between the two reads of a lookup.
TEST(every_global_type_is_minted_and_never_brought_back) {
  std::vector<std::string> returning;
  for (const Registry* registry : {&test::registryOf(test::WorldProduct::probe), &test::registryOf(test::WorldProduct::windmill)}) {
    for (const TypeDef& type : registry->types()) {
      if (type.idSpace == IdSpace::global && (type.identity != Identity::minted || type.revivable)) returning.push_back(type.name);
    }
  }
  CHECK_EQ(returning, std::vector<std::string>());
}

TEST(a_builder_spends_no_id_its_scope_could_not_hold) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  world().seed(strangers());
  Server server;
  CHECK_EQ(server.admits("Jane", R"({"reserved":"not a run"})"), std::string("invalid"));
}

TEST(an_intent_locks_the_ids_it_claims_and_none_its_scope_holds) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  world().seed(strangers());
  Server server;
  const auto twenty = [](const std::string& type, const std::string& rest) {
    std::string deltas;
    for (int n = 10; n < 30; ++n) deltas += (n > 10 ? "," : "") + std::string(R"({"t":")") + type + R"(","id":")" + type + "000" + std::to_string(n) + R"(",)" + rest + "}";
    return R"({"scope":"self/probe","d":[)" + deltas + "]}";
  };
  const std::string born = "1000000:2:srv";
  const std::vector<std::pair<std::string, std::string>> intents = {
      {"a board created", kCreateBoard},
      {"a run started", kStartRun},
      {"20 laps created in it", twenty("lap", R"("born":null,"life":["alive",null],"f":{"runId":["run00001",null],"at":[2000,null]})")},
      {"20 laps written to", twenty("lap", R"("born":")" + born + R"(","f":{"at":[3000,null]})")},
      {"the run deleted with its 20 laps", R"({"scope":"self/probe","d":[{"t":"run","id":"run00001","born":"1000000:1:srv","life":["dead",null]}]})"},
      {"20 absent cards deleted", twenty("card", R"("born":"900:0:srv","life":["dead",null])")},
      {"the 20 spent cards deleted again", twenty("card", R"("born":"900:0:srv","life":["dead",null])")},
      {"3 cards restored", R"({"scope":"self/probe","cmd":{"name":"probe.restore","args":{"expectedEpoch":"ep-1","operations":[
          {"kind":"createRecord","t":"card","id":"card0001","values":{"f":{"title":"Big task"}}},{"kind":"createRecord","t":"card","id":"card0002","values":{"f":{"title":"Big task"}}},
          {"kind":"createRecord","t":"card","id":"card0003","values":{"f":{"title":"Small task"}}}]}}})"},
      {"a board branched off it", R"({"scope":"self/probe","cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Big plan"}}})"},
      {"the first board deleted", R"({"scope":"self/probe","d":[{"t":"board","id":"b_00000001","born":"1000000:0:srv","life":["dead",null]}]})"},
  };
  std::vector<std::string> counted;
  for (const auto& [name, wire] : intents) {
    server.steps.clear();
    const std::string answer = server.admits("John", wire);
    counted.push_back(name + " " + answer + ": " + std::to_string(server.store.locksAtCommit) + " in " + std::to_string(server.steps.names().size()) + " calls");
  }
  const std::vector<std::string> expected = {
      "a board created ok: 1 in 12 calls",
      "a run started ok: 1 in 10 calls",
      "20 laps created in it ok: 20 in 12 calls",
      "20 laps written to ok: 0 in 7 calls",
      "the run deleted with its 20 laps ok: 0 in 31 calls",
      "20 absent cards deleted ok: 20 in 30 calls",
      "the 20 spent cards deleted again ok: 0 in 27 calls",
      "3 cards restored ok: 3 in 10 calls",
      "a board branched off it ok: 2 in 21 calls",
      "the first board deleted ok: 0 in 7 calls",
  };
  CHECK_EQ(counted, expected);
}

TEST(many_scopes_claiming_the_same_few_ids_at_once_leave_each_to_one_and_never_deadlock) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  Json::Value state = strangers();
  for (int worker = 0; worker < 8; ++worker) state["accounts"]["W" + std::to_string(worker)]["name"] = "Worker " + std::to_string(worker);
  world().seed(state);
  Server servers[2];
  for (int worker = 0; worker < 8; ++worker) {
    const std::string start = R"({"scope":"self/probe","cmd":{"name":"probe.start","args":{"id":"run0000)" + std::to_string(worker) + R"(","startedAt":1000,"join":false}}})";
    CHECK_EQ(servers[0].admits("W" + std::to_string(worker), start), std::string("ok"));
  }
  servers[0].store.begun = 0;

  // Four of six laps each, half the workers in the opposite order, a third of them deleting what they never held.
  const auto claimed = [](int round, int worker) {
    std::vector<std::string> deltas;
    for (int id = 0; id < 6; ++id) {
      if (id % 3 == (round + worker) % 3) continue;
      const std::string lap = R"({"t":"lap","id":"lap)" + std::to_string(10'000 + round * 10 + id) + R"(",)";
      deltas.push_back((round / 2 + worker) % 3 == 0
          ? lap + R"("born":"900:0:srv","life":["dead",null]})"
          : lap + R"("born":null,"life":["alive",null],"f":{"runId":["run0000)" + std::to_string(worker) + R"(",null],"at":[2000,null]}})");
    }
    if ((round + worker) % 2 == 0) std::reverse(deltas.begin(), deltas.end());
    std::string wire;
    for (const std::string& delta : deltas) wire += (wire.empty() ? "" : ",") + delta;
    return R"({"scope":"self/probe","d":[)" + wire + "]}";
  };
  std::set<std::string> answers;
  for (int round = 0; round < 40; ++round) {
    std::vector<std::future<std::string>> claims;
    for (int worker = 0; worker < 8; ++worker) {
      claims.push_back(std::async(std::launch::async, [&, round, worker] {
        return servers[worker % 2].admits("W" + std::to_string(worker), claimed(round, worker));
      }));
    }
    for (std::future<std::string>& claim : claims) answers.insert(claim.get());
  }

  CHECK_EQ(answers, (std::set<std::string>{"id-taken", "ok"}));
  CHECK_EQ(servers[0].store.begun + servers[1].store.begun, 40 * 8);
  CHECK_EQ(ownedTwice(), 0);
  test::checkDigests(world().dump());
}

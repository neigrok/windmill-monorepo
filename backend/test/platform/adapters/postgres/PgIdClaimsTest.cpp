#include "platform/adapters/postgres/PgAuthRepository.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "test/platform/adapters/postgres/SteppedServer.h"
#include "test/testing.h"

#include <algorithm>
#include <functional>
#include <future>
#include <set>
#include <string>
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

// What one account sends to one server.
struct Side {
  test::Server& server;
  std::string account;
  std::string wire;

  std::string admitted() const { return server.admits(account, wire); }
};

// Global ids two scopes own: alive in one, and alive or spent in another.
int ownedTwice() {
  return test::countOf(
      "select count(*) from (select t, id from (select 'board' as t, id from probe_boards union all select 'card', id from probe_cards "
      "union all select 'run', id from probe_runs union all select 'lap', id from probe_laps "
      "union all select type, id from sync_spent where type in ('board', 'card', 'run', 'lap')) as owned group by t, id having count(*) > 1) as twice");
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
    const test::Passed passed = test::pass(held.server, nth, [&held] { return held.admitted(); }, passing);

    const std::string answered = passed.held + " while the other is " + passed.passing + (passed.waited ? " after a wait" : "");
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
  test::Server janes{world()};
  test::Server johns{world()};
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
      "two creates: id-taken while the other is ok: from lockScope to lockIds",
      "two creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a create while the other deletes: id-taken while the other is ok: from lockScope to lockIds",
      "a create while the other deletes: ok while the other is ok after a wait: from elsewhere to commit",
      "a delete while the other creates: ok while the other is ok: from lockScope to lockIds",
      "a delete while the other creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a restore while the other creates: ok while the other is ok: from lockScope to lockIds",
      "a restore while the other creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "two commands that create: id-taken while the other is ok: from lockScope to lockIds",
      "two commands that create: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a reservation while the other's command creates: id-taken while the other is ok: from lockScope to lockIds",
      "a reservation while the other's command creates: ok while the other is id-taken after a wait: from elsewhere to commit",
      "two trees: id-taken while the other is ok: from lockScope to lockIds",
      "two trees: ok while the other is id-taken after a wait: from elsewhere to commit",
      "two commands' trees: id-taken while the other is ok: from lockScope to lockIds",
      "two commands' trees: ok while the other is id-taken after a wait: from elsewhere to commit",
      "a command's tree while the other creates: id-taken while the other is ok: from lockScope to lockIds",
      "a command's tree while the other creates: ok while the other is id-taken after a wait: from elsewhere to commit",
  };
  CHECK_EQ(raced, expected);
  CHECK(janes.failures.reports.empty());
  CHECK(johns.failures.reports.empty());
}

TEST(a_claim_never_wins_an_id_its_holder_deletes_meanwhile_and_neither_waits_for_the_other) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server janes{world()};
  test::Server johns{world()};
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
      "a card created: id-taken while the other is ok: from lockScope to spentElsewhere",
      "a card created, the death held: ok while the other is id-taken: from lockScope to commit",
      "a card deleted: ok while the other is ok: from lockScope to commit",
      "a card deleted, the death held: ok while the other is ok: from lockScope to commit",
      "a lap created: id-taken while the other is ok: from lockScope to spentElsewhere",
      "a lap created, the death held: ok while the other is id-taken: from lockScope to commit",
      "a run reserved: id-taken while the other is ok: from lockScope to spentElsewhere",
      "a run reserved, the death held: ok while the other is id-taken: from lockScope to commit",
      "a tree created: id-taken while the other is ok: from lockScope to scopes",
      "a tree created, the death held: ok while the other is id-taken: from lockScope to commit",
      "a command's tree: id-taken while the other is ok: from lockScope to scopes",
      "a command's tree, the death held: ok while the other is id-taken: from lockScope to commit",
  };
  CHECK_EQ(raced, expected);
  CHECK(janes.failures.reports.empty());
  CHECK(johns.failures.reports.empty());
}

TEST(an_erased_accounts_ids_are_free_once_the_erasure_commits_and_taken_until_then) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::Server janes{world()};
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
      "ok while the other is erased: from lockScope to elsewhere",
      "id-taken while the other is erased: from spentElsewhere to spentElsewhere",
      "ok while the other is erased: from lockScope to commit",
      "ok while the other is erased: from lockScope to elsewhere",
      "id-taken while the other is erased: from scopes to scopes",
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
  test::Server server{world()};
  CHECK_EQ(server.admits("Jane", R"({"reserved":"not a run"})"), std::string("invalid"));
}

TEST(an_intent_locks_the_ids_it_claims_and_none_its_scope_holds) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  world().seed(strangers());
  test::Server server{world()};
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
      "a run started ok: 1 in 9 calls",
      "20 laps created in it ok: 20 in 11 calls",
      "20 laps written to ok: 0 in 6 calls",
      "the run deleted with its 20 laps ok: 0 in 30 calls",
      "20 absent cards deleted ok: 20 in 29 calls",
      "the 20 spent cards deleted again ok: 0 in 26 calls",
      "3 cards restored ok: 3 in 9 calls",
      "a board branched off it ok: 1 in 18 calls",
      "the first board deleted ok: 0 in 6 calls",
  };
  CHECK_EQ(counted, expected);
}

TEST(many_scopes_claiming_the_same_few_ids_at_once_leave_each_to_one_and_never_deadlock) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  Json::Value state = strangers();
  for (int worker = 0; worker < 8; ++worker) state["accounts"]["W" + std::to_string(worker)]["name"] = "Worker " + std::to_string(worker);
  world().seed(state);
  test::Server servers[2]{test::Server{world()}, test::Server{world()}};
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

#include "products/roadmap/sync/PgRoadmap.h"

#include "platform/application/WorkerPool.h"
#include "platform/application/sync/Admission.h"
#include "platform/application/sync/SyncService.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "platform/infra/SyncProducts.h"
#include "test/platform/Fakes.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"
#include "test/platform/adapters/postgres/SteppedServer.h"
#include "test/testing.h"

#include <algorithm>
#include <iostream>
#include <string>
#include <vector>

// Roadmap in the production composition over Postgres (roadmap-on-the-engine.md §7): its tables answer what they hold
// and admit a person's roadmap. Gym's and journal's answers are their own suites': this database keeps what those
// wrote.

using namespace wm;
using namespace wm::sync;

TEST(the_production_composition_serves_roadmaps_scopes) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::roadmap);
  const Json::Value root = parseJson(R"({"t": "tree", "id": "t_0000000000000001", "born": "1000:0:r_aaaaaaaaaaaa",
      "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "seq": 1, "rc": 100, "ru": 100})");
  Json::Value state = parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"A": {"name": "Ann"}},
      "scopes": {"acct:A/roadmap": {"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {}},
                 "tree:t_0000000000000001": {"kind": "tree", "owner": "A", "governedBy": "acct:A/roadmap#tree#t_0000000000000001",
                                             "state": "alive", "seq": 0, "counters": {},
                                             "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}})");
  state["rows"]["acct:A/roadmap"].append(root);
  state["scopes"]["acct:A/roadmap"]["digest"] = scopeDigest({root}).hex();
  world.seed(state);
  wm::fake::FakeClock clock;
  clock.now = 1'000'000;
  const Credential owner = Credential::sent(world.account("A"));
  const std::string pull = R"({"scopes": [{"scope": "self/roadmap", "cursor": null}, {"scope": "tree/t_0000000000000001", "cursor": null}]})";
  auto pushOf = [&](const std::string& replica) {
    Json::Value request(Json::objectValue);
    request["replica"] = replica;
    request["account"] = world.account("A").str();
    request["ackThrough"] = 0;
    request["intents"].append(parseJson(R"({"n": 1, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000002",
        "born": "2000:0:r_aaaaaaaaaaaa", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"]}]})"));
    request["intents"].append(parseJson(R"({"n": 2, "scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
        "f": {"title": ["Learn Rust", "2000:0:r_aaaaaaaaaaaa"]}}]})"));
    return jcs(request);
  };
  auto kindsOf = [](const SyncReply& reply) {
    Json::Value kinds(Json::arrayValue);
    for (const Json::Value& page : reply.body["pages"]) kinds.append(page["kind"].asString() + " " + std::to_string(page["rows"].size()));
    return jcs(kinds);
  };

  const auto served = productCatalog();
  Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
  SyncService open(*served, world.store(), admission, clock);
  TimeBudget budget(60'000);
  const SyncReply openHello = open.hello(owner);
  const SyncReply openPull = open.pull(owner, pull);
  const SyncReply openPush = open.push(owner, pushOf("rp_0000000000000000000000000000000b"), budget);

  CHECK_EQ(jcs(openHello.body["holdsRecords"]["roadmap"]), "true");
  CHECK_EQ(kindsOf(openPull), jcs(parseJson(R"(["rows 1", "rows 0"])")));
  CHECK_EQ(jcs(openPush.body["results"]), jcs(parseJson(R"([{"n": 1, "s": "ok", "seq": 2}, {"n": 2, "s": "ok", "seq": 1}])")));
  const Json::Value after = world.dump();
  CHECK_EQ(after["rows"]["tree:t_0000000000000001"][0]["f"]["title"][0].asString(), "Learn Rust");
  CHECK_EQ(after["scopes"]["tree:t_0000000000000002"]["state"].asString(), "alive");
}

// §7's activity: the binding writes one tree_ops row for each gesture that leaves a deed in a roadmap, in the
// transaction that admits it, made by the intent's account; a later intent of the same gesture folds its deed into that
// row and moves it to its own seq, and an intent that leaves no deed writes none.
TEST(a_roadmaps_activity_keeps_one_row_a_gesture_that_leaves_a_deed_with_who_made_it) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::roadmap);
  const std::string tree = "t_00000000000000d1";
  Json::Value state = parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"A": {"name": "Ann"}},
      "scopes": {"tree:t_00000000000000d1": {"kind": "tree", "owner": "A", "governedBy": "acct:A/roadmap#tree#t_00000000000000d1",
                                             "state": "alive", "seq": 0, "counters": {},
                                             "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}})");
  const Json::Value root = parseJson(R"({"t": "tree", "id": "t_00000000000000d1", "born": "1000:0:r_aaaaaaaaaaaa",
      "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "seq": 1, "rc": 100, "ru": 100})");
  state["scopes"]["acct:A/roadmap"] = parseJson(R"({"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {}})");
  state["scopes"]["acct:A/roadmap"]["digest"] = scopeDigest({root}).hex();
  state["rows"]["acct:A/roadmap"].append(root);
  world.seed(state);
  {
    PgLease conn{*pgTestPool()};
    pqxx::work sql{*conn};
    sql.exec("delete from tree_ops where tree_id = $1", pqxx::params{tree});
    sql.commit();
  }

  const auto served = productCatalog();
  Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
  wm::fake::FakeClock clock;
  clock.now = 1'000'000;
  SyncService sync(*served, world.store(), admission, clock);
  TimeBudget budget(60'000);
  const std::string scope = "tree/" + tree;
  const char* stamp = "2000:0:r_aaaaaaaaaaaa";
  auto node = [&](const std::string& id, const std::string& label, const std::string& ord) {
    Json::Value delta = parseJson(R"({"t": "node", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa"})");
    delta["id"] = id;
    delta["f"]["label"] = parseJson("[\"" + label + "\", \"" + stamp + "\"]");
    delta["f"]["ord"] = parseJson("[\"" + ord + "\", \"" + stamp + "\"]");
    return delta;
  };
  Json::Value request(Json::objectValue);
  request["replica"] = "rp_00000000000000000000000000000d1a";
  request["account"] = world.account("A").str();
  request["ackThrough"] = 0;
  Json::Value made = parseJson(R"({"n": 1, "gestureId": "g-made", "d": [
      {"t": "meta", "id": "meta", "f": {"title": ["Learn Rust", "2000:0:r_aaaaaaaaaaaa"]}},
      {"t": "kind", "id": "build", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
       "f": {"hue": ["terracotta", "2000:0:r_aaaaaaaaaaaa"], "label": ["Build", "2000:0:r_aaaaaaaaaaaa"], "ord": ["a0", "2000:0:r_aaaaaaaaaaaa"]}},
      {"t": "edge", "id": ["basics", "ownership"], "life": ["alive", "2000:0:r_aaaaaaaaaaaa"]}]})");
  made["scope"] = scope;
  for (const auto& [id, label, ord] : {std::tuple{"basics", "Basics", "a0"}, std::tuple{"ownership", "Ownership", "a1"}, std::tuple{"traits", "Traits", "a2"}})
    made["d"].append(node(id, label, ord));
  request["intents"].append(made);
  Json::Value renamed = parseJson(R"({"n": 2, "gestureId": "g-two", "d": [
      {"t": "node", "id": "basics", "life": ["alive", "2100:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
       "f": {"label": ["Foundations", "2100:0:r_aaaaaaaaaaaa"]}}]})");
  renamed["scope"] = scope;
  request["intents"].append(renamed);
  Json::Value linked = parseJson(R"({"n": 3, "gestureId": "g-two", "d": [{"t": "edge", "id": ["ownership", "traits"], "life": ["alive", "2100:0:r_aaaaaaaaaaaa"]}]})");
  linked["scope"] = scope;
  request["intents"].append(linked);
  Json::Value annotated = parseJson(R"({"n": 4, "gestureId": "g-note", "d": [
      {"t": "node", "id": "traits", "life": ["alive", "2200:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
       "f": {"description": ["Shared behaviour", "2200:0:r_aaaaaaaaaaaa"]}}]})");
  annotated["scope"] = scope;
  request["intents"].append(annotated);

  const SyncReply pushed = sync.push(Credential::sent(world.account("A")), jcs(request), budget);

  CHECK_EQ(jcs(pushed.body["results"]), jcs(parseJson(R"([{"n": 1, "s": "ok", "seq": 1}, {"n": 2, "s": "ok", "seq": 2},
      {"n": 3, "s": "ok", "seq": 3}, {"n": 4, "s": "ok", "seq": 4}])")));
  Json::Value rows(Json::arrayValue);
  {
    PgLease conn{*pgTestPool()};
    pqxx::work sql{*conn};
    const pqxx::result kept = sql.exec("select seq, actor_id, op_id, kind, payload::text, hlc from tree_ops where tree_id = $1 order by seq", pqxx::params{tree});
    for (std::size_t i = 0; i < kept.size(); ++i) {
      Json::Value row(Json::arrayValue);
      row.append(static_cast<Json::Int64>(kept[i][0].as<long long>()));
      row.append(kept[i][1].as<std::string>() == world.account("A").str() ? "A" : "someone else");
      row.append(kept[i][2].as<std::string>());
      row.append(kept[i][3].as<std::string>());
      row.append(parseJson(kept[i][4].as<std::string>()));
      row.append(kept[i][5].as<std::string>());
      rows.append(row);
    }
  }
  CHECK_EQ(jcs(rows), jcs(parseJson(R"([
      [1, "A", "gesture:g-made", "Batch", {"commands": [
          {"kind": "CreateNode", "payload": {"id": "basics", "label": "Basics", "icon": "", "color": "terracotta"}},
          {"kind": "CreateNode", "payload": {"id": "ownership", "label": "Ownership", "icon": "", "color": "terracotta"}},
          {"kind": "CreateNode", "payload": {"id": "traits", "label": "Traits", "icon": "", "color": "terracotta"}}]}, ""],
      [3, "A", "gesture:g-two", "Batch", {"commands": [
          {"kind": "RenameNode", "payload": {"id": "basics", "label": "Foundations"}},
          {"kind": "AddEdge", "payload": {"from": "ownership", "to": "traits"}}]}, ""]])")));
}

// Roadmap Coach §9 over Postgres: a conversation one replica writes reaches the account's other replica through the
// server, and no other account's pull; the roadmap's death, written by that other replica, takes the conversation and
// its messages from the tables.
TEST(a_coach_conversation_reaches_every_replica_of_its_account_and_no_other_and_goes_with_its_roadmap) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::roadmap);
  const Json::Value root = parseJson(R"({"t": "tree", "id": "t_00000000000000c1", "born": "1000:0:r_aaaaaaaaaaaa",
      "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "seq": 1, "rc": 100, "ru": 100})");
  Json::Value state = parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"A": {"name": "Ann"}, "B": {"name": "Bob"}},
      "scopes": {"acct:A/roadmap": {"kind": "product", "owner": "A", "state": "alive", "seq": 1, "counters": {}}}})");
  state["rows"]["acct:A/roadmap"].append(root);
  state["scopes"]["acct:A/roadmap"]["digest"] = scopeDigest({root}).hex();
  world.seed(state);
  const auto served = productCatalog();
  Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
  wm::fake::FakeClock clock;
  clock.now = 1'000'000;
  SyncService sync(*served, world.store(), admission, clock);
  TimeBudget budget(60'000);
  auto pushed = [&](const std::string& replica, const std::string& intent) {
    Json::Value request(Json::objectValue);
    request["replica"] = replica;
    request["account"] = world.account("A").str();
    request["ackThrough"] = 0;
    request["intents"].append(parseJson(intent));
    return sync.push(Credential::sent(world.account("A")), jcs(request), budget).body["results"];
  };
  // Each record of `self/roadmap` the account's pull answers, as `<type> <id> <life>`, in that order.
  auto pulled = [&](const std::string& account) {
    const SyncReply reply = sync.pull(Credential::sent(world.account(account)), R"({"scopes": [{"scope": "self/roadmap", "cursor": null}]})");
    std::vector<std::string> records;
    for (const Json::Value& page : reply.body["pages"]) {
      for (const Json::Value& row : page["rows"]) records.push_back(row["t"].asString() + " " + row["id"].asString() + " " + row["life"][0].asString());
    }
    std::sort(records.begin(), records.end());
    Json::Value listed(Json::arrayValue);
    for (const std::string& record : records) listed.append(record);
    return jcs(listed);
  };

  const Json::Value opened = pushed("rp_000000000000000000000000000000c1", R"({"n": 1, "scope": "self/roadmap", "gestureId": "g-ask", "d": [
      {"t": "coachThread", "id": "thread0c1", "born": "2000:0:r_cccccccccccc", "life": ["alive", "2000:0:r_cccccccccccc"],
       "f": {"treeId": ["t_00000000000000c1", "2000:0:r_cccccccccccc"], "stepId": [null, "2000:0:r_cccccccccccc"],
             "title": ["What should I do next?", "2000:0:r_cccccccccccc"]}},
      {"t": "coachMessage", "id": "message0c1", "born": "2000:0:r_cccccccccccc", "life": ["alive", "2000:0:r_cccccccccccc"],
       "f": {"threadId": ["thread0c1", "2000:0:r_cccccccccccc"], "role": ["person", "2000:0:r_cccccccccccc"],
             "text": ["What should I do next?", "2000:0:r_cccccccccccc"], "at": [2000, "2000:0:r_cccccccccccc"]}},
      {"t": "coachMessage", "id": "message0c2", "born": "2000:0:r_cccccccccccc", "life": ["alive", "2000:0:r_cccccccccccc"],
       "f": {"threadId": ["thread0c1", "2000:0:r_cccccccccccc"], "role": ["coach", "2000:0:r_cccccccccccc"],
             "replica": ["rp_000000000000000000000000000000c1", "2000:0:r_cccccccccccc"], "text": ["", "2000:0:r_cccccccccccc"],
             "state": ["running", "2000:0:r_cccccccccccc"], "truncated": [false, "2000:0:r_cccccccccccc"],
             "refusal": [null, "2000:0:r_cccccccccccc"], "at": [2000, "2000:0:r_cccccccccccc"]}}]})");

  CHECK_EQ(jcs(opened), jcs(parseJson(R"([{"n": 1, "s": "ok", "seq": 2}])")));
  CHECK_EQ(pulled("A"), jcs(parseJson(R"(["coachMessage message0c1 alive", "coachMessage message0c2 alive", "coachThread thread0c1 alive",
      "tree t_00000000000000c1 alive"])")));
  CHECK_EQ(pulled("B"), "[]");

  const Json::Value deleted = pushed("rp_000000000000000000000000000000c2", R"({"n": 1, "scope": "self/roadmap", "d": [
      {"t": "tree", "id": "t_00000000000000c1", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "3000:0:r_dddddddddddd"]}]})");

  CHECK_EQ(jcs(deleted), jcs(parseJson(R"([{"n": 1, "s": "ok", "seq": 3}])")));
  const Json::Value after = world.dump();
  Json::Value left(Json::arrayValue);
  for (const Json::Value& row : after["rows"]["acct:A/roadmap"]) left.append(row["t"].asString() + " " + row["life"][0].asString());
  CHECK_EQ(jcs(left), jcs(parseJson(R"(["tree dead"])")));
}

namespace {

// John's roadmap t_0000000000000001 with its step `basics`, as the gesture that created it left it, and no mark yet.
Json::Value johnsNewRoadmap() {
  return parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"John": {"name": "John Doe"}},
      "scopes": {
        "acct:John/roadmap": {"kind": "product", "owner": "John", "state": "alive", "seq": 1, "counters": {},
                              "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
        "tree:t_0000000000000001": {"kind": "tree", "owner": "John", "state": "alive", "seq": 1, "counters": {"node": 1},
                                    "governedBy": "acct:John/roadmap#tree#t_0000000000000001",
                                    "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
      "rows": {
        "acct:John/roadmap": [{"t": "tree", "id": "t_0000000000000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                               "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 100, "ru": 100}],
        "tree:t_0000000000000001": [{"t": "node", "id": "basics", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                                     "f": {"label": ["Basics", "1000:0:r_aaaaaaaaaaaa"], "ord": ["a0", "1000:0:r_aaaaaaaaaaaa"]},
                                     "seq": 1, "rc": 100, "ru": 100}]}})");
}

// `ok`, or an inverse's outcome: `applied` or the code it skipped for; otherwise what refused the intent, or `retry`.
std::string undoneAs(const AdmitOutcome& outcome) {
  if (std::holds_alternative<Retry>(outcome)) return "retry";
  if (std::holds_alternative<OutOfTurn>(outcome)) return "out of turn";
  const Json::Value& result = std::get<Admitted>(outcome).result;
  if (result["s"] != "ok") return result["code"].asString();
  const Json::Value& inverse = result["detail"]["command"]["inverse"];
  if (inverse.isNull()) return "ok";
  const Json::Value& undone = inverse["outcomes"][0];
  return undone["s"] == "applied" ? "applied" : undone["code"].asString();
}

}

// John's laptop undoes the roadmap's creation while his phone marks its step, on two server processes, each held
// before every statement in turn while the other runs. The Undo holds the tree as its death would before it reads his
// overlay of it, and a mark holds the tree shared, so either the mark lands first and the Undo skips `scope-changed`, or
// the tree dies first and the mark is refused `scope-dead`: no mark is acknowledged and then lost.
TEST(an_undo_of_a_roadmaps_creation_and_its_owners_mark_on_two_processes_never_lose_the_mark) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::PgWorld world(test::WorldProduct::roadmap);
  test::Server laptop{world};
  test::Server phone{world};
  const UserId john = world.account("John");
  const Json::Value undo = parseJson(R"({"scope": "self/roadmap", "cmd": {"name": "roadmap.undoCreateRoadmap", "args": {
      "input": {"tree": "t_0000000000000001"},
      "evidence": {"expectedEpoch": "ep-1", "ownedFields": [],
                   "unchangedCreatedRecords": [{"record": {"scope": "self/roadmap", "t": "tree", "id": "t_0000000000000001"}, "rowSeq": 1,
                                                "footprint": [{"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:r_aaaaaaaaaaaa"}},
                                                              {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000:0:r_aaaaaaaaaaaa"}}]}],
                   "unchangedCreatedScopes": [{"scope": "tree/t_0000000000000001", "seq": 1}]}}}})");
  const Json::Value mark = parseJson(R"({"scope": "self/overlay/t_0000000000000001", "d": [{"t": "progress", "id": "basics",
      "f": {"mark": [{"status": "complete", "outOfOrder": false}, "5000:0:r_bbbbbbbbbbbb"]}}]})");
  const auto undoes = [&] {
    const ReplicaOrigin origin{john, "rp_" + std::string(32, 'a'), 1, intentDigest(undo)};
    return undoneAs(laptop.admit(origin, undo));
  };
  const auto marks = [&] {
    const ReplicaOrigin origin{john, "rp_" + std::string(32, 'b'), 1, intentDigest(mark)};
    return undoneAs(phone.admit(origin, mark));
  };

  world.seed(johnsNewRoadmap());
  phone.steps.clear();
  marks();
  const std::vector<std::string> marking = phone.steps.names();

  world.seed(johnsNewRoadmap());
  laptop.steps.clear();
  undoes();
  const std::vector<std::string> undoing = laptop.steps.names();

  std::vector<std::string> markHeld;
  for (std::size_t nth = 0; nth < marking.size(); ++nth) {
    world.seed(johnsNewRoadmap());
    const test::Passed passed = test::pass(phone, nth, marks, undoes);
    markHeld.push_back(marking[nth] + ": mark " + passed.held + ", undo " + passed.passing);
  }

  std::vector<std::string> undoHeld;
  for (std::size_t nth = 0; nth < undoing.size(); ++nth) {
    world.seed(johnsNewRoadmap());
    const test::Passed passed = test::pass(laptop, nth, undoes, marks);
    undoHeld.push_back(undoing[nth] + ": mark " + passed.passing + ", undo " + passed.held);
  }

  const auto lost = [](const std::vector<std::string>& lines) {
    std::vector<std::string> unlike;
    for (const std::string& line : lines) {
      const bool markFirst = line.ends_with(": mark ok, undo scope-changed");
      const bool undoFirst = line.ends_with(": mark scope-dead, undo applied");
      if (!markFirst && !undoFirst) unlike.push_back(line);
    }
    for (const std::string& line : unlike) std::cerr << "  met: " << line << "\n";
    return unlike;
  };
  CHECK_EQ(undoing, (std::vector<std::string>{"lockScope", "scopes", "lockScope", "rows", "rows", "scopes", "saveScope", "apply", "scopes",
                                              "scopes", "killTrees", "commit"}));
  CHECK_EQ(lost(markHeld), std::vector<std::string>{});
  CHECK_EQ(lost(undoHeld), std::vector<std::string>{});
  CHECK_EQ(markHeld.front(), marking.front() + ": mark scope-dead, undo applied");
  CHECK_EQ(markHeld.back(), "commit: mark ok, undo scope-changed");
  CHECK_EQ(undoHeld.front(), undoing.front() + ": mark ok, undo scope-changed");
  CHECK_EQ(undoHeld.back(), "commit: mark scope-dead, undo applied");
  CHECK(laptop.failures.reports.empty());
  CHECK(phone.failures.reports.empty());
}

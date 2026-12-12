#include "products/roadmap/sync/PgRoadmap.h"

#include "products/roadmap/application/RoadmapRows.h"
#include "products/roadmap/domain/read/RoadmapAccount.h"

#include "platform/application/WorkerPool.h"
#include "platform/application/sync/Admission.h"
#include "platform/application/sync/SyncService.h"
#include "platform/domain/sync/Digest.h"
#include "platform/domain/sync/Jcs.h"
#include "platform/infra/SyncProducts.h"
#include "test/platform/Fakes.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"
#include "test/testing.h"

#include <algorithm>
#include <memory>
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
  sync::Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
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
  sync::Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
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
  sync::Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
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

// §4's folders over Postgres: a folder's record lands in `roadmap_folders` and a root's filing in `roadmap_trees.folder`,
// and the server's rows read them back into the read domain: the folder a root is in, newest first, and a deleted folder
// gone from the list with the root still filed in it in none.
TEST(a_persons_folders_and_a_roots_filing_reach_the_servers_read_domain) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::roadmap);
  Json::Value state = parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"A": {"name": "Ann"}},
      "scopes": {"acct:A/roadmap": {"kind": "product", "owner": "A", "state": "alive", "seq": 0, "counters": {}}}})");
  world.seed(state);
  const auto served = productCatalog();
  sync::Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
  wm::fake::FakeClock clock;
  clock.now = 1'000'000;
  SyncService sync(*served, world.store(), admission, clock);
  TimeBudget budget(60'000);
  auto pushed = [&](const std::vector<std::string>& intents) {
    Json::Value request(Json::objectValue);
    request["replica"] = "rp_000000000000000000000000000000f1";
    request["account"] = world.account("A").str();
    request["ackThrough"] = 0;
    for (const std::string& intent : intents) request["intents"].append(parseJson(intent));
    return jcs(sync.push(Credential::sent(world.account("A")), jcs(request), budget).body["results"]);
  };
  auto folders = [&] {
    const roadmap::RoadmapRows rows(*served, world.store());
    const std::unique_ptr<SyncTxn> txn = world.store().begin(TxnMode::snapshot);
    const roadmap::AccountRows account = rows.account(*txn, world.account("A"));
    std::vector<roadmap::read::RoadmapTree> trees;
    for (const auto& [id, record] : account.trees) trees.emplace_back(roadmap::recordsOf(rows.tree(*txn, id, std::nullopt), account, world.account("A")));
    const roadmap::read::RoadmapAccount reading(std::move(trees), rows.folders(*txn, world.account("A"), world.account("A")));
    Json::Value out(Json::arrayValue);
    for (const roadmap::read::FolderListing& folder : reading.folders()) {
      Json::Value entry(Json::objectValue);
      entry["id"] = folder.id;
      entry["name"] = folder.name;
      entry["guide"] = folder.guide;
      for (const std::string& root : folder.roadmaps) entry["roadmaps"].append(root);
      out.append(entry);
    }
    return jcs(out);
  };

  const std::string made = pushed({
      R"({"n": 1, "scope": "self/roadmap", "d": [
        {"t": "folder", "id": "f_00000000000000f1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
         "f": {"name": ["Work", "2000:0:r_ffffffffffff"], "guide": ["Ship weekly.", "2000:0:r_ffffffffffff"]}},
        {"t": "folder", "id": "f_00000000000000f2", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
         "f": {"name": ["Play", "2000:0:r_ffffffffffff"], "guide": ["", "2000:0:r_ffffffffffff"]}},
        {"t": "tree", "id": "t_00000000000000f1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"]},
        {"t": "tree", "id": "t_00000000000000f2", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"]}]})",
      R"({"n": 2, "scope": "tree/t_00000000000000f1", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Rust", "2000:1:r_ffffffffffff"]}}]})",
      R"({"n": 3, "scope": "tree/t_00000000000000f2", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Go", "2000:2:r_ffffffffffff"]}}]})",
      R"({"n": 4, "scope": "self/roadmap", "d": [
        {"t": "tree", "id": "t_00000000000000f1", "born": "2000:0:r_ffffffffffff", "f": {"folder": ["f_00000000000000f1", "2100:0:r_ffffffffffff"]}},
        {"t": "tree", "id": "t_00000000000000f2", "born": "2000:0:r_ffffffffffff", "f": {"folder": ["f_00000000000000f2", "2100:0:r_ffffffffffff"]}}]})"});

  CHECK_EQ(made, jcs(parseJson(R"([{"n": 1, "s": "ok", "seq": 1}, {"n": 2, "s": "ok", "seq": 1}, {"n": 3, "s": "ok", "seq": 1},
      {"n": 4, "s": "ok", "seq": 2}])")));
  CHECK_EQ(world.dump()["rows"]["acct:A/roadmap"].size(), 4u);
  CHECK_EQ(folders(), jcs(parseJson(R"([
      {"id": "f_00000000000000f2", "name": "Play", "guide": "", "roadmaps": ["t_00000000000000f2"]},
      {"id": "f_00000000000000f1", "name": "Work", "guide": "Ship weekly.", "roadmaps": ["t_00000000000000f1"]}])")));

  const std::string deleted = pushed({R"({"n": 5, "scope": "self/roadmap", "d": [
      {"t": "folder", "id": "f_00000000000000f2", "born": "2000:0:r_ffffffffffff", "life": ["dead", "2200:0:r_ffffffffffff"]}]})"});

  CHECK_EQ(deleted, jcs(parseJson(R"([{"n": 5, "s": "ok", "seq": 3}])")));
  CHECK_EQ(folders(), jcs(parseJson(R"([{"id": "f_00000000000000f1", "name": "Work", "guide": "Ship weekly.", "roadmaps": ["t_00000000000000f1"]}])")));

  const std::string twin = pushed({R"({"n": 6, "scope": "self/roadmap", "d": [
      {"t": "folder", "id": "f_00000000000000f3", "born": "1500:0:r_eeeeeeeeeeee", "life": ["alive", "1500:0:r_eeeeeeeeeeee"],
       "f": {"name": [" WORK", "1500:0:r_eeeeeeeeeeee"], "guide": ["", "1500:0:r_eeeeeeeeeeee"]}}]})"});

  CHECK_EQ(twin, jcs(parseJson(R"([{"n": 6, "s": "ok", "seq": 4}])")));
  CHECK_EQ(folders(), jcs(parseJson(R"([{"id": "f_00000000000000f3", "name": " WORK", "guide": "", "roadmaps": ["t_00000000000000f1"]}])")));
}

TEST(a_strangers_read_of_a_public_roadmap_holds_none_of_its_owners_folders) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::roadmap);
  Json::Value state = parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"A": {"name": "Ann"}, "B": {"name": "Bo"}},
      "scopes": {"acct:A/roadmap": {"kind": "product", "owner": "A", "state": "alive", "seq": 0, "counters": {}}}})");
  world.seed(state);
  const auto served = productCatalog();
  sync::Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
  wm::fake::FakeClock clock;
  clock.now = 1'000'000;
  SyncService sync(*served, world.store(), admission, clock);
  TimeBudget budget(60'000);
  Json::Value request(Json::objectValue);
  request["replica"] = "rp_000000000000000000000000000000f1";
  request["account"] = world.account("A").str();
  request["ackThrough"] = 0;
  for (const char* intent : {R"({"n": 1, "scope": "self/roadmap", "d": [
        {"t": "folder", "id": "f_00000000000000f1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
         "f": {"name": ["Work", "2000:0:r_ffffffffffff"], "guide": ["Ship weekly.", "2000:0:r_ffffffffffff"]}},
        {"t": "tree", "id": "t_00000000000000f1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
         "f": {"folder": ["f_00000000000000f1", "2000:0:r_ffffffffffff"]}}]})",
                             R"({"n": 2, "scope": "tree/t_00000000000000f1", "d": [{"t": "meta", "id": "meta",
        "f": {"title": ["Rust", "2000:1:r_ffffffffffff"], "visibility": ["public", "2000:1:r_ffffffffffff"]}}]})"})
    request["intents"].append(parseJson(intent));
  CHECK_EQ(jcs(sync.push(Credential::sent(world.account("A")), jcs(request), budget).body["results"]),
           jcs(parseJson(R"([{"n": 1, "s": "ok", "seq": 1}, {"n": 2, "s": "ok", "seq": 1}])")));
  auto readFor = [&](const UserId& reader) {
    const roadmap::RoadmapRows rows(*served, world.store());
    const std::unique_ptr<SyncTxn> txn = world.store().begin(TxnMode::snapshot);
    const roadmap::TreeRows tree = rows.tree(*txn, "t_00000000000000f1", reader);
    const roadmap::AccountRows account = rows.account(*txn, tree.owner());
    const roadmap::read::TreeRecords records = roadmap::recordsOf(tree, account, reader);
    const std::vector<roadmap::read::Folder> folders = rows.folders(*txn, reader, tree.owner());
    const roadmap::read::RoadmapAccount reading({roadmap::read::RoadmapTree(records)}, folders);
    Json::Value out(Json::objectValue);
    out["reach"] = tree.reach() == Visibility::public_ ? "public" : "private";
    out["own"] = records.own;
    out["folder"] = records.folder ? Json::Value(*records.folder) : Json::Value();
    out["folders"] = static_cast<Json::UInt64>(folders.size());
    out["folderOf"] = reading.folderOf("t_00000000000000f1") ? Json::Value(*reading.folderOf("t_00000000000000f1")) : Json::Value();
    out["guides"] = Json::Value(Json::arrayValue);
    for (const roadmap::read::Guide& guide : reading.guides("t_00000000000000f1"))
      out["guides"].append(guide.folder ? *guide.folder + ": " + guide.text : guide.tree + ": " + guide.text);
    return jcs(out);
  };

  CHECK_EQ(readFor(world.account("B")),
           jcs(parseJson(R"({"reach": "public", "own": false, "folder": null, "folders": 0, "folderOf": null, "guides": []})")));
  CHECK_EQ(readFor(world.account("A")), jcs(parseJson(R"({"reach": "public", "own": true, "folder": "f_00000000000000f1", "folders": 1,
      "folderOf": "f_00000000000000f1", "guides": ["f_00000000000000f1: Ship weekly."]})")));
}

TEST(a_roadmaps_last_change_on_the_server_is_the_newest_receipt_a_device_reads_its_overlay_included) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  test::PgWorld world(test::WorldProduct::roadmap);
  Json::Value state = parseJson(R"({"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"A": {"name": "Ann"}},
      "scopes": {"acct:A/roadmap": {"kind": "product", "owner": "A", "state": "alive", "seq": 0, "counters": {}}}})");
  world.seed(state);
  const auto served = productCatalog();
  sync::Admission admission(*served, world.store(), world.feed, world.clock(), world.failures);
  wm::fake::FakeClock clock;
  SyncService sync(*served, world.store(), admission, clock);
  TimeBudget budget(60'000);
  int n = 0;
  auto pushedAt = [&](std::int64_t now, const std::string& intent) {
    clock.now = now;
    Json::Value request(Json::objectValue);
    request["replica"] = "rp_000000000000000000000000000000f1";
    request["account"] = world.account("A").str();
    request["ackThrough"] = 0;
    Json::Value parsed = parseJson(intent);
    parsed["n"] = ++n;
    request["intents"].append(parsed);
    return sync.push(Credential::sent(world.account("A")), jcs(request), budget).body["results"][0]["s"].asString();
  };
  CHECK_EQ(pushedAt(1'000'000, R"({"scope": "self/roadmap", "d": [
      {"t": "folder", "id": "f_00000000000000f1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
       "f": {"name": ["Work", "2000:0:r_ffffffffffff"], "guide": ["", "2000:0:r_ffffffffffff"]}},
      {"t": "tree", "id": "t_00000000000000b1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
       "f": {"folder": ["f_00000000000000f1", "2000:0:r_ffffffffffff"]}},
      {"t": "tree", "id": "t_00000000000000a1", "born": "2000:0:r_ffffffffffff", "life": ["alive", "2000:0:r_ffffffffffff"],
       "f": {"folder": ["f_00000000000000f1", "2000:0:r_ffffffffffff"]}}]})"), "ok");
  CHECK_EQ(pushedAt(1'100'000, R"({"scope": "tree/t_00000000000000b1", "d": [{"t": "meta", "id": "meta", "f": {"title": ["B", "2000:1:r_ffffffffffff"]}},
      {"t": "node", "id": "basics", "born": "2000:1:r_ffffffffffff", "life": ["alive", "2000:1:r_ffffffffffff"],
       "f": {"label": ["Basics", "2000:1:r_ffffffffffff"]}}]})"), "ok");
  CHECK_EQ(pushedAt(1'200'000, R"({"scope": "tree/t_00000000000000a1", "d": [{"t": "meta", "id": "meta", "f": {"title": ["A", "2000:2:r_ffffffffffff"]}}]})"), "ok");
  CHECK_EQ(pushedAt(1'300'000, R"({"scope": "self/overlay/t_00000000000000b1", "d": [{"t": "subtask", "id": "subtask0001", "born": "2000:3:r_ffffffffffff",
      "life": ["alive", "2000:3:r_ffffffffffff"], "f": {"step": ["basics", "2000:3:r_ffffffffffff"], "label": ["Read", "2000:3:r_ffffffffffff"],
      "ord": ["a0", "2000:3:r_ffffffffffff"]}}]})"), "ok");

  auto readAs = [&](const std::optional<UserId>& reader) {
    const roadmap::RoadmapRows rows(*served, world.store());
    const std::unique_ptr<SyncTxn> txn = world.store().begin(TxnMode::snapshot);
    const roadmap::AccountRows account = rows.account(*txn, world.account("A"));
    std::vector<roadmap::read::RoadmapTree> trees;
    Json::Value out(Json::objectValue);
    for (const auto& [id, record] : account.trees) {
      trees.emplace_back(roadmap::recordsOf(rows.tree(*txn, id, reader), account, world.account("A")));
      out["updatedAt"][id] = static_cast<Json::Int64>(trees.back().updatedAt.value_or(-1));
    }
    const roadmap::read::RoadmapAccount reading(std::move(trees), rows.folders(*txn, world.account("A"), world.account("A")));
    for (const std::string& id : reading.list()) out["list"].append(id);
    const std::vector<roadmap::read::FolderListing> folders = reading.folders();
    for (const std::string& id : folders.at(0).roadmaps) out["folder"].append(id);
    return jcs(out);
  };
  const std::string expected = jcs(parseJson(R"({"updatedAt": {"t_00000000000000a1": 1200000, "t_00000000000000b1": 1300000},
      "list": ["t_00000000000000b1", "t_00000000000000a1"], "folder": ["t_00000000000000b1", "t_00000000000000a1"]})"));
  CHECK_EQ(readAs(world.account("A")), expected);
  CHECK_EQ(readAs(std::nullopt), expected);
}

#include "products/gym/sync/PgGym.h"

#include "test/SyncCorpus.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"
#include "test/platform/application/sync/SyncCorpusRunners.h"

using namespace wm;
using namespace wm::sync;

namespace {

[[maybe_unused]] const bool registered = [] {
  Json::Value vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  for (const TypeDef& type : gym::engine::registry().types()) {
    const std::string name = type.name;
    ::testing::Register{"gym_store_round_trip/" + name, [name, vectors] {
      if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
      static test::PgWorld world(test::WorldProduct::gym);
      bool exercised = false;
      Json::Value samples = vectors;
      if (name == "prefs") {
        Json::Value sample = vectors[0];
        sample["input"]["state"]["rows"]["acct:A/gym"].append(parseJson(R"({"t":"prefs","id":"prefs","f":{"units":["lb","1760000000000:0:r_a"],"restSeconds":[null,"1760000000000:1:r_a"],"restSound":[false,"1760000000000:2:r_a"],"confirmHaptic":[true,"1760000000000:3:r_a"],"confirmSound":[true,"1760000000000:4:r_a"]},"seq":6,"rc":1760000000000,"ru":1760000000005})"));
        samples.append(sample);
      }
      for (const Json::Value& vector : samples) {
        Json::Value state = vector["input"]["state"];
        if (name == "routine") {
          for (auto& row : state["rows"]["acct:A/gym"]) {
            if (row["t"] != name) continue;
            row["f"]["entries"][0] = parseJson(R"([{"exerciseId":"dip"},{"exerciseId":"back-squat","sets":[{}, {"reps":5}, {"weightKg":0.01}]}])");
          }
        }
        if (name == "proposal") {
          for (auto& row : state["rows"]["acct:A/gym"]) {
            if (row["t"] != name) continue;
            row["f"]["changes"][0] = parseJson(R"([{"kind":"kept","exerciseId":"dip","before":{},"after":{"sets":[{}]}},{"kind":"removed","exerciseId":"back-squat","before":{"restSeconds":180}}])");
          }
        }
        if (name == "exercise") {
          for (auto& row : state["rows"]["acct:A/gym"]) if (row["t"] == name) row["f"]["aliases"] = parseJson(R"([["Old A","Old B","Old A"],"1760000000000:1:srv"])");
        }
        bool present = false;
        for (const auto& key : state["rows"].getMemberNames()) for (const auto& row : state["rows"][key]) if (row["t"] == name) present = true;
        if (!present) continue;
        world.seed(state);
        auto txn = world.store().begin(TxnMode::write);
        TypeStore& store = world.catalog().store(name);
        for (const auto& key : state["rows"].getMemberNames()) {
          const ScopeKey scope = world.storeKey(key);
          std::map<std::string, Row> expected;
          for (const auto& wire : state["rows"][key]) {
            if (wire["t"] != name) continue;
            Row row(wire);
            expected.emplace(row.id.key(), row);
            store.apply(*txn, scope, {RowWrite{world.catalog().registry().type(name), row.id, row, row, {}}});
            const auto locked = store.rows(*txn, scope, {row.id}, RowLock::update);
            CHECK_EQ(jcs(locked.at(row.id.key()).toJson()), jcs(row.toJson()));
          }
          CHECK_EQ(store.count(*txn, scope, FeedQuery{}), expected.size());
          Tally visibleRows;
          for (const auto& [id, row] : expected) {
            if (!visible(store.def(), row)) continue;
            ++visibleRows.count;
            visibleRows.lastWrittenAt = std::max(visibleRows.lastWrittenAt.value_or(0), row.ru);
          }
          const Tally tallied = store.tally(*txn, scope);
          CHECK_EQ(tallied.count, visibleRows.count);
          CHECK_EQ(tallied.lastWrittenAt, visibleRows.lastWrittenAt);
          CHECK_EQ(store.count(*txn, scope, FeedQuery{.visibleOnly = true}), visibleRows.count);
          for (const Row& fed : store.feed(*txn, scope, FeedQuery{})) {
            CHECK_EQ(rowHash(fed.toJson()).hex(), rowHash(expected.at(fed.id.key()).toJson()).hex());
            CHECK_EQ(jcs(fed.toJson()), jcs(expected.at(fed.id.key()).toJson()));
          }
        }
        exercised = true;
        break;
      }
      CHECK(exercised);
    }};
  }
  return true;
}();

}

TEST(gym_store_keeps_a_json_register_as_the_json_value_it_holds) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  test::PgWorld world(test::WorldProduct::gym);
  world.seed(vectors[0]["input"]["state"]);
  const ScopeKey scope = world.storeKey("acct:A/gym");
  TypeStore& store = world.catalog().store("message");
  for (const std::string held : {R"("not json")", R"("[]")", R"(7)", R"(true)", R"({"read":{"sets":0,"sessions":1,"weeks":1},"results":[]})"}) {
    const Row row(parseJson(R"({"t":"message","id":"turn00000001","born":"1760000000006:0:r_a","life":["alive","1760000000006:0:r_a"],"seq":8,)"
                            R"("rc":1760000000006,"ru":1760000000008,"f":{"threadId":["thread000001","1760000000006:0:r_a"],"role":["coach","1760000000006:0:r_a"],)"
                            R"("replica":["rp_0000000000000000000000000000000a","1760000000006:0:r_a"],"at":[1760000000006,"1760000000006:0:r_a"],)"
                            R"("receipt":[)" + held + R"(,"1760000000008:0:r_a"],"calls":[)" + held + R"(,"1760000000008:0:r_a"]}})"));
    auto txn = world.store().begin(TxnMode::write);
    store.apply(*txn, scope, {RowWrite{world.catalog().registry().type("message"), row.id, row, row, {}}});
    CHECK_EQ(jcs(store.rows(*txn, scope, {row.id}, RowLock::update).at(row.id.key()).toJson()), jcs(row.toJson()));
  }
}

TEST(gym_binding_foreign_keys_defer_to_commit_and_accept_a_set_before_its_session) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  test::PgWorld world(test::WorldProduct::gym);
  world.seed(vectors[0]["input"]["state"]);
  {
    auto txn = world.store().begin(TxnMode::write);
    auto& sql = sqlOf(*txn);
    const auto constraints = sql.exec("select conname,condeferrable,condeferred,confdeltype::text from pg_constraint where connamespace=current_schema()::regnamespace and conname in "
                                      "('gym_sets_session_id_fkey','gym_sets_exercise_id_fkey','gym_routine_entries_exercise_id_fkey','gym_proposal_changes_exercise_id_fkey','gym_sessions_routine_id_fkey','gym_proposals_routine_id_fkey','gym_messages_thread_id_fkey','gym_exercise_names_exercise_id_fkey','gym_exercise_aliases_exercise_id_fkey')");
    REQUIRE_EQ(constraints.size(), 9u);
    for (const auto& constraint : constraints) {
      CHECK(constraint["condeferrable"].as<bool>());
      CHECK(constraint["condeferred"].as<bool>());
      CHECK_EQ(constraint["confdeltype"].as<std::string>(), "a");
    }
    const auto owner = world.account("A").str();
    sql.exec("insert into gym_sets(id,session_id,user_id,exercise_id,set_number,weight_kg,reps,completed_at) values('setdefer001','sessiondf01',$1::uuid,'dip',1,0,5,to_timestamp(0))", pqxx::params{owner});
    CHECK_EQ(sql.exec("select count(*) from gym_sessions where id='sessiondf01'")[0][0].as<int>(), 0);
    sql.exec("insert into gym_sessions(id,user_id,started_at,finished_at) values('sessiondf01',$1::uuid,to_timestamp(0),to_timestamp(0))", pqxx::params{owner});
    txn->commit();
  }
  auto txn = world.store().begin(TxnMode::snapshot);
  const auto stored = sqlOf(*txn).exec("select s.id from gym_sets s join gym_sessions w on w.id=s.session_id where s.id='setdefer001' and w.id='sessiondf01'");
  REQUIRE_EQ(stored.size(), 1u);
  CHECK_EQ(stored[0][0].as<std::string>(), "setdefer001");
}

TEST(gym_set_deletion_keeps_the_prior_version_at_the_admission_time) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  for (const auto& vector : vectors) {
    if (vector["name"] != "a set in a finished workout is deleted") continue;
    test::PgWorld world(test::WorldProduct::gym);
    const auto input = vector["input"];
    const auto after = test::gymAdmitVector(world, input);
    CHECK_EQ(jcs(after), jcs(vector["expect"]));
    auto txn = world.store().begin(TxnMode::snapshot);
    const auto rows = sqlOf(*txn).exec("select deleted,(extract(epoch from replaced_at)*1000)::bigint as replaced_at from gym_set_revisions where set_id=$1", pqxx::params{input["intent"]["d"][0]["id"].asString()});
    REQUIRE_EQ(rows.size(), 1u);
    CHECK(rows[0][0].as<bool>());
    CHECK_EQ(rows[0][1].as<Ms>(), input["serverNow"].asUInt64());
    return;
  }
  CHECK(false);
}

TEST(gym_routine_deletion_clears_a_session_created_by_the_same_intent) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  for (const auto& vector : vectors) {
    if (vector["name"] != "a routine delete clears the same-intent start session routineId, retaining its frozen plan and history") continue;
    test::PgWorld world(test::WorldProduct::gym);
    const auto input = vector["input"];
    const auto after = test::gymAdmitVector(world, input);
    REQUIRE_EQ(jcs(after), jcs(vector["expect"]));
    REQUIRE_EQ(after["result"]["s"].asString(), "ok");
    auto txn = world.store().begin(TxnMode::snapshot);
    const auto routine = sqlOf(*txn).exec("select id from gym_routines where id='routine0001'");
    CHECK(routine.empty());
    const auto sessions = sqlOf(*txn).exec("select routine_id,history_routine_id,plan from gym_sessions where id=$1", pqxx::params{input["intent"]["cmd"]["args"]["id"].asString()});
    REQUIRE_EQ(sessions.size(), 1u);
    CHECK(sessions[0]["routine_id"].is_null());
    CHECK_EQ(sessions[0]["history_routine_id"].as<std::string>(), "routine0001");
    Json::Value plan;
    for (const auto& row : input["state"]["rows"]["acct:A/gym"]) {
      if (row["t"] == "routine" && row["id"] == "routine0001") plan = test::object({{"routine", row["f"]["name"][0]}, {"entries", row["f"]["entries"][0]}});
    }
    CHECK_EQ(jcs(parseJson(sessions[0]["plan"].as<std::string>())), jcs(plan));
    return;
  }
  CHECK(false);
}

TEST(gym_proposal_creates_supersede_once_in_the_same_intent_order) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  const auto vectors = corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json");
  for (const auto& vector : vectors) {
    if (vector["name"] != "two same-key proposal creates supersede in intent order: only the second stays pending") continue;
    test::PgWorld world(test::WorldProduct::gym);
    const auto input = vector["input"];
    const auto after = test::gymAdmitVector(world, input);
    REQUIRE_EQ(jcs(after), jcs(vector["expect"]));
    REQUIRE_EQ(after["result"]["s"].asString(), "ok");
    const std::string first = input["intent"]["d"][0]["id"].asString();
    const std::string second = input["intent"]["d"][1]["id"].asString();
    auto txn = world.store().begin(TxnMode::snapshot);
    const auto proposals = sqlOf(*txn).exec("select id,state,superseded_by,(extract(epoch from settled_at)*1000)::bigint as settled_at from gym_proposals where id in ($1,$2) order by id", pqxx::params{first, second});
    REQUIRE_EQ(proposals.size(), 2u);
    for (const auto& proposal : proposals) {
      if (proposal["id"].as<std::string>() == first) {
        CHECK_EQ(proposal["state"].as<std::string>(), "superseded");
        CHECK_EQ(proposal["superseded_by"].as<std::string>(), second);
        CHECK_EQ(proposal["settled_at"].as<Ms>(), input["serverNow"].asUInt64());
        continue;
      }
      CHECK_EQ(proposal["state"].as<std::string>(), "pending");
      CHECK(proposal["superseded_by"].is_null());
      CHECK(proposal["settled_at"].is_null());
    }
    return;
  }
  CHECK(false);
}

TEST(gym_apply_receipt_rolls_back_with_its_removal_and_survives_replay) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  Json::Value input;
  for (const auto& vector : corpus::readCorpusFile(WM_SYNC_CONTRACT_DIR "/corpus/gym/admit.json")) {
    if (vector["name"] == "apply of a removal kills the routine and its proposals, and writes routineId null on its sessions") input = vector["input"];
  }
  REQUIRE(input.isObject());
  const std::string replica = "rp_000000000000000000000000000000aa";
  input["state"]["replicas"][replica] = test::object({{"account", "A"}, {"lastN", 0}});
  test::PgWorld world(test::WorldProduct::gym);
  world.seed(input["state"]);
  Json::Value before = world.dump();
  const Json::Value intent = input["intent"];
  const Ms now = input["serverNow"].asUInt64();
  const ReplicaOrigin origin{world.account("A"), replica, 1, intentDigest(intent)};
  fake::FaultingStore fault(world.store(), fake::FaultingStore::Faults{.intents = {{1, FaultClass::transient}}});
  Admission failing(world.catalog(), fault, world.feed, world.clock(), world.failures);
  REQUIRE(std::holds_alternative<Retry>(failing.admit(origin, intent, now)));
  Json::Value rolledBack = world.dump();
  before.removeMember("clock");
  rolledBack.removeMember("clock");
  CHECK_EQ(jcs(rolledBack), jcs(before));
  CHECK(world.feed.published.empty());

  Admission recovered(world.catalog(), world.store(), world.feed, world.clock(), world.failures);
  const AdmitOutcome accepted = recovered.admit(origin, intent, now);
  REQUIRE(std::holds_alternative<Admitted>(accepted));
  CHECK_EQ(std::get<Admitted>(accepted).result["s"].asString(), "ok");
  const Json::Value committed = world.dump();
  const std::string proposal = intent["cmd"]["args"]["proposalId"].asString();
  CHECK_EQ(jcs(committed["product"]["proposalApplies"]), jcs(test::object({{"acct:A/gym", test::object({{proposal.c_str(), true}})}})));
  CHECK_EQ(world.feed.published.size(), 1u);

  Json::Value guarded = intent;
  guarded["guard"] = parseJson(R"([{"t":"routine","id":"routine0001","field":"name","stamp":"1000:0:r_aaaaaaaaaaaa"}])");
  const AdmitOutcome replayed = recovered.admit(ServerOrigin{world.account("A"), std::nullopt}, guarded, now);
  REQUIRE(std::holds_alternative<Admitted>(replayed));
  CHECK_EQ(std::get<Admitted>(replayed).result["s"].asString(), "ok");
  CHECK_EQ(jcs(std::get<Admitted>(replayed).result["write"]), "[]");
  CHECK_EQ(jcs(world.dump()), jcs(committed));
  CHECK_EQ(world.feed.published.size(), 1u);
  const AdmitOutcome foreign = recovered.admit(ServerOrigin{world.account("B"), std::nullopt}, intent, now);
  REQUIRE(std::holds_alternative<Admitted>(foreign));
  CHECK_EQ(std::get<Admitted>(foreign).result["code"].asString(), "unknown-record");
  CHECK(world.failures.reports.empty());
  test::checkDigests(world.dump());
}

TEST(gym_apply_receipts_cascade_with_their_account) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  test::PgWorld world(test::WorldProduct::gym);
  world.seed(parseJson(R"({"accounts":{"PURGE":{"name":"Receipt owner"}},"product":{"proposalApplies":{"acct:PURGE/gym":{"proposalPURGE":true}}}})"));
  auto txn = world.store().begin(TxnMode::write);
  const auto receipts = sqlOf(*txn).exec("select id,user_id::text from gym_proposal_applies");
  REQUIRE_EQ(receipts.size(), 1u);
  CHECK_EQ(receipts[0][0].as<std::string>(), "proposalPURGE");
  CHECK_EQ(receipts[0][1].as<std::string>(), world.account("PURGE").str());
  sqlOf(*txn).exec("delete from users where id=$1::uuid", pqxx::params{world.account("PURGE").str()});
  CHECK_EQ(sqlOf(*txn).exec("select count(*) from gym_proposal_applies where id='proposalPURGE'")[0][0].as<int>(), 0);
  txn->commit();
}

TEST(gym_an_intent_locks_the_ids_it_claims_and_none_its_scope_holds) {
  if (!test::postgresEnabled()) SKIP(test::kNeedsPostgres);
  class CountingStore final : public fake::ForwardingStore {
  public:
    using ForwardingStore::ForwardingStore;
    std::unique_ptr<SyncTxn> begin(TxnMode mode) override {
      std::unique_ptr<SyncTxn> txn = ForwardingStore::begin(mode);
      auto& pg = dynamic_cast<PgSyncTxn&>(*txn);
      pg.beforeCommit([this, &pg] {
        locksAtCommit = pg.sql().exec("select count(*) from pg_locks where locktype = 'advisory' and pid = pg_backend_pid()")[0][0].as<int>();
      });
      return txn;
    }
    int locksAtCommit = 0;
  };
  test::PgWorld world(test::WorldProduct::gym);
  world.seed(parseJson(R"({"epoch":"ep-1","clock":{"ms":0,"counter":0},"accounts":{"A":{"name":"John Doe"}},"product":{"seeds":{"dip":{"name":"Dip"}}}})"));
  CountingStore store(world.store());
  Admission admission(world.catalog(), store, world.feed, world.clock(), world.failures);

  std::vector<std::string> counted;
  const auto admitted = [&](const std::string& name, Ms serverNow, const std::string& wire) {
    BlockingThread::Mark blocking;
    const AdmitOutcome outcome = admission.admit(ServerOrigin{world.account("A"), std::nullopt}, parseJson(wire), serverNow);
    const Json::Value result = std::get<Admitted>(outcome).result;
    counted.push_back(name + ": " + (result["s"] == "ok" ? std::to_string(store.locksAtCommit) : result["code"].asString()));
  };
  const auto imported = [&](const std::string& session, int hoursAgo, int count) {
    const Ms startedAt = 1'750'000'000'000 - hoursAgo * 3'600'000;
    std::string sets;
    for (int n = 0; n < count; ++n) {
      sets += (n > 0 ? "," : "") + std::string(R"({"id":")") + session + "_set" + std::to_string(n) +
          R"(","exerciseId":"dip","weightKg":0,"reps":10,"completedAt":)" + std::to_string(startedAt + n) + "}";
    }
    return R"({"scope":"self/gym","cmd":{"name":"gym.importSession","args":{"routineId":"routine0001","id":")" + session + R"(","startedAt":)" +
        std::to_string(startedAt) + R"(,"finishedAt":)" + std::to_string(startedAt + 1'800'000) + R"(,"sets":[)" + sets + "]}}}";
  };

  admitted("a routine created", 1'760'000'000'000, R"({"scope":"self/gym","d":[{"t":"routine","id":"routine0001","born":null,"life":["alive",null],
      "f":{"name":["Push",null],"position":[0,null],"entries":[[{"exerciseId":"dip"}],null]}}]})");
  for (int n = 1; n < 20; ++n) admitted("a workout of it imported", 1'760'000'000'000, imported("workout" + std::to_string(1000 + n), n, 1));
  counted.resize(1);
  admitted("a workout of 20 sets imported", 1'760'000'000'001, imported("workout1020", 20, 20));
  admitted("the routine 20 workouts carry deleted", 1'760'000'000'002,
           R"({"scope":"self/gym","d":[{"t":"routine","id":"routine0001","born":"1760000000000:0:srv","life":["dead",null]}]})");
  admitted("the workout deleted with its 20 sets", 1'760'000'000'003,
           R"({"scope":"self/gym","d":[{"t":"session","id":"workout1020","born":"1760000000001:0:srv","life":["dead",null]}]})");

  std::string created = R"({"t":"thread","id":"thread00001","born":null,"life":["alive",null],"f":{"title":["Plan",null]}})";
  std::string dead = R"({"t":"thread","id":"thread00001","born":"1760000000004:0:srv","life":["dead",null]})";
  for (int n = 0; n < 100; ++n) {
    const std::string message = R"(,{"t":"message","id":"message)" + std::to_string(1000 + n) + R"(")";
    const std::string role = n % 2 == 0 ? R"("role":["lifter",null])" : R"("role":["coach",null],"replica":["rp_0000000000000000000000000000000a",null],"state":["completed",null])";
    created += message + R"(,"born":null,"life":["alive",null],"f":{"threadId":["thread00001",null],"text":["Hello",null],"at":[1000,null],)" + role + "}}";
    dead += message + R"(,"born":"1760000000004:0:srv","life":["dead",null]})";
  }
  admitted("a chat of 50 turns created", 1'760'000'000'004, R"({"scope":"self/gym","d":[)" + created + "]}");
  admitted("the chat deleted with its 50 turns", 1'760'000'000'005, R"({"scope":"self/gym","d":[)" + dead + "]}");
  admitted("the chat deleted again", 1'760'000'000'006, R"({"scope":"self/gym","d":[)" + dead + "]}");
  admitted("a seeded movement created", 1'760'000'000'007, R"({"scope":"self/gym","d":[{"t":"exercise","id":"dip","born":null,"life":["alive",null],
      "f":{"name":["Dip",null],"pattern":["press",null],"equipment":["bodyweight",null]}}]})");

  const std::vector<std::string> expected = {
      "a routine created: 1",
      "a workout of 20 sets imported: 21",
      "the routine 20 workouts carry deleted: 0",
      "the workout deleted with its 20 sets: 0",
      "a chat of 50 turns created: 101",
      "the chat deleted with its 50 turns: 0",
      "the chat deleted again: 0",
      "a seeded movement created: id-taken",
  };
  CHECK_EQ(counted, expected);
  CHECK(world.failures.reports.empty());
}

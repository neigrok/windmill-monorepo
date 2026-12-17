#include "platform/adapters/postgres/PgAuthRepository.h"
#include "products/roadmap/adapters/postgres/PgRoadmapErasure.h"
#include "products/roadmap/application/DoorForks.h"
#include "test/platform/adapters/postgres/SteppedServer.h"
#include "test/products/roadmap/adapters/mcp/DoorHarness.h"
#include "test/testing.h"

#include <pqxx/pqxx>

#include <atomic>
#include <chrono>
#include <future>
#include <iostream>
#include <map>
#include <string>
#include <thread>
#include <vector>

// An account's erasure (PgAuthRepository::eraseAccount) over the engine's tables, beside the writes it can meet: it
// locks every scope it ends before any goes, as a death does (engine.md §6.1 step 3, §6.10 G2), so no overlay outlives
// its tree, no write deadlocks with it, and nobody else's row goes.

using namespace wm;
using namespace wm::sync;

namespace {

constexpr UnixMs kErasedAt = 1'000'000;

sync::test::PgWorld& roadmaps() {
  static sync::test::PgWorld world{sync::test::WorldProduct::roadmap};
  return world;
}

sync::test::PgWorld& probes() {
  static sync::test::PgWorld world;
  return world;
}

// What an admission answers: `ok`, the code that refused it, `retry`, or `out of turn`.
std::string codeOf(const AdmitOutcome& outcome) {
  if (std::holds_alternative<Retry>(outcome)) return "retry";
  if (std::holds_alternative<OutOfTurn>(outcome)) return "out of turn";
  const Json::Value& result = std::get<Admitted>(outcome).result;
  return result["s"] == "ok" ? "ok" : result["code"].asString();
}

// The lines that are not as expected, told on stderr so a failing run says what it met.
std::vector<std::string> told(std::vector<std::string> lines) {
  for (const std::string& line : lines) std::cerr << "  met: " << line << "\n";
  return lines;
}

// The first column of every row `query` answers, in order.
std::vector<std::string> column(const std::string& query) {
  PgLease connection{*pgTestPool()};
  pqxx::work txn{*connection};
  std::vector<std::string> values;
  for (const auto& row : txn.exec(query)) values.push_back(row[0].as<std::string>());
  return values;
}

// The overlays whose tree is gone, which nobody can read or write and which a tree made again under the id would find.
std::vector<std::string> overlaysWithoutTree() {
  return column("select key from sync_scopes o where kind = 'overlay' and not exists (select 1 from sync_scopes t where t.key = o.governed_by) "
                "order by key");
}

// Closed by hand, past its grace: the close's own revocations are not what these cases race.
void closePastGrace(const UserId& account) {
  PgLease connection{*pgTestPool()};
  pqxx::work txn{*connection};
  txn.exec("update users set deleted_at = to_timestamp(0), closes_at = to_timestamp(0) where id = $1::uuid", pqxx::params{account.str()});
  txn.commit();
}

// `erased` when the erasure committed, or the state its statement failed with.
std::string erases(PgAuthRepository& accounts, const UserId& account) {
  try {
    return accounts.eraseAccount(account, kErasedAt) ? "erased" : "nothing to erase";
  } catch (const pqxx::sql_error& error) {
    return "failed " + std::string(error.sqlstate());
  }
}

// Jane's open roadmap t_0000000000000001 with its step `basics`; John has marked it already when `marked`.
Json::Value janesOpenRoadmap(bool marked) {
  Json::Value state = parseJson(R"({"epoch":"ep-1","clock":{"ms":3000,"counter":0},
      "accounts":{"Jane":{"name":"Jane Doe"},"John":{"name":"John Doe"}},
      "scopes":{
        "acct:Jane/roadmap":{"kind":"product","owner":"Jane","state":"alive","seq":1,"counters":{},
                             "digest":"0000000000000000000000000000000000000000000000000000000000000000"},
        "tree:t_0000000000000001":{"kind":"tree","owner":"Jane","state":"alive","seq":1,"counters":{"node":1},
                                   "governedBy":"acct:Jane/roadmap#tree#t_0000000000000001",
                                   "digest":"0000000000000000000000000000000000000000000000000000000000000000"}},
      "rows":{
        "acct:Jane/roadmap":[{"t":"tree","id":"t_0000000000000001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                              "seq":1,"rc":100,"ru":100}],
        "tree:t_0000000000000001":[
          {"t":"meta","id":"meta","f":{"reach":["public","1100:0:srv"],"title":["Learn to sail","1000:0:r_aaaaaaaaaaaa"],
                                       "visibility":["public","1100:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":100,"ru":100},
          {"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
           "f":{"label":["Basics","1000:0:r_aaaaaaaaaaaa"],"ord":["a0","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":100,"ru":100}]}})");
  if (!marked) return state;
  state["scopes"]["acct:John/overlay/t_0000000000000001"] = parseJson(R"({"kind":"overlay","owner":"John","state":"alive","seq":1,"counters":{},
      "governedBy":"tree:t_0000000000000001","digest":"0000000000000000000000000000000000000000000000000000000000000000"})");
  state["rows"]["acct:John/overlay/t_0000000000000001"] = parseJson(R"([{"t":"progress","id":"basics",
      "f":{"mark":[{"status":"none","outOfOrder":false},"1200:0:r_bbbbbbbbbbbb"]},"seq":1,"rc":100,"ru":100}])");
  return state;
}

// Jane's open roadmaps t_..1 and t_..2, both marked by John, whose replica rp_b… is bound with last_n 0.
Json::Value janesTwoRoadmapsMarkedByJohn() {
  Json::Value state = janesOpenRoadmap(true);
  state["scopes"]["tree:t_0000000000000002"] = state["scopes"]["tree:t_0000000000000001"];
  state["scopes"]["tree:t_0000000000000002"]["governedBy"] = "acct:Jane/roadmap#tree#t_0000000000000002";
  state["rows"]["tree:t_0000000000000002"] = state["rows"]["tree:t_0000000000000001"];
  Json::Value second = state["rows"]["acct:Jane/roadmap"][0];
  second["id"] = "t_0000000000000002";
  state["rows"]["acct:Jane/roadmap"].append(second);

  state["scopes"]["acct:John/overlay/t_0000000000000002"] = state["scopes"]["acct:John/overlay/t_0000000000000001"];
  state["scopes"]["acct:John/overlay/t_0000000000000002"]["governedBy"] = "tree:t_0000000000000002";
  state["rows"]["acct:John/overlay/t_0000000000000002"] = state["rows"]["acct:John/overlay/t_0000000000000001"];

  state["replicas"]["rp_" + std::string(32, 'b')]["account"] = "John";
  state["replicas"]["rp_" + std::string(32, 'b')]["lastN"] = 0;
  return state;
}

}

TEST(an_overlay_write_held_at_any_step_while_its_trees_owner_is_erased_commits_first_or_finds_no_tree) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgAuthRepository accounts{pgTestPool(), nullptr, {roadmapAccountErasure()}};
  sync::test::Server johns{roadmaps()};
  const UserId jane = roadmaps().account("Jane");
  const UserId john = roadmaps().account("John");
  const Json::Value mark = parseJson(R"({"scope":"self/overlay/t_0000000000000001","d":[{"t":"progress","id":"basics",
      "f":{"mark":[{"status":"complete","outOfOrder":false},"5000:0:r_bbbbbbbbbbbb"]}}]})");
  const auto marks = [&] {
    const ReplicaOrigin phone{john, "rp_" + std::string(32, 'b'), 1, intentDigest(mark)};
    return codeOf(johns.admit(phone, mark));
  };

  std::map<std::string, std::vector<std::string>> runs;
  for (const bool marked : {false, true}) {
    roadmaps().seed(janesOpenRoadmap(marked));
    johns.steps.clear();
    marks();
    const std::vector<std::string> statements = johns.steps.names();

    for (std::size_t nth = 0; nth < statements.size(); ++nth) {
      roadmaps().seed(janesOpenRoadmap(marked));
      closePastGrace(jane);

      const sync::test::Passed passed = sync::test::pass(johns, nth, marks, [&] { return erases(accounts, jane); });

      const std::string left = std::to_string(column("select key from sync_scopes").size()) + " scopes, " +
                               std::to_string(overlaysWithoutTree().size()) + " without tree, " +
                               std::to_string(column("select replica from sync_replicas where account = '" + john.str() + "'").size()) + " of John's replicas";
      runs[marked ? "his later mark" : "his first mark"].push_back(statements[nth] + ": " + passed.held + ", " + passed.passing + ", " + left);
    }
  }

  // Held before his guard on the tree, the erasure goes first and he finds no tree. Held anywhere after it, the
  // erasure waits for the tree he holds; he commits and his overlay goes with the tree. Nobody deadlocks.
  const auto onlyEither = [](const std::vector<std::string>& lines) {
    std::vector<std::string> unlike;
    for (const std::string& line : lines) {
      const bool erasedFirst = line.ends_with(": not-found, erased, 0 scopes, 0 without tree, 1 of John's replicas");
      const bool markedFirst = line.ends_with(": ok, erased, 0 scopes, 0 without tree, 1 of John's replicas");
      if (!erasedFirst && !markedFirst) unlike.push_back(line);
    }
    return told(unlike);
  };
  CHECK_EQ(onlyEither(runs["his first mark"]), std::vector<std::string>{});
  CHECK_EQ(onlyEither(runs["his later mark"]), std::vector<std::string>{});
  CHECK(runs["his first mark"].front().ends_with(": not-found, erased, 0 scopes, 0 without tree, 1 of John's replicas"));
  CHECK(runs["his first mark"].back().ends_with(": ok, erased, 0 scopes, 0 without tree, 1 of John's replicas"));
  CHECK(runs["his later mark"].back().ends_with(": ok, erased, 0 scopes, 0 without tree, 1 of John's replicas"));
  CHECK(johns.failures.reports.empty());
}

// Jane's own push, held before each of its statements, that kills two of her trees John marked, in the order her intent
// names them, while John is erased: her deaths lock both trees, then both of his overlays, as his erasure does.
TEST(deaths_of_two_trees_named_in_either_order_never_deadlock_with_the_erasure_of_an_account_that_marked_both) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgAuthRepository accounts{pgTestPool(), nullptr, {roadmapAccountErasure()}};
  sync::test::Server janes{roadmaps()};
  const UserId jane = roadmaps().account("Jane");
  const UserId john = roadmaps().account("John");

  std::vector<std::string> unlike;
  for (const bool descending : {true, false}) {
    const std::string first = descending ? "t_0000000000000002" : "t_0000000000000001";
    const std::string second = descending ? "t_0000000000000001" : "t_0000000000000002";
    const Json::Value kill = parseJson(R"({"scope":"self/roadmap","d":[
        {"t":"tree","id":")" + first + R"(","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:0:r_aaaaaaaaaaaa"]},
        {"t":"tree","id":")" + second + R"(","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:1:r_aaaaaaaaaaaa"]}]})");
    const auto kills = [&] {
      const ReplicaOrigin phone{jane, "rp_" + std::string(32, 'a'), 1, intentDigest(kill)};
      return codeOf(janes.admit(phone, kill));
    };

    roadmaps().seed(janesTwoRoadmapsMarkedByJohn());
    janes.steps.clear();
    CHECK_EQ(kills(), std::string("ok"));
    const std::vector<std::string> statements = janes.steps.names();

    for (std::size_t nth = 0; nth < statements.size(); ++nth) {
      roadmaps().seed(janesTwoRoadmapsMarkedByJohn());
      closePastGrace(john);

      const sync::test::Passed passed = sync::test::pass(janes, nth, kills, [&] { return erases(accounts, john); });

      const std::size_t johns = column("select key from sync_scopes where owner = '" + john.str() + "'").size();
      const std::string line = std::string(descending ? "descending, " : "ascending, ") + statements[nth] + ": " + passed.held + ", " +
                               passed.passing + ", " + std::to_string(overlaysWithoutTree().size()) + " without tree, " +
                               std::to_string(johns) + " of John's scopes";
      if (passed.held != "ok" || passed.passing != "erased" || johns != 0) unlike.push_back(line);
    }
  }

  CHECK_EQ(told(unlike), std::vector<std::string>{});
}

// John's own push, held before each of its statements while he is erased: his erasure takes his replica before his
// account's row, as his push takes its replica before anything that shares that row.
// Jane's deaths of t_..2 and t_..1 take every overlay of both in one statement. Another transaction holds John's overlay of
// t_..1, as his erasure's pass 2 would, and asks for his overlay of t_..2 once her deaths wait: taken in ascending order,
// she holds nothing it needs.
TEST(deaths_of_several_trees_lock_all_their_overlays_in_ascending_key_order) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  sync::test::Server janes{roadmaps()};
  const UserId jane = roadmaps().account("Jane");
  const Json::Value kill = parseJson(R"({"scope":"self/roadmap","d":[
      {"t":"tree","id":"t_0000000000000002","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:0:r_aaaaaaaaaaaa"]},
      {"t":"tree","id":"t_0000000000000001","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:1:r_aaaaaaaaaaaa"]}]})");

  roadmaps().seed(janesTwoRoadmapsMarkedByJohn());
  const std::string first = column("select key from sync_scopes where governed_by = 'tree:t_0000000000000001'").at(0);
  const std::string second = column("select key from sync_scopes where governed_by = 'tree:t_0000000000000002'").at(0);

  PgLease connection{*pgTestPool()};
  pqxx::work holder{*connection};
  holder.exec("select key from sync_scopes where key = $1 for update", pqxx::params{first});
  std::future<std::string> killed = std::async(std::launch::async, [&] {
    const ReplicaOrigin phone{jane, "rp_" + std::string(32, 'a'), 1, intentDigest(kill)};
    return codeOf(janes.admit(phone, kill));
  });
  while (sync::test::waiting() == 0) std::this_thread::sleep_for(std::chrono::milliseconds(1));

  std::string held = "held both";
  try {
    holder.exec("select key from sync_scopes where key = $1 for update", pqxx::params{second});
    holder.commit();
  } catch (const pqxx::sql_error& error) {
    held = "failed " + std::string(error.sqlstate());
  }

  CHECK_EQ(held + ", " + killed.get(), std::string("held both, ok"));
}

// Jane's deaths of t_..2 and t_..1 take both trees in one statement. Another transaction holds t_..1 as an overlay write
// holds its tree, and asks for t_..2 the same way once her deaths wait: taken in ascending order, she holds nothing it
// needs.
TEST(deaths_of_several_trees_lock_the_trees_in_ascending_key_order) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  sync::test::Server janes{roadmaps()};
  const UserId jane = roadmaps().account("Jane");
  const Json::Value kill = parseJson(R"({"scope":"self/roadmap","d":[
      {"t":"tree","id":"t_0000000000000002","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:0:r_aaaaaaaaaaaa"]},
      {"t":"tree","id":"t_0000000000000001","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5000:1:r_aaaaaaaaaaaa"]}]})");

  roadmaps().seed(janesTwoRoadmapsMarkedByJohn());

  PgLease connection{*pgTestPool()};
  pqxx::work holder{*connection};
  holder.exec("select key from sync_scopes where key = 'tree:t_0000000000000001' for key share");
  std::future<std::string> killed = std::async(std::launch::async, [&] {
    const ReplicaOrigin phone{jane, "rp_" + std::string(32, 'a'), 1, intentDigest(kill)};
    return codeOf(janes.admit(phone, kill));
  });
  while (sync::test::waiting() == 0) std::this_thread::sleep_for(std::chrono::milliseconds(1));

  std::string held = "held both";
  try {
    holder.exec("select key from sync_scopes where key = 'tree:t_0000000000000002' for key share");
    holder.commit();
  } catch (const pqxx::sql_error& error) {
    held = "failed " + std::string(error.sqlstate());
  }

  CHECK_EQ(held + ", " + killed.get(), std::string("held both, ok"));
}

TEST(an_accounts_own_push_held_at_any_step_never_deadlocks_with_its_erasure_and_leaves_nothing_of_it) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgAuthRepository accounts{pgTestPool(), nullptr, {roadmapAccountErasure()}};
  sync::test::Server johns{roadmaps()};
  const UserId john = roadmaps().account("John");
  const Json::Value mark = parseJson(R"({"scope":"self/overlay/t_0000000000000001","d":[{"t":"progress","id":"basics",
      "f":{"mark":[{"status":"complete","outOfOrder":false},"5000:0:r_bbbbbbbbbbbb"]}}]})");
  const auto marks = [&] {
    const ReplicaOrigin phone{john, "rp_" + std::string(32, 'b'), 1, intentDigest(mark)};
    return codeOf(johns.admit(phone, mark));
  };

  roadmaps().seed(janesTwoRoadmapsMarkedByJohn());
  johns.steps.clear();
  CHECK_EQ(marks(), std::string("ok"));
  const std::vector<std::string> statements = johns.steps.names();

  std::vector<std::string> unlike;
  for (std::size_t nth = 0; nth < statements.size(); ++nth) {
    roadmaps().seed(janesTwoRoadmapsMarkedByJohn());
    closePastGrace(john);

    const sync::test::Passed passed = sync::test::pass(johns, nth, marks, [&] { return erases(accounts, john); });

    const std::size_t left = column("select key from sync_scopes where owner = '" + john.str() + "'").size() +
                             column("select replica from sync_replicas where account = '" + john.str() + "'").size();
    const std::string line = statements[nth] + ": " + passed.held + ", " + passed.passing + ", " + std::to_string(left) + " left";
    const bool heldAnswered = passed.held == "ok" || passed.held == "not-found";
    if (passed.passing != "erased" || left != 0 || !heldAnswered) unlike.push_back(line);
  }

  CHECK_EQ(told(unlike), std::vector<std::string>{});
}

TEST(an_accounts_own_spend_held_at_any_step_is_erased_with_its_scope_and_never_fails_the_erasure) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgAuthRepository accounts{pgTestPool(), nullptr, {roadmapAccountErasure()}};
  sync::test::Server janes{probes()};
  const UserId jane = probes().account("Jane");
  const auto seeded = [&] {
    probes().seed(parseJson(R"({"epoch":"ep-1","clock":{"ms":0,"counter":0},"accounts":{"Jane":{"name":"Jane Doe"}}})"));
    CHECK_EQ(janes.admits("Jane", R"({"reserved":"run00001"})"), std::string("ok"));
    closePastGrace(jane);
  };

  seeded();
  janes.steps.clear();
  CHECK_EQ(janes.admits("Jane", R"({"reserved":"run00002"})"), std::string("ok"));
  const std::vector<std::string> statements = janes.steps.names();

  std::vector<std::string> unlike;
  for (std::size_t nth = 0; nth < statements.size(); ++nth) {
    seeded();

    const sync::test::Passed passed = sync::test::pass(janes, nth, [&] { return janes.admits("Jane", R"({"reserved":"run00002"})"); },
                                           [&] { return erases(accounts, jane); });

    const std::size_t left = column("select key from sync_scopes").size() + column("select id from sync_spent").size();
    if (passed.passing != "erased" || left != 0) unlike.push_back(statements[nth] + ": " + passed.held + ", " + passed.passing + ", " + std::to_string(left) + " left");
  }

  CHECK_EQ(told(unlike), std::vector<std::string>{});
}

TEST(erasures_of_accounts_overlaying_each_other_beside_overlay_writes_and_forks_leave_no_overlay_without_its_tree) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  BlockingThread::Mark blocking;
  PgAuthRepository accounts{pgTestPool(), nullptr, {roadmapAccountErasure()}};
  sync::test::PgWorld& world = roadmaps();
  sync::test::Server one{world};
  sync::test::Server another{world};
  wm::test::StepClock clock;
  wm::test::HexTokens tokens;
  roadmap::RoadmapDoor door{world.catalog(), world.store(), world.feed, world.clock(), clock, world.failures};
  DoorForks forks{door, tokens};
  const UserId jane = world.account("Jane");
  const UserId john = world.account("John");
  const UserId bob = world.account("Bob");
  const UserId cat = world.account("Cat");
  const auto markOf = [](const std::string& tree, int k) {
    return parseJson(R"({"scope":"self/overlay/)" + tree + R"(","d":[{"t":"progress","id":"basics",
        "f":{"mark":[{"status":")" + std::string(k % 2 ? "complete" : "none") + R"(","outOfOrder":false},")" + std::to_string(5000 + k) +
                     R"(:0:r_bbbbbbbbbbbb"]}}]})");
  };

  // Jane's t_..1 and John's t_..2 are open; each has marked the other's, and Bob has marked Jane's.
  Json::Value state = janesOpenRoadmap(true);
  state["accounts"] = parseJson(R"({"Jane":{"name":"Jane Doe"},"John":{"name":"John Doe"},"Bob":{"name":"Bob"},"Cat":{"name":"Cat"}})");
  state["scopes"]["acct:John/roadmap"] = state["scopes"]["acct:Jane/roadmap"];
  state["scopes"]["acct:John/roadmap"]["owner"] = "John";
  state["rows"]["acct:John/roadmap"] = parseJson(R"([{"t":"tree","id":"t_0000000000000002","life":["alive","1000:0:r_aaaaaaaaaaaa"],
      "born":"1000:0:r_aaaaaaaaaaaa","seq":1,"rc":100,"ru":100}])");
  state["scopes"]["tree:t_0000000000000002"] = state["scopes"]["tree:t_0000000000000001"];
  state["scopes"]["tree:t_0000000000000002"]["owner"] = "John";
  state["scopes"]["tree:t_0000000000000002"]["governedBy"] = "acct:John/roadmap#tree#t_0000000000000002";
  state["rows"]["tree:t_0000000000000002"] = state["rows"]["tree:t_0000000000000001"];
  for (const auto& [who, tree] : std::vector<std::pair<std::string, std::string>>{{"Jane", "t_0000000000000002"}, {"Bob", "t_0000000000000001"}}) {
    const std::string key = "acct:" + who + "/overlay/" + tree;
    state["scopes"][key] = state["scopes"]["acct:John/overlay/t_0000000000000001"];
    state["scopes"][key]["owner"] = who;
    state["scopes"][key]["governedBy"] = "tree:" + tree;
    state["rows"][key] = state["rows"]["acct:John/overlay/t_0000000000000001"];
  }

  std::vector<std::string> broken;
  for (int round = 0; round < 24; ++round) {
    world.seed(state);
    closePastGrace(jane);
    closePastGrace(john);

    std::atomic<bool> go = false;
    const auto started = [&go](std::function<std::string()> act) {
      return std::async(std::launch::async, [&go, act] {
        while (!go) std::this_thread::yield();
        return act();
      });
    };
    const auto marking = [&markOf](sync::test::Server& server, const UserId& who, const std::string& tree, const std::string& replica) {
      return [&server, &markOf, who, tree, replica] {
        std::string said;
        for (int k = 1; k <= 3; ++k) {
          const Json::Value intent = markOf(tree, k);
          said += " " + codeOf(server.admit(ReplicaOrigin{who, replica, static_cast<std::uint64_t>(k), intentDigest(intent)}, intent));
        }
        return said;
      };
    };
    std::future<std::string> janeErased = started([&] { return erases(accounts, jane); });
    std::future<std::string> johnErased = started([&] { return erases(accounts, john); });
    std::future<std::string> bobMarks = started(marking(one, bob, "t_0000000000000001", "rp_" + std::string(32, 'c')));
    std::future<std::string> catMarksJanes = started(marking(another, cat, "t_0000000000000001", "rp_" + std::string(32, 'd')));
    std::future<std::string> catMarksJohns = started(marking(another, cat, "t_0000000000000002", "rp_" + std::string(32, 'e')));
    std::future<std::string> bobForks = started([&] {
      const TreeForks::Result forked = forks.fork(TreeId{"t_0000000000000001"}, "", "", bob, std::nullopt);
      return forked.outcome == TreeForks::Outcome::forked ? forked.data.id.str() : std::string();
    });
    go = true;

    const std::string said = "Jane " + janeErased.get() + ", John " + johnErased.get() + ", Bob" + bobMarks.get() + ", Cat" + catMarksJanes.get() +
                             "," + catMarksJohns.get();
    const std::string fork = bobForks.get();
    const bool erasedBoth = said.starts_with("Jane erased, John erased, ");
    const bool neverRetried = said.find("retry") == std::string::npos;
    const bool noOverlayWithoutTree = overlaysWithoutTree().empty();
    const bool nothingOfTheErased =
        column("select key from sync_scopes where owner in ('" + jane.str() + "', '" + john.str() + "')").empty();
    const bool forkKept = fork.empty() ||
                          column("select key from sync_scopes where key = 'tree:" + fork + "' and owner = '" + bob.str() + "'").size() == 1;
    if (!erasedBoth || !neverRetried || !noOverlayWithoutTree || !nothingOfTheErased || !forkKept) broken.push_back(said + (fork.empty() ? "" : ", forked"));
  }

  CHECK_EQ(told(broken), std::vector<std::string>{});
  CHECK(one.failures.reports.empty());
  CHECK(another.failures.reports.empty());
}

#include "products/roadmap/application/DoorForks.h"

#include "platform/application/sync/KnownRows.h"
#include "platform/domain/sync/Jcs.h"
#include "test/platform/adapters/postgres/PgSyncWorld.h"
#include "test/platform/adapters/postgres/SteppedServer.h"
#include "test/platform/application/sync/SyncFakes.h"
#include "test/products/roadmap/adapters/mcp/DoorHarness.h"
#include "test/testing.h"

#include <algorithm>
#include <atomic>
#include <functional>
#include <stdexcept>
#include <thread>

// Roadmap's door over Postgres (Roadmap on the sync engine §7): the same calls the in-memory suite makes
// (DoorToolsTest.cpp), admitted through roadmap's tables on the sync database — a retried requestId writes once, a
// delete clears the caller's completions and a step is read through a deleted one, the fork copies the branch, and a
// call cut short between its tree write and its overlay write makes exactly the rest when sent again.
using namespace wm;
using namespace wm::test;

namespace {

using PgDoor = DoorOver<sync::test::PgWorld>;

Json::Value step(const char* id, const char* label, std::vector<const char*> prerequisites = {}) {
  Json::Value args = node(id, label);
  args["color"] = "terracotta";
  args["prerequisites"] = list(prerequisites);
  return args;
}

// The marks `reader`'s overlay of `tree` keeps, step by step.
std::string marksOf(const UserId& reader, const std::string& tree) {
  PgLease connection{*pgTestPool()};
  pqxx::work txn{*connection};
  const pqxx::result rows = txn.exec("select id, mark->>'status' as status from roadmap_progress where scope_key = $1 order by id",
                                     pqxx::params{sync::ScopeKey::overlay(reader, tree).text()});
  std::string marks;
  for (const auto& row : rows) marks += (marks.empty() ? "" : ", ") + row["id"].as<std::string>() + " " + row["status"].as<std::string>();
  return marks;
}

// `text` with every `tree` in it named {tree}.
std::string unnamed(std::string text, const std::string& tree) {
  if (tree.empty()) throw std::logic_error("no tree to name");
  const std::string name = "{tree}";
  for (std::size_t at = text.find(tree); at != std::string::npos; at = text.find(tree, at + name.size()))
    text.replace(at, tree.size(), name);
  return text;
}

}

TEST(the_door_over_postgres_writes_a_retried_call_once_and_reads_a_step_through_a_deleted_one) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  Json::Value first = step("a", "A");
  first["requestId"] = "req-a";
  const ToolResult made = h.call("create_node", first);
  REQUIRE(!made.isError);
  const Seq head = h.seqOf(h.tree);
  CHECK_EQ(sync::jcs(body(h.call("create_node", first))), sync::jcs(body(made)));
  CHECK_EQ(h.seqOf(h.tree), head);
  REQUIRE(!h.call("create_node", step("b", "B", {"a"})).isError);
  REQUIRE(!h.call("create_node", step("c", "C", {"b"})).isError);
  REQUIRE(!h.call("update_nodes", asUpdate(mark("b", "complete"))).isError);

  const ToolResult deleted = h.call("delete_node", with("nodeId", "b"));
  REQUIRE(!deleted.isError);
  CHECK_EQ(body(deleted)["pruned"]["progress"].asInt(), 1);
  CHECK_EQ(sync::jcs(body(h.call("get_progress", kNoArgs))["completed"]), sync::jcs(Json::Value(Json::arrayValue)));
  Json::Value read(Json::objectValue);
  read["nodeIds"] = list({"c"});
  read["fields"] = list({"id", "prerequisites"});
  CHECK_EQ(sync::jcs(body(h.call("get_nodes", read))["nodes"][0]["prerequisites"]), sync::jcs(list({"a"})));
}

TEST(the_door_over_postgres_forks_a_roadmap_into_the_callers_account) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  REQUIRE(!h.call("create_node", step("a", "A")).isError);
  REQUIRE(!h.call("create_node", step("b", "B", {"a"})).isError);
  DoorForks forks(h.door, h.tokens);
  const TreeForks::Result forked = forks.fork(TreeId{h.tree}, "", "", h.caller, std::nullopt);
  REQUIRE(forked.outcome == TreeForks::Outcome::forked);
  Json::Value read(Json::objectValue);
  read["treeId"] = forked.data.id.str();
  read["fields"] = list({"id", "prerequisites"});
  const Json::Value copy = body(h.call("get_tree", read))["tree"];
  REQUIRE_EQ(copy["nodes"].size(), 2u);
  CHECK_EQ(sync::jcs(copy["nodes"][1]["prerequisites"]), sync::jcs(list({"a"})));
}

TEST(the_door_over_postgres_makes_exactly_the_rest_of_a_call_cut_short_between_its_writes) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  const std::string other = h.plant(h.caller, "Other");
  Json::Value args = step("opener", "Opener");
  args["treeId"] = h.tree;
  args["opens"] = other;
  args["requestId"] = "req-opener";
  const Seq before = h.seqOf(h.tree);
  sync::fake::FaultingStore cut(h.world.store(), {{}, {{2, sync::FaultClass::transient}}});
  roadmap::RoadmapDoor brittle(h.world.catalog(), cut, h.world.feed, h.world.clock(), h.clock, h.world.failures);
  RoadmapDoorTools crashing(brittle, h.tokens, h.clock, "https://app.example");
  CHECK_EQ(crashing.callTool("create_node", args, ToolCaller{h.caller, ToolScope::everything()}).outcomeCode, std::string("busy"));
  CHECK_EQ(h.seqOf(h.tree), before + 1);

  h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
  const ToolResult resumed = h.call("create_node", args);
  REQUIRE(!resumed.isError);
  CHECK_EQ(body(resumed)["resumed"].asBool(), true);
  CHECK_EQ(h.seqOf(h.tree), before + 1);
  Json::Value read(Json::objectValue);
  read["nodeIds"] = list({"opener"});
  read["fields"] = list({"id", "opens"});
  CHECK_EQ(body(h.call("get_nodes", read))["nodes"][0]["opens"]["treeId"].asString(), other);
}

TEST(the_door_over_postgres_finishes_a_fork_cut_short_after_its_record_under_its_request_key) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  REQUIRE(!h.call("create_node", step("a", "A")).isError);
  REQUIRE(!h.call("create_node", step("b", "B", {"a"})).isError);
  const auto listed = [&] { return body(h.call("list_trees", kNoArgs))["trees"].size(); };
  const std::size_t roots = listed();
  sync::fake::FaultingStore cut(h.world.store(), {{}, {{2, sync::FaultClass::transient}}});
  roadmap::RoadmapDoor brittle(h.world.catalog(), cut, h.world.feed, h.world.clock(), h.clock, h.world.failures);
  CHECK(DoorForks(brittle, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, "fork-pg").outcome == TreeForks::Outcome::busy);
  CHECK_EQ(listed(), roots);

  h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
  DoorForks forks(h.door, h.tokens);
  const TreeForks::Result finished = forks.fork(TreeId{h.tree}, "", "", h.caller, "fork-pg");
  REQUIRE(finished.outcome == TreeForks::Outcome::forked);
  Json::Value read(Json::objectValue);
  read["treeId"] = finished.data.id.str();
  CHECK_EQ(body(h.call("get_tree", read))["count"].asUInt64(), 2u);
  CHECK_EQ(listed(), roots + 1);
  CHECK_EQ(forks.fork(TreeId{h.tree}, "", "", h.caller, "fork-pg").data.id, finished.data.id);
  CHECK_EQ(listed(), roots + 1);
}

// John marks a step of Jane's open roadmap, or deletes one, while she closes the roadmap, closes it and adds yew,
// deletes it, or only adds yew, before any one statement of his call. What he is answered, and what his overlay keeps,
// is what one of the two orders comes to: never what stood only while the roadmap was closed, nor a step read with a
// seq from before it (engine.md §6.1 step 8).
TEST(a_stranger_writing_beside_a_roadmap_its_owner_changes_is_answered_as_it_was_or_as_it_is) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  Json::Value seed = sync::parseJson(R"({"epoch":"ep-1","clock":{"ms":0,"counter":0},"accounts":{"John":{"name":"John Doe"}}})");
  for (int k = 0; k < 400; ++k) seed["accounts"]["J" + std::to_string(k)]["name"] = "Jane Doe";
  h.world.seed(seed);
  const UserId john = h.world.account("John");

  sync::test::Server johns(h.world);
  johns.steps.feeds = true;
  StepClock johnsClock;
  roadmap::RoadmapDoor johnsDoor(johns.catalog(), johns.store, johns.feed(), johns.clock(), johnsClock, johns.failures);
  RoadmapDoorTools johnsTools(johnsDoor, h.tokens, johnsClock, h.appOrigin);
  sync::Admission janesPhone(h.world.catalog(), h.world.store(), h.world.feed, h.world.clock(), h.world.failures);

  // Each roadmap is its own owner's only one: step boat, standing open.
  int owners = 0;
  std::map<std::string, UserId> ownerOf;
  const auto janeCalls = [&](const std::string& tree, const char* name, Json::Value args) {
    args["treeId"] = tree;
    CHECK(!h.tools.callTool(name, args, ToolCaller{ownerOf.at(tree), ToolScope::everything()}).isError);
  };
  const auto janeSees = [&](const std::string& tree, const char* visibility) {
    BlockingThread::Mark blocking;
    const Json::Value intent = sync::parseJson(R"({"scope":"tree/)" + tree + R"(","d":[{"t":"meta","id":"meta","f":{"visibility":[")" +
                                               visibility + R"(",null]}}]})");
    const sync::AdmitOutcome seen = janesPhone.admit(sync::ServerOrigin{ownerOf.at(tree), std::nullopt}, intent, h.clock.nowMs());
    REQUIRE(std::holds_alternative<sync::Admitted>(seen));
    CHECK_EQ(std::get<sync::Admitted>(seen).result["s"].asString(), "ok");
  };
  const auto grow = [&] {
    const UserId jane = h.world.account("J" + std::to_string(owners++));
    const std::string tree = h.plant(jane, "Sail");
    if (tree.empty()) throw std::logic_error("Jane's roadmap was not planted");
    ownerOf.emplace(tree, jane);
    janeCalls(tree, "create_node", step("boat", "Boat"));
    janeSees(tree, "public");
    return tree;
  };

  struct JohnsCall {
    std::string name;
    std::string tool;
    Json::Value args;
  };
  const std::vector<JohnsCall> calls = {
      {"marks boat", "update_nodes", asUpdate(mark("boat", "complete"))},
      {"marks yew", "update_nodes", asUpdate(mark("yew", "complete"))},
      {"deletes yew", "delete_node", with("nodeId", "yew")},
  };
  struct Change {
    std::string name;
    std::function<void(const std::string&)> made;
  };
  const std::vector<Change> changes = {
      {"she closes it", [&](const std::string& tree) { janeSees(tree, "private"); }},
      {"she closes it and adds yew", [&](const std::string& tree) {
         janeSees(tree, "private");
         janeCalls(tree, "create_node", step("yew", "Yew", {"boat"}));
       }},
      {"she deletes it", [&](const std::string& tree) { janeCalls(tree, "delete_tree", Json::Value(Json::objectValue)); }},
      {"she only adds yew", [&](const std::string& tree) { janeCalls(tree, "create_node", step("yew", "Yew", {"boat"})); }},
  };

  std::vector<std::string> told;
  std::vector<std::string> neither;
  for (const JohnsCall& call : calls) {
    const auto johnCalls = [&](const std::string& tree) {
      Json::Value args = call.args;
      args["treeId"] = tree;
      const ToolResult answered = johnsTools.callTool(call.tool, args, ToolCaller{john, ToolScope::everything()});
      const std::string text = unnamed(message(answered), tree);
      return text.substr(0, text.find(". ")) + ", keeping [" + marksOf(john, tree) + "]";
    };
    for (const Change& change : changes) {
      johns.steps.clear();
      const std::string asItWas = johnCalls(grow());
      const std::vector<std::string> statements = johns.steps.names();
      const std::string settled = grow();
      change.made(settled);
      const std::string asItIs = johnCalls(settled);

      std::string answers;
      std::string last;
      for (std::size_t nth = 0; nth < statements.size(); ++nth) {
        const std::string tree = grow();
        const sync::test::Passed passed = sync::test::pass(johns, nth, [&] { return johnCalls(tree); }, [&] {
          change.made(tree);
          return std::string("made");
        });
        const std::string at = statements[nth] + " " + std::to_string(nth + 1);
        if (passed.held != asItWas && passed.held != asItIs) neither.push_back(call.name + " as " + change.name + " before " + at + ": " + passed.held);
        if (passed.held == last) continue;
        last = passed.held;
        answers += (answers.empty() ? "" : "; ") + last + " from " + at;
      }
        told.push_back(call.name + " as " + change.name + ": " + answers);
    }
  }

  CHECK_EQ(neither, std::vector<std::string>{});
  const std::string boat = R"({"applied":true,"dryRun":false,"progress":[{"nodeId":"boat","prerequisitesMet":true,"status":"complete"}],)";
  const std::string yew = R"({"applied":true,"dryRun":false,"progress":[{"nodeId":"yew","prerequisitesMet":false,"status":"complete"}],)";
  CHECK_EQ(told, (std::vector<std::string>{
      R"(marks boat as she closes it: update_nodes: no such tree "{tree}", keeping [] from scopes 1; )" + boat +
          R"("seq":6,"treeId":"{tree}"}, keeping [boat complete] from rows 37)",
      R"(marks boat as she closes it and adds yew: update_nodes: no such tree "{tree}", keeping [] from scopes 1; )" + boat +
          R"("seq":6,"treeId":"{tree}"}, keeping [boat complete] from rows 37)",
      R"(marks boat as she deletes it: update_nodes: no such tree "{tree}", keeping [] from scopes 1; )" + boat +
          R"("seq":6,"treeId":"{tree}"}, keeping [boat complete] from insertScope 18)",
      R"(marks boat as she only adds yew: )" + boat + R"("seq":7,"treeId":"{tree}"}, keeping [boat complete] from scopes 1; )" + boat +
          R"("seq":6,"treeId":"{tree}"}, keeping [boat complete] from rows 37)",
      R"(marks yew as she closes it: update_nodes: no such tree "{tree}", keeping [] from scopes 1)",
      R"(marks yew as she closes it and adds yew: update_nodes: no such tree "{tree}", keeping [] from scopes 1)",
      R"(marks yew as she deletes it: update_nodes: no such tree "{tree}", keeping [] from scopes 1; update_nodes: no node in this tree is named "yew", keeping [] from insertScope 18)",
      R"(marks yew as she only adds yew: )" + yew + R"("seq":7,"treeId":"{tree}"}, keeping [yew complete] from scopes 1)",
      R"(deletes yew as she closes it: delete_node: no such tree "{tree}", keeping [] from scopes 1)",
      R"(deletes yew as she closes it and adds yew: delete_node: no such tree "{tree}", keeping [] from scopes 1)",
      R"(deletes yew as she deletes it: delete_node: no such tree "{tree}", keeping [] from scopes 1; delete_node: this tree belongs to another account, keeping [] from insertScope 3)",
      R"(deletes yew as she only adds yew: delete_node: this tree belongs to another account, keeping [] from scopes 1)",
  }));
  CHECK(johns.failures.reports.empty());
  CHECK(h.world.failures.reports.empty());
}

// Jane writes without pause while John marks her open Sail: beside her other roadmaps every mark lands, on Sail one may wait.
TEST(a_strangers_marks_land_while_their_owner_writes_on_her_other_roadmaps_and_wait_only_on_writes_to_the_one_they_read) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  h.world.seed(sync::parseJson(R"({"epoch":"ep-1","clock":{"ms":0,"counter":0},"accounts":{"John":{"name":"John Doe"},"Jane":{"name":"Jane Doe"}}})"));
  const UserId john = h.world.account("John");
  const UserId jane = h.world.account("Jane");

  sync::test::Server johns(h.world);
  StepClock johnsClock;
  roadmap::RoadmapDoor johnsDoor(johns.catalog(), johns.store, johns.feed(), johns.clock(), johnsClock, johns.failures);
  RoadmapDoorTools johnsTools(johnsDoor, h.tokens, johnsClock, h.appOrigin);

  const auto janeAdds = [&](const std::string& tree, const std::string& id) {
    Json::Value args = step(id.c_str(), "Step");
    args["treeId"] = tree;
    return !h.tools.callTool("create_node", args, ToolCaller{jane, ToolScope::everything()}).isError;
  };
  const std::string sail = h.plant(jane, "Sail");
  REQUIRE(!sail.empty());
  REQUIRE(janeAdds(sail, "boat"));
  {
    BlockingThread::Mark blocking;
    sync::Admission janesPhone(h.world.catalog(), h.world.store(), h.world.feed, h.world.clock(), h.world.failures);
    const Json::Value open = sync::parseJson(R"({"scope":"tree/)" + sail + R"(","d":[{"t":"meta","id":"meta","f":{"visibility":["public",null]}}]})");
    REQUIRE(std::holds_alternative<sync::Admitted>(janesPhone.admit(sync::ServerOrigin{jane, std::nullopt}, open, h.clock.nowMs())));
  }

  std::vector<std::string> others;
  for (int k = 0; k < 30; ++k) others.push_back(h.plant(jane, "Other"));
  REQUIRE(std::none_of(others.begin(), others.end(), [](const std::string& tree) { return tree.empty(); }));

  struct Answers {
    int applied = 0;
    int busy = 0;
    int other = 0;
    int janes = 0;
  };
  const auto marksWhileSheWrites = [&](const std::function<std::string(int)>& writtenTree) {
    std::atomic<bool> stop{false};
    std::atomic<int> janes{0};
    std::thread writing([&] {
      for (int k = 0; !stop; ++k)
        if (janeAdds(writtenTree(k), "step" + std::to_string(k))) ++janes;
    });

    Answers answers;
    for (int k = 0; k < 100; ++k) {
      Json::Value args = asUpdate(mark("boat", k % 2 == 0 ? "complete" : "none"));
      args["treeId"] = sail;
      const ToolResult answered = johnsTools.callTool("update_nodes", args, ToolCaller{john, ToolScope::everything()});
      if (!answered.isError) ++answers.applied;
      else if (answered.outcomeCode == "busy") ++answers.busy;
      else ++answers.other;
    }
    stop = true;
    writing.join();
    answers.janes = janes;
    return answers;
  };

  const Answers beside = marksWhileSheWrites([&](int k) { return others[k % others.size()]; });
  const Answers within = marksWhileSheWrites([&](int) { return sail; });

  CHECK_EQ(beside.applied, 100);
  CHECK_EQ(beside.busy, 0);
  CHECK_EQ(beside.other, 0);
  CHECK(beside.janes > 0);

  CHECK_EQ(within.applied + within.busy, 100);
  CHECK_EQ(within.other, 0);
  CHECK(within.busy * sync::KnownRows::kReads <= within.janes);
  CHECK(johns.failures.reports.empty());
}

// T.goal follows T.gate; gate owns S, S points at A, A owns B, B points at D in E; Jane marks d1 of D: John's mark is told so.
TEST(a_strangers_mark_is_told_what_the_owners_chain_of_openings_comes_to) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  const UserId jane = h.caller;
  const UserId john = h.reader;
  const auto janeCalls = [&](const std::string& tree, const char* name, Json::Value args) {
    args["treeId"] = tree;
    const ToolResult answered = h.tools.callTool(name, args, ToolCaller{jane, ToolScope::everything()});
    if (answered.isError) throw std::logic_error(std::string(name) + ": " + message(answered));
    return body(answered);
  };

  const std::string t = h.tree;
  janeCalls(t, "create_node", step("gate", "Gate"));
  janeCalls(t, "create_node", step("goal", "Goal", {"gate"}));
  const std::string s = janeCalls(t, "create_subtree", with("nodeId", "gate"))["subtree"]["id"].asString();
  const std::string a = h.plant(jane, "Above");
  const std::string e = h.plant(jane, "Elsewhere");
  Json::Value s1 = step("s1", "S1");
  s1["opens"] = a;
  janeCalls(s, "create_node", s1);
  janeCalls(a, "create_node", step("a1", "A1"));
  const std::string b = janeCalls(a, "create_subtree", with("nodeId", "a1"))["subtree"]["id"].asString();
  janeCalls(e, "create_node", step("e1", "E1"));
  const std::string d = janeCalls(e, "create_subtree", with("nodeId", "e1"))["subtree"]["id"].asString();
  Json::Value b1 = step("b1", "B1");
  b1["opens"] = d;
  janeCalls(b, "create_node", b1);
  janeCalls(d, "create_node", step("d1", "D1"));
  {
    BlockingThread::Mark blocking;
    sync::Admission janesPhone(h.world.catalog(), h.world.store(), h.world.feed, h.world.clock(), h.world.failures);
    const Json::Value open = sync::parseJson(R"({"scope":"tree/)" + t + R"(","d":[{"t":"meta","id":"meta","f":{"visibility":["public",null]}}]})");
    REQUIRE(std::holds_alternative<sync::Admitted>(janesPhone.admit(sync::ServerOrigin{jane, std::nullopt}, open, h.clock.nowMs())));
  }

  const auto johnMarksGoal = [&] {
    Json::Value args = asUpdate(mark("goal", "complete"));
    args["treeId"] = t;
    const ToolResult answered = h.tools.callTool("update_nodes", args, ToolCaller{john, ToolScope::everything()});
    if (answered.isError) return message(answered);
    return sync::jcs(body(answered)["progress"]);
  };
  const auto johnReadsGate = [&] {
    Json::Value args(Json::objectValue);
    args["treeId"] = t;
    args["nodeIds"] = list({"gate", "goal"});
    args["fields"] = list({"id", "state"});
    const ToolResult answered = h.tools.callTool("get_nodes", args, ToolCaller{john, ToolScope::everything()});
    if (answered.isError) return message(answered);
    const Json::Value read = sync::parseJson(message(answered));
    std::string states;
    for (const Json::Value& node : read["nodes"]) states += (states.empty() ? "" : " ") + node["id"].asString() + "=" + node["state"].asString();
    return states;
  };
  const auto janeMarksD1 = [&](const char* status) { janeCalls(d, "update_nodes", asUpdate(mark("d1", status))); };

  std::vector<std::string> told;
  const auto johnMarksThenReads = [&](const std::string& moment) {
    const std::string marked = johnMarksGoal();
    const std::string read = johnReadsGate();
    told.push_back(moment + ": " + marked + " / " + read);
  };
  johnMarksThenReads("d1 open");
  janeMarksD1("complete");
  johnMarksThenReads("d1 complete");
  janeMarksD1("none");
  johnMarksThenReads("d1 none");

  CHECK_EQ(told, (std::vector<std::string>{
      R"(d1 open: [{"nodeId":"goal","prerequisitesMet":false,"status":"complete"}] / gate=available goal=complete)",
      R"(d1 complete: [{"nodeId":"goal","prerequisitesMet":true,"status":"complete","unchanged":true}] / gate=complete goal=complete)",
      R"(d1 none: [{"nodeId":"goal","prerequisitesMet":false,"status":"complete","unchanged":true}] / gate=available goal=complete)",
  }));
  CHECK(h.world.failures.reports.empty());
}

// Jane makes a subtree on her other roadmap, or a step there, before each statement of John's mark on her open one.
TEST(a_subtree_made_on_her_other_roadmap_moves_a_strangers_read_of_this_one_and_a_step_made_there_does_not) {
  if (!sync::test::postgresEnabled()) SKIP(sync::test::kNeedsPostgres);
  PgDoor h;
  const UserId jane = h.caller;
  const UserId john = h.reader;
  sync::test::Server johns(h.world);
  johns.steps.feeds = true;
  StepClock johnsClock;
  roadmap::RoadmapDoor johnsDoor(johns.catalog(), johns.store, johns.feed(), johns.clock(), johnsClock, johns.failures);
  RoadmapDoorTools johnsTools(johnsDoor, h.tokens, johnsClock, h.appOrigin);
  const auto janeCalls = [&](const std::string& tree, const char* name, Json::Value args) {
    args["treeId"] = tree;
    const ToolResult answered = h.tools.callTool(name, args, ToolCaller{jane, ToolScope::everything()});
    return answered.isError ? "refused: " + message(answered) : std::string("made");
  };

  const std::string t = h.tree;
  const std::string other = h.plant(jane, "Other");
  janeCalls(t, "create_node", step("boat", "Boat"));
  {
    BlockingThread::Mark blocking;
    sync::Admission janesPhone(h.world.catalog(), h.world.store(), h.world.feed, h.world.clock(), h.world.failures);
    const Json::Value open = sync::parseJson(R"({"scope":"tree/)" + t + R"(","d":[{"t":"meta","id":"meta","f":{"visibility":["public",null]}}]})");
    REQUIRE(std::holds_alternative<sync::Admitted>(janesPhone.admit(sync::ServerOrigin{jane, std::nullopt}, open, h.clock.nowMs())));
  }
  int marks = 0;
  const auto johnMarks = [&] {
    Json::Value args = asUpdate(mark("boat", marks++ % 2 == 0 ? "complete" : "none"));
    args["treeId"] = t;
    const ToolResult answered = johnsTools.callTool("update_nodes", args, ToolCaller{john, ToolScope::everything()});
    return answered.isError ? "refused: " + message(answered) : std::string("applied");
  };

  REQUIRE_EQ(johnMarks(), "applied");
  johns.steps.clear();
  REQUIRE_EQ(johnMarks(), "applied");
  const std::vector<std::string> quiet = johns.steps.names();

  int next = 0;
  std::vector<std::size_t> grewUnderSubtree;
  std::vector<std::size_t> grewUnderStep;
  for (std::size_t nth = 0; nth < quiet.size(); ++nth) {
    const std::string oak = "oak" + std::to_string(next++);
    REQUIRE_EQ(janeCalls(other, "create_node", step(oak.c_str(), "Oak")), "made");
    johns.steps.clear();
    const sync::test::Passed subtree = sync::test::pass(johns, nth, johnMarks, [&] { return janeCalls(other, "create_subtree", with("nodeId", oak.c_str())); });
    if (johns.steps.names().size() > quiet.size()) grewUnderSubtree.push_back(nth);
    CHECK_EQ(subtree.held, "applied");
    CHECK_EQ(subtree.passing, "made");

    const std::string elm = "elm" + std::to_string(next++);
    johns.steps.clear();
    const sync::test::Passed added = sync::test::pass(johns, nth, johnMarks, [&] { return janeCalls(other, "create_node", step(elm.c_str(), "Elm")); });
    if (johns.steps.names().size() > quiet.size()) grewUnderStep.push_back(nth);
    CHECK_EQ(added.held, "applied");
    CHECK_EQ(added.passing, "made");
  }

  CHECK(grewUnderStep.empty());
  CHECK(!grewUnderSubtree.empty());
  CHECK(johns.failures.reports.empty());
}

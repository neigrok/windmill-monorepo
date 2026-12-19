#include "test/products/roadmap/adapters/mcp/DoorHarness.h"

#include "platform/adapters/mcp/CompositeToolHost.h"
#include "platform/application/WriteObservation.h"
#include "platform/application/sync/Admission.h"
#include "platform/domain/sync/Wire.h"
#include "products/roadmap/adapters/auth/ForkSignup.h"
#include "products/roadmap/application/DoorForks.h"
#include "products/roadmap/adapters/mcp/RoadmapToolCatalog.h"
#include "test/platform/application/sync/SyncFakes.h"
#include "test/testing.h"

#include <set>
#include <string>
#include <tuple>

// Roadmap's tools through the engine's door (Roadmap on the sync engine §7): a retried call writes once, MCP's meanings
// of delete_node, change_edges, import_subgraph and expectedSeq hold, reads follow through absent steps (D-5), and the
// fork copies a branch as §7 says. The session the wire corpus pins runs beside these (WireCorpusTest.cpp).
using namespace wm;
using namespace wm::test;

namespace {

Json::Value edge(const char* from, const char* to) {
  Json::Value value(Json::objectValue);
  value["from"] = from;
  value["to"] = to;
  return value;
}

Json::Value added(std::vector<Json::Value> edges) {
  Json::Value args(Json::objectValue);
  args["add"] = Json::Value(Json::arrayValue);
  for (Json::Value& one : edges) args["add"].append(one);
  return args;
}

Json::Value step(const char* id, const char* label, std::vector<const char*> prerequisites = {}) {
  Json::Value args = node(id, label);
  args["color"] = "terracotta";
  args["prerequisites"] = list(prerequisites);
  return args;
}

// A chain a → b → c of terracotta steps on the harness's roadmap.
void chain(DoorHarness& h) {
  REQUIRE(!h.call("create_node", step("a", "A")).isError);
  REQUIRE(!h.call("create_node", step("b", "B", {"a"})).isError);
  REQUIRE(!h.call("create_node", step("c", "C", {"b"})).isError);
}

Json::Value fields(std::vector<const char*> names) { return list(names); }

// The owner makes their roadmap public, as a device writes its visibility.
void publish(DoorHarness& h, const std::string& tree) {
  h.door.run(h.caller, std::nullopt, "test.publish", Json::Value(), [&](roadmap::RoadmapDoor::Call& call) {
    Json::Value fields(Json::objectValue);
    fields["visibility"] = "public";
    Json::Value deltas(Json::arrayValue);
    deltas.append(roadmap::Written{.type = "meta", .id = Json::Value("meta"), .fields = fields}.json());
    return call.admit(roadmap::intentIn("tree/" + tree, deltas));
  });
}

}

TEST(door_a_retried_write_under_its_request_id_writes_once_and_answers_as_the_first) {
  DoorHarness h;
  Json::Value args = step("a", "A");
  args["requestId"] = "req-create-a";
  const ToolResult first = h.call("create_node", args);
  REQUIRE(!first.isError);
  const Seq after = h.seqOf(h.tree);
  std::vector<WriteCompletion> lines;
  installWriteSink([&](const WriteCompletion& line) { lines.push_back(line); });
  const ToolResult again = h.call("create_node", args);
  installWriteSink({});
  CHECK_EQ(sync::jcs(body(again)), sync::jcs(body(first)));
  CHECK_EQ(h.seqOf(h.tree), after);
  Json::Value told(Json::arrayValue);
  for (const WriteCompletion& line : lines) told.append(line.operation + " " + line.outcome);
  CHECK_EQ(sync::jcs(told), sync::jcs(list({"sync.admit ok", "roadmap.server_call unchanged"})));

  Json::Value other = step("b", "B");
  other["requestId"] = "req-create-a";
  const ToolResult conflict = h.call("create_node", other);
  CHECK(conflict.isError);
  CHECK_EQ(conflict.outcomeCode, std::string("request-conflict"));
  CHECK_EQ(h.seqOf(h.tree), after);
}

TEST(door_a_request_id_that_names_a_part_is_refused_before_anything_is_written) {
  DoorHarness h;
  Json::Value args = step("a", "A");
  args["requestId"] = "req#1";
  const Seq before = h.seqOf(h.tree);
  const ToolResult refused = h.call("create_node", args);
  CHECK(refused.isError);
  CHECK_EQ(message(refused), std::string("create_node: requestId must not contain \"#\" — send any other id of your choosing"));
  CHECK_EQ(h.seqOf(h.tree), before);
}

TEST(door_declares_a_request_id_on_every_write_and_on_no_read) {
  DoorHarness h;
  for (const ToolDeclaration& tool : h.tools.declareTools()) {
    const bool takes = tool.descriptor["inputSchema"]["properties"].isMember("requestId");
    CHECK_EQ(takes, tool.access != Access::read);
  }
}

TEST(door_expected_seq_is_the_tree_scopes_sequence_number) {
  DoorHarness h;
  chain(h);
  const Seq head = h.seqOf(h.tree);
  CHECK_EQ(body(h.call("get_tree", kNoArgs))["seq"].asUInt64(), head);

  Json::Value stale = added({edge("a", "c")});
  stale["expectedSeq"] = static_cast<Json::Int64>(head - 1);
  const ToolResult refused = h.call("change_edges", stale);
  CHECK(refused.isError);
  CHECK_EQ(message(refused), "change_edges: expectedSeq conflict: requested " + std::to_string(head - 1) +
                                 ", current seq is " + std::to_string(head) +
                                 ". Nothing changed; read get_nodes or get_tree and retry with the current seq.");
  CHECK_EQ(h.seqOf(h.tree), head);

  Json::Value current = added({edge("a", "c")});
  current["expectedSeq"] = static_cast<Json::Int64>(head);
  const ToolResult landed = h.call("change_edges", current);
  REQUIRE(!landed.isError);
  CHECK_EQ(body(landed)["seq"].asUInt64(), head + 1);
  CHECK_EQ(h.seqOf(h.tree), head + 1);
}

TEST(door_change_edges_lands_a_loop_and_names_it) {
  DoorHarness h;
  chain(h);
  const ToolResult closed = h.call("change_edges", added({edge("c", "a")}));
  REQUIRE(!closed.isError);
  const Json::Value receipt = body(closed);
  CHECK_EQ(receipt["applied"].asBool(), true);
  CHECK_EQ(receipt["diagnosticsClean"].asBool(), false);
  REQUIRE_EQ(receipt["introducedDiagnostics"].size(), 1u);
  CHECK_EQ(receipt["introducedDiagnostics"][0].asString(), std::string("cycle among \"a\", \"b\", \"c\""));
  const Json::Value diagnostics = body(h.call("get_diagnostics", kNoArgs));
  REQUIRE_EQ(diagnostics["cycles"].size(), 1u);
  CHECK_EQ(sync::jcs(diagnostics["cycles"][0]["nodes"]), sync::jcs(list({"a", "b", "c"})));
}

TEST(door_import_subgraph_lands_a_loop_and_names_it) {
  DoorHarness h;
  chain(h);
  Json::Value args(Json::objectValue);
  args["nodes"] = Json::Value(Json::arrayValue);
  Json::Value looped = node("a", "A");
  looped["prerequisites"] = list({"c"});
  args["nodes"].append(looped);
  const ToolResult grafted = h.call("import_subgraph", args);
  REQUIRE(!grafted.isError);
  const Json::Value receipt = body(grafted);
  CHECK_EQ(receipt["imported"].asBool(), true);
  CHECK_EQ(receipt["diagnosticsClean"].asBool(), false);
  REQUIRE_EQ(receipt["introducedDiagnostics"].size(), 1u);
  CHECK_EQ(receipt["introducedDiagnostics"][0].asString(), std::string("cycle among \"a\", \"b\", \"c\""));
}

TEST(door_delete_node_clears_the_callers_marks_and_prunes_the_links_it_names) {
  DoorHarness h;
  chain(h);
  REQUIRE(!h.call("update_nodes", asUpdate(mark("b", "complete"))).isError);
  Json::Value args(Json::objectValue);
  args["nodeId"] = "b";
  args["prune"] = true;
  const ToolResult deleted = h.call("delete_node", args);
  REQUIRE(!deleted.isError);
  const Json::Value receipt = body(deleted);
  CHECK_EQ(receipt["id"].asString(), std::string("b"));
  CHECK_EQ(receipt["pruned"]["edges"].asInt(), 2);
  CHECK_EQ(receipt["pruned"]["progress"].asInt(), 1);
  CHECK_EQ(sync::jcs(body(h.call("get_progress", kNoArgs))["completed"]), sync::jcs(Json::Value(Json::arrayValue)));

  Json::Value revive = step("b", "B");
  REQUIRE(!h.call("create_node", revive).isError);
  CHECK_EQ(sync::jcs(body(h.call("get_progress", kNoArgs))["completed"]), sync::jcs(Json::Value(Json::arrayValue)));
}

TEST(door_a_step_follows_through_a_deleted_step_without_a_prune) {
  DoorHarness h;
  chain(h);
  Json::Value args(Json::objectValue);
  args["nodeId"] = "b";
  const ToolResult deleted = h.call("delete_node", args);
  REQUIRE(!deleted.isError);
  CHECK_EQ(body(deleted)["diagnosticsClean"].asBool(), true);
  CHECK_EQ(sync::jcs(body(deleted)["introducedDiagnostics"]), sync::jcs(Json::Value(Json::arrayValue)));
  CHECK_EQ(sync::jcs(body(h.call("get_diagnostics", kNoArgs))["dangling"]), sync::jcs(Json::Value(Json::arrayValue)));
  Json::Value read(Json::objectValue);
  read["nodeIds"] = list({"c"});
  read["fields"] = fields({"id", "prerequisites", "state"});
  const Json::Value nodes = body(h.call("get_nodes", read))["nodes"];
  REQUIRE_EQ(nodes.size(), 1u);
  CHECK_EQ(sync::jcs(nodes[0]["prerequisites"]), sync::jcs(list({"a"})));
  CHECK_EQ(nodes[0]["state"].asString(), std::string("locked"));
}

TEST(door_delete_node_refuses_a_step_that_owns_a_subtree_its_branches_do_not_name) {
  DoorHarness h;
  chain(h);
  const Json::Value made = body(h.call("create_subtree", with("nodeId", "b")));
  const std::string subtree = made["subtree"]["id"].asString();
  const Seq before = h.seqOf(h.tree);

  const ToolResult refused = h.call("delete_node", with("nodeId", "b"));
  CHECK(refused.isError);
  CHECK_EQ(refused.outcomeCode, std::string("branch-unconfirmed"));
  CHECK_EQ(message(refused), "delete_node: step \"b\" owns the subtree \"" + subtree +
                                 "\", holding 0 steps. Deleting a step that owns a subtree hides that subtree and "
                                 "everything under it until the step is revived; pass branches: [\"" + subtree +
                                 "\"] to take them with their steps. Nothing was deleted.");
  CHECK_EQ(h.seqOf(h.tree), before);

  Json::Value confirmed = with("nodeId", "b");
  confirmed["branches"] = list({subtree.c_str()});
  REQUIRE(!h.call("delete_node", confirmed).isError);
  Json::Value inside(Json::objectValue);
  inside["treeId"] = subtree;
  const ToolResult hidden = h.call("get_tree", inside);
  CHECK(hidden.isError);
  CHECK_EQ(message(hidden), "get_tree: no such tree \"" + subtree + "\"");
}

// A step's pointer lives in its owner's overlay, apart from the step, so a step an import brings back from a delete opens
// the tree it opened before, as it keeps its links: the import sends no `opens` and writes none.
TEST(door_a_step_an_import_brings_back_keeps_the_pointer_its_overlay_holds) {
  DoorHarness h;
  const std::string other = h.plant(h.caller, "Other");
  Json::Value pointing = step("a", "A");
  pointing["opens"] = other;
  REQUIRE(!h.call("create_node", pointing).isError);
  REQUIRE(!h.call("delete_node", with("nodeId", "a")).isError);

  REQUIRE(!h.call("import_subgraph", parse(R"({"nodes":[{"id":"a","label":"A back"}]})")).isError);

  Json::Value read(Json::objectValue);
  read["fields"] = fields({"id", "label", "opens"});
  const Json::Value nodes = body(h.call("get_tree", read))["tree"]["nodes"];
  REQUIRE_EQ(nodes.size(), 1u);
  CHECK_EQ(nodes[0]["label"].asString(), std::string("A back"));
  CHECK_EQ(nodes[0]["opens"]["treeId"].asString(), other);
}

TEST(door_another_persons_roadmap_is_absent_to_its_writes) {
  DoorHarness h;
  chain(h);
  const Seq before = h.seqOf(h.tree);
  const ToolResult refused = h.as(h.reader, "create_node", step("x", "X"));
  CHECK(refused.isError);
  CHECK_EQ(message(refused), "create_node: no such tree \"" + h.tree + "\"");
  CHECK_EQ(h.seqOf(h.tree), before);
}

TEST(door_delete_tree_takes_the_steps_of_the_owners_other_roadmaps_that_open_it) {
  DoorHarness h;
  const std::string other = h.plant(h.caller, "Other");
  Json::Value opener = step("to-other", "Other");
  opener["opens"] = other;
  REQUIRE(!h.call("create_node", opener).isError);
  Json::Value args(Json::objectValue);
  args["treeId"] = other;
  const ToolResult removed = h.call("delete_tree", args);
  REQUIRE(!removed.isError);
  const Json::Value receipt = body(removed);
  CHECK_EQ(receipt["deleted"].asBool(), true);
  REQUIRE_EQ(receipt["removed"].size(), 1u);
  CHECK_EQ(receipt["removed"][0]["treeId"].asString(), h.tree);
  CHECK_EQ(sync::jcs(receipt["removed"][0]["nodeIds"]), sync::jcs(list({"to-other"})));
  CHECK_EQ(body(h.call("get_tree", kNoArgs))["count"].asUInt64(), 0u);
}

TEST(door_fork_copies_a_branch_under_new_ids_clears_status_and_keeps_only_the_owners_pointers) {
  DoorHarness h;
  chain(h);
  REQUIRE(!h.call("update_tree", with("guide", "Work it top down.")).isError);
  Json::Value seeded(Json::objectValue);
  seeded["nodes"] = Json::Value(Json::arrayValue);
  Json::Value done = node("a", "A");
  done["seedStatus"] = "complete";
  seeded["nodes"].append(done);
  REQUIRE(!h.call("import_subgraph", seeded).isError);
  const std::string subtree = body(h.call("create_subtree", with("nodeId", "c")))["subtree"]["id"].asString();
  Json::Value inside = step("deep", "Deep");
  inside["treeId"] = subtree;
  REQUIRE(!h.call("create_node", inside).isError);
  const std::string other = h.plant(h.caller, "Other");
  REQUIRE(!h.call("update_nodes", [&] {
    Json::Value row = with("nodeId", "a");
    row["opens"] = other;
    return asUpdate(row);
  }()).isError);

  DoorForks forks(h.door, h.tokens);
  const TreeForks::Result mine = forks.fork(TreeId{h.tree}, "", "", h.caller, std::nullopt);
  REQUIRE(mine.outcome == TreeForks::Outcome::forked);
  CHECK(mine.data.id.str() != h.tree);
  Json::Value copied(Json::objectValue);
  copied["treeId"] = mine.data.id.str();
  copied["fields"] = fields({"id", "seedStatus", "opens", "subtree"});
  const Json::Value copy = body(h.call("get_tree", copied))["tree"];
  CHECK_EQ(copy["guide"]["yours"].asBool(), true);
  REQUIRE_EQ(copy["nodes"].size(), 3u);
  CHECK(!copy["nodes"][0].isMember("seedStatus"));
  CHECK_EQ(copy["nodes"][0]["opens"]["treeId"].asString(), other);
  const std::string subtreeCopy = copy["nodes"][2]["subtree"]["id"].asString();
  CHECK(!subtreeCopy.empty() && subtreeCopy != subtree);
  Json::Value deep(Json::objectValue);
  deep["treeId"] = subtreeCopy;
  const Json::Value below = body(h.call("get_tree", deep))["tree"];
  CHECK_EQ(below["parent"]["tree"].asString(), mine.data.id.str());
  REQUIRE_EQ(below["nodes"].size(), 1u);
  CHECK_EQ(below["nodes"][0]["id"].asString(), std::string("deep"));

  CHECK(forks.fork(TreeId{h.tree}, "", "", h.reader, std::nullopt).outcome == TreeForks::Outcome::noSource);
  publish(h, h.tree);
  const TreeForks::Result theirs = forks.fork(TreeId{h.tree}, "", "", h.reader, std::nullopt);
  REQUIRE(theirs.outcome == TreeForks::Outcome::forked);
  Json::Value read(Json::objectValue);
  read["treeId"] = theirs.data.id.str();
  read["fields"] = fields({"id", "opens"});
  const Json::Value forked = body(h.as(h.reader, "get_tree", read))["tree"];
  CHECK_EQ(forked["guide"]["text"].asString(), std::string("Work it top down."));
  CHECK_EQ(forked["guide"]["yours"].asBool(), false);
  REQUIRE_EQ(forked["nodes"].size(), 3u);
  CHECK(!forked["nodes"][0].isMember("opens"));
  const TreeForks::Result alone = forks.fork(TreeId{subtree}, "", "", h.caller, std::nullopt);
  REQUIRE(alone.outcome == TreeForks::Outcome::notARoot);
  CHECK_EQ(alone.notARoot->owningStep.step.str(), std::string("c"));
}

namespace {

// The door's tools over the same engine as `h`, on a store that fails the call's `k`-th stored admit as a lost
// connection would: what the call admitted before it stays, and the call stays running under its requestId.
struct CutShort {
  sync::fake::FaultingStore store;
  roadmap::RoadmapDoor door;
  RoadmapDoorTools tools;

  CutShort(DoorHarness& h, int k)
      : store(h.world.store(), {{}, {{k, sync::FaultClass::transient}}}),
        door(h.world.catalog(), store, h.world.feed, h.world.clock(), h.clock, h.world.failures),
        tools(door, h.tokens, h.clock, "https://app.example") {}
};

Json::Value opensOf(DoorHarness& h, const char* step) {
  Json::Value read(Json::objectValue);
  read["nodeIds"] = list({step});
  read["fields"] = list({"id", "opens"});
  return body(h.call("get_nodes", read))["nodes"][0]["opens"];
}

std::size_t marksIn(DoorHarness& h, const UserId& who) {
  return h.door.read([&](const roadmap::RoadmapRows& rows) { return rows.tree(h.tree, who).marks.size(); });
}

// The steps `ids` of `tree` as its owner reads them: each one's id and `fields`.
Json::Value stepsOf(DoorHarness& h, const std::string& tree, std::vector<const char*> ids, std::vector<const char*> fields) {
  Json::Value read(Json::objectValue);
  read["treeId"] = tree;
  read["nodeIds"] = list(ids);
  read["fields"] = list(fields);
  return body(h.call("get_nodes", read))["nodes"];
}

Json::Value opening(const std::string& tree, const char* title, const char* state) {
  Json::Value opens(Json::objectValue);
  opens["treeId"] = tree;
  opens["title"] = title;
  opens["state"] = state;
  return opens;
}

// A roadmap of the caller's whose record is written and whose meta is not yet, as a creation under way leaves it.
std::string unfinished(DoorHarness& h) {
  const std::string id = "t_ffffffffffff00cc";
  h.door.run(h.caller, std::nullopt, "test.create", Json::Value(), [&](roadmap::RoadmapDoor::Call& call) {
    Json::Value deltas(Json::arrayValue);
    deltas.append(roadmap::Written{.type = "tree", .id = Json::Value(id), .life = sync::LifeState::alive, .derived = true}.json());
    return call.admit(roadmap::intentIn("self/roadmap", deltas));
  });
  return id;
}

}

// A roadmap opened from many places: a standing subtree of the caller's is opened by a step of the roadmap above it, by
// another, and by a node another roadmap imports, each written after a dry run that writes nothing. Each reads it back,
// none dangles, and each completes when the subtree does, unlocking what follows it.
TEST(door_a_pointer_opens_a_standing_subtree_of_the_callers_from_any_roadmap_and_completes_with_it) {
  DoorHarness h;
  chain(h);
  const std::string subtree = body(h.call("create_subtree", with("nodeId", "c")))["subtree"]["id"].asString();
  Json::Value deep = step("deep", "Deep");
  deep["treeId"] = subtree;
  REQUIRE(!h.call("create_node", deep).isError);
  const std::string other = h.plant(h.caller, "Other");

  Json::Value created = step("x", "X");
  created["opens"] = subtree;
  REQUIRE(!h.call("create_node", created).isError);
  Json::Value row = with("nodeId", "a");
  row["opens"] = subtree;
  Json::Value preview = asUpdate(row);
  preview["dryRun"] = true;
  REQUIRE(!h.call("update_nodes", preview).isError);
  CHECK(opensOf(h, "a").isNull());
  REQUIRE(!h.call("update_nodes", asUpdate(row)).isError);
  Json::Value grafted = parse(R"({"nodes":[{"id":"y","label":"Y","color":"terracotta"}]})");
  grafted["treeId"] = other;
  grafted["nodes"][0]["opens"] = subtree;
  Json::Value dry = grafted;
  dry["dryRun"] = true;
  REQUIRE(!h.call("import_subgraph", dry).isError);
  CHECK_EQ(body(h.call("get_tree", with("treeId", other.c_str())))["count"].asUInt64(), 0u);
  REQUIRE(!h.call("import_subgraph", grafted).isError);

  const auto expected = [&](const char* state, const char* a, const char* b, const char* c, const char* x) {
    Json::Value steps(Json::arrayValue);
    for (const auto& [id, held, opens] : {std::tuple{"a", a, true}, std::tuple{"b", b, false}, std::tuple{"c", c, true},
                                          std::tuple{"x", x, true}}) {
      Json::Value one(Json::objectValue);
      one["id"] = id;
      one["state"] = held;
      if (opens) one["opens"] = opening(subtree, "C", state);
      steps.append(one);
    }
    return steps;
  };
  CHECK_EQ(stepsOf(h, h.tree, {"a", "b", "c", "x"}, {"id", "opens", "state"}),
           expected("open", "available", "locked", "locked", "available"));
  const Json::Value diagnostics = body(h.call("get_diagnostics", kNoArgs));
  CHECK_EQ(diagnostics["danglingPointers"], Json::Value(Json::arrayValue));
  CHECK_EQ(diagnostics["treeLoops"], Json::Value(Json::arrayValue));

  Json::Value done = asUpdate(mark("deep", "complete"));
  done["treeId"] = subtree;
  REQUIRE(!h.call("update_nodes", done).isError);
  CHECK_EQ(stepsOf(h, h.tree, {"a", "b", "c", "x"}, {"id", "opens", "state"}),
           expected("complete", "complete", "available", "complete", "complete"));
  Json::Value y(Json::objectValue);
  y["id"] = "y";
  y["opens"] = opening(subtree, "C", "complete");
  y["state"] = "complete";
  Json::Value elsewhere(Json::arrayValue);
  elsewhere.append(y);
  CHECK_EQ(stepsOf(h, other, {"y"}, {"id", "opens", "state"}), elsewhere);
}

// Only a roadmap of the caller's that stands is opened: a hidden subtree, a root whose creation is under way, a deleted
// roadmap and another person's are refused in one sentence that confirms no id, on every tool and every dry run, and
// nothing is written.
TEST(door_a_pointer_at_a_roadmap_that_does_not_stand_as_the_callers_is_refused_whole) {
  DoorHarness h;
  chain(h);
  const std::string hidden = body(h.call("create_subtree", with("nodeId", "b")))["subtree"]["id"].asString();
  Json::Value hide = with("nodeId", "b");
  hide["branches"] = list({hidden.c_str()});
  REQUIRE(!h.call("delete_node", hide).isError);
  const std::string deleted = h.plant(h.caller, "Deleted");
  REQUIRE(!h.call("delete_tree", with("treeId", deleted.c_str())).isError);
  const std::string theirs = h.plant(h.reader, "Theirs");
  const std::string creating = unfinished(h);
  const Seq before = h.seqOf(h.tree);

  for (const std::string& target : {hidden, creating, deleted, theirs}) {
    Json::Value created = step("x", "X");
    created["opens"] = target;
    const ToolResult refused = h.call("create_node", created);
    CHECK(refused.isError);
    CHECK_EQ(refused.outcomeCode, std::string("opens-not-yours"));
    CHECK_EQ(message(refused), "create_node: opens names \"" + target +
                                   "\", which is not a tree of yours — a node opens only a tree you own, top-level or a "
                                   "subtree: list_trees lists the top-level ones and get_tree the subtrees under each, "
                                   "and someone else's tree is copied into one of yours first, with create_tree then "
                                   "import_subgraph");
    Json::Value row = with("nodeId", "a");
    row["opens"] = target;
    for (const bool dryRun : {true, false}) {
      Json::Value patched = asUpdate(row);
      patched["dryRun"] = dryRun;
      CHECK_EQ(h.call("update_nodes", patched).outcomeCode, std::string("opens-not-yours"));
      Json::Value grafted = parse(R"({"nodes":[{"id":"y","label":"Y","color":"terracotta"}]})");
      grafted["nodes"][0]["opens"] = target;
      grafted["dryRun"] = dryRun;
      CHECK_EQ(h.call("import_subgraph", grafted).outcomeCode, std::string("opens-not-yours"));
    }
  }
  CHECK_EQ(h.seqOf(h.tree), before);
  CHECK(opensOf(h, "a").isNull());
  CHECK_EQ(body(h.call("get_tree", kNoArgs))["count"].asUInt64(), 2u);
}

namespace {

// A store that keeps the scopes the door reads.
class ReadScopesStore final : public sync::fake::ForwardingStore {
public:
  using ForwardingStore::ForwardingStore;

  std::map<sync::ScopeKey, sync::ScopeRow> scopes(sync::SyncTxn& txn, const std::set<sync::ScopeKey>& keys) override {
    read.insert(keys.begin(), keys.end());
    return ForwardingStore::scopes(txn, keys);
  }
  std::optional<sync::ScopeRow> lockScope(sync::SyncTxn& txn, const sync::ScopeLock& lock) override {
    read.insert(lock.scope());
    return ForwardingStore::lockScope(txn, lock);
  }

  std::set<sync::ScopeKey> read;
};

}

// A pointer at a roadmap the caller's account does not hold is refused before the door reads a row of it, and one at a
// roadmap of the caller's is judged on that roadmap's rows.
TEST(door_a_pointer_at_another_persons_roadmap_is_refused_before_any_of_its_rows_is_read) {
  DoorHarness h;
  const std::string theirs = h.plant(h.reader, "Theirs");
  const std::string mine = h.plant(h.caller, "Mine");
  ReadScopesStore store(h.world.store());
  roadmap::RoadmapDoor door(h.world.catalog(), store, h.world.feed, h.world.clock(), h.clock, h.world.failures);
  RoadmapDoorTools tools(door, h.tokens, h.clock, "https://app.example");

  Json::Value refused = step("x", "X");
  refused["treeId"] = h.tree;
  refused["opens"] = theirs;
  CHECK_EQ(tools.callTool("create_node", refused, h.actor).outcomeCode, std::string("opens-not-yours"));
  CHECK(!store.read.contains(sync::ScopeKey::tree(theirs)));

  Json::Value opened = step("y", "Y");
  opened["treeId"] = h.tree;
  opened["opens"] = mine;
  CHECK(!tools.callTool("create_node", opened, h.actor).isError);
  CHECK(store.read.contains(sync::ScopeKey::tree(mine)));
}

// A pointer is diagnosed where it stands: one inside a subtree at the roadmap above it closes a loop, which lands and is
// read from both ends; one at a subtree that no longer stands dangles; and one at another person's roadmap, which a
// device may write, is in neither list, as the caller's account does not hold that roadmap.
TEST(door_get_diagnostics_reads_a_loop_through_a_subtree_and_a_pointer_at_a_hidden_one_dangling) {
  DoorHarness h;
  chain(h);
  const std::string standing = body(h.call("create_subtree", with("nodeId", "c")))["subtree"]["id"].asString();
  Json::Value up = step("up", "Up");
  up["treeId"] = standing;
  up["opens"] = h.tree;
  REQUIRE(!h.call("create_node", up).isError);
  Json::Value inside(Json::objectValue);
  inside["treeId"] = standing;
  const Json::Value looped = body(h.call("get_diagnostics", inside));
  CHECK_EQ(looped["treeLoops"], parse(R"([{"node":"up","path":[{"treeId":")" + h.tree + R"(","title":"Test Roadmap"},
    {"treeId":")" + standing + R"(","title":"C"}]}])"));
  CHECK_EQ(looped["danglingPointers"], Json::Value(Json::arrayValue));

  const std::string hidden = body(h.call("create_subtree", with("nodeId", "b")))["subtree"]["id"].asString();
  Json::Value pointing = step("x", "X");
  pointing["opens"] = hidden;
  REQUIRE(!h.call("create_node", pointing).isError);
  Json::Value hide = with("nodeId", "b");
  hide["branches"] = list({hidden.c_str()});
  REQUIRE(!h.call("delete_node", hide).isError);
  const std::string theirs = h.plant(h.reader, "Theirs");
  h.door.run(h.caller, std::nullopt, "test.point", Json::Value(), [&](roadmap::RoadmapDoor::Call& call) {
    Json::Value fields(Json::objectValue);
    fields["opens"] = theirs;
    Json::Value deltas(Json::arrayValue);
    deltas.append(roadmap::Written{.type = "pointer", .id = Json::Value("a"), .fields = fields, .life = sync::LifeState::alive}.json());
    return call.admit(roadmap::intentIn("self/overlay/" + h.tree, deltas));
  });
  const Json::Value diagnostics = body(h.call("get_diagnostics", kNoArgs));
  CHECK_EQ(diagnostics["danglingPointers"], parse(R"([{"node":"x","treeId":")" + hidden + R"("}])"));
  CHECK_EQ(diagnostics["treeLoops"], parse(R"([{"node":"c","path":[{"treeId":")" + standing + R"(","title":"C"},
    {"treeId":")" + h.tree + R"(","title":"Test Roadmap"}]}])"));
}

// A root's death takes each step of the caller's other roadmaps that opens a subtree under it, and names it; a step
// inside the branch that opens the root goes with the branch and is not named.
TEST(door_delete_tree_takes_the_steps_elsewhere_that_open_a_subtree_under_it_and_names_none_inside_its_branch) {
  DoorHarness h;
  chain(h);
  const std::string subtree = body(h.call("create_subtree", with("nodeId", "c")))["subtree"]["id"].asString();
  Json::Value back = step("back", "Back");
  back["treeId"] = subtree;
  back["opens"] = h.tree;
  REQUIRE(!h.call("create_node", back).isError);
  const std::string other = h.plant(h.caller, "Other");
  Json::Value opener = step("to-sub", "To sub");
  opener["treeId"] = other;
  opener["opens"] = subtree;
  REQUIRE(!h.call("create_node", opener).isError);
  Json::Value stays = step("stays", "Stays");
  stays["treeId"] = other;
  REQUIRE(!h.call("create_node", stays).isError);

  const ToolResult removed = h.call("delete_tree", kNoArgs);
  REQUIRE(!removed.isError);
  CHECK_EQ(body(removed), parse(R"({"deleted":true,"id":")" + h.tree + R"(","branch":{"subtrees":1,"steps":4},
    "removed":[{"treeId":")" + other + R"(","nodeIds":["to-sub"]}]})"));
  Json::Value left(Json::objectValue);
  left["treeId"] = other;
  left["fields"] = list({"id"});
  CHECK_EQ(body(h.call("get_tree", left))["tree"]["nodes"], parse(R"([{"id":"stays"}])"));
}

TEST(door_a_call_cut_short_between_its_tree_and_overlay_writes_makes_exactly_the_rest_when_sent_again) {
  DoorHarness h;
  const std::string other = h.plant(h.caller, "Other");
  Json::Value args = step("opener", "Opener");
  args["treeId"] = h.tree;
  args["opens"] = other;
  args["requestId"] = "req-opener";
  const Seq before = h.seqOf(h.tree);

  CutShort cut(h, 2);
  const ToolResult first = cut.tools.callTool("create_node", args, ToolCaller{h.caller, ToolScope::everything()});
  CHECK(first.isError);
  CHECK_EQ(first.outcomeCode, std::string("busy"));
  CHECK_EQ(h.seqOf(h.tree), before + 1);
  CHECK(opensOf(h, "opener").isNull());

  const ToolResult running = h.call("create_node", args);
  CHECK_EQ(running.outcomeCode, std::string("busy"));
  CHECK(opensOf(h, "opener").isNull());

  h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
  const ToolResult resumed = h.call("create_node", args);
  REQUIRE(!resumed.isError);
  CHECK_EQ(body(resumed)["resumed"].asBool(), true);
  CHECK_EQ(body(resumed)["seq"].asUInt64(), before + 1);
  CHECK_EQ(h.seqOf(h.tree), before + 1);
  CHECK_EQ(opensOf(h, "opener")["treeId"].asString(), other);

  const ToolResult answered = h.call("create_node", args);
  CHECK_EQ(sync::jcs(body(answered)), sync::jcs(body(resumed)));
  CHECK_EQ(h.seqOf(h.tree), before + 1);
}

TEST(door_a_delete_cut_short_after_its_marks_cleared_deletes_the_steps_when_sent_again) {
  DoorHarness h;
  chain(h);
  REQUIRE(!h.call("update_nodes", asUpdate(mark("b", "complete"))).isError);
  Json::Value args = with("nodeId", "b");
  args["treeId"] = h.tree;
  args["requestId"] = "req-delete-b";
  const Seq before = h.seqOf(h.tree);

  CutShort cut(h, 2);
  CHECK_EQ(cut.tools.callTool("delete_node", args, ToolCaller{h.caller, ToolScope::everything()}).outcomeCode, std::string("busy"));
  CHECK_EQ(sync::jcs(body(h.call("get_progress", kNoArgs))["completed"]), sync::jcs(Json::Value(Json::arrayValue)));
  CHECK_EQ(h.seqOf(h.tree), before);

  h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
  const ToolResult resumed = h.call("delete_node", args);
  REQUIRE(!resumed.isError);
  CHECK_EQ(body(resumed)["resumed"].asBool(), true);
  CHECK_EQ(h.seqOf(h.tree), before + 1);
  CHECK_EQ(body(h.call("get_tree", kNoArgs))["count"].asUInt64(), 2u);
}

TEST(door_a_call_the_engine_cannot_take_now_answers_busy_and_writes_nothing) {
  DoorHarness h;
  const Seq before = h.seqOf(h.tree);
  CutShort cut(h, 1);
  Json::Value args = step("a", "A");
  args["treeId"] = h.tree;
  args["requestId"] = "req-busy";
  const ToolResult busy = cut.tools.callTool("create_node", args, ToolCaller{h.caller, ToolScope::everything()});
  CHECK(busy.isError);
  CHECK_EQ(busy.outcomeCode, std::string("busy"));
  CHECK_EQ(message(busy), std::string("create_node: the roadmap is busy just now and nothing was written. Send the same call "
                                      "again in a moment."));
  CHECK_EQ(h.seqOf(h.tree), before);
  REQUIRE(!h.call("create_node", args).isError);
  CHECK_EQ(h.seqOf(h.tree), before + 1);
}

TEST(door_a_readers_marks_on_a_public_roadmap_land_in_their_own_overlay_alone) {
  DoorHarness h;
  chain(h);
  CHECK(h.as(h.reader, "update_nodes", asUpdate(mark("a", "complete"))).isError);
  publish(h, h.tree);
  const ToolResult marked = h.as(h.reader, "update_nodes", asUpdate(mark("a", "complete")));
  REQUIRE(!marked.isError);
  CHECK_EQ(body(marked)["progress"][0]["status"].asString(), std::string("complete"));
  CHECK_EQ(sync::jcs(body(h.as(h.reader, "get_progress", kNoArgs))["completed"]), sync::jcs(list({"a"})));
  CHECK_EQ(sync::jcs(body(h.call("get_progress", kNoArgs))["completed"]), sync::jcs(Json::Value(Json::arrayValue)));
  CHECK_EQ(marksIn(h, h.reader), 1u);
  CHECK_EQ(marksIn(h, h.caller), 0u);
  CHECK(h.as(h.reader, "create_node", step("x", "X")).isError);
}

TEST(door_the_fork_at_sign_up_plants_a_readable_roadmap_in_the_new_account) {
  DoorHarness h;
  chain(h);
  DoorForks forks(h.door, h.tokens);
  ForkSignup signup(forks);
  std::vector<std::optional<std::string>> answers;
  const SignupFork::Planted answered = [&answers](const std::optional<std::string>& copy) { answers.push_back(copy); };
  std::vector<std::string> descriptions;
  const SignupFork::Described described = [&descriptions](const std::optional<ForkDescription>& description) {
    descriptions.push_back(description ? description->title + ", " + description->meta : "none");
  };
  signup.describe(h.tree, described);
  signup.plant(h.tree, h.reader, answered);
  REQUIRE_EQ(answers.size(), std::size_t{1});
  CHECK(!answers[0].has_value());
  publish(h, h.tree);
  signup.describe(h.tree, described);
  CHECK_EQ(descriptions, (std::vector<std::string>{"none", "Test Roadmap, 3 steps"}));
  signup.plant(h.tree, h.reader, answered);
  signup.plant(h.tree, h.reader, answered);
  REQUIRE_EQ(answers.size(), std::size_t{3});
  const std::optional<std::string> planted = answers[1];
  REQUIRE(planted.has_value());
  CHECK(*planted != h.tree);
  CHECK(answers[2] == planted);
  Json::Value read(Json::objectValue);
  read["treeId"] = *planted;
  const Json::Value copy = body(h.as(h.reader, "get_tree", read));
  CHECK_EQ(copy["count"].asUInt64(), 3u);
  CHECK_EQ(copy["tree"]["title"].asString(), std::string("Test Roadmap"));
  CHECK(h.call("get_tree", read).isError);
}

namespace {

// A roadmap a fork copies whole: the chain a → b → c, a subtree under c holding one step, and a's pointer at another
// roadmap of the owner's.
void branchy(DoorHarness& h) {
  chain(h);
  const std::string subtree = body(h.call("create_subtree", with("nodeId", "c")))["subtree"]["id"].asString();
  Json::Value deep = step("deep", "Deep");
  deep["treeId"] = subtree;
  REQUIRE(!h.call("create_node", deep).isError);
  const std::string other = h.plant(h.caller, "Other");
  Json::Value opener = with("nodeId", "a");
  opener["opens"] = other;
  REQUIRE(!h.call("update_nodes", asUpdate(opener)).isError);
}

std::size_t listed(DoorHarness& h) { return body(h.call("list_trees", kNoArgs))["trees"].size(); }

// How many admits a call made under its request key: the parts the store keeps for it.
std::size_t partsOf(DoorHarness& h, const std::string& key) {
  std::size_t parts = 0;
  for (const auto& [id, row] : h.world.db().requests)
    if (id.second.starts_with(key + "#")) ++parts;
  return parts;
}

// The copy a fork answered, read back whole as its owner reads it: its steps, and the steps of the subtree under c.
void readsWhole(DoorHarness& h, const std::string& copy) {
  Json::Value read(Json::objectValue);
  read["treeId"] = copy;
  read["fields"] = list({"id", "subtree"});
  const Json::Value tree = body(h.call("get_tree", read));
  REQUIRE_EQ(tree["count"].asUInt64(), 3u);
  Json::Value below(Json::objectValue);
  below["treeId"] = tree["tree"]["nodes"][2]["subtree"]["id"];
  CHECK_EQ(body(h.call("get_tree", below))["count"].asUInt64(), 1u);
}

}

// In the owner's own fork a pointer at a roadmap of the forked branch opens that roadmap's copy, in the copy and in the
// fork's answer, and a pointer at any other roadmap opens what it opened.
TEST(door_the_owners_fork_opens_the_copy_of_a_roadmap_of_its_branch_and_any_other_as_the_source_did) {
  DoorHarness h;
  branchy(h);
  const std::string other = opensOf(h, "a")["treeId"].asString();
  const std::string subtree = opensOf(h, "c")["treeId"].asString();
  Json::Value row = with("nodeId", "b");
  row["opens"] = subtree;
  REQUIRE(!h.call("update_nodes", asUpdate(row)).isError);

  const TreeForks::Result mine = DoorForks(h.door, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, std::nullopt);
  REQUIRE(mine.outcome == TreeForks::Outcome::forked);
  const std::string copy = mine.data.id.str();
  const std::string subtreeCopy = stepsOf(h, copy, {"c"}, {"id", "subtree"})[0]["subtree"]["id"].asString();
  CHECK(subtreeCopy != subtree);
  Json::Value expected(Json::arrayValue);
  for (const auto& [id, opens, title] : {std::tuple{"a", other, "Other"}, std::tuple{"b", subtreeCopy, "C"},
                                         std::tuple{"c", subtreeCopy, "C"}}) {
    Json::Value one(Json::objectValue);
    one["id"] = id;
    one["opens"] = opening(opens, title, "open");
    expected.append(one);
  }
  CHECK_EQ(stepsOf(h, copy, {"a", "b", "c"}, {"id", "opens"}), expected);
  REQUIRE_EQ(mine.data.nodes.size(), 3u);
  CHECK_EQ(mine.data.nodes[0].opens.str(), other);
  CHECK_EQ(mine.data.nodes[1].opens.str(), subtreeCopy);
}

TEST(door_a_fork_cut_short_after_its_record_is_listed_nowhere_and_its_resend_finishes_the_same_copy) {
  DoorHarness h;
  branchy(h);
  const std::size_t roots = listed(h);
  CutShort cut(h, 2);
  CHECK(DoorForks(cut.door, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, "fork-once").outcome == TreeForks::Outcome::busy);
  CHECK_EQ(listed(h), roots);

  h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
  DoorForks forks(h.door, h.tokens);
  const TreeForks::Result finished = forks.fork(TreeId{h.tree}, "", "", h.caller, "fork-once");
  REQUIRE(finished.outcome == TreeForks::Outcome::forked);
  readsWhole(h, finished.data.id.str());
  CHECK_EQ(listed(h), roots + 1);

  const TreeForks::Result again = forks.fork(TreeId{h.tree}, "", "", h.caller, "fork-once");
  REQUIRE(again.outcome == TreeForks::Outcome::forked);
  CHECK_EQ(again.data.id, finished.data.id);
  CHECK_EQ(listed(h), roots + 1);
  CHECK(forks.fork(TreeId{h.tree}, "", "Another name", h.caller, "fork-once").outcome == TreeForks::Outcome::requestConflict);
}

TEST(door_a_fork_cut_short_before_its_last_write_is_listed_nowhere_until_its_resend) {
  DoorHarness reference;
  branchy(reference);
  REQUIRE(DoorForks(reference.door, reference.tokens).fork(TreeId{reference.tree}, "", "", reference.caller, "measured").outcome ==
          TreeForks::Outcome::forked);
  const int last = static_cast<int>(partsOf(reference, "measured"));
  REQUIRE(last > 2);

  DoorHarness h;
  branchy(h);
  const std::size_t roots = listed(h);
  CutShort cut(h, last);
  CHECK(DoorForks(cut.door, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, "fork-late").outcome == TreeForks::Outcome::busy);
  CHECK_EQ(listed(h), roots);

  h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
  const TreeForks::Result finished = DoorForks(h.door, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, "fork-late");
  REQUIRE(finished.outcome == TreeForks::Outcome::forked);
  readsWhole(h, finished.data.id.str());
  CHECK_EQ(listed(h), roots + 1);
}

namespace {

// The life of `step` in `tree` as the engine holds it: alive, dead, or missing where the roadmap holds no such step.
std::string lifeOf(DoorHarness& h, const std::string& tree, const std::string& step) {
  return h.door.read([&](const roadmap::RoadmapRows& rows) -> std::string {
    for (const sync::Row& node : rows.tree(tree, std::nullopt).nodes)
      if (node.id.column() == step) return node.alive() ? "alive" : "dead";
    return "missing";
  });
}

// What a write line tells of the steps a death took elsewhere: each line carrying `openers_deleted`, as
// `operation severity bucket`.
Json::Value openersCounted(const std::vector<WriteCompletion>& lines) {
  Json::Value counted(Json::arrayValue);
  for (const WriteCompletion& line : lines) {
    if (!line.metadata.contains("openers_deleted")) continue;
    const char* severity = line.severity == WriteSeverity::info ? "info" : line.severity == WriteSeverity::debug ? "debug" : "warn";
    counted.append(line.operation + " " + severity + " " + line.metadata.at("openers_deleted"));
  }
  return counted;
}

}

// A roadmap's death takes every step of the caller's other alive roadmaps that opens it by its pointer, one in a hidden
// subtree included, and names each; a step that owns a subtree opens its own, so a pointer it holds takes it nowhere.
// The request's INFO line, the MCP tool's, counts the steps it took as a bounded label, and so does the admission's.
TEST(door_delete_tree_takes_and_names_a_step_of_a_hidden_subtree_and_spares_a_step_that_owns_one) {
  DoorHarness h;
  chain(h);
  const std::string other = h.plant(h.caller, "Other");
  const std::string hidden = body(h.call("create_subtree", with("nodeId", "b")))["subtree"]["id"].asString();
  Json::Value inside = step("in", "In");
  inside["treeId"] = hidden;
  inside["opens"] = other;
  REQUIRE(!h.call("create_node", inside).isError);
  Json::Value hide = with("nodeId", "b");
  hide["branches"] = list({hidden.c_str()});
  REQUIRE(!h.call("delete_node", hide).isError);
  REQUIRE(!h.call("create_subtree", with("nodeId", "c")).isError);
  h.door.run(h.caller, std::nullopt, "test.point", Json::Value(), [&](roadmap::RoadmapDoor::Call& call) {
    Json::Value fields(Json::objectValue);
    fields["opens"] = other;
    Json::Value deltas(Json::arrayValue);
    deltas.append(roadmap::Written{.type = "pointer", .id = Json::Value("c"), .fields = fields, .life = sync::LifeState::alive}.json());
    return call.admit(roadmap::intentIn("self/overlay/" + h.tree, deltas));
  });

  CompositeToolHost surface(std::vector<ToolModule>{{h.tools, "roadmap"}});
  std::vector<WriteCompletion> lines;
  installWriteSink([&](const WriteCompletion& line) { lines.push_back(line); });
  const ToolResult removed = surface.callTool("roadmap_delete_tree", with("treeId", other.c_str()), h.actor);
  installWriteSink({});
  REQUIRE(!removed.isError);
  CHECK_EQ(body(removed), parse(R"({"deleted":true,"id":")" + other + R"(","branch":{"subtrees":0,"steps":0},
    "removed":[{"treeId":")" + hidden + R"(","nodeIds":["in"]}]})"));
  CHECK_EQ(lifeOf(h, hidden, "in"), std::string("dead"));
  CHECK_EQ(lifeOf(h, h.tree, "c"), std::string("alive"));
  CHECK_EQ(openersCounted(lines), list({"sync.admit debug 1", "mcp.roadmap_delete_tree info 1"}));
}

// A device's delete of a roadmap takes the steps elsewhere that open it, and its push's INFO line counts them, summed
// over the push's intents, as the admission that took each counts its own.
TEST(door_a_push_that_deletes_roadmaps_counts_the_steps_they_took_on_its_line) {
  DoorHarness h;
  const std::string first = h.plant(h.caller, "First");
  const std::string second = h.plant(h.caller, "Second");
  for (const auto& [id, opens] : {std::pair{"a", first}, std::pair{"b", first}, std::pair{"c", second}}) {
    Json::Value opener = step(id, id);
    opener["opens"] = opens;
    REQUIRE(!h.call("create_node", opener).isError);
  }
  const auto death = [&](const std::string& tree) {
    const std::optional<Hlc> born = h.door.read([&](const roadmap::RoadmapRows& rows) { return rows.account(h.caller).tree(tree)->lattice.born; });
    Json::Value delta(Json::objectValue);
    delta["t"] = "tree";
    delta["id"] = tree;
    delta["born"] = toString(*born);
    delta["life"] = Json::Value(Json::arrayValue);
    delta["life"].append("dead");
    delta["life"].append(std::to_string(h.clock.ms) + ":0:r_phone");
    Json::Value deltas(Json::arrayValue);
    deltas.append(delta);
    return roadmap::intentIn("self/roadmap", deltas);
  };

  sync::Admission admission(h.world.catalog(), h.world.store(), h.world.feed, h.world.clock(), h.world.failures);
  std::vector<WriteCompletion> lines;
  installWriteSink([&](const WriteCompletion& line) { lines.push_back(line); });
  {
    WriteObservation push("sync.push", "platform", "sync");
    WriteContext context(push);
    std::uint64_t n = 0;
    for (const std::string& tree : {first, second}) {
      const Json::Value intent = death(tree);
      const sync::AdmitOutcome outcome = admission.admit(sync::ReplicaOrigin{h.caller, "r_phone", ++n, sync::intentDigest(intent)}, intent, h.clock.ms);
      REQUIRE(std::holds_alternative<sync::Admitted>(outcome));
      CHECK_EQ(std::get<sync::Admitted>(outcome).result["s"].asString(), std::string("ok"));
    }
    push.finish();
  }
  installWriteSink({});
  CHECK_EQ(body(h.call("get_tree", kNoArgs))["count"].asUInt64(), 0u);
  CHECK_EQ(openersCounted(lines), list({"sync.admit debug 2-5", "sync.admit debug 1", "sync.push info 2-5"}));
}

// A fork sent again under its request key answers what its first send answered: each pointer at a roadmap of the branch
// opens that roadmap's copy.
TEST(door_a_fork_sent_again_answers_the_copies_its_first_send_opened) {
  DoorHarness h;
  branchy(h);
  const std::string subtree = opensOf(h, "c")["treeId"].asString();
  Json::Value row = with("nodeId", "b");
  row["opens"] = subtree;
  REQUIRE(!h.call("update_nodes", asUpdate(row)).isError);
  DoorForks forks(h.door, h.tokens);
  const TreeForks::Result first = forks.fork(TreeId{h.tree}, "", "", h.caller, "fork-twice");
  REQUIRE(first.outcome == TreeForks::Outcome::forked);
  const std::string subtreeCopy = stepsOf(h, first.data.id.str(), {"c"}, {"id", "subtree"})[0]["subtree"]["id"].asString();
  REQUIRE_EQ(first.data.nodes.size(), 3u);
  CHECK_EQ(first.data.nodes[1].opens.str(), subtreeCopy);

  const TreeForks::Result again = forks.fork(TreeId{h.tree}, "", "", h.caller, "fork-twice");
  REQUIRE(again.outcome == TreeForks::Outcome::forked);
  CHECK_EQ(again.data.id, first.data.id);
  REQUIRE_EQ(again.data.nodes.size(), 3u);
  for (std::size_t index = 0; index < 3; ++index) CHECK_EQ(again.data.nodes[index].opens.str(), first.data.nodes[index].opens.str());
}

// A fork cut short at any admit and sent again after a subtree of its source stopped standing deletes no step of the
// copy: the copy of that subtree dies before any copied pointer could open it, so b, which opens the subtree, stays.
TEST(door_a_fork_resent_after_a_subtree_of_its_source_stopped_standing_keeps_every_step_that_opened_it) {
  DoorHarness reference;
  branchy(reference);
  REQUIRE(DoorForks(reference.door, reference.tokens).fork(TreeId{reference.tree}, "", "", reference.caller, "measured").outcome ==
          TreeForks::Outcome::forked);
  const int last = static_cast<int>(partsOf(reference, "measured"));

  for (int k = 1; k <= last; ++k) {
    DoorHarness h;
    branchy(h);
    const std::string subtree = opensOf(h, "c")["treeId"].asString();
    Json::Value row = with("nodeId", "b");
    row["opens"] = subtree;
    REQUIRE(!h.call("update_nodes", asUpdate(row)).isError);
    CutShort cut(h, k);
    REQUIRE(DoorForks(cut.door, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, "fork-cut").outcome == TreeForks::Outcome::busy);
    Json::Value hide = with("nodeId", "c");
    hide["branches"] = list({subtree.c_str()});
    REQUIRE(!h.call("delete_node", hide).isError);

    h.clock.ms += sync::Limits{}.requestLeaseMs + 1;
    const TreeForks::Result finished = DoorForks(h.door, h.tokens).fork(TreeId{h.tree}, "", "", h.caller, "fork-cut");
    REQUIRE(finished.outcome == TreeForks::Outcome::forked);
    const std::string copy = finished.data.id.str();
    CHECK_EQ(lifeOf(h, copy, "a"), std::string("alive"));
    CHECK_EQ(lifeOf(h, copy, "b"), std::string("alive"));
  }
}

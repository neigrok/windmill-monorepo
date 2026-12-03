#include "products/roadmap/application/DoorForks.h"

#include "test/products/roadmap/adapters/mcp/DoorHarness.h"
#include "test/testing.h"

#include <string>

// The fork through the engine's door, on its own outcomes: an id and a title it is asked for, the conflict of an id a
// roadmap holds, and the refusal of a source that is no root, an absent one and one the caller may not read.
using namespace wm;
using namespace wm::test;

namespace {

// The title get_tree answers for `tree`, read by its owner.
std::string titleOf(DoorHarness& h, const std::string& tree) {
  Json::Value read(Json::objectValue);
  read["treeId"] = tree;
  read["includeGuides"] = false;
  return body(h.call("get_tree", read))["tree"]["title"].asString();
}

}

TEST(door_fork_takes_the_id_and_title_it_is_asked_for_and_answers_conflict_for_an_id_a_roadmap_holds) {
  DoorHarness h;
  REQUIRE(!h.call("create_node", node("a", "A")).isError);
  DoorForks forks(h.door, h.tokens);

  const TreeForks::Result asked = forks.fork(TreeId{h.tree}, "t_00000000000000aa", "My copy", h.caller, std::nullopt);
  REQUIRE(asked.outcome == TreeForks::Outcome::forked);
  CHECK_EQ(asked.data.id.str(), std::string("t_00000000000000aa"));
  CHECK_EQ(asked.data.title, std::string("My copy"));
  CHECK_EQ(titleOf(h, "t_00000000000000aa"), std::string("My copy"));
  REQUIRE_EQ(asked.data.nodes.size(), 1u);
  CHECK_EQ(asked.data.nodes[0].id.str(), std::string("a"));

  const TreeForks::Result untitled = forks.fork(TreeId{h.tree}, "", "", h.caller, std::nullopt);
  REQUIRE(untitled.outcome == TreeForks::Outcome::forked);
  CHECK_EQ(untitled.data.title, std::string("Test Roadmap"));

  CHECK(forks.fork(TreeId{h.tree}, "t_00000000000000aa", "", h.caller, std::nullopt).outcome == TreeForks::Outcome::conflict);
  CHECK(forks.fork(TreeId{h.tree}, h.tree, "", h.caller, std::nullopt).outcome == TreeForks::Outcome::conflict);
  CHECK_EQ(titleOf(h, "t_00000000000000aa"), std::string("My copy"));
}

TEST(door_fork_copies_nothing_from_an_absent_source_or_one_the_caller_may_not_read) {
  DoorHarness h;
  DoorForks forks(h.door, h.tokens);
  const std::size_t listed = body(h.tools.callTool("list_trees", kNoArgs, h.actor))["trees"].size();

  CHECK(forks.fork(TreeId{"t_ffffffffffffffff"}, "", "", h.caller, std::nullopt).outcome == TreeForks::Outcome::noSource);
  CHECK(forks.fork(TreeId{h.tree}, "", "", h.reader, std::nullopt).outcome == TreeForks::Outcome::noSource);
  CHECK_EQ(body(h.tools.callTool("list_trees", kNoArgs, h.actor))["trees"].size(), listed);
  CHECK(body(h.as(h.reader, "list_trees", kNoArgs))["trees"].empty());
}

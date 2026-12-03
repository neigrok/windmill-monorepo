#include "products/roadmap/domain/TreeSummary.h"
#include "test/testing.h"

#include <string>
#include <vector>

using namespace wm;

static NodeId nid(const char* s) { return NodeId{std::string(s)}; }

static NodeSpec spec(const char* id, NodeColor color, std::vector<NodeId> prereqs) {
  NodeSpec node;
  node.id = nid(id);
  node.label = id;
  node.color = color;
  node.prerequisites = std::move(prereqs);
  return node;
}

static TreeData tree(const char* id, std::vector<NodeSpec> nodes) {
  TreeData data;
  data.id = TreeId{std::string(id)};
  data.title = id;
  data.nodes = std::move(nodes);
  return data;
}

TEST(stats_count_total_and_done_clamped_to_present_nodes) {
  TreeData data = tree("t", {spec("a", NodeColor::sky, {}), spec("b", NodeColor::sky, {nid("a")}),
                             spec("c", NodeColor::sky, {nid("b")})});
  Progress progress;
  progress.completed = {nid("a"), nid("b"), nid("ghost")};  // ghost no longer exists

  TreeStats stats = treeStats(data, progress);
  CHECK_EQ(stats.total, 3);
  CHECK_EQ(stats.done, 2);  // ghost is clamped out, so done never exceeds total
}

TEST(dominant_kind_is_the_most_worn_color) {
  TreeData data = tree("t", {spec("a", NodeColor::olive, {}), spec("b", NodeColor::olive, {nid("a")}),
                             spec("c", NodeColor::sky, {nid("b")})});
  TreeStats stats = treeStats(data, Progress{});
  CHECK_EQ(stats.dominantKind, NodeColor::olive);
}

TEST(dominant_kind_breaks_a_tie_to_the_root_color) {
  // one gold, one sky — a tie; the root (no prerequisites) is 'a', so gold wins.
  TreeData data = tree("t", {spec("a", NodeColor::gold, {}), spec("b", NodeColor::sky, {nid("a")})});
  TreeStats stats = treeStats(data, Progress{});
  CHECK_EQ(stats.dominantKind, NodeColor::gold);
}

TEST(dominant_kind_breaks_a_tie_to_the_smallest_id_root_whatever_order_the_steps_arrive_in) {
  // The engine's reads hand the steps over in the roadmap's order, not by id: 'two' first, 'one' the smallest id.
  const TreeData authored = tree("t", {spec("two", NodeColor::terracotta, {}), spec("one", NodeColor::gold, {})});
  CHECK_EQ(treeStats(authored, Progress{}).dominantKind, NodeColor::gold);
  const TreeData followed = tree("t", {spec("b", NodeColor::sky, {}), spec("a", NodeColor::gold, {nid("b")})});
  CHECK_EQ(treeStats(followed, Progress{}).dominantKind, NodeColor::sky);
}

TEST(dominant_kind_of_an_empty_tree_is_absent) {
  TreeStats stats = treeStats(tree("t", {}), Progress{});
  CHECK_EQ(stats.total, 0);
  CHECK_FALSE(stats.dominantKind.has_value());
}

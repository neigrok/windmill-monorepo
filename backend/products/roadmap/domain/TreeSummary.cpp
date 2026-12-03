#include "products/roadmap/domain/TreeSummary.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <map>
#include <utility>

namespace wm {

TreeStats treeStats(const TreeData& tree, const Progress& progress) {
  TreeStats stats;
  stats.total = static_cast<int>(tree.nodes.size());
  for (const NodeSpec& node : tree.nodes)
    if (progress.completed.count(node.id)) ++stats.done;  // clamp to nodes that still exist

  if (tree.nodes.empty()) return stats;

  std::array<int, 6> worn{};  // node colors are a fixed six (domain/Tree.h)
  for (const NodeSpec& node : tree.nodes) ++worn[static_cast<std::size_t>(node.color)];

  auto leader = std::max_element(worn.begin(), worn.end());  // the first hue at the peak count
  if (std::count(worn.begin(), worn.end(), *leader) == 1) {
    stats.dominantKind = static_cast<NodeColor>(std::distance(worn.begin(), leader));
    return stats;
  }

  // A tie for most-worn breaks to the root's color — the smallest-id node with no
  // prerequisites, else the smallest-id node, in whatever order the nodes arrive.
  const auto rootBefore = [](const NodeSpec& a, const NodeSpec& b) {
    return std::pair(!a.prerequisites.empty(), a.id) < std::pair(!b.prerequisites.empty(), b.id);
  };
  stats.dominantKind = std::min_element(tree.nodes.begin(), tree.nodes.end(), rootBefore)->color;
  return stats;
}

std::uint64_t lastActiveAt(std::uint64_t updatedAt, std::uint64_t lastMarkedAt) {
  return std::max(updatedAt, lastMarkedAt);
}

}

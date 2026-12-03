#pragma once

#include "products/roadmap/domain/Ids.h"
#include "products/roadmap/domain/Tree.h"

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

namespace wm {

// A pure projection of a tree + one caller's overlay.
struct TreeStats {
  int total = 0;
  int done = 0;
  std::optional<NodeColor> dominantKind;
};

TreeStats treeStats(const TreeData& tree, const Progress& progress);

// When a tree last moved forward: the later of its last edit and its latest progress mark. Every ordering that means
// "last active" folds the pair here.
std::uint64_t lastActiveAt(std::uint64_t updatedAt, std::uint64_t lastMarkedAt);

// The two timestamps answer different questions — how old the tree is, and how fresh it is.
struct TreeSummary {
  TreeId id;
  std::string title;
  std::uint64_t createdAt = 0;  // epoch ms; the planting time
  std::uint64_t updatedAt = 0;  // epoch ms; lastActiveAt — a structural edit or a progress mark
  TreeStats stats;
};

}

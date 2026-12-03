#pragma once

#include "products/roadmap/domain/Ids.h"

#include <map>
#include <optional>
#include <string>

namespace wm {

// What one node's pointer comes to; a `missing` one names a tree that is not valid and says nothing more.
struct Opening {
  TreeId tree;
  bool missing = false;
  std::string title;
  bool complete = false;
  int done = 0;
  int total = 0;
  bool operator==(const Opening&) const = default;
};

// What a step that owns a subtree says of it to anyone who may read the tree (SPEC.md, Model, Subtrees): the subtree,
// and what it comes to for the owner once the owner's trees are followed, none until then.
struct OwnedSubtree {
  TreeId id;
  std::optional<Opening> opening;
  bool operator==(const OwnedSubtree&) const = default;
};

// The pointers of `after` that `before` does not hold: the nodes an edit made open a tree, or another tree.
inline std::map<NodeId, TreeId> pointersSetSince(const std::map<NodeId, TreeId>& before,
                                                 const std::map<NodeId, TreeId>& after) {
  std::map<NodeId, TreeId> set;
  for (const auto& [node, tree] : after) {
    const auto held = before.find(node);
    if (held == before.end() || held->second != tree) set.emplace(node, tree);
  }
  return set;
}

// The code a mark on a node that holds a valid pointer is refused under; a client branches on it and it never changes.
inline constexpr char kOpensATree[] = "opens-a-tree";

}

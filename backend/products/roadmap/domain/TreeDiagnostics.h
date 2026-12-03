#pragma once

#include "products/roadmap/domain/Ids.h"
#include "products/roadmap/domain/Legend.h"
#include "products/roadmap/domain/LooseGraph.h"
#include "products/roadmap/domain/Tree.h"

#include <algorithm>
#include <cstddef>
#include <span>
#include <string>
#include <vector>

namespace wm {

// The nodes a smell covers: every one counted, the first `cap` named in the order nodes are reported, so a smell stays
// one short line whatever the tree's size.
struct CountedNodes {
  static constexpr std::size_t cap = 10;

  std::size_t count = 0;
  std::vector<NodeId> named;

  void add(const NodeId& node) {
    if (named.size() < cap) named.push_back(node);
    ++count;
  }

  bool operator==(const CountedNodes&) const = default;
};

// Nodes that each lead back to themselves through the others, in id order.
struct Cycle {
  std::vector<NodeId> members;

  // The members a reply names: every one counted and the first ten named, as a smell's nodes are.
  CountedNodes counted() const {
    CountedNodes nodes;
    for (const NodeId& member : members) nodes.add(member);
    return nodes;
  }
};

// What a reply carries of a list of errors: its first `cap` entries, in the list's order, and the count of the rest, as
// the read domain cuts the pointer lists. The assessment itself keeps every entry: an edit's receipt names the
// errors it introduced by comparing the one before it with the one after.
template <typename Entry>
struct Listed {
  static constexpr std::size_t cap = 50;

  std::span<const Entry> first;
  std::size_t omitted = 0;

  explicit Listed(const std::vector<Entry>& all)
      : first(all.data(), std::min(all.size(), cap)), omitted(all.size() - first.size()) {}
};

// One kind of per-node warning — `label-too-long`, `empty-icon`, `high-in-degree` — and the nodes it covers.
struct Smell {
  std::string kind;
  CountedNodes nodes;

  bool operator==(const Smell&) const = default;
};

// A hue present nodes wear that no kind of the legend does, and the nodes wearing it.
struct UnclaimedHue {
  NodeColor hue;
  CountedNodes nodes;

  bool operator==(const UnclaimedHue&) const = default;
};

// How a LooseGraph departs from a valid tree, read beside its legend. Errors (cycles, dangling,
// self-edges) block the SkillTree projection, and every one is held, in an order a reply can state:
// `cycles` by the first member of each, `dangling` and `selfEdges` by `from` and then `to`. Smells
// are warnings, one line each however many nodes they cover: `smells` one per kind some node has, in
// the order above, `unclaimedHues` one per hue no kind wears, and `legendEmpty` in their place for a
// tree with nodes whose legend holds no kind, where every hue would be one. `maskedWork` is nodes
// deleted while a subtree of live children hangs off them, in id order — the delete stands,
// resurrecting the parent re-connects it.
struct TreeDiagnostics {
  std::vector<Cycle> cycles;
  std::vector<Edge> dangling;
  std::vector<Edge> selfEdges;
  std::vector<Smell> smells;
  std::vector<UnclaimedHue> unclaimedHues;  // in hue order
  bool legendEmpty = false;
  std::vector<NodeId> maskedWork;  // tombstoned parents that still have present children

  bool clean() const { return cycles.empty() && dangling.empty() && selfEdges.empty(); }

  static TreeDiagnostics assess(const LooseGraph& graph, const Legend& legend);

  static constexpr std::size_t maxLabel = 256;
  static constexpr std::size_t inDegreeSmell = 4;
};

// One tree on the way from the tree a node opens back to the node's own tree.
struct TreeOnLoop {
  TreeId tree;
  std::string title;
  bool operator==(const TreeOnLoop&) const = default;
};

// A node whose pointer leads back to its own tree, which is why that tree never completes. `path` is a shortest way
// back, the tree the node opens first and the node's own tree last; `pathOmitted` counts the trees a cut path left off.
struct TreeLoop {
  NodeId node;
  std::vector<TreeOnLoop> path;
  std::size_t pathOmitted = 0;
  bool operator==(const TreeLoop&) const = default;
};

// A node whose pointer is not valid, with the pointer as it is stored: such a node is an ordinary node.
struct DanglingPointer {
  NodeId node;
  TreeId tree;
  bool operator==(const DanglingPointer&) const = default;
};

// How one tree's pointers depart from the rule in SPEC.md (Model, Reading), as the read domain finds and caps them
// (read/Reads.h), with the entries past each cap counted beside it.
struct PointerDiagnostics {
  std::vector<TreeLoop> treeLoops;
  std::size_t treeLoopsOmitted = 0;
  std::vector<DanglingPointer> danglingPointers;
  std::size_t danglingPointersOmitted = 0;
  bool operator==(const PointerDiagnostics&) const = default;
};

}

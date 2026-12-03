#pragma once

#include "products/roadmap/domain/Crdt.h"
#include "products/roadmap/domain/GraphState.h"
#include "products/roadmap/domain/Ids.h"
#include "products/roadmap/domain/Legend.h"

#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>

namespace wm {

// A causal frontier: the greatest stamp seen from each actor. Frontiers join by pointwise max.
// Keyed by actor string, so distinct replicas (a tab, a device, the server) never alias.
struct VersionVector {
  std::map<std::string, Hlc> marks;

  void observe(const Hlc& stamp);
  bool covers(const Hlc& stamp) const;
  void join(const VersionVector& other);
  bool operator==(const VersionVector&) const = default;
};

// A partial, stamped slice of a tree's lattice: what one write of a TreeRoom lands. Absent sections, entries and fields
// mean "no information". `title` and `guide` are the tree's own registers, beside its graph and legend. `branches` names
// the subtrees the write knowingly takes with the owning steps it deletes: a confirmation, never a register, never
// joined.
struct Subgraph {
  std::optional<Lww<std::string>> title;
  std::optional<Lww<std::string>> guide;
  GraphState graph;
  LegendState legend;
  std::set<TreeId> branches;
  bool operator==(const Subgraph&) const = default;
};

// Every stamp a full serialized state carries, folded together.
VersionVector frontier(const GraphState& graph, const LegendState& legend);

// What `graph` and `legend` hold beyond `since`: every entry stamped beyond the vector, with already-covered fields
// masked back to "no information".
Subgraph deltaBetween(const GraphState& graph, const LegendState& legend, const VersionVector& since);

}

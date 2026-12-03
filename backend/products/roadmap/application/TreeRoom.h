#pragma once

#include "products/roadmap/domain/Access.h"
#include "products/roadmap/domain/Command.h"
#include "products/roadmap/domain/Crdt.h"
#include "products/roadmap/domain/Ids.h"
#include "products/roadmap/domain/Legend.h"
#include "products/roadmap/domain/LooseGraph.h"
#include "products/roadmap/domain/OpenedTrees.h"
#include "products/roadmap/domain/Subgraph.h"
#include "products/roadmap/domain/Subtree.h"
#include "products/roadmap/domain/Tree.h"
#include "products/roadmap/domain/TreeDiagnostics.h"

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace wm {

// The root's owner and visibility, which every tree under it is read by, and the owning steps under it that are absent.
// A subtree has no access of its own (SPEC.md, Authorization): the door makes the root's from the tree scope's rows
// (roadmap::roomOf), and the room records each owning step as every write lands.
class RootAccess {
public:
  RootAccess(std::optional<UserId> owner, Visibility visibility) : owner_(std::move(owner)), visibility_(visibility) {}
  const std::optional<UserId>& owner() const { return owner_; }
  Visibility visibility() const { return visibility_; }
  // Whether a tree at `path` stands: no owning step on the way is absent.
  bool admits(const std::vector<OwningStep>& path) const;
  // Whether `step`, an owning step under the root, is present.
  void record(const OwningStep& step, bool present);

private:
  std::optional<UserId> owner_;
  Visibility visibility_;
  std::set<OwningStep> absent_;
};

// One tree's state as roadmap's door plans a call in it: built from the tree scope's rows (roadmap::roomOf), the edit
// planned and applied here, and every entry it touched written as the intent's deltas (roadmap::writesOf). It applies
// what it is given and refuses nothing on its own; validity is a separate read model (diagnose()).
class TreeRoom {
public:
  // The HLC actor stamped on every server-minted write.
  static constexpr std::string_view kServerActor{"srv"};

  // `access` is the root's; `root` names it, and is `id` for a root. `path` is the
  // tree's owning steps from the root down, empty for a root, and `subtrees` the subtree each step owns, by step.
  TreeRoom(TreeId id, Lww<std::string> title, Lww<std::string> guide, bool guideInherited, LooseGraph graph,
           Legend legend, Seq head, TreeId root, std::vector<OwningStep> path, std::map<NodeId, TreeId> subtrees,
           std::shared_ptr<RootAccess> access, std::uint64_t createdAt);

  // Why grafting this arrival would breach the tree's caps, or nullopt. Asked against THIS room's live state, not
  // against the arrival alone.
  std::optional<Admission> admit(const Graft& incoming) const { return wm::admit(graph_, incoming); }

  // The owning steps a write would remove without naming their subtrees (wm::unconfirmedBranches), read off this room's
  // live state: a graft's by its tombstones, a deletion's by the steps it names.
  std::vector<UnconfirmedBranch> unconfirmedBranches(const Graft& incoming) const;
  std::vector<UnconfirmedBranch> unconfirmedBranches(const std::vector<NodeId>& deleting,
                                                     const std::set<TreeId>& branches) const;

  // What importTree(incoming) would do beyond the upsert — the edges it keeps, replaces or
  // tombstones — read off this room's live state, changing nothing.
  GraftFootprint footprintOf(const Graft& incoming) const { return wm::footprintOf(graph_, incoming); }
  // The nodes importTree(incoming) would repaint for the kinds it re-hues, read off this room's live state.
  Repaint repaintOf(const Graft& incoming) const { return wm::repaintOf(graph_, legend_, incoming); }
  // Whether importTree(incoming) at `nowMs` would land nothing, read off a copy of the room clock so
  // nothing moves: the preview a dry run answers.
  bool graftLandsNothing(const Graft& incoming, std::uint64_t nowMs) const {
    GraftFrame frame = graftFrame(graph_, legend_, incoming, HlcClock(clock_).tick(nowMs));
    withoutOwnedPointers(frame.graph, subtrees_);
    return frame.landsNothing();
  }
  // Every write path lands no pointer on a step that owns a subtree, so a door answers each pointer that would otherwise
  // have changed the step's register `owns-a-subtree`, and the rest of its write applies. Of the pointers a write sends, each a step and the tree it names, in the order sent: one naming a
  // tree the register does not hold, nor the subtree (wm::refusedPointers).
  std::vector<NodeId> refusedPointers(const std::vector<std::pair<NodeId, TreeId>>& sent) const;
  // Whether `step`, present or deleted, owns a subtree: a pointer it is sent is judged by its register alone
  // (refusedPointers), never by where it leads.
  bool ownsASubtree(const NodeId& step) const { return subtrees_.count(step) > 0; }

  // A node write's kind read off this room's own legend, under the strand the write then takes, so a
  // kind always lands as the hue it wears in the legend the write is applied to. `node` names the node
  // the write lands on, whose held colour beside the kind is an echo; a node being created names none.
  std::variant<std::optional<NodeColor>, KindRefusal> resolveHue(const HueChoice& choice,
                                                                 const std::optional<NodeId>& node,
                                                                 const std::string& path) const {
    return wm::resolveHue(legend_.kinds(), choice, node ? graph_.exportNode(*node) : std::nullopt, path);
  }
  std::variant<Graft, KindRefusal> resolveKinds(Graft incoming) const {
    return wm::resolveKinds(graph_, legend_, std::move(incoming));
  }
  std::variant<Graft, std::string> resolveLinks(Graft incoming) const {
    return wm::resolveLinks(graph_, std::move(incoming));
  }

  // The title and the guide, each set only when sent, stamped from the room clock and landed at one seq, so a call that
  // sets both lands both there; each LWW-merges like any other field write. A call that changes neither takes no seq.
  Seq describe(const std::optional<std::string>& title, const std::optional<std::string>& guide, std::uint64_t nowMs);

  // A server edit, stamped from the room clock and applied at the next seq.
  Seq applyCommand(const Command& command, std::uint64_t nowMs);
  // Several commands as ONE edit: one stamp and one seq, so a reader never sees the tree between them. An empty list is
  // a no-op answering the current head. Admits nothing on its own; deleting an owning step whose subtree `branches` does
  // not name is a fault (std::logic_error), refused before anything lands.
  Seq applyCommands(const std::vector<Command>& commands, std::uint64_t nowMs, const std::set<TreeId>& branches = {});

  // Stamped from the room clock, so a by-id collision is an upsert; the graft's tombstones and
  // replaced edges are removed at that same stamp. An empty `kinds` leaves the legend untouched. A graft that lands
  // nothing takes no seq, dirties nothing, and the answer is nullopt.
  std::optional<Seq> importTree(const Graft& incoming, std::uint64_t nowMs);

  // wm::validate over this room's live state: a malformed or over-cap field, a node edit naming no
  // present node, or a legend rule. Server-driven undo/redo bypasses it.
  std::optional<std::string> validate(const Command& command) const;

  std::variant<NodePatchPlan, std::string, KindRefusal> planNodePatches(const std::vector<NodePatch>& updates) const {
    return wm::planNodePatches(graph_, legend_, updates, subtrees_);
  }
  std::variant<EdgeChangePlan, std::string> planEdgeChanges(const EdgeChanges& changes) const {
    return wm::planEdgeChanges(graph_, changes);
  }
  std::variant<KindUpdatePlan, std::string> planKindUpdate(const KindUpdate& update) const {
    return wm::planKindUpdate(graph_, legend_, update);
  }

  TreeDiagnostics diagnose() const;
  // The tree each present step opens, without the copy of every node snapshot() makes: the subtree it owns, whatever its
  // pointer holds (SPEC.md, Model, Subtrees), else the tree its pointer names (LooseGraph::pointers).
  std::map<NodeId, TreeId> pointers() const;
  // The subtree each present step owns, by step.
  std::map<NodeId, TreeId> subtrees() const;
  // The document: each present node opens the tree pointers() says it does.
  TreeData snapshot() const;
  std::vector<Kind> kinds() const { return legend_.kinds(); }  // the snapshot's legend, without its nodes
  GraphState exportState() const;
  LegendState exportLegend() const;
  // Every entry a write of this room has touched since it was built, as it now stands: what the door writes.
  std::pair<GraphState, LegendState> dirtyState() const;

  bool hasNode(const NodeId& node) const;  // present: created, not tombstoned
  // A present node's label; none for a node the tree does not hold.
  std::optional<std::string> labelOf(const NodeId& node) const;
  // Present edges with either endpoint among `nodes`: what deleting them would leave dangling.
  std::vector<Edge> edgesTouching(const std::vector<NodeId>& nodes) const;
  // An unset stamp means the create-time baseline, never written since.
  const Lww<std::string>& title() const { return title_; }
  const Lww<std::string>& guide() const { return guide_; }
  // A guide a fork copied from someone else's tree, until a guide frame wins over it: its author's
  // words, never the owner's own.
  bool guideInherited() const { return guideInherited_; }
  Seq head() const { return head_; }
  // epoch ms; immutable.
  std::uint64_t createdAt() const { return createdAt_; }

  // The root's, for a tree of any depth. The owner is empty only on a legacy row nobody owns; writes require it.
  const std::optional<UserId>& owner() const { return access_->owner(); }
  Visibility visibility() const { return access_->visibility(); }
  const TreeId& root() const { return root_; }
  // Where the tree hangs: its owning steps from the root down, the step that owns it (none for a root), and how deep it
  // sits. Fixed when the tree is created, so read without the strand.
  const std::vector<OwningStep>& path() const { return path_; }
  std::optional<OwningStep> parent() const {
    if (path_.empty()) return std::nullopt;
    return path_.back();
  }
  int depth() const { return static_cast<int>(path_.size()); }
  // Whether the tree stands: its root stands and every owning step on its path is present, as the root's access holds
  // them.
  bool stands() const { return access_->admits(path_); }
  // The read gate a door asks of a live room: the tree stands and `caller` may read its root.
  bool readableBy(const std::optional<UserId>& caller) const {
    return stands() && canRead(caller, access_->owner(), access_->visibility());
  }

private:
  // The registers of a frame the room stamped itself that take, joined at the next seq: nullopt when none takes.
  std::optional<Seq> land(const Subgraph& frame);
  void markDirty(const GraphState& graph, const LegendState& legend);
  // A write that would remove an owning step `branches` do not name is a door's fault, never a landing.
  void insistConfirmed(const std::vector<NodeId>& removed, const std::set<TreeId>& branches) const;
  // Each owning step's presence, as the graph now holds it, recorded in the root's access.
  void recordOwningSteps();

  TreeId id_;
  Lww<std::string> title_;
  Lww<std::string> guide_;
  bool guideInherited_;
  LooseGraph graph_;
  Legend legend_;
  Seq head_;
  TreeId root_;
  std::vector<OwningStep> path_;
  std::map<NodeId, TreeId> subtrees_;
  std::shared_ptr<RootAccess> access_;
  std::uint64_t createdAt_;
  HlcClock clock_;
  std::set<NodeId> dirtyNodes_;
  std::set<Edge> dirtyEdges_;
  std::set<KindId> dirtyKinds_;
};

}

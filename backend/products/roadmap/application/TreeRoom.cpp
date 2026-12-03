#include "products/roadmap/application/TreeRoom.h"

#include <algorithm>
#include <stdexcept>

namespace wm {

namespace {
// The present nodes `commands` delete, a batch's among them.
std::vector<NodeId> deletedBy(const std::vector<Command>& commands, const LooseGraph& graph) {
  std::vector<NodeId> deleted;
  for (const Command& command : commands) {
    if (const DeleteNode* deletion = std::get_if<DeleteNode>(&command); deletion && graph.hasNode(deletion->id))
      deleted.push_back(deletion->id);
    if (const Batch* batch = std::get_if<Batch>(&command)) {
      const std::vector<NodeId> inner = deletedBy(batch->commands, graph);
      deleted.insert(deleted.end(), inner.begin(), inner.end());
    }
  }
  return deleted;
}

// `commands` with no pointer written on a step of `owned`, the subtree each step owns, a batch's members among them: such
// a step's pointer takes no write (SPEC.md, Model, Legacy pointers).
std::vector<Command> withoutOwnedPointers(std::vector<Command> commands, const std::map<NodeId, TreeId>& owned) {
  for (Command& command : commands) {
    if (CreateNode* created = std::get_if<CreateNode>(&command); created && owned.count(created->id))
      created->opens.reset();
    if (AnnotateNode* annotated = std::get_if<AnnotateNode>(&command); annotated && owned.count(annotated->id))
      annotated->opens.reset();
    if (Batch* batch = std::get_if<Batch>(&command)) batch->commands = withoutOwnedPointers(std::move(batch->commands), owned);
  }
  return commands;
}
}

bool RootAccess::admits(const std::vector<OwningStep>& path) const {
  return std::none_of(path.begin(), path.end(), [this](const OwningStep& step) { return absent_.count(step) > 0; });
}

void RootAccess::record(const OwningStep& step, bool present) {
  if (present) absent_.erase(step);
  else absent_.insert(step);
}

TreeRoom::TreeRoom(TreeId id, Lww<std::string> title, Lww<std::string> guide, bool guideInherited, LooseGraph graph,
                   Legend legend, Seq head, TreeId root, std::vector<OwningStep> path,
                   std::map<NodeId, TreeId> subtrees, std::shared_ptr<RootAccess> access, std::uint64_t createdAt)
    : id_(std::move(id)), title_(std::move(title)), guide_(std::move(guide)), guideInherited_(guideInherited),
      graph_(std::move(graph)), legend_(std::move(legend)), head_(head), root_(std::move(root)), path_(std::move(path)),
      subtrees_(std::move(subtrees)), access_(std::move(access)), createdAt_(createdAt),
      clock_(std::string{kServerActor}) {
  // Fold every stamp the loaded document already carries — the graph frontier and the title and guide
  // registers — so a fresh mint is always ahead of anything stored.
  VersionVector loaded = frontier(graph_.exportState(), legend_.exportState());
  loaded.observe(title_.stamp);
  loaded.observe(guide_.stamp);
  for (const auto& [actor, mark] : loaded.marks) clock_.observe(mark);
  recordOwningSteps();
}

std::optional<Seq> TreeRoom::land(const Subgraph& frame) {
  insistConfirmed(graph_.removedBy(frame.graph), frame.branches);
  const bool titleTook = frame.title && title_.merge(frame.title->value, frame.title->stamp);
  const bool guideTook = frame.guide && frame.guide->stamp > guide_.stamp;
  if (guideTook) {
    guide_ = *frame.guide;
    guideInherited_ = false;  // the guide that won is a write of this tree's, not its source's
  }
  // Each entry cut to the registers that took: a register the room already holds changed nothing and marks no row,
  // and a step that owns a subtree takes no pointer.
  GraphState arriving = frame.graph;
  withoutOwnedPointers(arriving, subtrees_);
  const GraphState graph = graph_.join(arriving);
  const LegendState legend = legend_.join(frame.legend);
  if (!titleTook && !guideTook && graph.empty() && legend.empty()) return std::nullopt;
  markDirty(graph, legend);
  ++head_;
  recordOwningSteps();
  return head_;
}

Seq TreeRoom::describe(const std::optional<std::string>& title, const std::optional<std::string>& guide,
                       std::uint64_t nowMs) {
  Hlc stamp = clock_.tick(nowMs);
  Subgraph frame;
  if (title) frame.title = Lww<std::string>{*title, stamp};
  if (guide) frame.guide = Lww<std::string>{*guide, stamp};
  return land(frame).value_or(head_);
}

Seq TreeRoom::applyCommand(const Command& command, std::uint64_t nowMs) {
  return applyCommands({command}, nowMs);
}

Seq TreeRoom::applyCommands(const std::vector<Command>& commands, std::uint64_t nowMs, const std::set<TreeId>& branches) {
  if (commands.empty()) return head_;  // nothing to apply mints no seq
  insistConfirmed(deletedBy(commands, graph_), branches);
  const std::vector<Command> landing = withoutOwnedPointers(commands, subtrees_);
  Hlc stamp = clock_.tick(nowMs);  // one stamp for the whole edit, as a graft takes one
  VersionVector before = frontier(graph_.exportState(), legend_.exportState());
  for (const Command& command : landing) merge(graph_, legend_, command, stamp);
  ++head_;
  const Subgraph produced = deltaBetween(graph_.exportState(), legend_.exportState(), before);
  markDirty(produced.graph, produced.legend);  // the delta is exactly the write's footprint
  recordOwningSteps();
  return head_;
}

std::optional<Seq> TreeRoom::importTree(const Graft& incoming, std::uint64_t nowMs) {
  Hlc at = clock_.tick(nowMs);  // one dominating stamp for the whole graft: the upsert and every removal
  GraftFrame landed = graftFrame(graph_, legend_, incoming, at);
  withoutOwnedPointers(landed.graph, subtrees_);
  if (landed.landsNothing()) return std::nullopt;
  Subgraph frame;
  frame.graph = std::move(landed.graph);
  frame.legend = std::move(landed.legend);
  frame.branches = incoming.branches;
  return land(frame).value_or(head_);
}

std::optional<std::string> TreeRoom::validate(const Command& command) const {
  return wm::validate(graph_, legend_, command);
}

std::vector<UnconfirmedBranch> TreeRoom::unconfirmedBranches(const Graft& incoming) const {
  return wm::unconfirmedBranches(footprintOf(incoming).tombstonedNodes, subtrees_, incoming.branches);
}

std::vector<UnconfirmedBranch> TreeRoom::unconfirmedBranches(const std::vector<NodeId>& deleting,
                                                             const std::set<TreeId>& branches) const {
  std::vector<NodeId> present;
  for (const NodeId& node : deleting)
    if (graph_.hasNode(node)) present.push_back(node);
  return wm::unconfirmedBranches(present, subtrees_, branches);
}

void TreeRoom::insistConfirmed(const std::vector<NodeId>& removed, const std::set<TreeId>& branches) const {
  if (!wm::unconfirmedBranches(removed, subtrees_, branches).empty())
    throw std::logic_error("a write would remove an owning step whose subtree it does not name");
}

void TreeRoom::recordOwningSteps() {
  for (const auto& [step, subtree] : subtrees_) access_->record(OwningStep{id_, step}, graph_.hasNode(step));
}

void TreeRoom::markDirty(const GraphState& graph, const LegendState& legend) {
  for (const NodeStateEntry& node : graph.nodes) dirtyNodes_.insert(node.id);
  for (const EdgeStateEntry& edge : graph.edges) dirtyEdges_.insert(edge.edge);
  for (const KindStateEntry& kind : legend.kinds) dirtyKinds_.insert(kind.id);
}

std::pair<GraphState, LegendState> TreeRoom::dirtyState() const {
  GraphState graph;
  LegendState legend;
  for (const NodeId& id : dirtyNodes_)
    if (std::optional<NodeStateEntry> entry = graph_.exportNode(id)) graph.nodes.push_back(std::move(*entry));
  for (const Edge& edge : dirtyEdges_)
    if (std::optional<EdgeStateEntry> entry = graph_.exportEdge(edge)) graph.edges.push_back(std::move(*entry));
  for (const KindId& id : dirtyKinds_)
    if (std::optional<KindStateEntry> entry = legend_.exportKind(id)) legend.kinds.push_back(std::move(*entry));
  return {std::move(graph), std::move(legend)};
}

TreeDiagnostics TreeRoom::diagnose() const {
  return TreeDiagnostics::assess(graph_, legend_);
}

std::map<NodeId, TreeId> TreeRoom::subtrees() const {
  std::map<NodeId, TreeId> owned;
  for (const auto& [step, subtree] : subtrees_)
    if (graph_.hasNode(step)) owned.emplace(step, subtree);
  return owned;
}

std::map<NodeId, TreeId> TreeRoom::pointers() const {
  std::map<NodeId, TreeId> opened = graph_.pointers();
  for (const auto& [step, subtree] : subtrees()) opened[step] = subtree;
  return opened;
}

TreeData TreeRoom::snapshot() const {
  TreeData data = graph_.toTreeData(id_, title_.value);
  data.guide = guide_.value;
  data.kinds = legend_.kinds();
  for (NodeSpec& node : data.nodes)
    if (const auto owned = subtrees_.find(node.id); owned != subtrees_.end()) node.opens = owned->second;
  return data;
}

bool TreeRoom::hasNode(const NodeId& node) const {
  return graph_.hasNode(node);
}

std::vector<NodeId> TreeRoom::refusedPointers(const std::vector<std::pair<NodeId, TreeId>>& sent) const {
  std::map<NodeId, TreeId> held;
  for (const auto& [step, subtree] : subtrees_)
    if (const std::optional<NodeStateEntry> entry = graph_.exportNode(step)) held.emplace(step, entry->opens);
  return wm::refusedPointers(sent, subtrees_, held);
}

std::optional<std::string> TreeRoom::labelOf(const NodeId& node) const {
  if (!graph_.hasNode(node)) return std::nullopt;
  return graph_.exportNode(node)->label;
}

std::vector<Edge> TreeRoom::edgesTouching(const std::vector<NodeId>& nodes) const {
  return graph_.edgesTouching(nodes);
}

GraphState TreeRoom::exportState() const {
  return graph_.exportState();
}

LegendState TreeRoom::exportLegend() const {
  return legend_.exportState();
}

}

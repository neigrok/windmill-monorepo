#include "products/roadmap/application/ActivityFeed.h"
#include "products/roadmap/application/TreeRoom.h"
#include "test/products/roadmap/Fakes.h"
#include "test/testing.h"

#include <algorithm>
#include <memory>
#include <stdexcept>

using namespace wm;
using namespace wm::fake;

namespace {

TreeRoom makeRoom() {
  return TreeRoom(tid(), {"Title", {}}, {}, false, LooseGraph{}, Legend{}, 0, tid(), {}, {},
                  std::make_shared<RootAccess>(std::nullopt, Visibility::private_), 0);
}

// The prerequisites the room's document gives `node`.
std::vector<NodeId> prerequisitesOf(const TreeRoom& room, const char* node) {
  for (const NodeSpec& spec : room.snapshot().nodes)
    if (spec.id == nid(node)) return spec.prerequisites;
  return {};
}

Seq apply(TreeRoom& room, Command command, std::uint64_t ms) {
  return room.applyCommand(command, ms);
}

}

TEST(room_applies_a_command_at_the_next_seq) {
  TreeRoom room = makeRoom();

  Seq seq = apply(room, createNode("a"), 1);
  CHECK_EQ(seq, static_cast<Seq>(1));
  CHECK_EQ(room.head(), static_cast<Seq>(1));
  CHECK_EQ(room.snapshot().nodes.size(), 1u);
}

TEST(room_next_stamp_dominates_the_loaded_document_state) {
  LooseGraph loaded;
  Hlc old{8000, 2, "old"};
  loaded.createNode(nid("seed"), "S", "i", NodeColor::sky, old);
  TreeRoom room(tid(), {"T", {}}, {}, false, std::move(loaded), Legend{}, 0, tid(), {}, {},
                std::make_shared<RootAccess>(std::nullopt, Visibility::private_), 0);

  room.applyCommand(RenameNode{nid("seed"), "Seed"}, 10);  // wall clock behind the stored stamp
  const std::optional<NodeStateEntry> renamed = LooseGraph(room.exportState()).exportNode(nid("seed"));
  CHECK(renamed->labelAt > old);  // the constructor folded the loaded document's frontier
  CHECK_EQ(renamed->labelAt.actor, std::string(TreeRoom::kServerActor));
}

TEST(room_never_rejects_and_surfaces_cycle) {
  TreeRoom room = makeRoom();

  apply(room, createNode("a"), 1);
  apply(room, createNode("b"), 2);
  apply(room, AddEdge{nid("a"), nid("b")}, 3);
  Seq closing = apply(room, AddEdge{nid("b"), nid("a")}, 4);

  CHECK_EQ(closing, static_cast<Seq>(4));
  CHECK_EQ(room.head(), static_cast<Seq>(4));

  auto report = room.diagnose();
  CHECK_FALSE(report.clean());
  REQUIRE_EQ(report.cycles.size(), 1u);
  CHECK_EQ(report.cycles[0].members.size(), 2u);
}

// A frame of replica `r_a`'s: the registers given, as its lattice sends a write.
static Subgraph frameOf(const char* frameId, GraphState graph, LegendState legend = {}) {
  Subgraph frame;
  frame.treeId = tid();
  frame.frameId = frameId;
  frame.actor = "r_a";
  frame.graph = std::move(graph);
  frame.legend = std::move(legend);
  return frame;
}

TEST(room_snapshot_carries_the_legend) {
  TreeRoom room = makeRoom();

  apply(room, AddKind{KindId{"sky"}, NodeColor::sky}, 1);
  apply(room, RenameKind{KindId{"sky"}, "Infra"}, 2);

  TreeData snapshot = room.snapshot();
  REQUIRE_EQ(snapshot.kinds.size(), 1u);
  CHECK_EQ(snapshot.kinds[0].id, KindId{"sky"});
  CHECK_EQ(snapshot.kinds[0].hue, NodeColor::sky);
  CHECK_EQ(snapshot.kinds[0].label, std::string("Infra"));
}

TEST(room_validate_speaks_for_the_live_state) {
  TreeRoom room = makeRoom();

  apply(room, AddKind{KindId{"sky"}, NodeColor::sky}, 1);
  CHECK(room.validate(AddKind{KindId{"dupe"}, NodeColor::sky}).has_value());
  CHECK_FALSE(room.validate(AddKind{KindId{"gold"}, NodeColor::gold}).has_value());
  apply(room, CreateNode{nid("a"), "A", "i", NodeColor::sky}, 2);
  CHECK_FALSE(room.validate(RenameNode{nid("a"), "x"}).has_value());
  CHECK_EQ(room.validate(RenameNode{nid("anything"), "x"}),
           std::optional<std::string>("no node in this tree is named \"anything\""));
}

TEST(room_recoloring_a_kind_repaints_nodes) {
  TreeRoom room = makeRoom();

  apply(room, CreateNode{nid("a"), "A", "i", NodeColor::olive}, 1);
  apply(room, AddKind{KindId{"learn"}, NodeColor::olive}, 2);
  apply(room, RecolorKind{KindId{"learn"}, NodeColor::brick}, 3);

  TreeData snapshot = room.snapshot();
  REQUIRE_EQ(snapshot.nodes.size(), 1u);
  CHECK_EQ(snapshot.nodes[0].color, NodeColor::brick);
  CHECK_EQ(snapshot.kinds[0].hue, NodeColor::brick);
}

TEST(room_tracks_exactly_the_entries_its_writes_touched) {
  LooseGraph graph;
  graph.createNode(nid("a"), "A", "", NodeColor::sky, at(1));
  graph.createNode(nid("b"), "B", "", NodeColor::sky, at(2));
  TreeRoom room(tid(), {"Title", {}}, {}, false, graph, Legend{}, 0, tid(), {}, {},
                std::make_shared<RootAccess>(std::nullopt, Visibility::private_), 0);
  CHECK(room.dirtyState().first.nodes.empty());

  apply(room, RenameNode{nid("b"), "B2"}, 3);
  auto [touched, legend] = room.dirtyState();
  REQUIRE_EQ(touched.nodes.size(), 1u);
  CHECK_EQ(touched.nodes[0].id, nid("b"));
  CHECK_EQ(touched.nodes[0].label, std::string("B2"));
  CHECK_EQ(touched.edges.size(), 0u);
  CHECK_EQ(legend.kinds.size(), 0u);

  apply(room, AddEdge{nid("a"), nid("b")}, 4);
  auto [withEdge, legendStill] = room.dirtyState();
  CHECK_EQ(withEdge.nodes.size(), 1u);
  REQUIRE_EQ(withEdge.edges.size(), 1u);
  CHECK_EQ(withEdge.edges[0].edge, (Edge{nid("a"), nid("b")}));
  CHECK_EQ(legendStill.kinds.size(), 0u);
}

TEST(room_applies_a_batch_as_one_edit_under_one_seq) {
  TreeRoom room = makeRoom();
  apply(room, createNode("a"), 1);
  apply(room, createNode("b"), 2);
  apply(room, AddEdge{nid("a"), nid("b")}, 3);

  Seq seq = room.applyCommands(
      {DeleteNode{nid("a")}, DeleteNode{nid("b")}, RemoveEdge{nid("a"), nid("b")}}, 4);
  CHECK_EQ(seq, static_cast<Seq>(4));
  CHECK_EQ(room.head(), static_cast<Seq>(4));
  CHECK_FALSE(room.hasNode(nid("a")));
  CHECK_FALSE(room.hasNode(nid("b")));
  CHECK(room.edgesTouching({nid("a")}).empty());
  CHECK(room.diagnose().clean());
  // One stamp for every member.
  const GraphState state = room.exportState();
  REQUIRE_EQ(state.nodes.size(), 2u);
  CHECK_EQ(state.nodes[0].deletedAt, state.nodes[1].deletedAt);
  REQUIRE_EQ(state.edges.size(), 1u);
  CHECK_EQ(state.edges[0].removedAt, state.nodes[0].deletedAt);
}

TEST(room_edges_touching_reads_the_live_graph) {
  TreeRoom room = makeRoom();
  apply(room, createNode("a"), 1);
  apply(room, createNode("b"), 2);
  apply(room, createNode("c"), 3);
  apply(room, AddEdge{nid("a"), nid("b")}, 4);
  apply(room, AddEdge{nid("b"), nid("c")}, 5);

  CHECK_EQ(room.edgesTouching({nid("b")}), (std::vector<Edge>{Edge{nid("a"), nid("b")}, Edge{nid("b"), nid("c")}}));
  CHECK_EQ(room.edgesTouching({nid("a")}), (std::vector<Edge>{Edge{nid("a"), nid("b")}}));
}

TEST(room_import_tree_lands_the_upsert_the_replacements_and_the_tombstones_at_one_seq) {
  TreeRoom room = makeRoom();
  for (const char* id : {"a", "b", "c", "n"}) apply(room, createNode(id), 1);
  apply(room, AddEdge{nid("a"), nid("n")}, 2);
  apply(room, AddEdge{nid("c"), nid("n")}, 3);
  apply(room, AddEdge{nid("n"), nid("b")}, 4);
  const Seq before = room.head();

  NodeSpec n;
  n.id = nid("n");
  n.label = "N";
  n.prerequisites = {nid("a")};
  Graft graft;
  graft.document.nodes = {n};
  graft.prerequisites = PrerequisiteMode::replace;
  graft.tombstones = {nid("b")};

  const Seq seq = room.importTree(graft, 100).value();
  CHECK_EQ(seq, before + 1);
  CHECK_EQ(room.head(), seq);
  CHECK_EQ(prerequisitesOf(room, "n"), (std::vector<NodeId>{nid("a")}));
  CHECK_FALSE(room.hasNode(nid("b")));
  CHECK(room.diagnose().dangling.empty());

  // Every removal carries the graft's one stamp, later than anything the room held.
  const GraphState state = room.exportState();
  Hlc removal;
  for (const EdgeStateEntry& edge : state.edges) {
    if (edge.edge == Edge{nid("a"), nid("n")}) CHECK_FALSE(edge.removedAt.isSet());
    if (edge.edge == Edge{nid("c"), nid("n")} || edge.edge == Edge{nid("n"), nid("b")}) {
      CHECK(edge.removedAt > edge.addedAt);
      if (removal.isSet()) CHECK_EQ(edge.removedAt, removal);
      removal = edge.removedAt;
    }
  }
  CHECK(removal.isSet());

  // A later merge re-add outranks the removal.
  n.prerequisites = {nid("c")};
  Graft again;
  again.document.nodes = {n};
  room.importTree(again, 200);
  CHECK_EQ(prerequisitesOf(room, "n"), (std::vector<NodeId>{nid("a"), nid("c")}));
}

TEST(room_applies_an_empty_batch_as_a_no_op_that_mints_no_seq) {
  TreeRoom room = makeRoom();
  apply(room, createNode("a"), 1);

  CHECK_EQ(room.applyCommands({}, 2), static_cast<Seq>(1));
  CHECK_EQ(room.head(), static_cast<Seq>(1));
}

// A step that owns a subtree opens it in every projection the room makes, whatever its pointer holds, and under no stamp;
// a step deleted from the tree owns nothing the room tells.
TEST(room_reads_the_subtree_a_step_owns_as_the_tree_it_opens_whatever_its_pointer_holds) {
  LooseGraph graph;
  graph.createNode(nid("sail"), "Sail", "", NodeColor::sky, at(1));
  graph.createNode(nid("rig"), "Rig", "", NodeColor::sky, at(2));
  graph.createNode(nid("gone"), "Gone", "", NodeColor::sky, at(3));
  graph.createNode(nid("idea"), "Idea", "", NodeColor::sky, at(4));
  graph.setOpens(nid("sail"), tid("t_old"), at(5));
  graph.setOpens(nid("idea"), tid("t_other"), at(6));
  graph.deleteNode(nid("gone"), at(7));
  TreeRoom room(tid(), {"Title", {}}, {}, false, graph, Legend{}, 0, tid(), {},
                {{nid("sail"), tid("t_s")}, {nid("gone"), tid("t_g")}},
                std::make_shared<RootAccess>(uid("owner"), Visibility::public_), 0);

  CHECK(room.subtrees() == (std::map<NodeId, TreeId>{{nid("sail"), tid("t_s")}}));
  CHECK(room.pointers() == (std::map<NodeId, TreeId>{{nid("idea"), tid("t_other")}, {nid("sail"), tid("t_s")}}));
  std::map<NodeId, TreeId> opened;
  for (const NodeSpec& node : room.snapshot().nodes) opened.emplace(node.id, node.opens);
  CHECK(opened == (std::map<NodeId, TreeId>{{nid("idea"), tid("t_other")}, {nid("rig"), TreeId{}}, {nid("sail"), tid("t_s")}}));
}

// A deletion of an owning step names its subtree, whatever door it comes through: the room tells each door which steps
// a write would take unnamed — a graft by its tombstones, a deletion by the steps it names — and a write that would land
// one anyway is a fault, refused with nothing landed.
TEST(room_names_the_owning_steps_a_write_would_remove_unconfirmed_and_never_lands_one) {
  LooseGraph graph;
  graph.createNode(nid("sail"), "Sail", "", NodeColor::sky, at(1));
  graph.createNode(nid("plain"), "Plain", "", NodeColor::sky, at(1));
  TreeRoom room(tid(), {"Title", {}}, {}, false, graph, Legend{}, 0, tid(), {}, {{nid("sail"), tid("t_s")}},
                std::make_shared<RootAccess>(uid("owner"), Visibility::private_), 0);

  Graft graft;
  graft.tombstones = {nid("sail")};
  CHECK(room.unconfirmedBranches(graft) == (std::vector<UnconfirmedBranch>{{nid("sail"), tid("t_s")}}));
  CHECK(room.unconfirmedBranches({nid("sail"), nid("plain")}, {}) ==
        (std::vector<UnconfirmedBranch>{{nid("sail"), tid("t_s")}}));

  const auto aFault = [](const auto& write) {
    try {
      write();
    } catch (const std::logic_error&) {
      return true;
    }
    return false;
  };
  CHECK(aFault([&] { room.importTree(graft, 10); }));
  CHECK(aFault([&] { room.applyCommands({DeleteNode{nid("sail")}}, 10); }));
  CHECK(room.hasNode(nid("sail")));
  CHECK(room.hasNode(nid("plain")));
  CHECK_EQ(room.head(), Seq{0});

  graft.branches = {tid("t_s")};
  CHECK(room.unconfirmedBranches(graft).empty());
  CHECK(room.importTree(graft, 10) == std::optional<Seq>(1));
  CHECK_FALSE(room.hasNode(nid("sail")));
}

// Every write records the room's owning steps in the root's access, so the access answers a deleted step's branch as
// absent, and a revive's as standing.
TEST(room_records_its_owning_steps_in_the_roots_access_as_each_write_lands) {
  LooseGraph graph;
  graph.createNode(nid("sail"), "Sail", "", NodeColor::sky, at(1));
  const auto access = std::make_shared<RootAccess>(uid("owner"), Visibility::private_);
  TreeRoom room(tid(), {"Title", {}}, {}, false, graph, Legend{}, 0, tid(), {}, {{nid("sail"), tid("t_s")}}, access, 0);
  const std::vector<OwningStep> below{OwningStep{tid(), nid("sail")}};
  CHECK(access->admits(below));

  room.applyCommands({DeleteNode{nid("sail")}}, 10, {tid("t_s")});
  CHECK_FALSE(access->admits(below));
  CHECK(access->admits({}));
  room.applyCommand(RenameNode{nid("sail"), "Still gone"}, 11);
  room.applyCommand(CreateNode{nid("sail"), "Sail", "", NodeColor::sky}, 12);
  CHECK(access->admits(below));
}

// A step that owns a subtree takes no pointer on any write path — a command or a graft — whatever the write names,
// an echo of its subtree included, while every other register the write carries lands. The room names the pointers a
// write sent that it refuses, and a write whose whole word was such a pointer lands nothing and takes no seq.
TEST(room_lands_no_pointer_on_a_step_that_owns_a_subtree_on_any_write_path_and_names_the_ones_it_refuses) {
  LooseGraph graph;
  graph.createNode(nid("sail"), "Sail", "", NodeColor::sky, at(1));
  graph.createNode(nid("idea"), "Idea", "", NodeColor::sky, at(1));
  graph.createNode(nid("gone"), "Gone", "", NodeColor::sky, at(1));
  graph.setOpens(nid("sail"), tid("t_stale"), at(2));
  graph.deleteNode(nid("gone"), at(3));
  TreeRoom room(tid(), {"Title", {}}, {}, false, graph, Legend{}, 0, tid(), {},
                {{nid("sail"), tid("t_s")}, {nid("gone"), tid("t_g")}},
                std::make_shared<RootAccess>(uid("owner"), Visibility::private_), 0);
  const auto registerOf = [&room](const char* step) {
    const LooseGraph held(room.exportState());
    const std::optional<NodeStateEntry> entry = held.exportNode(nid(step));
    return std::make_pair(entry->opens, entry->opensAt);
  };
  const std::pair<TreeId, Hlc> stale{tid("t_stale"), at(2)};

  using Sent = std::vector<std::pair<NodeId, TreeId>>;
  CHECK(room.refusedPointers(Sent{{nid("sail"), tid("t_s")}, {nid("idea"), tid("t_x")}, {nid("gone"), TreeId{}},
                                  {nid("sail"), tid("t_stale")}})
            .empty());
  CHECK(room.refusedPointers(Sent{{nid("gone"), tid("t_x")}, {nid("sail"), TreeId{}}}) ==
        (std::vector<NodeId>{nid("gone"), nid("sail")}));

  room.applyCommands({AnnotateNode{nid("sail"), std::string("why"), std::nullopt, std::nullopt, std::nullopt, TreeId{}},
                      CreateNode{nid("gone"), "Gone", "", NodeColor::sky, {}, {}, {}, tid("t_x")}},
                     20);
  CHECK(registerOf("sail") == stale);
  CHECK(registerOf("gone") == (std::pair<TreeId, Hlc>{TreeId{}, Hlc{}}));
  CHECK(room.hasNode(nid("gone")));
  CHECK(room.subtrees() == (std::map<NodeId, TreeId>{{nid("gone"), tid("t_g")}, {nid("sail"), tid("t_s")}}));

  Graft graft;
  graft.document.nodes.push_back(NodeSpec{.id = nid("sail"), .label = "Sail", .opens = tid("t_x")});
  graft.omittedNodeRegisters[nid("sail")] = {NodeRegister::icon,   NodeRegister::color,       NodeRegister::order,
                                             NodeRegister::status, NodeRegister::description, NodeRegister::links};
  CHECK(room.graftLandsNothing(graft, 30));
  const Seq head = room.head();
  CHECK(room.importTree(graft, 30) == std::nullopt);
  CHECK_EQ(room.head(), head);
  CHECK(registerOf("sail") == stale);
}

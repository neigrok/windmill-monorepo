#include "platform/domain/sync/FractionalIndex.h"
#include "products/roadmap/domain/Legend.h"
#include "products/roadmap/sync/RoadmapRules.h"
#include "test/testing.h"

#include <fstream>
#include <sstream>
#include <string>

using namespace wm;

static KindId kid(const char* s) { return KindId{std::string(s)}; }
static Hlc at(std::uint64_t ms, const char* actor = "a") { return Hlc{ms, 0, actor}; }

TEST(seeded_defaults_are_three_kinds_in_order) {
  Legend legend = Legend::seededDefaults(at(1));
  std::vector<Kind> kinds = legend.kinds();
  REQUIRE_EQ(kinds.size(), 3u);
  CHECK_EQ(kinds[0].id, kid("build"));
  CHECK_EQ(kinds[0].hue, NodeColor::terracotta);
  CHECK_EQ(kinds[0].label, std::string("Build"));
  CHECK_EQ(kinds[0].description, std::string("Things you make"));
  CHECK_EQ(kinds[1].id, kid("learn"));
  CHECK_EQ(kinds[1].hue, NodeColor::olive);
  CHECK_EQ(kinds[2].id, kid("milestone"));
  CHECK_EQ(kinds[2].hue, NodeColor::gold);
}

// packages/api-contract/genesis.js is the one source of the kinds a roadmap is born with when it is given none: the web
// plants them from there, and the backend's are the same bytes.
TEST(the_kinds_a_roadmap_is_born_with_are_the_shared_contracts_seed) {
  std::ifstream stream(WM_GENESIS_JS);
  std::stringstream text;
  text << stream.rdbuf();
  std::string kinds;
  for (const Kind& kind : Legend::bornWith({}))
    kinds += "  { id: '" + kind.id.str() + "', hue: '" + std::string(toString(kind.hue)) + "', label: '" + kind.label +
             "', description: '" + kind.description + "' },\n";
  CHECK(text.str().find("export const DEFAULT_KINDS = [\n" + kinds + "];") != std::string::npos);
}

// A subtree is born with the kinds create_tree plants for a roadmap given none, each at the order key create_tree
// writes it under, so the seed's chain reaches from genesis.js through Legend::bornWith to every subtree birth.
TEST(a_subtree_is_born_with_the_kinds_a_roadmap_is_born_with_in_their_order) {
  const std::vector<Kind> born = Legend::bornWith({});
  REQUIRE_EQ(roadmap::engine::kGenesisKinds.size(), born.size());
  std::optional<std::string> ord;
  for (std::size_t i = 0; i < born.size(); ++i) {
    const roadmap::engine::GenesisKind& genesis = roadmap::engine::kGenesisKinds[i];
    ord = sync::between(ord, std::nullopt);
    CHECK_EQ(std::string(genesis.id), born[i].id.str());
    CHECK_EQ(std::string(genesis.hue), std::string(toString(born[i].hue)));
    CHECK_EQ(std::string(genesis.label), born[i].label);
    CHECK_EQ(std::string(genesis.description), born[i].description);
    CHECK_EQ(std::string(genesis.ord), *ord);
  }
}

TEST(add_kind_appends_at_end_and_owns_its_hue) {
  Legend legend = Legend::seededDefaults(at(1));
  legend.addKind(kid("infra"), NodeColor::sky, at(2));
  CHECK_EQ(legend.size(), 4u);
  CHECK_EQ(legend.orderedIds()[3], kid("infra"));
  CHECK_EQ(legend.ownerOf(NodeColor::sky).value(), kid("infra"));
  CHECK_EQ(legend.hueOf(kid("infra")).value(), NodeColor::sky);
}

TEST(remove_kind_makes_it_absent) {
  Legend legend = Legend::seededDefaults(at(1));
  legend.removeKind(kid("learn"), at(2));
  CHECK_FALSE(legend.has(kid("learn")));
  CHECK_FALSE(legend.hueOf(kid("learn")).has_value());
  CHECK_FALSE(legend.ownerOf(NodeColor::olive).has_value());
  CHECK_EQ(legend.size(), 2u);
}

TEST(fields_are_last_writer_wins) {
  Legend legend = Legend::seededDefaults(at(1));
  legend.setLabel(kid("build"), "Make", at(5));
  legend.setLabel(kid("build"), "stale", at(3));   // lower HLC loses
  legend.setDescription(kid("build"), "Stuff you ship", at(5));
  legend.setHue(kid("build"), NodeColor::brick, at(5));
  auto view = legend.view(kid("build"));
  CHECK_EQ(view->label, std::string("Make"));
  CHECK_EQ(view->description, std::string("Stuff you ship"));
  CHECK_EQ(view->hue, NodeColor::brick);
}

TEST(reorder_sets_new_order) {
  Legend legend = Legend::seededDefaults(at(1));
  legend.reorder({kid("milestone"), kid("build"), kid("learn")}, at(2));
  CHECK_EQ(legend.orderedIds()[0], kid("milestone"));
  CHECK_EQ(legend.orderedIds()[1], kid("build"));
  CHECK_EQ(legend.orderedIds()[2], kid("learn"));
}

TEST(construct_from_view_preserves_given_order) {
  Legend legend({{kid("c"), NodeColor::sky, "C", ""},
                 {kid("a"), NodeColor::gold, "A", ""},
                 {kid("b"), NodeColor::plum, "B", ""}},
                at(1));
  CHECK_EQ(legend.orderedIds()[0], kid("c"));
  CHECK_EQ(legend.orderedIds()[1], kid("a"));
  CHECK_EQ(legend.orderedIds()[2], kid("b"));
}

TEST(export_import_round_trips_kinds_order_and_tombstones) {
  Legend legend = Legend::seededDefaults(at(1));
  legend.addKind(kid("infra"), NodeColor::sky, at(2));
  legend.reorder({kid("infra"), kid("build"), kid("learn"), kid("milestone")}, at(3));
  legend.removeKind(kid("milestone"), at(4));  // a tombstone must survive the round-trip

  Legend reloaded(legend.exportState());
  CHECK_EQ(reloaded.size(), 3u);
  CHECK_FALSE(reloaded.has(kid("milestone")));
  CHECK_EQ(reloaded.orderedIds()[0], kid("infra"));
  CHECK_EQ(reloaded.view(kid("build"))->label, std::string("Build"));

  // The tombstone is preserved: a stale re-add (lower HLC than the remove) stays cancelled.
  reloaded.addKind(kid("milestone"), NodeColor::gold, at(2));
  CHECK_FALSE(reloaded.has(kid("milestone")));
}

TEST(empty_legend_reports_empty) {
  Legend legend;
  CHECK(legend.empty());
  CHECK_EQ(legend.size(), 0u);
  CHECK_EQ(legend.kinds().size(), 0u);
}

TEST(join_folds_a_partial_legend_and_is_commutative) {
  Legend seeded = Legend::seededDefaults(at(1));

  Legend renamed(seeded.exportState());
  renamed.setLabel(kid("build"), "Make", at(9));

  Legend added(seeded.exportState());
  added.addKind(kid("infra"), NodeColor::sky, at(5));

  Legend renamedFirst(seeded.exportState());
  renamedFirst.join(renamed.exportState());
  renamedFirst.join(added.exportState());

  Legend addedFirst(seeded.exportState());
  addedFirst.join(added.exportState());
  addedFirst.join(renamed.exportState());

  CHECK(renamedFirst.exportState() == addedFirst.exportState());
  CHECK_EQ(renamedFirst.view(kid("build"))->label, std::string("Make"));
  CHECK(renamedFirst.has(kid("infra")));
}

// The join answers a kind cut to the stamps of it that took: one whose label is new and whose hue is the one held
// answers the label alone.
TEST(join_answers_a_kind_as_the_part_of_it_that_landed) {
  Legend legend({{kid("k"), NodeColor::sky, "K"}}, at(1));
  const KindStateEntry held = legend.exportState().kinds.front();
  KindStateEntry sent = held;
  sent.label = "Kay";
  sent.labelAt = at(5);

  CHECK((legend.join(LegendState{{sent}}) == LegendState{{KindStateEntry{.id = kid("k"), .label = "Kay", .labelAt = at(5)}}}));
}

// A kind that carries no stamp is no information: the join takes nothing and keeps no record of the id it named.
TEST(join_of_a_kind_that_carries_no_stamp_takes_nothing_and_leaves_the_legend_as_it_was) {
  Legend legend = Legend::seededDefaults(at(1));
  const LegendState before = legend.exportState();
  KindStateEntry ghost;
  ghost.id = kid("ghost");

  CHECK(legend.join(LegendState{{ghost}}).empty());
  CHECK(legend.exportState() == before);
}

TEST(join_keeps_more_a_concurrent_edit_survives_a_delete_and_a_re_add_resurrects_it) {
  Legend seeded = Legend::seededDefaults(at(1));

  Legend remover(seeded.exportState());
  remover.removeKind(kid("learn"), at(5, "a"));       // one replica removes the kind

  Legend editor(seeded.exportState());
  editor.setLabel(kid("learn"), "Study", at(5, "b")); // another, concurrently, relabels it

  Legend converged(seeded.exportState());
  converged.join(remover.exportState());
  converged.join(editor.exportState());
  CHECK_FALSE(converged.has(kid("learn")));           // the delete stands (a field edit is not a re-add)

  converged.addKind(kid("learn"), NodeColor::olive, at(6, "a"));  // a strictly-later re-add wins
  CHECK(converged.has(kid("learn")));
  CHECK_EQ(converged.view(kid("learn"))->label, std::string("Study"));  // the latent edit resurrects with it
}

TEST(a_kind_resolves_to_the_hue_it_wears_and_a_colour_beside_it_must_agree) {
  const std::vector<Kind> roles = {{kid("developer"), NodeColor::terracotta},
                                   {kid("designer"), NodeColor::olive},
                                   {kid("owner"), NodeColor::gold}};
  using Resolved = std::variant<std::optional<NodeColor>, KindRefusal>;
  using Reason = KindRefusal::Reason;

  CHECK(resolveHue(roles, HueChoice{std::nullopt, kid("owner")}, std::nullopt, "") == Resolved{NodeColor::gold});
  CHECK(resolveHue(roles, HueChoice{NodeColor::gold, kid("owner")}, std::nullopt, "") == Resolved{NodeColor::gold});
  CHECK(resolveHue(roles, HueChoice{NodeColor::sky, std::nullopt}, std::nullopt, "") == Resolved{NodeColor::sky});
  CHECK(resolveHue(roles, HueChoice{}, std::nullopt, "") == Resolved{std::optional<NodeColor>{}});
  CHECK((resolveHue(roles, HueChoice{NodeColor::sky, kid("owner")}, std::nullopt, "updates[0].") ==
         Resolved{KindRefusal{Reason::hueMismatch, "updates[0].kind \"owner\" wears gold, but updates[0].color is "
                                                   "\"sky\" — send one of the two, or both when they agree"}}));
  CHECK((resolveHue(roles, HueChoice{std::nullopt, kid("ownr")}, std::nullopt, "nodes[2].") ==
         Resolved{KindRefusal{Reason::unknownKind, "nodes[2].kind \"ownr\" is not a kind of this tree; its legend "
                                                   "holds \"developer\", \"designer\", \"owner\""}}));
  CHECK((resolveHue({}, HueChoice{std::nullopt, kid("owner")}, std::nullopt, "") ==
         Resolved{KindRefusal{Reason::unknownKind, "kind \"owner\" is not a kind of this tree, whose legend holds "
                                                   "none — add one with roadmap_add_kind first"}}));
}

// A node created naming neither a colour nor a kind takes terracotta. Where the legend holds kinds and none of them
// wears terracotta it would belong to no kind, so the write is refused: the sentence names every such node as the call
// names it, the first ten of them and a count of the rest, and lists the legend in order, each kind by id and label.
// Judged by the legend a batch would leave, it says so. A legend with a terracotta kind, an empty legend and a write
// that creates no such node are not refused.
TEST(a_new_node_that_names_no_hue_is_refused_where_the_legend_has_kinds_and_none_wears_terracotta) {
  const std::vector<Kind> roles = {{kid("read"), NodeColor::sky, "Reading"}, {kid("ship"), NodeColor::plum},
                                   {kid("rest"), NodeColor::gold, "Rest days"}};
  using Reason = KindRefusal::Reason;

  CHECK((unnamedHueRefusal(roles, {"the node"}, JudgedLegend::held) ==
         std::optional(KindRefusal{Reason::unnamedHue,
                                   "the node names neither \"kind\" nor \"color\", and no kind of this tree wears "
                                   "terracotta, the hue a new node takes without them — name one of the legend's kinds: "
                                   "\"read\" (Reading), \"ship\", \"rest\" (Rest days)"})));
  CHECK((unnamedHueRefusal(roles, {"nodes[0] \"hull\"", "nodes[2] \"mast\""}, JudgedLegend::held) ==
         std::optional(KindRefusal{Reason::unnamedHue,
                                   "nodes[0] \"hull\", nodes[2] \"mast\" name neither \"kind\" nor \"color\", and no kind "
                                   "of this tree wears terracotta, the hue a new node takes without them — name one of "
                                   "the legend's kinds for each: \"read\" (Reading), \"ship\", \"rest\" (Rest days)"})));
  CHECK((unnamedHueRefusal(roles, {"nodes[0] \"hull\""}, JudgedLegend::leftByTheBatch) ==
         std::optional(KindRefusal{Reason::unnamedHue,
                                   "nodes[0] \"hull\" names neither \"kind\" nor \"color\", and no kind of the legend this "
                                   "batch would leave wears terracotta, the hue a new node takes without them — name one "
                                   "of that legend's kinds: \"read\" (Reading), \"ship\", \"rest\" (Rest days)"})));
  CHECK((unnamedHueRefusal(roles, {"n0", "n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9", "n10", "n11"},
                           JudgedLegend::held) ==
         std::optional(KindRefusal{Reason::unnamedHue,
                                   "n0, n1, n2, n3, n4, n5, n6, n7, n8, n9 and 2 more name neither \"kind\" nor \"color\", "
                                   "and no kind of this tree wears terracotta, the hue a new node takes without them — "
                                   "name one of the legend's kinds for each: \"read\" (Reading), \"ship\", \"rest\" (Rest "
                                   "days)"})));
  CHECK(unnamedHueRefusal(roles, {}, JudgedLegend::held) == std::nullopt);
  CHECK(unnamedHueRefusal({}, {"the node"}, JudgedLegend::held) == std::nullopt);
  CHECK(unnamedHueRefusal({{kid("read"), NodeColor::sky}, {kid("build"), NodeColor::terracotta}}, {"the node"},
                          JudgedLegend::held) == std::nullopt);
}

// A colour sent beside a kind is an echo when the node already holds it: the kind is the write's word and the node
// lands its hue. A colour the node does not hold, or any colour on a node the tree does not hold, must still agree.
TEST(a_colour_the_node_holds_beside_a_kind_is_an_echo_and_the_kind_lands) {
  const std::vector<Kind> roles = {{kid("developer"), NodeColor::terracotta}, {kid("owner"), NodeColor::gold}};
  using Resolved = std::variant<std::optional<NodeColor>, KindRefusal>;
  const std::optional<NodeStateEntry> held = NodeStateEntry{.id = NodeId{"a"}, .color = NodeColor::sky};

  CHECK(resolveHue(roles, HueChoice{NodeColor::sky, kid("owner")}, held, "") == Resolved{NodeColor::gold});
  CHECK((resolveHue(roles, HueChoice{NodeColor::olive, kid("owner")}, held, "updates[0].") ==
         Resolved{KindRefusal{KindRefusal::Reason::hueMismatch, "updates[0].kind \"owner\" wears gold, but "
                                                                "updates[0].color is \"olive\" — send one of the "
                                                                "two, or both when they agree"}}));
  CHECK((resolveHue(roles, HueChoice{NodeColor::sky, kid("owner")}, std::nullopt, "") ==
         Resolved{KindRefusal{KindRefusal::Reason::hueMismatch, "kind \"owner\" wears gold, but color is \"sky\" — "
                                                                "send one of the two, or both when they agree"}}));
}

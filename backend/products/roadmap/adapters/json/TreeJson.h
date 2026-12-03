#pragma once

#include "products/roadmap/application/EngineReadModels.h"
#include "products/roadmap/domain/Gallery.h"
#include "products/roadmap/domain/GraphState.h"
#include "products/roadmap/domain/Ids.h"
#include "products/roadmap/domain/Legend.h"
#include "products/roadmap/domain/Openings.h"
#include "products/roadmap/domain/Subtree.h"
#include "products/roadmap/domain/Tree.h"
#include "products/roadmap/domain/TreeDiagnostics.h"
#include "products/roadmap/domain/TreeSummary.h"

#include "platform/adapters/json/JsonText.h"

#include <json/json.h>

#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>

namespace wm {

Json::Value nodeToJson(const NodeSpec& node);
Json::Value toJson(const TreeData& data);
// What a step that owns a subtree says of it, on every door's node read: {id, done, total, state}, `state` "complete" or
// "open", or {id} alone where the owner's trees were not followed.
Json::Value toJson(const OwnedSubtree& owned);
// Where a tree sits as MCP get_tree answers it: `root`, `parent` as {tree, step} or null, `path` as
// [{tree, step, title}], root first, and `depth`. Its name is the document's title.
Json::Value toJson(const Place& place);
Json::Value toJson(const Progress& progress);
// The owner's progress as its caller is shown it, with what each standing subtree has come to:
// {marks, subtrees: [{node, tree, done, total}]}.
Json::Value toJson(const ShownProgress& shown);
Json::Value toJson(const TreeDiagnostics& diagnostics);
// A tree's diagnostics as its writer is answered them: the graph's, and beside them `treeLoops` as
// [{node, path: [{treeId, title}], pathOmitted?}] and `danglingPointers` as [{node, treeId}], the pointer as it is
// stored. `treeLoopsOmitted`, `danglingPointersOmitted` and a loop's `pathOmitted` count what the domain's caps left
// off, and are absent when that is nothing.
Json::Value toJson(const TreeDiagnostics& diagnostics, const PointerDiagnostics& pointers);
Json::Value toJson(const TreeSummary& summary);   // one registry row, as MCP list_trees answers it
// A root's change aimed at a subtree, as REST answers it: {code: "not-a-root", error, parent: {tree, step}, root}, the
// error naming where it hangs and then `remedy`, the door's own words.
Json::Value toJson(const NotARoot& refusal, const std::string& remedy);
Json::Value toJson(const GalleryEntry& entry);    // one gallery card (GET /v1/gallery)
Json::Value toJson(const GraphState& state);    // the persisted graph document
Json::Value toJson(const LegendState& legend);  // the persisted legend document

// nullopt when the root is not an object, or when a field is present but the wrong type. A document
// never sets the guide: it rides out with a tree and is written only through its own doors.
std::optional<TreeData> treeFromJson(const Json::Value& root, const TreeId& id);
// The kinds a body sends, in its order: none for an absent or null `kinds`, and nullopt when it is not a list of
// objects whose id, hue, label and description are strings where present.
std::optional<std::vector<Kind>> kindsFromJson(const Json::Value& kinds);
GraphState graphStateFromJson(const Json::Value& root);
LegendState legendStateFromJson(const Json::Value& kinds);

// A link may arrive as an object {url, label?} or as a bare url string (label defaults to empty).
Json::Value linksToJson(const std::vector<Link>& links);
std::vector<Link> linksFromJson(const Json::Value& array);

}

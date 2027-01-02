use product_roadmap::plans::planned::Grant;
use product_roadmap::records::Hue;
use serde_json::{Value, json};
use service_mcp::tools::Effect;

use crate::shapes::{KindField, NodeField, NodePage, NodeView, ProgressField};
use crate::tools::update_folders::FolderOp;

// Every tool the endpoint serves, under the `roadmap_` names they are called by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    GetNodes,
    UpdateNodes,
    ChangeEdges,
    CreateTree,
    CreateSubtree,
    ListTrees,
    DeleteTree,
    GetTree,
    UpdateTree,
    UpdateFolders,
    GetDiagnostics,
    GetProgress,
    FindNodes,
    CreateNode,
    DeleteNode,
    AddKind,
    RemoveKind,
    UpdateKind,
    ImportSubgraph,
    TakeNode,
}

impl Tool {
    pub const PREFIX: &str = "roadmap_";

    // In the order tools/list lists them, then the one it does not.
    pub fn all() -> [Tool; 20] {
        [
            Tool::GetNodes,
            Tool::UpdateNodes,
            Tool::ChangeEdges,
            Tool::CreateTree,
            Tool::CreateSubtree,
            Tool::ListTrees,
            Tool::DeleteTree,
            Tool::GetTree,
            Tool::UpdateTree,
            Tool::UpdateFolders,
            Tool::GetDiagnostics,
            Tool::GetProgress,
            Tool::FindNodes,
            Tool::CreateNode,
            Tool::DeleteNode,
            Tool::AddKind,
            Tool::RemoveKind,
            Tool::UpdateKind,
            Tool::ImportSubgraph,
            Tool::TakeNode,
        ]
    }

    pub fn named(public_name: &str) -> Option<Tool> {
        Tool::all().into_iter().find(|tool| tool.public_name() == public_name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::GetNodes => "get_nodes",
            Tool::ListTrees => "list_trees",
            Tool::GetTree => "get_tree",
            Tool::GetDiagnostics => "get_diagnostics",
            Tool::GetProgress => "get_progress",
            Tool::FindNodes => "find_nodes",
            Tool::UpdateNodes => "update_nodes",
            Tool::ChangeEdges => "change_edges",
            Tool::CreateNode => "create_node",
            Tool::DeleteNode => "delete_node",
            Tool::ImportSubgraph => "import_subgraph",
            Tool::CreateTree => "create_tree",
            Tool::CreateSubtree => "create_subtree",
            Tool::DeleteTree => "delete_tree",
            Tool::UpdateTree => "update_tree",
            Tool::UpdateFolders => "update_folders",
            Tool::AddKind => "add_kind",
            Tool::RemoveKind => "remove_kind",
            Tool::UpdateKind => "update_kind",
            Tool::TakeNode => "take_node",
        }
    }

    // The list a tool sends its rows in, which a refusal names a row by; none for a tool of one row.
    pub fn rows(self) -> Option<&'static str> {
        match self {
            Tool::UpdateNodes => Some("updates"),
            Tool::ImportSubgraph => Some("nodes"),
            Tool::CreateTree | Tool::CreateSubtree => Some("kinds"),
            Tool::UpdateFolders => Some("rows"),
            Tool::GetNodes
            | Tool::ChangeEdges
            | Tool::ListTrees
            | Tool::DeleteTree
            | Tool::GetTree
            | Tool::UpdateTree
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes
            | Tool::CreateNode
            | Tool::DeleteNode
            | Tool::AddKind
            | Tool::RemoveKind
            | Tool::UpdateKind
            | Tool::TakeNode => None,
        }
    }

    pub fn public_name(self) -> String {
        format!("{}{}", Tool::PREFIX, self.name())
    }

    // "Roadmap · Get tree": the product's word first, so a client's search groups one product's tools.
    pub fn title(self) -> String {
        let words = self.name().replace('_', " ");
        let mut characters = words.chars();
        let capitalised: String = match characters.next() {
            Some(first) => first.to_uppercase().chain(characters).collect(),
            None => String::new(),
        };
        format!("Roadmap \u{b7} {capitalised}")
    }

    // The grant that reaches the tool; none implies another.
    pub fn grant(self) -> Grant {
        match self {
            Tool::GetNodes
            | Tool::ListTrees
            | Tool::GetTree
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes
            | Tool::TakeNode => Grant::Read,
            Tool::UpdateNodes
            | Tool::ChangeEdges
            | Tool::CreateTree
            | Tool::CreateSubtree
            | Tool::UpdateTree
            | Tool::UpdateFolders
            | Tool::CreateNode
            | Tool::AddKind
            | Tool::UpdateKind
            | Tool::ImportSubgraph => Grant::Write,
            Tool::DeleteTree | Tool::DeleteNode | Tool::RemoveKind => Grant::Delete,
        }
    }

    // Whether tools/list offers it. An agent offered `take_node` would hold steps under an id that no runner keeps.
    pub fn is_listed(self) -> bool {
        match self {
            Tool::TakeNode => false,
            Tool::GetNodes
            | Tool::UpdateNodes
            | Tool::ChangeEdges
            | Tool::CreateTree
            | Tool::CreateSubtree
            | Tool::ListTrees
            | Tool::DeleteTree
            | Tool::GetTree
            | Tool::UpdateTree
            | Tool::UpdateFolders
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes
            | Tool::CreateNode
            | Tool::DeleteNode
            | Tool::AddKind
            | Tool::RemoveKind
            | Tool::UpdateKind
            | Tool::ImportSubgraph => true,
        }
    }

    // Whether a call changes anything, and by which read its caller sees what it changed.
    pub fn effect(self) -> Effect {
        match self {
            Tool::GetNodes
            | Tool::ListTrees
            | Tool::GetTree
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes => Effect::Read,
            Tool::CreateTree | Tool::UpdateFolders | Tool::DeleteTree => Effect::Change {
                shown_by: "list_trees",
            },
            Tool::TakeNode => Effect::Change {
                shown_by: "take_node",
            },
            Tool::UpdateNodes
            | Tool::ChangeEdges
            | Tool::CreateSubtree
            | Tool::UpdateTree
            | Tool::CreateNode
            | Tool::DeleteNode
            | Tool::AddKind
            | Tool::RemoveKind
            | Tool::UpdateKind
            | Tool::ImportSubgraph => Effect::Change {
                shown_by: "get_tree",
            },
        }
    }

    // A tool that can remove what a roadmap holds.
    pub fn destructive(self) -> bool {
        match self {
            Tool::DeleteTree
            | Tool::UpdateFolders
            | Tool::DeleteNode
            | Tool::RemoveKind
            | Tool::ImportSubgraph => true,
            Tool::GetNodes
            | Tool::UpdateNodes
            | Tool::ChangeEdges
            | Tool::CreateTree
            | Tool::CreateSubtree
            | Tool::ListTrees
            | Tool::GetTree
            | Tool::UpdateTree
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes
            | Tool::CreateNode
            | Tool::AddKind
            | Tool::UpdateKind
            | Tool::TakeNode => false,
        }
    }

    // A tool whose second call with the same arguments leaves the roadmap as the first left it.
    pub fn idempotent(self) -> bool {
        match self {
            Tool::UpdateNodes | Tool::CreateTree | Tool::UpdateFolders | Tool::CreateNode => false,
            Tool::GetNodes
            | Tool::ChangeEdges
            | Tool::CreateSubtree
            | Tool::ListTrees
            | Tool::DeleteTree
            | Tool::GetTree
            | Tool::UpdateTree
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes
            | Tool::DeleteNode
            | Tool::AddKind
            | Tool::RemoveKind
            | Tool::UpdateKind
            | Tool::ImportSubgraph
            | Tool::TakeNode => true,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Tool::GetNodes => {
                "Read nodes by exact id, in the order asked. Use it when you know the ids; roadmap_get_tree pages \
                 the whole roadmap and roadmap_find_nodes searches it."
            }
            Tool::ListTrees => {
                "List the top-level roadmaps you own, most recently active first, each with the id the other \
                 tools take as `treeId`. A subtree is reached from the step that owns it."
            }
            Tool::GetTree => {
                "Read a roadmap: its title, guides, legend and a page of its nodes, with the `seq` it stands at. \
                 Call it before editing to learn node ids, and read the guides before working the tree. A page ends \
                 at `limit` nodes, or sooner past 4 MiB of them."
            }
            Tool::GetDiagnostics => {
                "Report what is wrong with a roadmap's graph: cycles, dangling edges, self-edges and smells. Edits \
                 that break the graph are accepted, so read this after structural edits and repair what it lists."
            }
            Tool::GetProgress => {
                "Read your own progress on a roadmap: the ids of the nodes you have completed. For progress beside \
                 each node, ask roadmap_get_tree or roadmap_find_nodes for the `status` or `state` field."
            }
            Tool::FindNodes => {
                "Search a roadmap's nodes by hue, kind, state, text or owned subtree, best match first; every \
                 filter set must match. `state: \"available\"` answers what you can work on now. Use it to find \
                 nodes without reading the whole roadmap. A page ends at `limit` nodes, or sooner past 4 MiB of \
                 them."
            }
            Tool::UpdateNodes => {
                "Edit existing nodes and set your own progress marks on them, many rows in one call. A field sent \
                 replaces what the node holds and a field left out stays; `appendDescription` and `addLinks` add to \
                 it instead."
            }
            Tool::ChangeEdges => {
                "Add and remove prerequisite edges between existing nodes in one step: an edge runs `from` a \
                 prerequisite `to` the node it unlocks. To move an edge, remove the old one and add the new one in \
                 the same call."
            }
            Tool::CreateNode => {
                "Add one node to a roadmap. Name a `kind` or `color` when the legend has no terracotta kind. For \
                 many nodes, or nodes with edges among them, roadmap_import_subgraph does it in one call."
            }
            Tool::DeleteNode => {
                "Delete one node with `nodeId` or several with `nodeIds`; your marks on them are cleared. Edges \
                 that touch them stay, dangling, unless `prune` is true, and a step that owns a subtree hides that \
                 subtree with it."
            }
            Tool::ImportSubgraph => {
                "Create or update many nodes, their prerequisite edges and legend kinds in one step, matched by id. \
                 A field sent replaces what the roadmap holds and a field left out keeps it; only `tombstone` and \
                 `prerequisiteMode` \"replace\" remove anything."
            }
            Tool::CreateTree => {
                "Create an empty top-level roadmap that you own; roadmap_create_subtree makes one under a step. \
                 Send `kinds` to plant your own legend in place of the default one."
            }
            Tool::CreateSubtree => {
                "Give a step its own subtree: an empty roadmap the step opens and completes with. Send the parent \
                 roadmap's legend as `kinds` to inherit it; without them the subtree gets the default legend, and \
                 a retry keeps the first legend."
            }
            Tool::DeleteTree => {
                "Delete a roadmap you own, every subtree under it, the steps of your other roadmaps that open it or \
                 a subtree under it, and your Coach conversations about them. This cannot be undone."
            }
            Tool::UpdateTree => {
                "Rename a roadmap with `title`, set its guide with `guide`, file it in a folder with `folder`, or \
                 any of them. The guide is a plain-text note on what the roadmap is and how to work it, shown to \
                 everyone who reads it."
            }
            Tool::UpdateFolders => {
                "Make, rename and re-guide your folders, file roadmaps in and out of them, and delete or ungroup a \
                 folder, many rows in one call; each row works on what the rows before it left."
            }
            Tool::AddKind => {
                "Add a kind to a roadmap's legend: a named hue that nodes are filed under. roadmap_update_kind \
                 changes one later."
            }
            Tool::RemoveKind => {
                "Remove a kind from a roadmap's legend, once no node wears its hue."
            }
            Tool::TakeNode => {
                "Ask for the step an agent works on next, as the program it runs in asks for it. Every call names the \
                 agent and what it serves, and says that it still runs."
            }
            Tool::UpdateKind => {
                "Change a legend kind's label, description or hue. A new hue repaints every node that wears the \
                 old one."
            }
        }
    }

    // Closed objects throughout: the gate names a key no schema declares rather than dropping it.
    pub fn input_schema(self) -> Value {
        let fields = json!({
            "type": "array",
            "description": "The fields to return. A field not asked for is left out, whatever it holds.",
            "items": {"type": "string", "enum": NodeField::names()},
        });
        let limit = json!({"type": "integer", "default": NodePage::DEFAULT_LIMIT});
        let cursor =
            json!({"type": "string", "description": "The `nextCursor` of the page before."});

        let tree_id = json!({"type": "string"});
        let request_id = json!({
            "type": "string",
            "description": "An id of your choosing for this call; send the same call with it again and it writes once.",
        });
        let expected_seq = json!({
            "type": "integer",
            "description": "The `seq` you last read; the call is refused when the tree has moved past it.",
        });

        let edge_list = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {"from": {"type": "string"}, "to": {"type": "string"}},
                "required": ["from", "to"],
                "additionalProperties": false,
            },
        });
        let link_list = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {"url": {"type": "string"}, "label": {"type": "string"}},
                "required": ["url"],
                "additionalProperties": false,
            },
        });

        let hues: Vec<&str> = Hue::palette().into_iter().map(Hue::name).collect();
        let icon =
            json!({"type": "string", "description": "An icon name or an emoji; \"\" for none."});
        let kind = json!({
            "type": "string",
            "description": "A legend kind's id, standing for the hue that kind wears.",
        });

        let opens = json!({
            "type": "string",
            "description": "The id of a roadmap of yours to open, top-level or a subtree; \"\" for none. A step that \
                            owns a subtree keeps its own.",
        });
        let status = json!({
            "type": "string",
            "description": "Your own mark. A node that opens a tree takes none: it is complete when that tree is.",
            "enum": ["complete", "none"],
        });
        let out_of_order = json!({
            "type": "boolean",
            "description": "True to say this completion comes before the node's prerequisites on purpose.",
        });

        let prerequisites = json!({
            "type": "array",
            "description": "Ids of the nodes that must be complete before this one unlocks.",
            "items": {"type": "string"},
        });
        let branches = json!({
            "type": "array",
            "description": "Ids of the subtrees you mean to hide along with the steps that own them.",
            "items": {"type": "string"},
        });

        let legend = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "hue": {"type": "string", "enum": hues},
                    "label": {"type": "string"},
                    "description": {"type": "string"},
                },
                "required": ["id", "hue"],
                "additionalProperties": false,
            },
        });

        let (properties, required) = match self {
            Tool::UpdateNodes => (
                json!({
                    "treeId": tree_id,
                    "updates": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "nodeId": {"type": "string"},
                                "label": {"type": "string"},
                                "color": {"type": "string", "enum": hues},
                                "kind": kind,
                                "icon": icon,
                                "description": {"type": "string"},
                                "appendDescription": {"type": "string", "description": "Text added after a blank line."},
                                "links": link_list,
                                "addLinks": link_list,
                                "opens": opens,
                                "status": status,
                                "outOfOrder": out_of_order,
                            },
                            "required": ["nodeId"],
                            "additionalProperties": false,
                        },
                    },
                    "expectedSeq": expected_seq,
                    "dryRun": {"type": "boolean"},
                    "requestId": request_id,
                }),
                json!(["treeId", "updates"]),
            ),
            Tool::ChangeEdges => (
                json!({
                    "treeId": tree_id,
                    "add": edge_list,
                    "remove": edge_list,
                    "expectedSeq": expected_seq,
                    "dryRun": {"type": "boolean"},
                    "requestId": request_id,
                }),
                json!(["treeId"]),
            ),
            Tool::CreateNode => (
                json!({
                    "treeId": tree_id,
                    "id": {"type": "string", "description": "The id to give the node; made from the label when left out."},
                    "label": {"type": "string"},
                    "color": {"type": "string", "enum": hues},
                    "kind": kind,
                    "icon": icon,
                    "description": {"type": "string"},
                    "links": link_list,
                    "prerequisites": prerequisites,
                    "parentId": {"type": "string", "description": "One prerequisite, added to `prerequisites`."},
                    "opens": opens,
                    "requestId": request_id,
                }),
                json!(["treeId", "label"]),
            ),
            Tool::DeleteNode => (
                json!({
                    "treeId": tree_id,
                    "nodeId": {"type": "string"},
                    "id": {"type": "string", "deprecated": true},
                    "nodeIds": {"type": "array", "items": {"type": "string"}},
                    "prune": {"type": "boolean", "description": "Also remove every edge that touches a deleted node."},
                    "branches": branches,
                    "requestId": request_id,
                }),
                json!(["treeId"]),
            ),
            Tool::ImportSubgraph => (
                json!({
                    "treeId": tree_id,
                    "nodes": {
                        "type": "array",
                        "description": "Nodes as roadmap_get_tree returns them; a new one names a `kind` or `color` \
                                        when the legend has no terracotta kind.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": {"type": "string"},
                                "label": {"type": "string"},
                                "color": {"type": "string", "enum": hues},
                                "kind": kind,
                                "icon": icon,
                                "description": {"type": "string"},
                                "links": link_list,
                                "order": {"type": "string", "description": "The sibling order key roadmap_get_tree returns."},
                                "prerequisites": prerequisites,
                                "opens": opens,
                                "seedStatus": {
                                    "type": "string",
                                    "description": "The baseline every reader sees before their own marks; your own \
                                                    marks go in `progress`.",
                                    "enum": ["complete", "none"],
                                },
                            },
                            "required": ["id"],
                            "additionalProperties": false,
                        },
                    },
                    "kinds": legend,
                    "progress": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "nodeId": {"type": "string"},
                                "id": {"type": "string", "deprecated": true},
                                "status": status,
                                "outOfOrder": out_of_order,
                            },
                            "required": ["nodeId", "status"],
                            "additionalProperties": false,
                        },
                    },
                    "prerequisiteMode": {
                        "type": "string",
                        "description": "merge, the default, adds the prerequisites sent to the ones a node has; \
                                        replace removes the ones not sent.",
                        "enum": ["merge", "replace"],
                    },
                    "tombstone": {
                        "type": "array",
                        "description": "Ids of nodes to delete in this call, with every edge that touches them and \
                                        your marks on them.",
                        "items": {"type": "string"},
                    },
                    "branches": branches,
                    "expectedSeq": expected_seq,
                    "dryRun": {"type": "boolean"},
                    "requestId": request_id,
                }),
                json!(["treeId", "nodes"]),
            ),
            Tool::CreateTree => (
                json!({
                    "title": {"type": "string"},
                    "kinds": legend,
                    "folder": {"type": "string", "description": "A folder's id: the new roadmap is filed in it."},
                    "requestId": request_id,
                }),
                json!([]),
            ),
            Tool::CreateSubtree => (
                json!({
                    "treeId": tree_id,
                    "nodeId": {"type": "string"},
                    "kinds": legend,
                    "requestId": request_id,
                }),
                json!(["treeId", "nodeId"]),
            ),
            Tool::DeleteTree => (
                json!({"treeId": tree_id, "requestId": request_id}),
                json!(["treeId"]),
            ),
            Tool::UpdateTree => (
                json!({
                    "treeId": tree_id,
                    "title": {"type": "string"},
                    "guide": {
                        "type": "string",
                        "description": "The whole guide, replacing the one the roadmap has; \"\" clears it.",
                    },
                    "folder": {
                        "type": "string",
                        "description": "A folder's id to file the roadmap in; \"\" takes it out of its folder.",
                    },
                    "requestId": request_id,
                }),
                json!(["treeId"]),
            ),
            Tool::UpdateFolders => (
                json!({
                    "rows": {
                        "type": "array",
                        "description": "Each row one change, applied in order: create {name, guide?}, change \
                                        {folderId, name?, guide?}, file {treeId, folderId} with \"\" for out of \
                                        every folder, delete {folderId, roadmaps}, ungroup {folderId}.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": {"type": "string", "enum": FolderOp::names()},
                                "folderId": {"type": "string"},
                                "name": {"type": "string"},
                                "guide": {"type": "string", "description": "The whole guide; \"\" clears it."},
                                "treeId": {"type": "string"},
                                "roadmaps": {
                                    "type": "array",
                                    "description": "The ids of every roadmap the folder holds, deleted with it.",
                                    "items": {"type": "string"},
                                },
                            },
                            "required": ["op"],
                            "additionalProperties": false,
                        },
                    },
                    "requestId": request_id,
                }),
                json!(["rows"]),
            ),
            Tool::AddKind => (
                json!({
                    "treeId": tree_id,
                    "id": {"type": "string"},
                    "hue": {"type": "string", "enum": hues},
                    "label": {"type": "string"},
                    "description": {"type": "string"},
                    "requestId": request_id,
                }),
                json!(["treeId", "id", "hue"]),
            ),
            Tool::RemoveKind => (
                json!({
                    "treeId": tree_id,
                    "id": {"type": "string"},
                    "kindId": {"type": "string", "description": "Alias of `id`."},
                    "requestId": request_id,
                }),
                json!(["treeId", "id"]),
            ),
            Tool::UpdateKind => (
                json!({
                    "treeId": tree_id,
                    "id": {"type": "string"},
                    "hue": {"type": "string", "enum": hues},
                    "label": {"type": "string"},
                    "description": {"type": "string"},
                    "requestId": request_id,
                }),
                json!(["treeId", "id"]),
            ),
            Tool::GetNodes => (
                json!({
                    "treeId": tree_id,
                    "nodeIds": {"type": "array", "items": {"type": "string"}},
                    "fields": fields,
                }),
                json!(["treeId", "nodeIds"]),
            ),
            Tool::ListTrees => (
                json!({
                    "folder": {
                        "type": "string",
                        "description": "A folder's id: list only the roadmaps filed in it.",
                    },
                }),
                json!([]),
            ),
            Tool::TakeNode => (
                json!({
                    "agent": {"type": "string", "description": "The agent's id, kept for as long as it is the same agent."},
                    "name": {"type": "string", "description": "What its owner reads it as."},
                    "folder": {"type": "string", "description": "The id of the folder it serves."},
                    "kinds": {
                        "type": "array",
                        "description": "The names of the kinds it serves.",
                        "items": {"type": "string"},
                    },
                    "ready": {"type": "boolean", "description": "Whether it is ready for a new step."},
                }),
                json!(["agent", "name", "folder", "kinds", "ready"]),
            ),
            Tool::GetTree => (
                json!({
                    "treeId": tree_id,
                    "fields": fields,
                    "kindFields": {"type": "array", "items": {"type": "string", "enum": KindField::names()}},
                    "includeEdges": {"type": "boolean"},
                    "includeGuides": {"type": "boolean"},
                    "limit": limit,
                    "cursor": cursor,
                }),
                json!(["treeId"]),
            ),
            Tool::GetDiagnostics => (
                json!({
                    "treeId": tree_id,
                    "includePointers": {
                        "type": "boolean",
                        "description":
                            "On a roadmap you own, also report loops and dead ends among the trees its nodes open.",
                    },
                }),
                json!(["treeId"]),
            ),
            Tool::GetProgress => (
                json!({
                    "treeId": tree_id,
                    "fields": {
                        "type": "array",
                        "description": "The fields to return. A field not asked for is left out, whatever it holds.",
                        "items": {"type": "string", "enum": ProgressField::names()},
                    },
                }),
                json!(["treeId"]),
            ),
            Tool::FindNodes => (
                json!({
                    "treeId": tree_id,
                    "color": {"type": "string", "enum": hues},
                    "kind": {
                        "type": "string",
                        "description": "A legend kind's id, standing for the hue that kind wears.",
                    },
                    "query": {
                        "type": "string",
                        "description": "Text to find in a node's id, label or description, in any case.",
                    },
                    "state": {"type": "string", "enum": ["locked", "available", "complete"]},
                    "owns": {
                        "type": "boolean",
                        "description":
                            "True for the steps that own a subtree, false for the steps that own none.",
                    },
                    "fields": fields,
                    "limit": limit,
                    "cursor": cursor,
                }),
                json!(["treeId"]),
            ),
        };

        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    }

    // What an answer holds, as its `structuredContent` carries it, closed wherever the answer is.
    pub fn output_schema(self) -> Value {
        let hues: Vec<&str> = Hue::palette().into_iter().map(Hue::name).collect();
        let text = json!({"type": "string"});
        let count = json!({"type": "integer"});
        let ids = json!({"type": "array", "items": text});
        let nodes = json!({"type": "array", "items": NodeView::schema()});
        let edges = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {"from": text, "to": text},
                "required": ["from", "to"],
                "additionalProperties": false,
            },
        });

        let flag = json!({"type": "boolean"});
        let diagnostics = json!({"type": "array", "items": text});

        let progress = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "nodeId": text,
                    "status": {"type": "string", "enum": ["complete", "none"]},
                    "prerequisitesMet": flag,
                    "acknowledged": flag,
                    "unchanged": flag,
                    "refused": text,
                },
                "required": ["nodeId"],
                "additionalProperties": false,
            },
        });

        let (properties, required) = match self {
            Tool::UpdateNodes => (
                json!({
                    "treeId": text,
                    "seq": count,
                    "applied": flag,
                    "dryRun": flag,
                    "changedNodeIds": ids,
                    "unchangedNodeIds": ids,
                    "unchanged": flag,
                    "opensRefused": ids,
                    "opensError": text,
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                    "progress": progress,
                    "progressApplied": flag,
                    "progressError": text,
                    "progressRefused": ids,
                }),
                json!(["treeId", "seq", "applied", "dryRun"]),
            ),
            Tool::ChangeEdges => (
                json!({
                    "treeId": text,
                    "seq": count,
                    "applied": flag,
                    "dryRun": flag,
                    "addedEdges": edges,
                    "removedEdges": edges,
                    "unchangedEdges": count,
                    "unchanged": flag,
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                }),
                json!([
                    "treeId",
                    "seq",
                    "applied",
                    "dryRun",
                    "addedEdges",
                    "removedEdges",
                    "unchangedEdges"
                ]),
            ),
            Tool::CreateNode => (
                json!({
                    "applied": flag,
                    "seq": count,
                    "id": text,
                    "kind": text,
                    "opensRefused": ids,
                    "opensError": text,
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                }),
                json!([
                    "applied",
                    "seq",
                    "id",
                    "diagnosticsClean",
                    "introducedDiagnostics"
                ]),
            ),
            Tool::DeleteNode => (
                json!({
                    "applied": flag,
                    "seq": count,
                    "id": text,
                    "ids": ids,
                    "pruned": {
                        "type": "object",
                        "properties": {"edges": count, "progress": count},
                        "required": ["edges", "progress"],
                        "additionalProperties": false,
                    },
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                }),
                json!([
                    "applied",
                    "seq",
                    "ids",
                    "pruned",
                    "diagnosticsClean",
                    "introducedDiagnostics"
                ]),
            ),
            Tool::ImportSubgraph => (
                json!({
                    "nodes": count,
                    "edges": count,
                    "kinds": count,
                    "nodeCollisions": ids,
                    "kindCollisions": ids,
                    "newNodes": count,
                    "newKinds": count,
                    "prerequisiteMode": {"type": "string", "enum": ["merge", "replace"]},
                    "keptEdges": {"type": "array", "items": {"anyOf": [edges["items"], text]}},
                    "keptEdgeCount": count,
                    "removedEdges": count,
                    "tombstoned": {
                        "type": "object",
                        "properties": {"nodes": count, "edges": count},
                        "required": ["nodes", "edges"],
                        "additionalProperties": false,
                    },
                    "tombstone": ids,
                    "repaintedNodes": count,
                    "opensRefused": ids,
                    "opensError": text,
                    "dryRun": flag,
                    "unchanged": flag,
                    "graphApplied": flag,
                    "progressApplied": flag,
                    "imported": flag,
                    "seq": count,
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                    "progress": progress,
                    "progressError": text,
                    "progressRefused": ids,
                    "progressSkipped": ids,
                }),
                json!([
                    "nodes",
                    "edges",
                    "kinds",
                    "nodeCollisions",
                    "kindCollisions",
                    "newNodes",
                    "newKinds",
                    "prerequisiteMode",
                    "keptEdges",
                    "keptEdgeCount",
                    "tombstoned"
                ]),
            ),
            Tool::CreateTree => (
                json!({
                    "treeId": text,
                    "url": text,
                    "kinds": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {"id": text, "hue": {"type": "string", "enum": hues}, "label": text},
                            "required": ["id", "hue", "label"],
                            "additionalProperties": false,
                        },
                    },
                }),
                json!(["treeId", "url", "kinds"]),
            ),
            Tool::CreateSubtree => (
                json!({
                    "created": flag,
                    "subtree": {
                        "type": "object",
                        "properties": {
                            "id": text,
                            "root": text,
                            "parent": {
                                "type": "object",
                                "properties": {"tree": text, "step": text},
                                "required": ["tree", "step"],
                                "additionalProperties": false,
                            },
                            "depth": count,
                        },
                        "required": ["id", "root", "parent", "depth"],
                        "additionalProperties": false,
                    },
                    "parentSeq": count,
                    "kindsError": text,
                }),
                json!(["created", "subtree", "parentSeq"]),
            ),
            Tool::DeleteTree => (
                json!({
                    "deleted": flag,
                    "id": text,
                    "branch": {
                        "type": "object",
                        "properties": {"subtrees": count, "steps": count},
                        "required": ["subtrees", "steps"],
                        "additionalProperties": false,
                    },
                    "removed": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {"treeId": text, "nodeIds": ids},
                            "required": ["treeId", "nodeIds"],
                            "additionalProperties": false,
                        },
                    },
                }),
                json!(["deleted", "id", "branch", "removed"]),
            ),
            Tool::UpdateTree => (
                json!({"applied": flag, "seq": count, "unchanged": flag}),
                json!(["applied", "seq"]),
            ),
            Tool::UpdateFolders => (
                json!({
                    "applied": flag,
                    "rows": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": {"type": "string", "enum": FolderOp::names()},
                                "folderId": text,
                                "folderIds": ids,
                                "treeId": text,
                                "unchanged": flag,
                                "removed": {
                                    "type": "object",
                                    "properties": {"roadmaps": ids, "subtrees": count, "steps": count},
                                    "required": ["roadmaps", "subtrees", "steps"],
                                    "additionalProperties": false,
                                },
                            },
                            "required": ["op"],
                            "additionalProperties": false,
                        },
                    },
                }),
                json!(["applied", "rows"]),
            ),
            Tool::TakeNode => (
                json!({
                    "node": {
                        "type": ["object", "null"],
                        "properties": {"treeId": text, "nodeId": text},
                        "required": ["treeId", "nodeId"],
                        "additionalProperties": false,
                    },
                    "holds": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "treeId": text,
                                "nodeId": text,
                                "standing": {"type": "string", "enum": ["workable", "locked"]},
                            },
                            "required": ["treeId", "nodeId", "standing"],
                            "additionalProperties": false,
                        },
                    },
                }),
                json!(["node", "holds"]),
            ),
            Tool::AddKind | Tool::RemoveKind => (
                json!({
                    "applied": flag,
                    "seq": count,
                    "id": text,
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                }),
                json!([
                    "applied",
                    "seq",
                    "id",
                    "diagnosticsClean",
                    "introducedDiagnostics"
                ]),
            ),
            Tool::UpdateKind => (
                json!({
                    "applied": flag,
                    "seq": count,
                    "id": text,
                    "unchanged": flag,
                    "repaintedNodes": count,
                    "diagnosticsClean": flag,
                    "introducedDiagnostics": diagnostics,
                }),
                json!([
                    "applied",
                    "seq",
                    "id",
                    "diagnosticsClean",
                    "introducedDiagnostics"
                ]),
            ),
            Tool::GetNodes => (
                json!({
                    "treeId": text,
                    "seq": count,
                    "nodes": nodes,
                    "missingNodeIds": ids,
                }),
                json!(["treeId", "seq", "nodes", "missingNodeIds"]),
            ),
            Tool::ListTrees => (
                json!({
                    "trees": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": text,
                                "title": text,
                                "url": text,
                                "total": count,
                                "done": count,
                                "createdAt": count,
                                "updatedAt": count,
                                "dominantKind": {"type": "string", "enum": hues},
                                "folder": {
                                    "type": "object",
                                    "properties": {"id": text, "name": text},
                                    "required": ["id", "name"],
                                    "additionalProperties": false,
                                },
                            },
                            "required": ["id", "title", "url", "total", "done", "createdAt", "updatedAt"],
                            "additionalProperties": false,
                        },
                    },
                }),
                json!(["trees"]),
            ),
            Tool::GetTree => {
                let tree = json!({
                    "type": "object",
                    "properties": {
                        "id": text,
                        "title": text,
                        "url": text,
                        "root": text,
                        "parent": {
                            "type": ["object", "null"],
                            "properties": {"tree": text, "step": text},
                            "required": ["tree", "step"],
                            "additionalProperties": false,
                        },
                        "depth": count,
                        "path": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {"tree": text, "step": text, "title": text},
                                "required": ["tree", "step", "title"],
                                "additionalProperties": false,
                            },
                        },
                        "guide": {
                            "type": "object",
                            "properties": {"text": text, "yours": {"type": "boolean"}},
                            "required": ["text", "yours"],
                            "additionalProperties": false,
                        },
                        "kinds": {"type": "array", "items": KindField::schema()},
                        "guides": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "treeId": text,
                                    "folderId": text,
                                    "title": text,
                                    "text": text,
                                    "yours": {"type": "boolean"},
                                },
                                "required": ["title", "text", "yours"],
                                "additionalProperties": false,
                            },
                        },
                        "nodes": nodes,
                    },
                    "required": ["id", "title", "url", "root", "parent", "depth", "path", "guide", "kinds", "nodes"],
                    "additionalProperties": false,
                });
                (
                    json!({
                        "count": count,
                        "seq": count,
                        "nextCursor": text,
                        "pageBytes": count,
                        "tree": tree,
                        "edges": edges,
                        "edgesOmitted": text,
                    }),
                    json!(["count", "seq", "tree"]),
                )
            }
            Tool::GetDiagnostics => {
                let cycles = json!({
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {"count": count, "nodes": ids},
                        "required": ["count", "nodes"],
                        "additionalProperties": false,
                    },
                });
                let smells = json!({
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {
                                "type": "string",
                                "enum": ["empty-legend", "unclaimed-hue", "label-too-long", "empty-icon", "high-in-degree"],
                            },
                            "hue": {"type": "string", "enum": hues},
                            "count": count,
                            "nodes": ids,
                        },
                        "required": ["kind"],
                        "additionalProperties": false,
                    },
                });
                let tree_loops = json!({
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "node": text,
                            "path": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {"treeId": text, "title": text},
                                    "required": ["treeId", "title"],
                                    "additionalProperties": false,
                                },
                            },
                            "pathOmitted": count,
                        },
                        "required": ["node", "path"],
                        "additionalProperties": false,
                    },
                });
                let dangling_pointers = json!({
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {"node": text, "treeId": text},
                        "required": ["node", "treeId"],
                        "additionalProperties": false,
                    },
                });
                (
                    json!({
                        "cycles": cycles,
                        "cyclesOmitted": count,
                        "dangling": edges,
                        "danglingOmitted": count,
                        "selfEdges": edges,
                        "selfEdgesOmitted": count,
                        "smells": smells,
                        "treeLoops": tree_loops,
                        "treeLoopsOmitted": count,
                        "danglingPointers": dangling_pointers,
                        "danglingPointersOmitted": count,
                    }),
                    json!(["cycles", "dangling", "selfEdges", "smells"]),
                )
            }
            Tool::GetProgress => (
                json!({"completed": ids, "cleared": ids, "outOfOrder": ids}),
                json!([]),
            ),
            Tool::FindNodes => (
                json!({"count": count, "nodes": nodes, "nextCursor": text, "pageBytes": count}),
                json!(["count", "nodes"]),
            ),
        };

        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    }

    // The tools/list entry an agent reads, with `readOnlyHint` and `_meta` derived from the grant, never declared.
    pub fn declaration(self) -> Value {
        json!({
            "name": self.public_name(),
            "title": self.title(),
            "description": self.description(),
            "inputSchema": self.input_schema(),
            "outputSchema": self.output_schema(),
            "annotations": {
                "title": self.title(),
                "readOnlyHint": self.grant() == Grant::Read,
                "destructiveHint": self.destructive(),
                "idempotentHint": self.idempotent(),
                "openWorldHint": false,
            },
            "_meta": {"product": "roadmap", "access": self.grant().name()},
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use product_roadmap::account::Account;
    use product_roadmap::agents::assignments::{AgentSteps, HeldStep};
    use product_roadmap::agents::standings::HeldStanding;
    use product_roadmap::ids::{
        AccountId, Entropy, FracKey, IdSeed, KindId, StepId, TreeId, TreeSeq,
    };
    use product_roadmap::plans::create_subtree;
    use product_roadmap::plans::create_tree::{self, TreeCreated};
    use product_roadmap::plans::planned::Caller;
    use product_roadmap::reads::reading::TreeRead;
    use product_roadmap::reads::summaries::{TreeDates, TreeSummaries};
    use product_roadmap::records::{
        Branch, Edge, Kind, Link, Mark, MarkStatus, Meta, Parent, Pointer, Step, Tree,
    };
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::{EpochMillis, RecordStamp};

    use actions::create_subtree::SubtreeAnswer;
    use actions::edits::{AccountEdit, AccountReplies, Landed, Replies, TreeEdit};

    use super::*;
    use crate::tools::add_kind::AddKind;
    use crate::tools::change_edges::ChangeEdges;
    use crate::tools::create_node::CreateNode;
    use crate::tools::create_subtree::CreateSubtree;
    use crate::tools::create_tree::CreateTree;
    use crate::tools::delete_node::DeleteNode;
    use crate::tools::delete_tree::DeleteTree;
    use crate::tools::find_nodes::FindNodes;
    use crate::tools::get_diagnostics::GetDiagnostics;
    use crate::tools::get_nodes::GetNodes;
    use crate::tools::get_progress::GetProgress;
    use crate::tools::get_tree::GetTree;
    use crate::tools::import_subgraph::ImportSubgraph;
    use crate::tools::list_trees::ListTrees;
    use crate::tools::remove_kind::RemoveKind;
    use crate::tools::take_node::TakeNode;
    use crate::tools::update_folders::UpdateFolders;
    use crate::tools::update_kind::UpdateKind;
    use crate::tools::update_nodes::UpdateNodes;
    use crate::tools::update_tree::UpdateTree;
    use product_roadmap::addresses::AppOrigin;
    use service_mcp::arguments::Arguments;
    use service_mcp::wire::WireText;

    // Each path where a value breaks the schema subset the output schemas use.
    fn violations(schema: &Value, value: &Value, path: &str) -> Vec<String> {
        let given = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(number) if number.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        let wanted: Vec<&str> = match &schema["type"] {
            Value::String(one) => vec![one.as_str()],
            Value::Array(several) => several.iter().filter_map(Value::as_str).collect(),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => vec![given],
        };
        if !wanted.contains(&given) {
            return vec![format!(
                "{path}: wanted {}, got {given}",
                wanted.join(" or ")
            )];
        }
        if let Some(legal) = schema["enum"].as_array().filter(|legal| !legal.contains(value)) {
            return vec![format!(
                "{path}: {value} is not one of {}",
                Value::Array(legal.clone())
            )];
        }

        match value {
            Value::Object(fields) => {
                let mut found = Vec::new();
                for (key, field) in fields {
                    match schema["properties"].get(key) {
                        Some(declared) => {
                            found.extend(violations(declared, field, &format!("{path}.{key}")))
                        }
                        None if schema["additionalProperties"] == json!(false) => {
                            found.push(format!("{path}.{key}: not declared"))
                        }
                        None => {}
                    }
                }
                let required = schema["required"].as_array().cloned().unwrap_or_default();
                for key in required.iter().filter_map(Value::as_str) {
                    if !fields.contains_key(key) {
                        found.push(format!("{path}.{key}: required, missing"));
                    }
                }
                found
            }
            Value::Array(items) => items
                .iter()
                .enumerate()
                .flat_map(|(index, item)| {
                    violations(&schema["items"], item, &format!("{path}[{index}]"))
                })
                .collect(),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Vec::new(),
        }
    }

    // A test's step ids are written by hand, so one that does not parse fails the test it is written in.
    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    // John Doe's marks on his home roadmap: one complete, one complete out of order, one cleared.
    fn marks() -> Vec<Mark> {
        vec![
            Mark::new(
                step("Big task"),
                MarkStatus::Complete,
                RecordStamp::Unstamped,
            ),
            Mark::new(
                step("Small task"),
                MarkStatus::Complete,
                RecordStamp::Unstamped,
            )
            .with_out_of_order(true),
            Mark::new(step("Owner"), MarkStatus::Unmarked, RecordStamp::Unstamped),
        ]
    }

    // John Doe's roadmap with something for every field and every fault, and a step owning a subtree that points back.
    fn account() -> Account {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let below = TreeId::new("t_0000000000000002").unwrap();
        let gone = TreeId::new("t_00000000000000ff").unwrap();

        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0"))
                .with_label("Big task".to_owned())
                .with_icon("star".to_owned())
                .with_color(Hue::Terracotta)
                .with_description("Big task ".repeat(30))
                .with_links(vec![Link::new(
                    "https://example.com".to_owned(),
                    "Example".to_owned(),
                )]),
            Step::new(step("Small task"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a1"))
                .with_label("Small task".to_owned())
                .with_color(Hue::Sky),
            Step::new(step("Owner"), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a2"))
                .with_label("Owner".to_owned())
                .with_branch(Some(Branch::new(below, RecordStamp::Unstamped))),
        ];
        let build = Kind::new(KindId::new("build").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(Hue::Terracotta)
            .with_label("Build".to_owned())
            .with_description("Things you make".to_owned());
        let meta = Meta::new("Home".to_owned()).with_guide("Big guide".to_owned());
        let edges = vec![
            Edge::new(step("Big task"), step("Small task")),
            Edge::new(step("Small task"), step("Big task")),
            Edge::new(step("Big task"), step("Absent task")),
            Edge::new(step("Owner"), step("Owner")),
        ];
        let removed = Pointer::new(step("Small task"), gone, RecordStamp::Unstamped);
        let home_roadmap = Roadmap::new(
            home,
            Some(meta),
            steps,
            edges,
            vec![build],
            marks(),
            vec![removed],
        )
        .unwrap();

        let leaf = Step::new(step("Leaf"), RecordStamp::Unstamped).with_ord(FracKey::new("a0"));
        let done = Mark::new(step("Leaf"), MarkStatus::Complete, RecordStamp::Unstamped);
        let back_home = Pointer::new(step("Leaf"), home, RecordStamp::Unstamped);
        let below_roadmap = Roadmap::new(
            below,
            Some(Meta::new(String::new())),
            vec![leaf],
            vec![],
            vec![],
            vec![done],
            vec![back_home],
        )
        .unwrap();

        let trees = vec![
            Tree::new(home, None),
            Tree::new(below, Some(Parent::new(home, step("Owner")))),
            Tree::new(gone, None).with_present(false),
        ];
        Account::new(
            AccountId::new("john-doe"),
            trees,
            vec![home_roadmap, below_roadmap],
        )
        .unwrap()
    }

    fn read() -> TreeRead {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);

        TreeRead::new(account(), &owner, home, TreeSeq::new(7)).unwrap().with_own_marks(marks())
    }

    #[test]
    fn the_list_fits_what_the_agents_gateway_counts_for_it() {
        let listed = Tool::all().into_iter().filter(|tool| tool.is_listed());
        let entries: Vec<Value> = listed.map(Tool::declaration).collect();

        let bytes = WireText::length(&entries);

        assert!(
            bytes <= 64 * 1024,
            "roadmap's list of tools is {bytes} bytes, and the agents' gateway counts 64 KiB for it: raise its \
             EXCHANGE_HELD and the sum in services/agents-gateway/ARCHITECTURE.md, and cut nothing from the list"
        );
    }

    // The transcript's replay reads the listed tools alone, so any other is tested by name.
    #[test]
    fn tools_list_leaves_out_take_node_alone() {
        let unlisted: Vec<String> = Tool::all()
            .into_iter()
            .filter(|tool| !tool.is_listed())
            .map(Tool::public_name)
            .collect();

        assert_eq!(unlisted, ["roadmap_take_node"]);
    }

    #[test]
    fn every_answer_holds_to_its_tools_output_schema() {
        let read = read();
        let origin = AppOrigin::new("https://app.example");
        let fields = NodeField::names();
        let writer = Caller::new(AccountId::new("john-doe"), &[Grant::Write, Grant::Delete]);
        let landed = Landed::Written(TreeSeq::new(8));
        let seed = IdSeed::new(writer.account(), None, Entropy::new([0; 16]));

        let answers: Vec<(Tool, Value)> = Tool::all()
            .into_iter()
            .map(|tool| {
                let answer = match tool {
                    Tool::GetNodes => {
                        let sent = json!({"treeId": "t_0000000000000001", "nodeIds": ["Big task", "Absent task"], "fields": fields});
                        GetNodes::new(&Arguments::new(&sent).unwrap()).unwrap().answer(&read, &origin)
                    }
                    Tool::ListTrees => {
                        let home = TreeId::new("t_0000000000000001").unwrap();
                        let dates = TreeDates::new(EpochMillis::new(1000), EpochMillis::new(2000));
                        let summaries =
                            TreeSummaries::new(read.account(), &BTreeMap::from([(home, dates)]));
                        let sent = json!({});
                        ListTrees::new(&Arguments::new(&sent).unwrap())
                            .unwrap()
                            .answer(&summaries, &origin)
                            .unwrap()
                    }
                    Tool::GetTree => {
                        let sent = json!({
                            "treeId": "t_0000000000000001",
                            "fields": fields,
                            "kindFields": KindField::names(),
                            "includeEdges": true,
                        });
                        GetTree::new(&Arguments::new(&sent).unwrap()).unwrap().answer(&read, &origin).unwrap()
                    }
                    Tool::GetDiagnostics => {
                        let sent = json!({"treeId": "t_0000000000000001"});
                        GetDiagnostics::new(&Arguments::new(&sent).unwrap()).unwrap().answer(&read)
                    }
                    Tool::GetProgress => {
                        let sent = json!({"treeId": "t_0000000000000001", "fields": ProgressField::names()});
                        GetProgress::new(&Arguments::new(&sent).unwrap()).unwrap().answer(&read)
                    }
                    Tool::FindNodes => {
                        let sent = json!({"treeId": "t_0000000000000001", "fields": fields, "limit": 1});
                        FindNodes::new(&Arguments::new(&sent).unwrap()).unwrap().answer(&read, &origin).unwrap()
                    }
                    Tool::TakeNode => {
                        let sent = json!({
                            "agent": "laptop",
                            "name": "Big laptop",
                            "folder": "f_0000000000000001",
                            "kinds": ["Developer"],
                            "ready": true,
                        });
                        let held = |step: &str, standing: HeldStanding| {
                            let tree = TreeId::new("t_0000000000000001").unwrap();
                            HeldStep::new(Parent::new(tree, StepId::new(step).unwrap()), standing)
                        };
                        let steps = AgentSteps::new(vec![
                            held("Small task", HeldStanding::Locked),
                            held("Big task", HeldStanding::Workable),
                        ]);
                        TakeNode::new(&Arguments::new(&sent).unwrap()).unwrap().answer(&steps)
                    }
                    Tool::UpdateNodes => {
                        let sent = json!({
                            "treeId": "t_0000000000000001",
                            "updates": [
                                {"nodeId": "Big task", "label": "Bigger task", "opens": "t_0000000000000002"},
                                {"nodeId": "Owner", "opens": "t_0000000000000001"},
                                {"nodeId": "Small task", "status": "none"},
                            ],
                        });
                        let call = UpdateNodes::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::ChangeEdges => {
                        let sent = json!({
                            "treeId": "t_0000000000000001",
                            "add": [{"from": "Small task", "to": "Owner"}, {"from": "Owner", "to": "Small task"}],
                        });
                        let call = ChangeEdges::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::CreateNode => {
                        let sent = json!({
                            "treeId": "t_0000000000000001",
                            "label": "New task",
                            "prerequisites": ["Absent task"],
                        });
                        let call = CreateNode::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::DeleteNode => {
                        let sent = json!({"treeId": "t_0000000000000001", "nodeId": "Small task", "prune": true});
                        let call = DeleteNode::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::ImportSubgraph => {
                        let sent = json!({
                            "treeId": "t_0000000000000001",
                            "nodes": [
                                {"id": "Big task", "label": "Bigger task", "prerequisites": ["Small task"]},
                                {"id": "New task", "prerequisites": ["Big task"], "opens": "t_0000000000000002"},
                            ],
                            "kinds": [{"id": "build", "hue": "terracotta"}],
                            "progress": [{"nodeId": "Small task", "status": "none"}, {"nodeId": "Ghost task", "status": "complete"}],
                            "prerequisiteMode": "replace",
                        });
                        let call = ImportSubgraph::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::CreateTree => {
                        let sent = json!({
                            "title": "New roadmap",
                            "kinds": [{"id": "build", "hue": "terracotta", "label": "Build"}, {"id": "learn", "hue": "olive"}],
                        });
                        let call = CreateTree::new(&Arguments::new(&sent).unwrap(), &origin).unwrap();
                        let founding = create_tree::plan(&account(), &writer, &seed, call.tree()).unwrap();
                        call.answer(&TreeCreated::new(founding.tree(), call.tree().legend().clone()))
                    }
                    Tool::CreateSubtree => {
                        let sent = json!({
                            "treeId": "t_0000000000000001",
                            "nodeId": "Big task",
                            "kinds": [{"id": "build", "hue": "terracotta"}],
                        });
                        let call = CreateSubtree::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = create_subtree::plan(&account(), &writer, &seed, call.holder(), call.subtree());
                        let placed = planned.unwrap();
                        let kept = TreeId::new("t_0000000000000003").unwrap();
                        call.answer(&SubtreeAnswer::new(placed, kept, false, TreeSeq::new(7)))
                    }
                    Tool::DeleteTree => {
                        let sent = json!({"treeId": "t_0000000000000001"});
                        let call = DeleteTree::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::UpdateTree => {
                        let sent = json!({"treeId": "t_0000000000000001", "title": "Home"});
                        let call = UpdateTree::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::UpdateFolders => {
                        let sent = json!({
                            "rows": [
                                {"op": "create", "name": "Big folder"},
                                {"op": "file", "treeId": "t_0000000000000001", "folderId": ""},
                                {"op": "delete", "folderId": "f_00000000000000ff", "roadmaps": []},
                            ],
                        });
                        let call = UpdateFolders::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer, &seed).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt())).unwrap()
                    }
                    Tool::AddKind => {
                        let sent = json!({"treeId": "t_0000000000000001", "id": "learn", "hue": "olive"});
                        let call = AddKind::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::RemoveKind => {
                        let added = json!({"treeId": "t_0000000000000001", "id": "learn", "hue": "olive"});
                        let adding = AddKind::new(&Arguments::new(&added).unwrap()).unwrap();
                        let with_learn = account().with_writes(adding.edit().plan(account(), &writer).unwrap().writes());

                        let sent = json!({"treeId": "t_0000000000000001", "kindId": "learn"});
                        let call = RemoveKind::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(with_learn, &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                    Tool::UpdateKind => {
                        let sent = json!({"treeId": "t_0000000000000001", "id": "build", "hue": "plum"});
                        let call = UpdateKind::new(&Arguments::new(&sent).unwrap()).unwrap();
                        let planned = call.edit().plan(account(), &writer).unwrap();
                        serde_json::from_str(&call.reply(planned.receipt(), landed)).unwrap()
                    }
                };
                (tool, answer)
            })
            .collect();

        let found: Vec<String> = answers
            .iter()
            .flat_map(|(tool, answer)| violations(&tool.output_schema(), answer, tool.name()))
            .collect();
        let covered: Vec<(&str, Vec<&str>)> = answers
            .iter()
            .map(|(tool, answer)| {
                let keys = answer.as_object().unwrap().keys().map(String::as_str).collect();
                (tool.name(), keys)
            })
            .collect();
        assert_eq!(found, Vec::<String>::new());
        assert_eq!(
            covered,
            [
                (
                    "get_nodes",
                    vec!["missingNodeIds", "nodes", "seq", "treeId"]
                ),
                (
                    "update_nodes",
                    vec![
                        "applied",
                        "changedNodeIds",
                        "diagnosticsClean",
                        "dryRun",
                        "introducedDiagnostics",
                        "opensError",
                        "opensRefused",
                        "progress",
                        "seq",
                        "treeId",
                        "unchangedNodeIds"
                    ]
                ),
                (
                    "change_edges",
                    vec![
                        "addedEdges",
                        "applied",
                        "diagnosticsClean",
                        "dryRun",
                        "introducedDiagnostics",
                        "removedEdges",
                        "seq",
                        "treeId",
                        "unchangedEdges"
                    ]
                ),
                ("create_tree", vec!["kinds", "treeId", "url"]),
                (
                    "create_subtree",
                    vec!["created", "kindsError", "parentSeq", "subtree"]
                ),
                ("list_trees", vec!["trees"]),
                ("delete_tree", vec!["branch", "deleted", "id", "removed"]),
                ("get_tree", vec!["count", "edges", "seq", "tree"]),
                ("update_tree", vec!["applied", "seq", "unchanged"]),
                ("update_folders", vec!["applied", "rows"]),
                (
                    "get_diagnostics",
                    vec![
                        "cycles",
                        "dangling",
                        "danglingPointers",
                        "selfEdges",
                        "smells",
                        "treeLoops"
                    ]
                ),
                ("get_progress", vec!["cleared", "completed", "outOfOrder"]),
                ("find_nodes", vec!["count", "nextCursor", "nodes"]),
                (
                    "create_node",
                    vec![
                        "applied",
                        "diagnosticsClean",
                        "id",
                        "introducedDiagnostics",
                        "kind",
                        "seq"
                    ]
                ),
                (
                    "delete_node",
                    vec![
                        "applied",
                        "diagnosticsClean",
                        "id",
                        "ids",
                        "introducedDiagnostics",
                        "pruned",
                        "seq"
                    ]
                ),
                (
                    "add_kind",
                    vec![
                        "applied",
                        "diagnosticsClean",
                        "id",
                        "introducedDiagnostics",
                        "seq"
                    ]
                ),
                (
                    "remove_kind",
                    vec![
                        "applied",
                        "diagnosticsClean",
                        "id",
                        "introducedDiagnostics",
                        "seq"
                    ]
                ),
                (
                    "update_kind",
                    vec![
                        "applied",
                        "diagnosticsClean",
                        "id",
                        "introducedDiagnostics",
                        "repaintedNodes",
                        "seq"
                    ]
                ),
                (
                    "import_subgraph",
                    vec![
                        "diagnosticsClean",
                        "edges",
                        "graphApplied",
                        "imported",
                        "introducedDiagnostics",
                        "keptEdgeCount",
                        "keptEdges",
                        "kindCollisions",
                        "kinds",
                        "newKinds",
                        "newNodes",
                        "nodeCollisions",
                        "nodes",
                        "prerequisiteMode",
                        "progress",
                        "progressApplied",
                        "progressError",
                        "progressSkipped",
                        "removedEdges",
                        "seq",
                        "tombstoned"
                    ]
                ),
                ("take_node", vec!["holds", "node"]),
            ]
        );
    }

    #[test]
    fn the_schema_checker_names_each_value_a_schema_refuses_by_its_path() {
        let found_wrong =
            json!({"count": "two", "extra": true, "nodes": [12, {"id": 12, "colour": "sky"}]});
        let tree_wrong = json!({"count": 1});
        let diagnostics_wrong = json!({
            "cycles": [],
            "dangling": [{"from": "Big task"}],
            "selfEdges": [],
            "smells": [{"kind": "empty-icon", "hue": 3}],
        });

        let mut found = violations(&Tool::FindNodes.output_schema(), &found_wrong, "find_nodes");
        found.extend(violations(
            &Tool::GetTree.output_schema(),
            &tree_wrong,
            "get_tree",
        ));
        found.extend(violations(
            &Tool::GetDiagnostics.output_schema(),
            &diagnostics_wrong,
            "get_diagnostics",
        ));

        assert_eq!(
            found,
            [
                "find_nodes.count: wanted integer, got string",
                "find_nodes.extra: not declared",
                "find_nodes.nodes[0]: wanted object, got integer",
                "find_nodes.nodes[1].colour: not declared",
                "find_nodes.nodes[1].id: wanted string, got integer",
                "get_tree.seq: required, missing",
                "get_tree.tree: required, missing",
                "get_diagnostics.dangling[0].to: required, missing",
                "get_diagnostics.smells[0].hue: wanted string, got integer",
            ]
        );
    }
}

use std::collections::BTreeSet;

use actions::edits::{AccountReplies, Sending};
use actions::update_folders::UpdateFolders as Updating;
use product_roadmap::folders::SentFolderName;
use product_roadmap::ids::{FolderId, TreeId};
use product_roadmap::plans::planned::Filing;
use product_roadmap::plans::update_folders::{
    FolderAnswer, FolderDeletion, FolderEdit, FolderRow, FolderRows, NewFolder,
};
use product_roadmap::values::GuideText;
use serde_json::{Value, json};
use service_mcp::arguments::{ArgumentRefusal, Arguments};
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments, SentText};
use crate::catalogue::Tool;

// What one row of `update_folders` does, by the `op` it sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderOp {
    Create,
    Change,
    File,
    Delete,
    Ungroup,
}

impl FolderOp {
    pub fn all() -> [FolderOp; 5] {
        [
            FolderOp::Create,
            FolderOp::Change,
            FolderOp::File,
            FolderOp::Delete,
            FolderOp::Ungroup,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            FolderOp::Create => "create",
            FolderOp::Change => "change",
            FolderOp::File => "file",
            FolderOp::Delete => "delete",
            FolderOp::Ungroup => "ungroup",
        }
    }

    pub fn names() -> Vec<&'static str> {
        FolderOp::all().into_iter().map(FolderOp::name).collect()
    }

    pub fn vocabulary() -> Vec<(&'static str, FolderOp)> {
        FolderOp::all().into_iter().map(|op| (op.name(), op)).collect()
    }
}

// `update_folders`: the caller's folders made, renamed, re-guided, filled, deleted and ungrouped, row by row.
pub struct UpdateFolders {
    edit: Updating,
    sending: Sending,
}

impl UpdateFolders {
    pub fn new(arguments: &Arguments<'_>) -> Result<UpdateFolders, Refusal> {
        let Some(sent_rows) = arguments.objects("rows", FolderRows::MAX_ROWS)? else {
            return Err(ArgumentRefusal::MissingArgument {
                path: "rows".to_owned(),
            }
            .into());
        };
        let request = arguments.request_id()?;

        let mut rows = Vec::with_capacity(sent_rows.len());
        for row in &sent_rows {
            let Some(op) = row.optional_one_of("op", &FolderOp::vocabulary())? else {
                return Err(Refusal::MissingOneOf {
                    path: row.path("op"),
                    legal: FolderOp::names(),
                });
            };
            let folder_row = match op {
                FolderOp::Create => {
                    let Some(name) = UpdateFolders::name(row)? else {
                        return Err(ArgumentRefusal::MissingArgument {
                            path: row.path("name"),
                        }
                        .into());
                    };
                    FolderRow::Create(NewFolder::new(name, UpdateFolders::guide(row)?))
                }
                FolderOp::Change => {
                    let folder = UpdateFolders::folder(row)?;
                    let name = UpdateFolders::name(row)?;
                    let guide = UpdateFolders::guide(row)?;
                    FolderRow::Change(FolderEdit::new(folder, name, guide))
                }
                FolderOp::File => {
                    let tree = row.required_string("treeId", Some(Arguments::ID_CHARS))?;
                    let tree = TreeId::new(tree).map_err(|_| Refusal::NoSuchTree {
                        tree: tree.to_owned(),
                    })?;
                    let Some(filing) = row.filing("folderId")? else {
                        return Err(ArgumentRefusal::MissingArgument {
                            path: row.path("folderId"),
                        }
                        .into());
                    };
                    FolderRow::File { tree, filing }
                }
                FolderOp::Delete => {
                    let folder = UpdateFolders::folder(row)?;
                    let sent =
                        row.ids("roadmaps", usize::MAX, Arguments::ID_CHARS)?.unwrap_or_default();
                    let mut roadmaps = BTreeSet::new();
                    for tree in sent {
                        let tree = TreeId::new(tree).map_err(|_| Refusal::NoSuchTree {
                            tree: tree.to_owned(),
                        })?;
                        roadmaps.insert(tree);
                    }
                    FolderRow::Delete(FolderDeletion::new(folder, roadmaps))
                }
                FolderOp::Ungroup => FolderRow::Ungroup(UpdateFolders::folder(row)?),
            };
            rows.push(folder_row);
        }

        let rows = FolderRows::new(rows).map_err(|error| Refusal::Plan {
            tool: Tool::UpdateFolders,
            error,
        })?;
        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(UpdateFolders {
            edit: Updating::new(rows),
            sending,
        })
    }

    pub fn edit(&self) -> &Updating {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }

    // A row's `folderId`, required: a folder of the caller's, or no such folder.
    pub fn folder(row: &Arguments<'_>) -> Result<FolderId, Refusal> {
        match row.filing("folderId")? {
            Some(Filing::Into(folder)) => Ok(folder),
            Some(Filing::Out) | None => Err(ArgumentRefusal::MissingArgument {
                path: row.path("folderId"),
            }
            .into()),
        }
    }

    pub fn name(row: &Arguments<'_>) -> Result<Option<SentFolderName>, Refusal> {
        let Some(name) = row.optional_string("name", Some(SentFolderName::MAX_CHARS))? else {
            return Ok(None);
        };

        SentFolderName::new(name).map(Some).map_err(|error| Refusal::TextsTooLong {
            texts: vec![SentText::new(row.path("name"), error)],
        })
    }

    pub fn guide(row: &Arguments<'_>) -> Result<Option<GuideText>, Refusal> {
        let Some(guide) = row.optional_string("guide", Some(GuideText::MAX_CHARS))? else {
            return Ok(None);
        };

        GuideText::new(guide).map(Some).map_err(|error| Refusal::TextsTooLong {
            texts: vec![SentText::new(row.path("guide"), error)],
        })
    }
}

impl AccountReplies<Vec<FolderAnswer>> for UpdateFolders {
    fn reply(&self, receipt: &Vec<FolderAnswer>) -> String {
        let folder_ids = |folders: &[FolderId]| -> Vec<String> {
            folders.iter().map(|folder| folder.text()).collect()
        };

        let mut rows = Vec::with_capacity(receipt.len());
        for answer in receipt {
            let row = match answer {
                FolderAnswer::Created(folder) => {
                    json!({"op": FolderOp::Create.name(), "folderId": folder.text()})
                }
                FolderAnswer::Changed { folder, unchanged } => {
                    let mut row = json!({"op": FolderOp::Change.name(), "folderId": folder.text()});
                    if *unchanged {
                        row["unchanged"] = json!(true);
                    }
                    row
                }
                FolderAnswer::Filed { tree, unchanged } => {
                    let mut row = json!({"op": FolderOp::File.name(), "treeId": tree.text()});
                    if *unchanged {
                        row["unchanged"] = json!(true);
                    }
                    row
                }
                FolderAnswer::Deleted { folders, removal } => {
                    let roadmaps: Vec<String> =
                        removal.roadmaps().iter().map(|tree| tree.text()).collect();
                    json!({
                        "op": FolderOp::Delete.name(),
                        "folderIds": folder_ids(folders),
                        "removed": {
                            "roadmaps": roadmaps,
                            "subtrees": removal.subtrees(),
                            "steps": removal.steps(),
                        },
                    })
                }
                FolderAnswer::Ungrouped { folders } => {
                    json!({"op": FolderOp::Ungroup.name(), "folderIds": folder_ids(folders)})
                }
            };
            rows.push(row);
        }

        let reply: Value = json!({"applied": true, "rows": rows});
        WireText::new(&reply).into_string()
    }
}

#[cfg(test)]
mod tests {
    use actions::edits::{AccountEdit, AccountReplies};
    use product_roadmap::account::Account;
    use product_roadmap::ids::{AccountId, Entropy, IdSeed, TreeId};
    use product_roadmap::plans::planned::{Caller, Grant};
    use product_roadmap::records::{Meta, Tree};
    use product_roadmap::roadmap::Roadmap;
    use serde_json::json;

    use super::*;

    fn refused(sent: Value) -> String {
        match UpdateFolders::new(&Arguments::new(&sent).unwrap()) {
            Ok(_) => "read".to_owned(),
            Err(refusal) => refusal.sentence(Tool::UpdateFolders),
        }
    }

    #[test]
    fn each_row_reads_by_its_op_and_answers_what_it_did_in_order() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let roadmap = Roadmap::new(
            home,
            Some(Meta::new("Big roadmap".to_owned())),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        );
        let account = Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(home, None)],
            vec![roadmap.unwrap()],
        );
        let writer = Caller::new(AccountId::new("john-doe"), &[Grant::Write, Grant::Delete]);
        let seed = IdSeed::new(writer.account(), None, Entropy::new([0; 16]));
        let sent = json!({
            "rows": [
                {"op": "create", "name": "Big folder", "guide": "Big guide"},
                {"op": "file", "treeId": "t_0000000000000001", "folderId": ""},
                {"op": "delete", "folderId": "f_00000000000000ff", "roadmaps": []},
            ],
        });

        let call = UpdateFolders::new(&Arguments::new(&sent).unwrap()).unwrap();
        let planned = call.edit().plan(account.unwrap(), &writer, &seed).unwrap();
        let answer: Value = serde_json::from_str(&call.reply(planned.receipt())).unwrap();

        assert_eq!(
            answer,
            json!({
                "applied": true,
                "rows": [
                    {"op": "create", "folderId": seed.folder(0).text()},
                    {"op": "file", "treeId": "t_0000000000000001", "unchanged": true},
                    {"op": "delete", "folderIds": [], "removed": {"roadmaps": [], "subtrees": 0, "steps": 0}},
                ],
            })
        );
    }

    #[test]
    fn a_row_is_refused_by_its_path_before_anything_is_planned() {
        let refusals = [
            refused(json!({})),
            refused(json!({"rows": []})),
            refused(json!({"rows": [{"name": "Big folder"}]})),
            refused(json!({"rows": [{"op": "move"}]})),
            refused(json!({"rows": [{"op": "create", "name": "Big folder"}, {"op": "create"}]})),
            refused(
                json!({"rows": [{"op": "change", "folderId": "Big folder", "name": "Small folder"}]}),
            ),
            refused(json!({"rows": [{"op": "change", "folderId": "f_00000000000000ff"}]})),
            refused(json!({"rows": [{"op": "file", "treeId": "t_0000000000000001"}]})),
            refused(json!({"rows": [{"op": "ungroup", "folderId": ""}]})),
        ];

        assert_eq!(
            refusals,
            [
                "roadmap_update_folders: missing required argument \"rows\"",
                "roadmap_update_folders: rows has 0 items, max 200",
                "roadmap_update_folders: missing required argument \"rows[0].op\", one of {create, change, file, \
                 delete, ungroup}",
                "roadmap_update_folders: rows[0].op \"move\" is not one of {create, change, file, delete, ungroup}",
                "roadmap_update_folders: missing required argument \"rows[1].name\"",
                "roadmap_update_folders: no folder \"Big folder\" of yours. Call list_trees without \"folder\" to \
                 see each roadmap's folder.",
                "roadmap_update_folders: rows[0] sets nothing — pass at least one of name, guide.",
                "roadmap_update_folders: missing required argument \"rows[0].folderId\"",
                "roadmap_update_folders: missing required argument \"rows[0].folderId\"",
            ]
        );
    }
}

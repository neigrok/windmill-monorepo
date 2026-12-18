use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::declarations::fields::FieldKind;
use sync_core::declarations::identity::{IdRule, Identity};
use sync_core::declarations::types::{DeadRows, TypeDecl};
use sync_core::digest::RowHash;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};

// Where the C++ server keeps one type's records: a table of its own, one row per record, the envelope beside each
// field's value column, which is the field's name in snake case (PgRoadmap.cpp's TableMap, PgTableType.cpp).
pub struct TypedTable {
    type_decl: Arc<TypeDecl>,
    table: &'static str,
    keeps_revisions: bool,
}

impl TypedTable {
    // Each roadmap type's table as db/schema.sql builds it, and whether `<table>_revisions` keeps its text's heads.
    const TABLES: [(&str, &str, bool); 14] = [
        ("tree", "roadmap_trees", false),
        ("meta", "roadmap_metas", false),
        ("node", "roadmap_nodes", false),
        ("edge", "roadmap_edges", false),
        ("kind", "roadmap_kinds", false),
        ("progress", "roadmap_progress", false),
        ("pointer", "roadmap_pointers", false),
        ("subtask", "roadmap_subtasks", false),
        ("stepLink", "roadmap_step_links", false),
        ("stepNote", "roadmap_step_notes", true),
        ("coachThread", "roadmap_coach_threads", false),
        ("coachMessage", "roadmap_coach_messages", false),
        ("coachProposal", "roadmap_coach_proposals", false),
        ("coachWriteFate", "roadmap_coach_write_fates", false),
    ];

    // The type's table, where the C++ server keeps one for it.
    pub fn new(type_decl: &Arc<TypeDecl>) -> Option<TypedTable> {
        let (_, table, keeps_revisions) =
            Self::TABLES.into_iter().find(|(type_name, _, _)| *type_name == type_decl.name())?;

        Some(TypedTable {
            type_decl: Arc::clone(type_decl),
            table,
            keeps_revisions,
        })
    }

    pub fn table(&self) -> &'static str {
        self.table
    }

    pub fn type_decl(&self) -> &Arc<TypeDecl> {
        &self.type_decl
    }

    // Every row of the scopes named, each whole as one JSON object of its columns, in the order the feed reads them.
    pub fn rows_statement(&self) -> String {
        format!(
            "select scope_key, to_jsonb(stored)::text as columns from {} stored
             where scope_key = any($1) order by scope_key collate \"C\", id collate \"C\"",
            self.table
        )
    }

    // The superseded heads its text keeps, where it keeps any.
    pub fn revisions_statement(&self) -> Option<String> {
        if !self.keeps_revisions {
            return None;
        }

        Some(format!(
            "select scope_key, id, field, rev, text from {}_revisions
             where scope_key = any($1) order by scope_key collate \"C\", id collate \"C\", field collate \"C\", rev",
            self.table
        ))
    }

    // A record's id as its column keeps it: the id itself, or a tuple's JCS.
    pub fn record_id(&self, column: &str) -> Option<Json> {
        match self.type_decl.identity() {
            Identity::Keyed {
                key: IdRule::Tuple(_),
                ..
            } => Json::parse(column.as_bytes()).ok(),
            Identity::Keyed { .. }
            | Identity::Minted { .. }
            | Identity::Derived { .. }
            | Identity::Singleton { .. } => Some(Json::String(column.into())),
        }
    }

    // The row as the C++ feed returns it from its columns: `t`, `id`, `seq`, `rc` and `ru`; `born` where its ids are
    // born; `life` where its type has one, alive where no dead row is kept; each register whose stamp is set, each
    // text whose rev is set, and each serial set. The column it cannot read, where there is one.
    pub fn rebuilt_row(&self, columns: &Json) -> Result<RebuiltRow, Box<str>> {
        let set = |column: &str| columns.get(column).filter(|value| **value != Json::Null);
        let required = |column: &str| set(column).cloned().ok_or_else(|| Box::<str>::from(column));

        let mut row = BTreeMap::new();
        row.insert("t".into(), Json::String(self.type_decl.name().into()));
        let id = set("id").and_then(Json::as_str).and_then(|id| self.record_id(id));
        row.insert("id".into(), id.ok_or("id")?);
        row.insert("seq".into(), required("seq")?);
        row.insert("rc".into(), required("rc")?);
        row.insert("ru".into(), required("ru")?);

        if self.type_decl.identity().is_born() {
            row.insert("born".into(), required("born")?);
        }
        if self.type_decl.life() {
            let state = match self.type_decl.dead_rows() {
                Some(DeadRows::Keep) => required("life")?,
                Some(DeadRows::Spent) | None => Json::String("alive".into()),
            };
            let life = [state, required("life_stamp")?];
            row.insert("life".into(), Json::Array(Box::new(life)));
        }

        let mut registers = BTreeMap::new();
        let mut texts = BTreeMap::new();
        let mut serials = BTreeMap::new();
        for field in self.type_decl.fields() {
            let column: String = field
                .name()
                .chars()
                .flat_map(|character| match character.is_ascii_uppercase() {
                    true => vec!['_', character.to_ascii_lowercase()],
                    false => vec![character],
                })
                .collect();
            let value = set(&column).cloned();

            match field.kind() {
                FieldKind::Text => {
                    let Some(rev) = set(&format!("{column}_rev")).cloned() else {
                        continue;
                    };
                    let merged = required(&format!("{column}_merged"))?;
                    let text = BTreeMap::from([
                        ("merged".into(), merged),
                        ("rev".into(), rev),
                        ("text".into(), value.unwrap_or(Json::String("".into()))),
                    ]);
                    texts.insert(field.name().into(), Json::Object(Object::new(text)));
                }
                FieldKind::Serial(_) => {
                    if let Some(value) = value {
                        serials.insert(field.name().into(), value);
                    }
                }
                FieldKind::Lww
                | FieldKind::Ranked(_)
                | FieldKind::Fww
                | FieldKind::Const
                | FieldKind::Time => {
                    let Some(stamp) = set(&format!("{column}_stamp")).cloned() else {
                        continue;
                    };
                    let register = [value.unwrap_or(Json::Null), stamp];
                    registers.insert(field.name().into(), Json::Array(Box::new(register)));
                }
            }
        }
        for (part, members) in [("f", registers), ("x", texts), ("v", serials)] {
            if !members.is_empty() {
                row.insert(part.into(), Json::Object(Object::new(members)));
            }
        }

        Ok(RebuiltRow::new(Json::Object(Object::new(row))))
    }
}

// A row rebuilt from its typed table, the JSON the C++ server hashed for its scope's digest.
#[derive(Clone, Debug, PartialEq)]
pub struct RebuiltRow {
    json: Json,
}

impl RebuiltRow {
    pub fn new(json: Json) -> RebuiltRow {
        RebuiltRow { json }
    }

    pub fn json(&self) -> &Json {
        &self.json
    }

    pub fn type_name(&self) -> &str {
        self.json.get("t").and_then(Json::as_str).unwrap_or("")
    }

    // Its id's JCS, as the store orders and names records by it.
    pub fn id(&self) -> Canonical {
        Canonical::new(self.json.get("id").unwrap_or(&Json::Null))
    }

    // Alive where its life is absent or alive: a dead row counts in no digest.
    pub fn is_alive(&self) -> bool {
        let state = self.json.get("life").and_then(Json::as_array).and_then(<[Json]>::first);
        state.and_then(Json::as_str) != Some("dead")
    }

    // What it adds to its scope's digest: the hash of its JCS while it is alive.
    pub fn hash(&self) -> Option<RowHash> {
        if !self.is_alive() {
            return None;
        }

        Some(RowHash::new(&Canonical::new(&self.json)))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;

    use super::*;

    // The table of a type of the C++ server's registry, the one the tables are read by.
    fn table(type_name: &str) -> TypedTable {
        let document =
            include_bytes!("../../../../../packages/api-contract/sync/roadmap.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        TypedTable::new(registry.type_decl(type_name).unwrap()).unwrap()
    }

    // A row is its columns as the C++ feed reads them: registers whose stamp is set, the text whose rev is, an alive
    // life where no dead row is kept, and a tuple id from its JCS.
    #[test]
    fn a_row_is_rebuilt_from_its_columns_as_the_cpp_feed_reads_them() {
        let node = br#"{"scope_key": "tree:t_00000000000000a1", "id": "tie-a-bowline", "seq": 3, "rc": 1000,
            "ru": 2000, "born": "1000:0:r_johndoe00001", "life": "alive", "life_stamp": "1000:0:r_johndoe00001",
            "label": "Tie a bowline", "label_stamp": "2000:0:r_johndoe00001", "icon": null, "icon_stamp": null,
            "color": null, "color_stamp": "1000:0:r_johndoe00001", "ord": null, "ord_stamp": null, "status": null,
            "status_stamp": null, "description": null, "description_stamp": null,
            "links": [{"label": "Big task", "url": "https://example.com"}], "links_stamp": "1000:0:r_johndoe00001",
            "branch": null, "branch_stamp": null}"#;
        let note = br#"{"scope_key": "acct:00000000-0000-4000-8000-00000000000a/roadmap", "id": "tie-a-bowline",
            "seq": 4, "rc": 1000, "ru": 3000, "text": null, "text_rev": 2, "text_merged": false}"#;
        let edge = br#"{"scope_key": "tree:t_00000000000000a1", "id": "[\"read-a-chart\",\"tie-a-bowline\"]",
            "seq": 5, "rc": 1000, "ru": 1000, "life": "dead", "life_stamp": "1000:0:r_johndoe00001"}"#;
        let subtask = br#"{"scope_key": "acct:00000000-0000-4000-8000-00000000000a/overlay/t_00000000000000a1",
            "id": "s_0000000000000001", "seq": 6, "rc": 1000, "ru": 1000, "born": "1000:0:r_johndoe00001",
            "life_stamp": "1000:0:r_johndoe00001", "step": null, "step_stamp": null, "label": null,
            "label_stamp": null, "done": true, "done_stamp": "1000:0:r_johndoe00001", "ord": null,
            "ord_stamp": null}"#;
        let tables = [
            ("node", &node[..]),
            ("stepNote", &note[..]),
            ("edge", &edge[..]),
            ("subtask", &subtask[..]),
        ];

        let rebuilt: Vec<String> = tables
            .into_iter()
            .map(|(type_name, columns)| {
                let row = table(type_name).rebuilt_row(&Json::parse(columns).unwrap()).unwrap();
                Canonical::new(row.json()).into_string()
            })
            .collect();

        assert_eq!(
            rebuilt,
            [
                r#"{"born":"1000:0:r_johndoe00001","f":{"color":[null,"1000:0:r_johndoe00001"],"label":["Tie a bowline","2000:0:r_johndoe00001"],"links":[[{"label":"Big task","url":"https://example.com"}],"1000:0:r_johndoe00001"]},"id":"tie-a-bowline","life":["alive","1000:0:r_johndoe00001"],"rc":1000,"ru":2000,"seq":3,"t":"node"}"#,
                r#"{"id":"tie-a-bowline","rc":1000,"ru":3000,"seq":4,"t":"stepNote","x":{"text":{"merged":false,"rev":2,"text":""}}}"#,
                r#"{"id":["read-a-chart","tie-a-bowline"],"life":["dead","1000:0:r_johndoe00001"],"rc":1000,"ru":1000,"seq":5,"t":"edge"}"#,
                r#"{"born":"1000:0:r_johndoe00001","f":{"done":[true,"1000:0:r_johndoe00001"]},"id":"s_0000000000000001","life":["alive","1000:0:r_johndoe00001"],"rc":1000,"ru":1000,"seq":6,"t":"subtask"}"#,
            ]
        );
    }

    #[test]
    fn a_row_without_a_column_its_type_requires_names_the_column() {
        let tree = br#"{"scope_key": "acct:00000000-0000-4000-8000-00000000000a/roadmap", "id": "t_00000000000000a1",
            "seq": 1, "rc": 1000, "ru": 1000, "born": "1000:0:r_johndoe00001", "life": "alive", "life_stamp": null,
            "parent": null, "parent_stamp": null}"#;

        let refused = table("tree").rebuilt_row(&Json::parse(tree).unwrap()).unwrap_err();

        assert_eq!(&*refused, "life_stamp");
    }
}

use std::collections::BTreeMap;
use std::sync::Arc;

use sqlx::{AssertSqlSafe, Postgres, Row, Transaction};
use sync_core::declarations::fields::FieldKind;
use sync_core::declarations::identity::{IdRule, Identity};
use sync_core::declarations::types::{DeadRows, TypeDecl};
use sync_core::digest::RowHash;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::seq::Seq;

use crate::errors::CopyError;
use crate::source::{SourceRevision, SourceScope};

// Where the C++ server keeps one type's records, a column per field (PgRoadmap.cpp's TableMap, PgTableType.cpp).
pub struct TypedTable {
    type_decl: Arc<TypeDecl>,
    table: &'static str,
    revisions_table: Option<&'static str>,
}

impl TypedTable {
    // Each roadmap type's table as db/schema.sql builds it, and the table that keeps its text's heads, if any.
    const TABLES: [(&str, &str, Option<&str>); 14] = [
        ("tree", "roadmap_trees", None),
        ("meta", "roadmap_metas", None),
        ("node", "roadmap_nodes", None),
        ("edge", "roadmap_edges", None),
        ("kind", "roadmap_kinds", None),
        ("progress", "roadmap_progress", None),
        ("pointer", "roadmap_pointers", None),
        ("subtask", "roadmap_subtasks", None),
        ("stepLink", "roadmap_step_links", None),
        (
            "stepNote",
            "roadmap_step_notes",
            Some("roadmap_step_notes_revisions"),
        ),
        ("coachThread", "roadmap_coach_threads", None),
        ("coachMessage", "roadmap_coach_messages", None),
        ("coachProposal", "roadmap_coach_proposals", None),
        ("coachWriteFate", "roadmap_coach_write_fates", None),
    ];

    // The type's table, where the C++ server keeps one for it.
    pub fn new(type_decl: &Arc<TypeDecl>) -> Option<TypedTable> {
        let (_, table, revisions_table) =
            Self::TABLES.into_iter().find(|(type_name, _, _)| *type_name == type_decl.name())?;

        Some(TypedTable {
            type_decl: Arc::clone(type_decl),
            table,
            revisions_table,
        })
    }

    pub fn table(&self) -> &'static str {
        self.table
    }

    // Every row of the scopes read, each rebuilt as the C++ feed returns it, into the scope it belongs to.
    pub async fn read_rows(
        &self,
        snapshot: &mut Transaction<'static, Postgres>,
        scopes: &mut BTreeMap<String, SourceScope>,
    ) -> Result<(), CopyError> {
        let unread_table = |error: sqlx::Error| CopyError::source(self.table, &error);
        let keys: Vec<&String> = scopes.keys().collect();
        let statement = format!(
            "select scope_key, id, to_jsonb(stored)::text as columns from {} stored
             where scope_key = any($1) order by scope_key collate \"C\", id collate \"C\"",
            self.table
        );
        let rows = sqlx::query(AssertSqlSafe(statement))
            .bind(keys)
            .fetch_all(&mut **snapshot)
            .await
            .map_err(unread_table)?;

        for row in rows {
            let scope_key: String = row.try_get("scope_key").map_err(unread_table)?;
            let id: String = row.try_get("id").map_err(unread_table)?;
            let columns: String = row.try_get("columns").map_err(unread_table)?;

            let unread = |column: &str| CopyError::UnreadColumn {
                table: self.table,
                key: format!("{scope_key} {id}").into(),
                column: column.into(),
            };
            let columns = Json::parse(columns.as_bytes()).map_err(|_| unread("row"))?;
            let rebuilt = self.rebuilt_row(&columns).map_err(|column| unread(&column))?;

            let Some(scope) = scopes.get_mut(&scope_key) else {
                return Err(unread("scope_key"));
            };
            scope.add_row(rebuilt);
        }

        Ok(())
    }

    // The superseded heads its text keeps, where it keeps any, into the scope they belong to.
    pub async fn read_revisions(
        &self,
        snapshot: &mut Transaction<'static, Postgres>,
        scopes: &mut BTreeMap<String, SourceScope>,
    ) -> Result<(), CopyError> {
        let Some(revisions_table) = self.revisions_table else {
            return Ok(());
        };

        let unread_table = |error: sqlx::Error| CopyError::source(revisions_table, &error);
        let keys: Vec<&String> = scopes.keys().collect();
        let statement = format!(
            "select scope_key, id, field, rev, text from {revisions_table}
             where scope_key = any($1) order by scope_key collate \"C\", id collate \"C\", field collate \"C\", rev"
        );
        let revisions = sqlx::query(AssertSqlSafe(statement))
            .bind(keys)
            .fetch_all(&mut **snapshot)
            .await
            .map_err(unread_table)?;

        for revision in revisions {
            let scope_key: String = revision.try_get("scope_key").map_err(unread_table)?;
            let id: String = revision.try_get("id").map_err(unread_table)?;
            let field: String = revision.try_get("field").map_err(unread_table)?;
            let rev: i64 = revision.try_get("rev").map_err(unread_table)?;
            let text: String = revision.try_get("text").map_err(unread_table)?;

            let unread = |column: &str| CopyError::UnreadColumn {
                table: revisions_table,
                key: format!("{scope_key} {id} {field} {rev}").into(),
                column: column.into(),
            };
            let record_id = self.record_id(&id).ok_or_else(|| unread("id"))?;
            let rev = Seq::new(rev.cast_unsigned()).ok_or_else(|| unread("rev"))?;
            let kept = SourceRevision::new(
                self.type_decl.name(),
                Canonical::new(&record_id),
                &field,
                rev,
                &text,
            );

            let Some(scope) = scopes.get_mut(&scope_key) else {
                return Err(unread("scope_key"));
            };
            scope.add_revision(kept);
        }

        Ok(())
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

    // The row as the C++ feed returns it from its columns (PgTableType::rowOf), or the column it cannot read.
    pub fn rebuilt_row(&self, columns: &Json) -> Result<RebuiltRow, Box<str>> {
        let mut row = self.rebuilt_envelope(columns)?;
        row.extend(self.rebuilt_fields(columns)?);

        Ok(RebuiltRow::new(Json::Object(Object::new(row))))
    }

    // `t`, `id`, `seq`, `rc` and `ru`, `born` where its ids are born, `life` where its type has one.
    pub fn rebuilt_envelope(&self, columns: &Json) -> Result<BTreeMap<Box<str>, Json>, Box<str>> {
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

        Ok(row)
    }

    // Each register whose stamp is set as `f`, each text whose rev is set as `x`, each serial set as `v`; no part empty.
    pub fn rebuilt_fields(&self, columns: &Json) -> Result<BTreeMap<Box<str>, Json>, Box<str>> {
        let set = |column: &str| columns.get(column).filter(|value| **value != Json::Null);
        let required = |column: &str| set(column).cloned().ok_or_else(|| Box::<str>::from(column));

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

        let mut parts = BTreeMap::new();
        for (part, members) in [("f", registers), ("x", texts), ("v", serials)] {
            if !members.is_empty() {
                parts.insert(part.into(), Json::Object(Object::new(members)));
            }
        }
        Ok(parts)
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

    // The row less the registers, texts and serials of the fields named.
    pub fn without_fields(&self, fields: &[Box<str>]) -> Json {
        let Json::Object(members) = &self.json else {
            return self.json.clone();
        };

        let mut kept = BTreeMap::new();
        for (name, value) in members.members() {
            let ("f" | "x" | "v", Json::Object(parts)) = (&**name, value) else {
                kept.insert(name.clone(), value.clone());
                continue;
            };

            let parts: BTreeMap<Box<str>, Json> = parts
                .members()
                .iter()
                .filter(|(field, _)| !fields.contains(field))
                .cloned()
                .collect();
            if !parts.is_empty() {
                kept.insert(name.clone(), Json::Object(Object::new(parts)));
            }
        }

        Json::Object(Object::new(kept))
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

    // A row is its columns as the C++ feed reads them: set registers and texts, a kept life, a tuple id's JCS.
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

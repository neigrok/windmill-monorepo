use std::collections::BTreeMap;

use sqlx::{PgConnection, Row};

// What a transaction has read of some tables so far: each one's index entries and its scans.
pub struct IndexReads {
    tables: BTreeMap<String, (i64, i64)>,
}

impl IndexReads {
    pub async fn new(connection: &mut PgConnection, schema: &str, tables: &[&str]) -> Self {
        let counted = sqlx::query(
            "select t.relname::text as relation,
                    (select coalesce(sum(pg_stat_get_xact_tuples_returned(x.indexrelid)), 0)::bigint
                     from pg_index x where x.indrelid = t.oid) as entries,
                    pg_stat_get_xact_numscans(t.oid) as scans
             from pg_class t
             join pg_namespace n on n.oid = t.relnamespace
             where n.nspname = $1 and t.relname = any($2)",
        )
        .bind(schema)
        .bind(tables)
        .fetch_all(connection)
        .await
        .unwrap();

        let read = |row| {
            (
                Row::get(row, "relation"),
                (Row::get(row, "entries"), Row::get(row, "scans")),
            )
        };
        Self {
            tables: counted.iter().map(read).collect(),
        }
    }

    // What a call read between two counts: each table's index entries, and its scans if any.
    pub fn since(&self, before: &Self) -> String {
        let mut read = Vec::new();
        for (table, (entries, scans)) in &self.tables {
            let (entries_before, scans_before) = before.tables[table];

            if entries > &entries_before {
                read.push(format!("{table} {}", entries - entries_before));
            }
            if scans > &scans_before {
                read.push(format!("{table} scanned {}", scans - scans_before));
            }
        }

        if read.is_empty() {
            return "nothing".to_string();
        }
        read.join(", ")
    }
}

use std::collections::BTreeMap;

use binding::binding::{NoCommands, NothingElsewhere};
use binding::projection::JournalProjection;
use binding::rules::JournalRules;
use echoes::echo_page::{Derivation, DueCause, EchoPage, Settlement};
use pages::clock::EpochMillis;
use sqlx::{AssertSqlSafe, PgConnection};
use storage::echo_pages::PgEchoPages;
use storage::spans::PgSpans;
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_postgres::store::PgProductStorage;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{Origin, Projection};
use sync_server::ports::store::{Batch, Store, WriteTransaction};

use crate::postgres::{find_all, tables, with_postgres};
use crate::section::JournalSection;
use crate::support::JournalAdmission;

// Three journals on PostgreSQL, each page saved through the engine and cut into passages by hand.
struct Journals<'c> {
    engine: CorpusEngine<
        'c,
        InPostgres,
        JournalRules,
        NoCommands,
        NoInverses,
        NothingElsewhere,
        JournalProjection<PgEchoPages, PgSpans>,
        JournalSection,
    >,
    saves: u64,
}

impl<'c> Journals<'c> {
    async fn new(stores: &'c InPostgres) -> Self {
        let state = br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {
            "Jane": {"name": "Jane Doe"}, "John": {"name": "John Doe"}, "Mary": {"name": "Mary Major"}}}"#;
        let state = Json::parse(state).unwrap();
        let binding = JournalAdmission::new(tables).binding().unwrap();
        let now = EpochMs::new(1_790_000_000_000).unwrap();

        Self {
            engine: CorpusEngine::new(stores, &state, binding, now).await.unwrap(),
            saves: 0,
        }
    }

    // A save over the text that stood, from a device of its own. A delete is a save of no words.
    async fn save(&mut self, account: &str, day: &str, words: &str, stood: &str) {
        self.saves += 1;
        let origin = Origin::Replica {
            replica: ReplicaId::new(&format!("rp_{:032x}", self.saves)).unwrap(),
            n: IntentNumber::FIRST,
        };
        let intent = format!(
            r#"{{"scope": "self/journal", "d": [{{"t": "page", "id": "{day}",
                "x": {{"body": {{"text": "{words}", "base": {{"text": "{stood}"}}}}}}}}]}}"#
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let account = AccountId::new(account).unwrap();

        let admitted = SentIntent::new(&account, &origin, &intent).admit(self.engine.engine());
        let (_, answer) = AdmitVector::answer(&admitted.await);
        assert_eq!(answer.get("s").and_then(Json::as_str), Some("ok"));
    }

    // Runs the work in a transaction of the store's and commits it.
    async fn maintain<T>(&self, work: impl AsyncFnOnce(&mut PgProductStorage) -> T) -> T {
        let store = self.engine.engine().store().store();
        let mut transaction = store.maintain().await.unwrap();

        let worked = work(transaction.product_storage()).await;

        transaction.commit(Batch::new()).await.unwrap();
        worked
    }

    // The page judged: one passage of all its words, and an echo from it to every passage of an earlier day.
    async fn judge(&self, account: &str, day: &str, words: &str) {
        self.maintain(async |storage| {
            sqlx::query(
                "with judged as (
                   update journal.echo_pages
                   set state = 'derived', ready_at = null, cause = null, opened_bytes = null,
                       cut_body_hash = body_hash, cut_segment = 'segment', cut_embed = 'embed',
                       derived_segment = 'segment', derived_embed = 'embed', derived_judge = 'judge'
                   where account = $1 and day = $2
                   returning account, day
                 ), passage as (
                   insert into journal.spans (account, day, start, words, vector, embed)
                   select account, day, 0, convert_to($3, 'UTF8'), '', 'embed' from judged
                   returning account, id
                 )
                 insert into journal.echoes
                   (account, trigger_span, match_span, cosine, relation, is_own_voice, curator)
                 select account, passage.id, earlier.id, 0.5, 0.5, true, 'judge'
                 from passage join journal.spans earlier using (account)
                 where earlier.day < $2",
            )
            .bind(account)
            .bind(day)
            .bind(words)
            .execute(storage.connection())
            .await
            .unwrap();
        })
        .await;
    }

    // The tables of the whole database that hold one of the words, as text or as its bytes.
    async fn tables_holding(&self, words: &[&str]) -> Vec<String> {
        self.maintain(async |storage| {
            let connection = storage.connection();

            let mut holding = Vec::new();
            for table in tables_of(connection, "%").await {
                let found: bool = sqlx::query_scalar(AssertSqlSafe(format!(
                    "select exists (
                       select from {table} as held, unnest($1::text[]) as word
                       where held::text like '%' || word || '%'
                         or held::text like '%' || encode(convert_to(word, 'UTF8'), 'hex') || '%')"
                )))
                .bind(words)
                .fetch_one(&mut *connection)
                .await
                .unwrap();

                if found {
                    holding.push(table);
                }
            }
            holding
        })
        .await
    }

    // Each table of journal's schema, and whose rows it holds.
    async fn accounts_held(&self) -> BTreeMap<String, Vec<String>> {
        self.maintain(async |storage| {
            let connection = storage.connection();

            let mut held = BTreeMap::new();
            for table in tables_of(connection, "journal").await {
                let accounts = sqlx::query_scalar(AssertSqlSafe(format!(
                    "select distinct account from {table} order by account"
                )));
                held.insert(
                    table.clone(),
                    accounts.fetch_all(&mut *connection).await.unwrap(),
                );
            }
            held
        })
        .await
    }
}

// The database's tables as PostgreSQL lists them, those that count migrations aside.
async fn tables_of(connection: &mut PgConnection, schema: &str) -> Vec<String> {
    sqlx::query_scalar(
        "select format('%I.%I', nspname, relname) from pg_class
         join pg_namespace on pg_namespace.oid = relnamespace
         where relkind in ('r', 'p') and nspname like $1 and relname <> 'migrations'
           and nspname not in ('pg_catalog', 'information_schema')
         order by 1",
    )
    .bind(schema)
    .fetch_all(connection)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_page_left_without_writing_leaves_no_word_of_it_in_any_table() {
    with_postgres("blank_page", async |stores| {
        let mut journals = Journals::new(stores).await;

        journals.save("John", "2026-10-01", "Had tea.", "").await;
        journals.save("John", "2026-10-02", "Saw a zanzibar.", "").await;
        journals.save("John", "2026-10-02", "Saw a quokka.", "Saw a zanzibar.").await;
        journals.save("John", "2026-10-03", "Walked home.", "").await;

        journals.judge("John", "2026-10-01", "Had tea.").await;
        journals.judge("John", "2026-10-02", "Saw a quokka.").await;
        journals.judge("John", "2026-10-03", "Walked home.").await;
        let held_before = journals.tables_holding(&["zanzibar", "quokka"]).await;

        journals.save("John", "2026-10-02", "", "Saw a quokka.").await;

        let held_after = journals.tables_holding(&["zanzibar", "quokka"]).await;
        assert_eq!(
            held_before,
            ["journal.spans", "sync.rows", "sync.text_revisions"]
        );
        assert_eq!(held_after, [""; 0]);

        let (echoes, pages) = journals
            .maintain(async |storage| {
                let echoes: Vec<(String, String)> = sqlx::query_as(
                    "select late.day, early.day from journal.echoes
                     join journal.spans late on late.id = trigger_span
                     join journal.spans early on early.id = match_span",
                )
                .fetch_all(storage.connection())
                .await
                .unwrap();
                (echoes, find_all(storage.connection()).await.unwrap())
            })
            .await;
        assert_eq!(echoes, [("2026-10-03".to_owned(), "2026-10-01".to_owned())]);

        let owed: Vec<Derivation> = pages.iter().map(|page| page.derivation()).collect();
        let settled = Derivation::Settled(Settlement::Derived);
        let looked_at_again = Derivation::Due {
            ready_at: EpochMillis::new(1_790_000_000_000 + EchoPage::HISTORY_QUIET_MILLIS),
            cause: DueCause::HistoryChanged,
        };
        assert_eq!(owed, [settled, settled, looked_at_again]);
    })
    .await;
}

#[tokio::test]
async fn an_account_erased_or_purged_leaves_no_row_in_any_table_of_the_schema() {
    with_postgres("erased_account", async |stores| {
        let mut journals = Journals::new(stores).await;

        for account in ["Jane", "John", "Mary"] {
            for (day, words) in [("2026-10-01", "Had tea."), ("2026-10-02", "Walked home.")] {
                journals.save(account, day, words, "").await;
                journals.judge(account, day, words).await;
            }
        }
        let held_before = journals.accounts_held().await;

        let engine = journals.engine.engine();
        engine.erase_account(&AccountId::new("John").unwrap()).await.unwrap();
        let after_erasure = journals.accounts_held().await;

        let journal = ScopeKey::parse("acct:Jane/journal").unwrap();
        let projection = engine.binding().projection();
        journals
            .maintain(async |storage| projection.scopes_purged(&[journal], storage).await)
            .await
            .unwrap();
        let after_purge = journals.accounts_held().await;

        let every_table = |accounts: &[&str]| -> BTreeMap<String, Vec<String>> {
            let accounts: Vec<String> = accounts.iter().map(|name| name.to_string()).collect();
            held_before.keys().map(|table| (table.clone(), accounts.clone())).collect()
        };
        assert_eq!(held_before, every_table(&["Jane", "John", "Mary"]));
        assert_eq!(after_erasure, every_table(&["Jane", "Mary"]));
        assert_eq!(after_purge, every_table(&["Mary"]));
    })
    .await;
}

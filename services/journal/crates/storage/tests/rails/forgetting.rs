use std::collections::BTreeMap;

use binding::projection::JournalProjection;
use binding::rules::JournalRules;
use echoes::echo_page::DueCause;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use storage::echo_tables::PgEchoTables;
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::postgres::InPostgres;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{NoCommands, NothingElsewhere, Origin, Projection};

use crate::postgres::{find_all, with_postgres};
use crate::section::JournalSection;
use crate::support::JournalAdmission;
use crate::worker::Worker;

// Three journals on PostgreSQL, saved through the engine and judged by the worker in small.
struct Journals<'c> {
    engine: CorpusEngine<
        'c,
        InPostgres,
        JournalRules,
        NoCommands,
        NoInverses,
        NothingElsewhere,
        JournalProjection<PgEchoTables>,
        JournalSection,
    >,
    pool: &'c PgPool,
    worker: Worker<'c>,
    saves: u64,
}

impl<'c> Journals<'c> {
    // The person of each of these journals has turned Echoes on.
    async fn new(stores: &'c InPostgres, pool: &'c PgPool, names: &[&str]) -> Self {
        let state = br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {
            "Jane": {"name": "Jane Doe"}, "John": {"name": "John Doe"}, "Mary": {"name": "Mary Major"}}}"#;
        let state = Json::parse(state).unwrap();
        let binding = JournalAdmission::new(PgEchoTables::new).binding().unwrap();
        let now = EpochMs::new(1_790_000_000_000).unwrap();
        let engine = CorpusEngine::new(stores, &state, binding, now).await.unwrap();

        let worker = Worker::new(pool);
        for name in names {
            worker.answer(name, true).await;
        }

        Self {
            engine,
            pool,
            worker,
            saves: 0,
        }
    }

    // What a device of its own changed since it saw the text that stood. A delete is a save of no words.
    async fn save(&mut self, account: &str, edits: &[(&str, &str, &str)]) {
        self.saves += 1;
        let origin = Origin::Replica {
            replica: ReplicaId::new(&format!("rp_{:032x}", self.saves)).unwrap(),
            n: IntentNumber::FIRST,
        };
        let deltas = edits.iter().map(|(day, stood, words)| {
            format!(
                r#"{{"t": "page", "id": "{day}", "x": {{"body": {{"text": "{words}", "base": {{"text": "{stood}"}}}}}},
                    "f": {{"mood": [4, "{}:0:r_aaaaaaaaaaaa"]}}}}"#,
                1_790_000_000_000_u64 + self.saves
            )
        });
        let deltas: Vec<String> = deltas.collect();
        let intent = format!(
            r#"{{"scope": "self/journal", "d": [{}]}}"#,
            deltas.join(", ")
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let account = AccountId::new(account).unwrap();

        let admitted = SentIntent::new(&account, &origin, &intent).admit(self.engine.engine());
        let (_, answer) = AdmitVector::answer(&admitted.await);
        assert_eq!(answer.get("s").and_then(Json::as_str), Some("ok"));
    }

    // A page of one save, judged.
    async fn first_save(&mut self, account: &str, day: &str, words: &str) {
        self.save(account, &[(day, "", words)]).await;
        self.worker.derive(account, day, words).await;
    }

    // The tables of the whole database that hold one of the words, as text or as its bytes.
    async fn tables_holding(&self, words: &[&str]) -> Vec<String> {
        let mut holding = Vec::new();
        for table in self.tables("%").await {
            let found: bool = sqlx::query_scalar(AssertSqlSafe(format!(
                "select exists (
                   select from {table} as held, unnest($1::text[]) as word
                   where held::text like '%' || word || '%'
                     or held::text like '%' || encode(convert_to(word, 'UTF8'), 'hex') || '%')"
            )))
            .bind(words)
            .fetch_one(self.pool)
            .await
            .unwrap();

            if found {
                holding.push(table);
            }
        }
        holding
    }

    // Each table of journal's schema, and whose rows it holds.
    async fn accounts_held(&self) -> BTreeMap<String, Vec<String>> {
        let mut held = BTreeMap::new();
        for table in self.tables("journal").await {
            let accounts = sqlx::query_scalar(AssertSqlSafe(format!(
                "select distinct account from {table} order by account"
            )));
            held.insert(table, accounts.fetch_all(self.pool).await.unwrap());
        }
        held
    }

    // The schema's tables as PostgreSQL lists them, those that count migrations aside.
    async fn tables(&self, schema: &str) -> Vec<String> {
        sqlx::query_scalar(
            "select format('%I.%I', nspname, relname) from pg_class
             join pg_namespace on pg_namespace.oid = relnamespace
             where relkind in ('r', 'p') and nspname like $1 and relname <> 'migrations'
               and nspname not in ('pg_catalog', 'information_schema')
             order by 1",
        )
        .bind(schema)
        .fetch_all(self.pool)
        .await
        .unwrap()
    }

    // Each passage by its account and day.
    async fn passages(&self) -> Vec<String> {
        sqlx::query_scalar(
            "select concat_ws(' ', account, day, convert_from(words, 'UTF8'))
             from journal.spans order by account, day, start",
        )
        .fetch_all(self.pool)
        .await
        .unwrap()
    }

    // Each echo, dismissal and signal, by its account, its page's day and the one it points at.
    async fn echoes(&self) -> Vec<String> {
        sqlx::query_scalar(
            "with pair as (
               select 'echo' as kind, account, trigger_span, match_span from journal.echoes
               union all select 'signal', account, trigger_span, match_span from journal.echo_signals
             ), told as (
               select kind, pair.account, own.day, matched.day as match_day from pair
               join journal.spans own on own.id = trigger_span
               join journal.spans matched on matched.id = match_span
               union all select 'dismissal', account, day, match_day from journal.echo_dismissals
             )
             select concat_ws(' ', account, day, kind, match_day) from told order by 1",
        )
        .fetch_all(self.pool)
        .await
        .unwrap()
    }

    // Each page by its account and day: how often it was written, whether it is cut, and why it is owed a look.
    async fn pages(&self) -> Vec<String> {
        let pages = find_all(&mut self.pool.acquire().await.unwrap()).await.unwrap();
        let pages = pages.iter().map(|page| {
            let owed = match page.cause() {
                Some(DueCause::Saved { .. }) => "saved",
                Some(DueCause::MatchChanged) => "match changed",
                Some(DueCause::HistoryChanged) => "history changed",
                Some(DueCause::VersionMoved) => "version moved",
                None => "settled",
            };
            format!(
                "{} {} v{} {}, {owed}",
                page.account().as_str(),
                page.day().text(),
                page.version().value(),
                if page.cut().is_some() { "cut" } else { "uncut" },
            )
        });

        pages.collect()
    }
}

#[tokio::test]
async fn deleted_pages_leave_no_word_in_any_table_and_every_later_day_is_looked_at_again() {
    with_postgres("deleted_pages", async |stores, pool| {
        let mut journals = Journals::new(stores, pool, &["Jane", "John"]).await;

        for (account, [first, seen, fed]) in [
            ("Jane", ["platypus", "opossum", "toad"]),
            ("John", ["zanzibar", "quokka", "wombat"]),
        ] {
            let first = format!("marta saw a {first}.");
            journals.save(account, &[("2026-04-01", "", &first)]).await;

            let edits = [
                ("2026-03-01", "", "marta had tea."),
                ("2026-04-01", &first, &format!("marta saw a {seen}.")),
                ("2026-05-01", "", "marta was late."),
                ("2026-06-01", "", &format!("marta fed a {fed}.")),
                ("2026-07-01", "", "marta walked home."),
            ];
            for (day, stood, words) in edits {
                journals.save(account, &[(day, stood, words)]).await;
                journals.worker.derive(account, day, words).await;
            }
            journals.worker.wave_away(account, "2026-07-01").await;
        }
        let words = ["zanzibar", "quokka", "wombat"];
        let held_before = journals.tables_holding(&words).await;
        let echoes_before = journals.echoes().await;

        // In the same breath the first page is rated, which says nothing to Echoes.
        let deletes = [
            ("2026-03-01", "marta had tea.", "marta had tea."),
            ("2026-04-01", "marta saw a quokka.", ""),
            ("2026-06-01", "marta fed a wombat.", ""),
        ];
        let started = journals.engine.wall().now();
        let an_hour_later = EpochMs::new(started.get() + 3_600_000).unwrap();
        journals.engine.wall().set(an_hour_later);
        journals.save("John", &deletes).await;

        let three_tables = ["journal.spans", "sync.rows", "sync.text_revisions"];
        assert_eq!(held_before, three_tables);
        assert_eq!(journals.tables_holding(&words).await, [""; 0]);
        let of_jane = journals.tables_holding(&["platypus", "opossum", "toad"]).await;
        assert_eq!(of_jane, three_tables);

        let is_left = |line: &&String| {
            line.starts_with("Jane")
                || !(line.contains("2026-04-01") || line.contains("2026-06-01"))
        };
        for account in ["Jane", "John"] {
            for kind in ["echo", "signal", "dismissal"] {
                let line = format!("{account} 2026-07-01 {kind} 2026-04-01");
                assert!(echoes_before.contains(&line), "{echoes_before:#?}");
            }
        }
        let left: Vec<String> = echoes_before.iter().filter(is_left).cloned().collect();
        assert_eq!(journals.echoes().await, left);

        let held = find_all(&mut pool.acquire().await.unwrap()).await.unwrap();
        let saved_later =
            held.iter().filter(|page| page.content().saved_at().millis() > started.get());
        let saved_later = saved_later.map(|page| {
            (
                page.day().text(),
                page.content().saved_at().millis() - started.get(),
            )
        });
        assert_eq!(
            saved_later.collect::<Vec<_>>(),
            [
                ("2026-04-01".to_owned(), 3_600_000),
                ("2026-06-01".to_owned(), 3_600_000)
            ]
        );
        assert_eq!(
            journals.pages().await,
            [
                "Jane 2026-03-01 v4 cut, settled",
                "Jane 2026-04-01 v5 cut, settled",
                "Jane 2026-05-01 v4 cut, settled",
                "Jane 2026-06-01 v4 cut, settled",
                "Jane 2026-07-01 v4 cut, settled",
                "John 2026-03-01 v4 cut, settled",
                "John 2026-04-01 v6 uncut, settled",
                "John 2026-05-01 v5 cut, history changed",
                "John 2026-06-01 v5 uncut, settled",
                "John 2026-07-01 v5 cut, history changed",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_delete_that_meets_another_device_s_words_takes_the_deleted_ones_from_every_table() {
    with_postgres("delete_met_words", async |stores, pool| {
        let mut journals = Journals::new(stores, pool, &["John"]).await;
        for (day, words) in [
            ("2026-03-01", "marta saw a quokka."),
            ("2026-04-01", "marta fed a wombat."),
            ("2026-05-01", "marta walked home."),
        ] {
            journals.first_save("John", day, words).await;
        }
        journals.worker.wave_away("John", "2026-05-01").await;

        // Another device adds to one page and replaces every word of the next.
        let edits = [
            (
                "2026-03-01",
                "marta saw a quokka.",
                "marta saw a quokka. marta had tea.",
            ),
            ("2026-04-01", "marta fed a wombat.", "it rained all day."),
        ];
        journals.save("John", &edits).await;
        let held_before = journals.tables_holding(&["quokka", "wombat"]).await;

        let deletes = [
            ("2026-03-01", "marta saw a quokka.", ""),
            ("2026-04-01", "marta fed a wombat.", ""),
        ];
        journals.save("John", &deletes).await;

        assert_eq!(
            held_before,
            ["journal.spans", "sync.rows", "sync.text_revisions"]
        );
        assert_eq!(
            journals.tables_holding(&["quokka", "wombat"]).await,
            [""; 0]
        );
        // The words that nobody deleted stand whole.
        let added = journals.tables_holding(&["marta had tea."]).await;
        let replaced = journals.tables_holding(&["it rained all day."]).await;
        assert_eq!([added, replaced], [["sync.rows"], ["sync.rows"]]);
        assert_eq!(journals.echoes().await, [""; 0]);
        assert_eq!(
            journals.pages().await,
            [
                "John 2026-03-01 v6 uncut, saved",
                "John 2026-04-01 v6 uncut, saved",
                "John 2026-05-01 v5 cut, history changed",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn words_edited_out_stand_in_no_passage_while_echoes_is_off() {
    with_postgres("echoes_off", async |stores, pool| {
        let mut journals = Journals::new(stores, pool, &["Jane", "John"]).await;
        for account in ["Jane", "John"] {
            journals.first_save(account, "2026-03-01", "marta saw a quokka.").await;
            journals.first_save(account, "2026-04-01", "marta fed a wombat.").await;
        }

        // John turns Echoes off before he edits, and Jane after.
        let edit = ("2026-03-01", "marta saw a quokka.", "marta was late.");
        journals.worker.answer("John", false).await;
        let when_john_is_off = journals.passages().await;
        journals.save("John", &[edit]).await;
        journals.save("Jane", &[edit]).await;
        let when_both_have_edited = journals.passages().await;
        journals.worker.answer("Jane", false).await;

        let [of_jane, of_john] = ["Jane", "John"].map(|account| {
            [
                format!("{account} 2026-03-01 marta saw a quokka."),
                format!("{account} 2026-04-01 marta fed a wombat."),
            ]
        });
        assert_eq!(when_john_is_off, [&of_jane[..], &of_john[..]].concat());
        assert_eq!(
            when_both_have_edited,
            [&of_jane[..], &of_john[1..]].concat()
        );
        assert_eq!(
            journals.passages().await,
            [&of_jane[1..], &of_john[1..]].concat()
        );
        assert_eq!(
            journals.pages().await,
            [
                "Jane 2026-03-01 v6 uncut, saved",
                "Jane 2026-04-01 v4 cut, settled",
                "John 2026-03-01 v5 uncut, saved",
                "John 2026-04-01 v4 cut, settled",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn an_account_erased_or_purged_leaves_no_row_in_any_table_of_the_schema() {
    with_postgres("erased_account", async |stores, pool| {
        let mut journals = Journals::new(stores, pool, &["Jane", "John", "Mary"]).await;

        for account in ["Jane", "John", "Mary"] {
            journals.first_save(account, "2026-03-01", "marta had tea.").await;
            journals.first_save(account, "2026-04-01", "marta walked home.").await;
            journals.worker.wave_away(account, "2026-04-01").await;
            journals.save(account, &[("2026-05-01", "", "")]).await;
        }
        let held_before = journals.accounts_held().await;

        let engine = journals.engine.engine();
        engine.erase_account(&AccountId::new("John").unwrap()).await.unwrap();
        let after_erasure = journals.accounts_held().await;

        let journal = ScopeKey::parse("acct:Jane/journal").unwrap();
        let mut transaction = pool.begin().await.unwrap();
        let projection = engine.binding().projection();
        Projection::<PgConnection>::scopes_purged(projection, &[journal], &mut transaction)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        let after_purge = journals.accounts_held().await;

        let every_table = |accounts: &[&str]| -> BTreeMap<String, Vec<String>> {
            let accounts: Vec<String> = accounts.iter().map(|name| name.to_string()).collect();
            held_before.keys().map(|table| (table.clone(), accounts.clone())).collect()
        };
        assert_eq!(held_before.len(), 6);
        assert_eq!(held_before, every_table(&["Jane", "John", "Mary"]));
        assert_eq!(after_erasure, every_table(&["Jane", "Mary"]));
        assert_eq!(after_purge, every_table(&["Mary"]));
    })
    .await;
}

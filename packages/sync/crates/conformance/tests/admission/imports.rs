use std::collections::BTreeMap;
use std::io::BufReader;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool};
use sync_conformance::postgres::{InPostgres, PgSection};
use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::IntentNumber;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::tables::Tables;
use sync_postgres::import::form::{
    HeldCounts, ImportEntry, ImportWriter, ImportedRevision, ImportedScope,
};
use sync_postgres::import::import_store::ImportStore;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::postgres::MIGRATOR;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::actions::sweep::Sweep;
use sync_server::envelope::Received;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::ports::product::{NothingElsewhere, Origin};
use sync_server::ports::store::{Batch, RowAddress, RowState, Store, WriteTransaction};
use sync_server::revisions::RevisionBudget;
use sync_server::runtimes::TokioRuntime;

use crate::ProbeEngine;
use crate::database::with_database;
use crate::revisions::{Memos, budgeted, kept_memos, memo};
use crate::watched::Watch;

// A service of the probe over one database.
struct Service {
    engine: ProbeEngine<
        PgStore,
        ProbeRules,
        ProbeCommands,
        ProbeInverses,
        NothingElsewhere,
        ProbeProjection,
        TokioRuntime,
    >,
}

impl Service {
    // The first one, over an empty database it migrates.
    async fn new(options: &PgConnectOptions, now: u64) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
                "accounts": {"Jane Doe": {"name": "Jane"}, "John Doe": {"name": "John"}}}"#,
            EpochMs::new(now).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        Self {
            engine: engine.await.unwrap(),
        }
    }

    // One started over a database that another filled, as after an import.
    async fn beside(options: &PgConnectOptions, now: u64) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::beside(
            options.clone(),
            PgPoolOptions::new(),
            EpochMs::new(now).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        Self {
            engine: engine.await.unwrap(),
        }
    }

    // The next intent's answer, or why there was none, at the time the intents have come to.
    async fn admit(&self, intents: &mut RandomIntents) -> String {
        let (caller, origin, intent) = intents.next();
        self.engine.wall().set(EpochMs::new(intents.now).unwrap());
        match self.engine.admit(&caller, &origin, &intent).await {
            Ok(admitted) => Canonical::new(&admitted.to_json()).as_str().to_string(),
            Err(unanswered) => format!("unanswered: {unanswered}"),
        }
    }

    // What both are told by hello, and by a pull of each scope from where each pull before it ended.
    async fn read_as_clients(
        &self,
        now: u64,
        cursors: &mut BTreeMap<(String, String), Json>,
    ) -> Vec<String> {
        let engine = self.engine.engine();
        let server_now = EpochMs::new(now).unwrap();
        let mut credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(server_now)));
        for (phone, account) in [("jane-phone", "Jane Doe"), ("john-phone", "John Doe")] {
            let expires_at = EpochMs::new(now + 1_000).unwrap();
            let account = AccountId::new(account).unwrap();
            let session = Session::new(SessionId::new(phone), account, expires_at);
            credentials = credentials.with_session(phone, session);
        }

        let mut scopes = vec!["self/probe".to_string()];
        for board in 0..100 {
            scopes.push(format!("tree/b_{board:08x}"));
            scopes.push(format!("self/overlay/b_{board:08x}"));
        }
        let version = engine.binding().registry().version().to_string();
        let mut told = Vec::new();
        for phone in ["jane-phone", "john-phone"] {
            let bearer = format!("Bearer {phone}");
            let headers = [("Authorization", bearer.as_bytes())];
            let received = Received::new(Some(&version), &headers, b"{}");
            let hello = Hello::new(engine.store(), &credentials).run(&received, server_now).await;
            told.push(hello.unwrap().body().as_str().to_string());

            for scope in &scopes {
                let cursor =
                    cursors.entry((phone.to_string(), scope.clone())).or_insert(Json::Null);
                let from = Canonical::new(cursor);
                let body = format!(
                    r#"{{"scopes": [{{"scope": "{scope}", "cursor": {}}}]}}"#,
                    from.as_str()
                );
                let received = Received::new(Some(&version), &headers, body.as_bytes());
                let pull = Pull::new(
                    engine.store(),
                    &credentials,
                    engine,
                    &NothingElsewhere,
                    PullLimits::new(),
                );
                let answer = pull.run(&received, server_now).await.unwrap();
                let answer = answer.body().as_str().to_string();

                let pages = Json::parse(answer.as_bytes()).unwrap();
                let page = &pages.get("pages").and_then(Json::as_array).unwrap()[0];
                assert!(page.get("more").is_none_or(|more| more.as_bool() == Some(false)));
                *cursor = page.get("cursor").cloned().unwrap_or(Json::Null);
                told.push(answer);
            }
        }
        told
    }
}

// Two people's intents over one small fixed id set, so each kind of record is made, changed, removed, revived, refused.
#[derive(Clone)]
struct RandomIntents {
    state: u64,
    now: u64,
    step: u64,
    john: bool,
    replicas: BTreeMap<String, u64>,
    device: char,
}

impl RandomIntents {
    fn new(now: u64) -> Self {
        Self {
            state: 1,
            now,
            step: 0,
            john: false,
            replicas: BTreeMap::new(),
            device: 'a',
        }
    }

    // The same devices signed in again, each under a replica id no store holds.
    fn change_devices(&mut self, device: char) {
        self.replicas.clear();
        self.device = device;
    }

    fn pick(&mut self, below: u64) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.state >> 33) % below
    }

    fn one_of<'t>(&mut self, texts: &[&'t str]) -> &'t str {
        let at = self.pick(texts.len() as u64);
        texts[usize::try_from(at).unwrap()]
    }

    // One of the last `window` numbers of those given so far, a new one every `every` intents.
    fn recent(&mut self, every: u64, window: u64) -> u64 {
        self.step / every + self.pick(window)
    }

    // One of the caller's, who takes the odd numbers or the even, and in one of ten the other's.
    fn own(&mut self, number: u64) -> u64 {
        let is_johns = self.john != (self.pick(10) == 0);
        number * 2 + u64::from(is_johns)
    }

    fn board_number(&mut self) -> u64 {
        let number = self.recent(400, 4);
        self.own(number)
    }

    fn run_number(&mut self) -> u64 {
        let number = self.recent(100, 4);
        self.own(number)
    }

    fn stamp(&mut self) -> String {
        let ms = self.now + self.pick(60_000) - 50_000;
        let counter = self.pick(3);
        let actor = self.one_of(&["r_aaaaaaaaaaaa", "r_bbbbbbbbbbbb"]);
        format!("{ms}:{counter}:{actor}")
    }

    // A minted record's life and born, as an intent creating, removing, reviving or leaving it writes them.
    fn life(&mut self, born: u64) -> String {
        let born = format!("{born}:0:r_aaaaaaaaaaaa");
        let stamp = self.stamp();
        match self.pick(10) {
            0..5 => format!(r#""born": "{born}", "life": ["alive", "{born}"]"#),
            5 => format!(r#""born": "{born}", "life": ["dead", "{stamp}"]"#),
            6 => format!(r#""born": "{born}", "life": ["alive", "{stamp}"]"#),
            _ => format!(r#""born": "{born}""#),
        }
    }

    fn keyed_life(&mut self) -> String {
        let stamp = self.stamp();
        let state = if self.pick(10) < 3 { "dead" } else { "alive" };
        format!(r#""life": ["{state}", "{stamp}"]"#)
    }

    // A member of `f` in two of three, so a record is written in parts.
    fn field(&mut self, name: &str, value: &str) -> Option<String> {
        let stamp = self.stamp();
        (self.pick(3) > 0).then(|| format!(r#""{name}": [{value}, "{stamp}"]"#))
    }

    fn card(&mut self) -> String {
        let number = self.recent(16, 4);
        let number = self.own(number);
        let life = self.life(1000 + number);
        let title = self.one_of(&["Big task", "Small task", "Task"]);
        let body = self.one_of(&["Bread", "Milk and eggs", ""]);
        let size = self.pick(1000) as i64 - 500;
        let tier = self.one_of(&["draft", "review", "done", "dropped"]);
        let fields = [
            self.field("title", &format!("\"{title}\"")),
            self.field("body", &format!("\"{body}\"")),
            self.field("size", &format!("{size}")),
            self.field("claim", &format!("\"{title}\"")),
            self.field("tier", &format!("\"{tier}\"")),
        ];
        let fields: Vec<String> = fields.into_iter().flatten().collect();
        format!(
            r#"{{"t": "card", "id": "card{number:04}", {life}, "f": {{{}}}}}"#,
            fields.join(", ")
        )
    }

    fn run(&mut self) -> String {
        let number = self.run_number();
        let born = 2000 + number;
        let life = self.life(born);
        let label = self.field("label", "\"Morning\"").map(|label| format!(", {label}"));
        format!(
            r#"{{"t": "run", "id": "run{number:05}", {life},
                "f": {{"startedAt": [{born}, "{born}:0:r_aaaaaaaaaaaa"]{}}}}}"#,
            label.unwrap_or_default()
        )
    }

    fn lap(&mut self) -> String {
        let run = self.run_number();
        let number = run * 10 + self.pick(10);
        let born = 3000 + number;
        let life = self.life(born);
        let weight = self.pick(100);
        let weight = self.field("weight", &weight.to_string()).map(|weight| format!(", {weight}"));
        format!(
            r#"{{"t": "lap", "id": "lap{number:05}", {life},
                "f": {{"runId": ["run{:05}", "{born}:0:r_aaaaaaaaaaaa"], "at": [{born}, "{born}:0:r_aaaaaaaaaaaa"]{}}}}}"#,
            run,
            weight.unwrap_or_default()
        )
    }

    fn day(&mut self) -> String {
        let day = 1 + self.pick(28);
        let life = self.keyed_life();
        let score = self.pick(11);
        let score = self.field("score", &score.to_string()).unwrap_or_default();
        format!(r#"{{"t": "day", "id": "2001-01-{day:02}", {life}, "f": {{{score}}}}}"#)
    }

    // A put of a fact writes every field at its life's stamp.
    fn fact(&mut self) -> String {
        let day = 1 + self.pick(28);
        let stamp = self.stamp();
        if self.pick(3) == 0 {
            return format!(
                r#"{{"t": "fact", "id": "2001-02-{day:02}", "life": ["dead", "{stamp}"]}}"#
            );
        }
        let value = self.pick(500);
        format!(
            r#"{{"t": "fact", "id": "2001-02-{day:02}", "life": ["alive", "{stamp}"],
                "f": {{"value": [{value}, "{stamp}"], "at": [{value}, "{stamp}"]}}}}"#
        )
    }

    fn board(&mut self, board: u64) -> String {
        let life = self.life(4000 + board);
        format!(r#"{{"t": "board", "id": "b_{board:08x}", {life}}}"#)
    }

    fn tag(&mut self) -> String {
        let number = self.pick(12);
        let life = self.life(5000 + number);
        let label = self.one_of(&["Oak", "Elm", "Ash"]);
        let label = self.field("label", &format!("\"{label}\"")).unwrap_or_default();
        format!(r#"{{"t": "tag", "id": "tag{number:02}", {life}, "f": {{{label}}}}}"#)
    }

    fn link(&mut self) -> String {
        let from = self.pick(12);
        let to = self.pick(12);
        let life = self.keyed_life();
        let strength = self.pick(10);
        let strength = self.field("strength", &strength.to_string()).unwrap_or_default();
        format!(
            r#"{{"t": "link", "id": ["tag{from:02}", "tag{to:02}"], {life}, "f": {{{strength}}}}}"#
        )
    }

    fn mark(&mut self, board: u64) -> String {
        let number = self.pick(4);
        let done = self.one_of(&["true", "false", "null"]);
        let done = self.field("done", done);
        let opens = self.field("opens", &format!("\"b_{board:08x}\""));
        let fields: Vec<String> = [done, opens].into_iter().flatten().collect();
        let text = self.one_of(&["First draft", "Second draft", "Third draft", ""]);
        let base = match self.pick(4) {
            0 => format!(r#"{{"rev": {}}}"#, 1 + self.pick(60)),
            _ => format!(
                r#"{{"text": "{}"}}"#,
                self.one_of(&["First draft", "Second draft", ""])
            ),
        };
        let memo = match self.pick(4) {
            0 => String::new(),
            _ => format!(r#", "x": {{"memo": {{"text": "{text}", "base": {base}}}}}"#),
        };
        format!(
            r#"{{"t": "mark", "id": "tag{number:02}", "f": {{{}}}{memo}}}"#,
            fields.join(", ")
        )
    }

    fn command(&mut self) -> String {
        let board = self.board_number();
        let child = self.board_number();
        let run = self.run_number();
        let tag = self.pick(12);
        let time = self.now;
        match self.pick(6) {
            0 => format!(
                r#"{{"name": "probe.branch", "args": {{"parent": "b_{board:08x}", "child": "b_{child:08x}", "title": "Branch"}}}}"#
            ),
            1 => format!(
                r#"{{"name": "probe.copy", "args": {{"src": "b_{board:08x}", "dst": "b_{child:08x}"}}}}"#
            ),
            2 => format!(
                r#"{{"name": "probe.sprout", "args": {{"board": "b_{board:08x}", "tag": "tag{tag:02}", "child": "b_{child:08x}"}}}}"#
            ),
            3 => format!(
                r#"{{"name": "probe.start", "args": {{"id": "run{run:05}", "startedAt": {time}, "join": false}}}}"#
            ),
            4 => format!(
                r#"{{"name": "probe.start", "args": {{"id": "run{run:05}", "startedAt": {time}, "join": true}}}}"#
            ),
            _ => format!(
                r#"{{"name": "probe.end", "args": {{"runId": "run{run:05}", "endedAt": {time}}}}}"#
            ),
        }
    }

    fn intent(&mut self) -> String {
        let board = self.board_number();
        let (scope, deltas) = match self.pick(10) {
            0 => ("self/probe".to_string(), vec![self.card(), self.run()]),
            1 => ("self/probe".to_string(), vec![self.card()]),
            2 => (
                "self/probe".to_string(),
                vec![self.lap(), self.lap(), self.day()],
            ),
            3 => ("self/probe".to_string(), vec![self.run(), self.fact()]),
            4 => ("self/probe".to_string(), vec![self.board(board)]),
            5 => {
                let command = self.command();
                return format!(r#"{{"scope": "self/probe", "cmd": {command}}}"#);
            }
            6 | 7 => {
                let mut deltas = vec![self.tag(), self.link()];
                if let Some(title) = self.field("title", "\"Big tree\"") {
                    deltas.push(format!(
                        r#"{{"t": "meta", "id": "meta", "f": {{{title}}}}}"#
                    ));
                }
                (format!("tree/b_{board:08x}"), deltas)
            }
            _ => (
                format!("self/overlay/b_{board:08x}"),
                vec![self.mark(board)],
            ),
        };
        format!(r#"{{"scope": "{scope}", "d": [{}]}}"#, deltas.join(", "))
    }

    // The next intent, a while after the last, from a device of one of the two or from the server.
    fn next(&mut self) -> (AccountId, Origin, Json) {
        self.now += self.pick(20_000);
        self.step += 1;
        self.john = self.pick(2) == 0;
        let account = if self.john { "John Doe" } else { "Jane Doe" };
        let intent = self.intent();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let account_id = AccountId::new(account).unwrap();
        if self.pick(10) == 0 {
            return (account_id, Origin::Server { request: None }, intent);
        }

        let owner = if self.john { '1' } else { '2' };
        let replica = format!("rp_{}{}", String::from(self.device).repeat(31), owner);
        let n = self.replicas.entry(replica.clone()).or_default();
        *n += 1;
        let origin = Origin::Replica {
            replica: ReplicaId::new(&replica).unwrap(),
            n: IntentNumber::new(*n).unwrap(),
        };
        (account_id, origin, intent)
    }
}

// Every column of every table that an import fills, but the number the database gives a scope.
async fn columns(pool: &PgPool) -> Vec<String> {
    let mut columns = Vec::new();
    for (table, number) in [
        ("accounts", "none"),
        ("scopes", "id"),
        ("rows", "scope_id"),
        ("row_serials", "scope_id"),
        ("text_revisions", "scope_id"),
    ] {
        let lines = format!(
            "select '{table} ' || coalesce(s.key, '') || ' ' || (to_jsonb(t) - '{number}')::text
             from sync.{table} t
             left join sync.scopes s on s.id = (to_jsonb(t) ->> 'scope_id')::bigint
             order by 1"
        );
        let lines: Vec<String> =
            sqlx::query_scalar(AssertSqlSafe(lines)).fetch_all(pool).await.unwrap();
        columns.extend(lines);
    }
    columns
}

// A store's tables as an exporter writes them.
pub(crate) fn exported(registry: &Registry, tables: &Tables<MemoryProbeTables>) -> Vec<u8> {
    let mut writer = ImportWriter::new(Vec::new(), registry);
    for account in tables.accounts().all() {
        writer.write(&ImportEntry::Account(account.clone())).unwrap();
    }

    for head in tables.scopes().all() {
        let mut records = BTreeMap::new();
        for write in tables.rows().scope(head.key()).into_iter().flat_map(|rows| rows.all()) {
            let stored = write.stored_row();
            let id = stored.address().key().id().canonical().as_str().to_string();
            records.insert((stored.type_decl().name().to_string(), id), stored.clone());
        }
        let mut revisions: BTreeMap<RowAddress, Vec<ImportedRevision>> = BTreeMap::new();
        for revision in tables.revisions().all() {
            let row = revision.key().field().row();
            if row.scope() == head.key() {
                let imported = ImportedRevision::new(registry, revision);
                revisions.entry(row.clone()).or_default().push(imported);
            }
        }

        let spent = records.values().filter(|stored| matches!(stored.state(), RowState::Spent));
        let spent = spent.count() as u64;
        let held = HeldCounts::new()
            .with_rows(records.len() as u64 - spent)
            .with_spent(spent)
            .with_revisions(revisions.values().map(Vec::len).sum::<usize>() as u64);
        writer.write(&ImportEntry::Scope(ImportedScope::new(head.clone(), held))).unwrap();
        for stored in records.values() {
            writer.write(&ImportEntry::Record(stored.stored().unwrap())).unwrap();
            for revision in revisions.get(stored.address()).into_iter().flatten() {
                writer.write(&ImportEntry::Revision(revision.clone())).unwrap();
            }
        }
    }
    writer.finish().unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_store_imported_from_anothers_export_answers_as_that_one_does() {
    with_database("import_from", async |options, pool| {
        let exporter = Service::new(&options, 1_000_000).await;
        let engine = exporter.engine.engine();
        let registry = Arc::clone(engine.binding().registry());

        let mut intents = RandomIntents::new(1_000_000);
        for _ in 0..5_000 {
            exporter.admit(&mut intents).await;
        }
        intents.now += 31 * 86_400_000;
        let mut sweep = Sweep::new(engine);
        while sweep.run(EpochMs::new(intents.now).unwrap()).await.has_more() {}
        let mut cursors = BTreeMap::new();
        exporter.read_as_clients(intents.now, &mut cursors).await;
        for _ in 0..5_000 {
            exporter.admit(&mut intents).await;
        }

        let held = "select distinct concat_ws(' ', s.kind, s.state, r.type, r.state)
                    from sync.scopes s left join sync.rows r on r.scope_id = s.id order by 1";
        let held: Vec<String> = sqlx::query_scalar(held).fetch_all(&pool).await.unwrap();
        assert_eq!(
            held,
            [
                "overlay alive mark present",
                "overlay dead mark present",
                "overlay purged",
                "product alive board dead",
                "product alive board present",
                "product alive card present",
                "product alive card spent",
                "product alive day present",
                "product alive day spent",
                "product alive fact present",
                "product alive fact spent",
                "product alive lap present",
                "product alive lap spent",
                "product alive run present",
                "product alive run spent",
                "tree alive",
                "tree alive link dead",
                "tree alive link present",
                "tree alive meta present",
                "tree alive tag dead",
                "tree alive tag present",
                "tree dead",
                "tree dead link dead",
                "tree dead link present",
                "tree dead meta present",
                "tree dead tag dead",
                "tree dead tag present",
                "tree purged"
            ]
        );

        let tables = InPostgres::read(engine.store().store()).await.unwrap();
        let input = exported(&registry, &tables);
        drop(exporter);

        with_database("import_to", async |imported_options, imported_pool| {
            let store = PgStore::new(
                imported_options.clone(),
                PgPoolOptions::new(),
                Arc::clone(&registry),
            );
            migrate(store.pool()).await.unwrap();
            MIGRATOR.run(store.pool()).await.unwrap();

            let import = ImportStore::new(EpochMs::new(intents.now).unwrap());
            let write = store.maintain().await.unwrap();
            let imported = import.run(write, &mut BufReader::new(input.as_slice())).await;
            let (mut write, imported) = imported.map_err(|error| error.to_string()).unwrap();
            tables.product().seed(write.product_storage()).await.unwrap();
            write.commit(Batch::new()).await.unwrap();
            store.pool().close().await;

            assert_ne!(imported.epoch(), tables.meta().epoch());
            assert_eq!(columns(&imported_pool).await, columns(&pool).await);

            // Under the epoch of the store it came from, whose cursors then go on from where they were.
            let epoch = "update sync.meta set epoch = 'ep-1'";
            sqlx::query(epoch).execute(&imported_pool).await.unwrap();
            let exporter = Service::beside(&options, intents.now).await;
            let importer = Service::beside(&imported_options, intents.now).await;
            for from in [cursors, BTreeMap::new()] {
                let told = exporter.read_as_clients(intents.now, &mut from.clone()).await;
                let told_again = importer.read_as_clients(intents.now, &mut from.clone()).await;
                assert_eq!(told_again, told);
            }

            intents.change_devices('b');
            let mut repeated = intents.clone();
            for _ in 0..1_000 {
                let answer = exporter.admit(&mut intents).await;
                assert_eq!(importer.admit(&mut repeated).await, answer);
            }
            assert_eq!(columns(&imported_pool).await, columns(&pool).await);
        })
        .await;
    })
    .await;
}

// Imported well after its texts were replaced: their age still counts from then.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_import_keeps_when_each_text_was_replaced_and_prunes_at_the_next_as_its_source_does() {
    with_database("import_revisions", async |options, _pool| {
        let budget =
            RevisionBudget::new(10, 500, ByteCount::new(1000), Duration::from_millis(1000));
        let memos = Memos::new(budget);
        memos.admit(2000, &memo("oak", "Oak 1", r#"{"text": ""}"#));
        memos.admit(2100, &memo("oak", "Oak 2", r#"{"rev": 1}"#));
        memos.admit(2200, &memo("oak", "Oak 3", r#"{"rev": 2}"#));
        memos.admit(2300, &memo("oak", "Oak 4", r#"{"rev": 3}"#));
        let exported = exported(memos.registry(), &memos.tables());

        let registry = Arc::clone(memos.registry());
        let store = PgStore::new(options.clone(), PgPoolOptions::new(), registry);
        migrate(store.pool()).await.unwrap();
        MIGRATOR.run(store.pool()).await.unwrap();
        let import = ImportStore::new(EpochMs::new(3150).unwrap());
        let write = store.maintain().await.unwrap();
        let imported = import.run(write, &mut BufReader::new(exported.as_slice())).await;
        let (mut write, _) = imported.map_err(|error| error.to_string()).unwrap();
        let imported = kept_memos(&write.revisions().find_all().await.unwrap());
        write.commit(Batch::new()).await.unwrap();
        assert_eq!(
            imported,
            [
                "oak 1: Oak 1 at 2100",
                "oak 2: Oak 2 at 2200",
                "oak 3: Oak 3 at 2300"
            ]
        );
        assert_eq!(imported, memos.kept());

        let watch = Arc::new(Watch::default());
        let importer = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            EpochMs::new(3150).unwrap(),
            &watch,
            budgeted(budget),
            TokioRuntime::new(),
        );
        let next = memo("oak", "Oak 5", r#"{"rev": 4}"#);
        memos.admit(3150, &next);
        let tablet = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000b").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let john = AccountId::new("John Doe").unwrap();
        importer.await.unwrap().admit(&john, &tablet, &next).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let kept_there = kept_memos(&write.revisions().find_all().await.unwrap());
        write.rollback().await.unwrap();
        assert_eq!(
            kept_there,
            [
                "oak 2: Oak 2 at 2200",
                "oak 3: Oak 3 at 2300",
                "oak 4: Oak 4 at 3150"
            ]
        );
        assert_eq!(kept_there, memos.kept());
    })
    .await;
}

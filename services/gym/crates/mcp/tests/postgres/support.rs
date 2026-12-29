use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use actions::errors::{NoLogTurn, WriteFailure};
use actions::reads::{LogTurns, StoreReads};
use actions::writes::{DoorAnswer, WriteAction, Writes};
use binding::audit::LogAudit;
use binding::binding::{BoundGym, GymBinding, GymElsewhere, GymTables};
use binding::commands::dispatch::GymCommands;
use binding::declarations::Declarations;
use binding::door::held_account::DoorDesk;
use binding::door::write_action::DoorAdmits;
use binding::log_tables::{SetTable, WorkoutTable};
use binding::projection::GymProjection;
use binding::rules::GymRules;
use binding::share_tables::WorkoutShareTable;
use mcp::catalogue::{Contract, Tool};
use mcp::gym_tools::GymTools;
use product_gym::addresses::AppOrigin;
use product_gym::ids::{AccountId, WorkoutId};
use product_gym::share::{ShareToken, WorkoutShare};
use product_gym::time::EpochMillis;
use serde_json::{Value, json};
use service_mcp::tools::{AgentName, Caller, Catalogue, CredentialKey, ToolRefusal, Tools};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, Executor, PgConnection};
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::receipts::PgReceipts;
use storage::schema::MIGRATOR;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::postgres::InPostgres;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_core::json::Json;
use sync_memory::clock::MemoryEntropy;
use sync_memory::state::KeptSection;
use sync_postgres::store::PgStore;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::store::Store;

pub type Engine<'c> = CorpusEngine<
    'c,
    InPostgres,
    GymRules,
    GymCommands<PgWorkouts, PgReceipts>,
    NoInverses,
    GymElsewhere,
    GymProjection<PgWorkouts, PgSets, PgReceipts, PgLogShares>,
    KeptSection,
>;

// The writes on a test engine of its own, as the service runs them on its threads.
pub struct EngineWrites<'c> {
    engine: Engine<'c>,
    desk: DoorDesk<PgWorkouts, PgSets, PgReceipts, PgWorkoutShares, PgLogShares>,
}

impl Writes for EngineWrites<'_> {
    async fn write<A: WriteAction + 'static>(
        &self,
        account: &AccountId,
        action: A,
    ) -> Result<DoorAnswer<A::Answer>, WriteFailure> {
        let account = Declarations::engine_account(account).map_err(WriteFailure::Account)?;
        let admits = DoorAdmits::new(&action, &self.desk, &account);
        let args = Json::parse(b"{}").unwrap();

        let called = self.engine.engine().call(&account, None, A::NAME, &args, &admits);
        let admitted = called.await.map_err(WriteFailure::Call)?;
        Ok(admits.answer(&admitted)?)
    }
}

// One reader alone never waits.
pub struct FreeTurns;

impl LogTurns for FreeTurns {
    type Turn = ();

    async fn take(&self) -> Result<(), NoLogTurn> {
        Ok(())
    }
}

type StoredReads<'c> = StoreReads<PgStore, PgWorkouts, PgSets, EngineWrites<'c>, FreeTurns>;

// John's gym as an agent holds it: its tools by their public names.
pub struct AgentGym<'c> {
    tools: GymTools<StoredReads<'c>, EngineWrites<'c>>,
    catalogue: Catalogue<Tool>,
}

impl<'c> AgentGym<'c> {
    // Over the account's records as engine rows, the log's tables filled from them, and a live link to each of `shared`.
    pub async fn new(
        stores: &'c InPostgres,
        options: &PgConnectOptions,
        now: u64,
        records: &[Value],
        shared: &[String],
    ) -> Self {
        let binding = GymBinding::new().unwrap();
        let declarations = Arc::clone(binding.declarations());
        let tables = GymTables::new(
            PgWorkouts::new(),
            PgSets::new(),
            PgReceipts::new(),
            PgLogShares::new(PgFrozenWorkouts::new()),
        );
        let entropy = Arc::new(MemoryEntropy::new());
        let desk = binding.door_desk(&tables, PgWorkoutShares::new(), entropy).unwrap();
        let read_desk = binding.read_desk(&tables);

        let pool = PgPoolOptions::new().max_connections(1);
        let registry = Arc::clone(binding.registry());
        let store = Arc::new(PgStore::new(options.clone(), pool, Arc::clone(&registry)));

        let alive = |name: &str| {
            let of_type = records.iter().filter(|record| record["t"] == name);
            of_type.filter(|record| record["life"][0] == "alive").count()
        };
        let capped = registry.types().iter().filter(|declared| declared.cap().is_some());
        let counters: BTreeMap<&str, usize> =
            capped.map(|declared| (declared.name(), alive(declared.name()))).collect();

        let seqs = records.iter().filter_map(|record| record["seq"].as_u64());
        let state = json!({
            "epoch": "ep-1",
            "clock": {"ms": now, "counter": 0},
            "accounts": {"john": {"name": "John Doe"}},
            "scopes": {"acct:john/gym": {
                "kind": "product", "owner": "john", "state": "alive", "seq": seqs.max().unwrap_or_default(),
                "counters": counters, "digest": "0".repeat(64),
            }},
            "rows": {"acct:john/gym": records},
        });
        let state = Json::parse(state.to_string().as_bytes()).unwrap();
        let bound: BoundGym<_, _, _, _> = binding.into_binding(tables).unwrap();
        let clock = EpochMs::new(now).unwrap();
        let engine = CorpusEngine::new(stores, &state, bound, clock).await.unwrap();

        let john = sync_core::id::AccountId::new("john").unwrap();
        let audit = LogAudit::new(declarations, PgWorkouts::new(), PgSets::new());
        let mut read = store.read().await.unwrap();
        let workouts = audit.rebuild(&john, &mut read).await.unwrap();
        let sets = audit.rebuild(&john, &mut read).await.unwrap();
        drop(read);

        let mut tables = PgConnection::connect_with(options).await.unwrap();
        let emptied = "truncate gym.sessions, gym.sets, gym.receipts, gym.session_shares, gym.log_shares cascade";
        tables.execute(emptied).await.unwrap();
        PgWorkouts::new().put(&mut tables, &john, &workouts).await.unwrap();
        PgSets::new().put(&mut tables, &john, &sets).await.unwrap();
        for workout in shared {
            let token = ShareToken::new("s1");
            let workout = WorkoutId::new(workout).unwrap();
            let share = WorkoutShare::minted(workout, token, EpochMillis::new(now));
            PgWorkoutShares::new().put(&mut tables, &john, &share).await.unwrap();
        }
        tables.close().await.unwrap();

        let writes = Arc::new(EngineWrites { engine, desk });
        let tools = GymTools::new(
            StoreReads::new(store, read_desk, Arc::clone(&writes), Arc::new(FreeTurns)),
            writes,
            AppOrigin::new("https://windmill.works"),
            Contract::new().unwrap(),
        );
        Self {
            catalogue: tools.catalogue().unwrap(),
            tools,
        }
    }

    // The answer to a call as its client reads it, once it is held to the schema the tool declares for it.
    pub async fn call(&self, name: &str, arguments: Value) -> Result<Value, ToolRefusal> {
        let account = sync_core::id::AccountId::new("john").unwrap();
        let credential = CredentialKey::new("connection-1");
        let grants = self.catalogue.grants().iter().map(|grant| (*grant).to_owned()).collect();
        let caller = Caller::new(account, credential, AgentName::new("Big laptop"), grants);

        let declared = self.catalogue.tool(name).unwrap();
        let admitted = declared.admit(&caller, &arguments)?;
        let answer = self.tools.call(declared.tool(), &admitted, &caller).await?;

        let sent = serde_json::to_value(&answer).unwrap();
        let answer = sent["structuredContent"].clone();
        let breaches = Schema(&declared.entry()["outputSchema"]).breaches(&answer, name);
        assert_eq!(breaches, Vec::<String>::new());
        Ok(answer)
    }

    // What a call that must be refused is told, and the code it is counted under.
    pub async fn refused(&self, name: &str, arguments: Value) -> (&'static str, String) {
        match self.call(name, arguments).await {
            Ok(answer) => panic!("{name} answers {answer}"),
            Err(refusal) => {
                assert_eq!(refusal.detail(), None, "{refusal:?}");
                (refusal.outcome(), refusal.sentence().to_owned())
            }
        }
    }

    pub fn names(&self) -> BTreeSet<&str> {
        self.catalogue.tools().iter().map(|tool| tool.public_name()).collect()
    }
}

// The part of JSON Schema the contract describes its results in.
pub struct Schema<'a>(&'a Value);

impl Schema<'_> {
    pub fn breaches(&self, value: &Value, path: &str) -> Vec<String> {
        let keyword = |name: &str| self.0.get(name);
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(number) if number.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        let is_kind = |named: &Value| named == kind || (named == "number" && kind == "integer");

        let mut breaches = Vec::new();
        let is_typed = match keyword("type") {
            Some(Value::Array(kinds)) => kinds.iter().any(is_kind),
            Some(named) => is_kind(named),
            None => true,
        };
        if !is_typed {
            breaches.push(format!("{path} is a {kind}"));
        }
        if let Some(Value::Array(legal)) = keyword("enum")
            && !legal.contains(value)
        {
            breaches.push(format!("{path} is {value}"));
        }
        if let Some(only) = keyword("const")
            && only != value
        {
            breaches.push(format!("{path} is {value}"));
        }

        if let (Some(items), Value::Array(held)) = (keyword("items"), value) {
            for (place, item) in held.iter().enumerate() {
                breaches.extend(Schema(items).breaches(item, &format!("{path}[{place}]")));
            }
        }
        if let (Some(Value::Object(declared)), Value::Object(held)) = (keyword("properties"), value)
        {
            for (key, member) in held {
                match declared.get(key) {
                    Some(schema) => {
                        breaches.extend(Schema(schema).breaches(member, &format!("{path}.{key}")));
                    }
                    None => breaches.push(format!("{path}.{key} is not declared")),
                }
            }
            for required in keyword("required").and_then(Value::as_array).into_iter().flatten() {
                let name = required.as_str().unwrap();
                if !held.contains_key(name) {
                    breaches.push(format!("{path}.{name} is missing"));
                }
            }
        }
        breaches
    }
}

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&InPostgres, &PgConnectOptions) -> T,
) -> T {
    let name = format!("gyms_mcp_{test_name}");
    let database = ScratchDatabase::new("GYM_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(GymBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();
            let pool = PgPoolOptions::new()
                .max_connections(1)
                .connect_with(options.clone())
                .await
                .unwrap();
            MIGRATOR.run(&pool).await.unwrap();
            pool.close().await;

            let tested = test(&stores, options).await;

            stores.close().await;
            tested
        })
        .await
        .unwrap()
}

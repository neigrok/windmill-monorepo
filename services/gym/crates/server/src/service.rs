use std::sync::Arc;

use actions::list_log_shares::ListLogSharesAction;
use actions::read_shared_log::ReadSharedLogAction;
use actions::read_shared_workout::ReadSharedWorkoutAction;
use actions::reads::StoreReads;
use actions::share_log::ShareLogAction;
use axum::Router;
use binding::binding::{GymBinding, GymElsewhere, GymTables};
use binding::commands::dispatch::GymCommands;
use binding::door::held_account::DoorDesk;
use binding::projection::GymProjection;
use binding::rules::GymRules;
use mcp::catalogue::Contract;
use mcp::gym_tools::GymTools;
use product_gym::addresses::AppOrigin;
use service_shell::clock::OsEntropy;
use service_shell::errors::ServiceError;
use service_shell::host::{Host, HostEngine};
use service_shell::running::Running;
use service_shell::settings::Settings;
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::receipts::PgReceipts;
use storage::schema::MIGRATOR;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::NoInverses;
use tokio_util::sync::CancellationToken;

use crate::engine_writes::EngineWrites;
use crate::errors::StartError;
use crate::log_line::LogLine;
use crate::public::routes;
use crate::public::routes::AppRoutes;
use crate::public::routes::create_log_share::LogShareIn;
use crate::public::shared_reads::SharedReads;

// The shared host over gym's binding, and the engine and the desk its doors' writes go through.
pub type GymHost<'s> = Host<
    's,
    GymRules,
    GymCommands<PgWorkouts, PgReceipts>,
    NoInverses,
    GymElsewhere,
    GymProjection<PgWorkouts, PgSets, PgReceipts, PgLogShares>,
>;
pub type GymEngine = HostEngine<
    GymRules,
    GymCommands<PgWorkouts, PgReceipts>,
    NoInverses,
    GymElsewhere,
    GymProjection<PgWorkouts, PgSets, PgReceipts, PgLogShares>,
>;
pub type GymDoorDesk = DoorDesk<PgWorkouts, PgSets, PgReceipts, PgWorkoutShares, PgLogShares>;

// The composition root: what gym adds to the host every product's service starts by.
pub struct Service;

impl Service {
    // How many calls of its tools run at once: what they and a whole log take is in RUNBOOK.md.
    pub const TOOLS_AT_ONCE: usize = 2;

    // How many whole logs are read at once, by the tools, the links and the snapshots together: each is held whole.
    pub const LOGS_AT_ONCE: usize = 1;

    // Starts and serves until SIGTERM, SIGINT or `stop`, which stop the start too; logs once the failure it ends by.
    pub async fn run(
        settings: &Settings,
        clock: Arc<dyn Clock>,
        stop: CancellationToken,
    ) -> Result<(), ServiceError<StartError>> {
        Running::run(Self::start(settings, clock), stop).await
    }

    // `clock` is the wall time every part reads: the engine, the credentials' cache, the live hub and the links.
    pub async fn start(settings: &Settings, clock: Arc<dyn Clock>) -> Result<Running, StartError> {
        let binding = GymBinding::new().map_err(StartError::Binding)?;
        let contract = Contract::new().map_err(StartError::Contract)?;
        let tables = GymTables::new(
            PgWorkouts::new(),
            PgSets::new(),
            PgReceipts::new(),
            PgLogShares::new(PgFrozenWorkouts::new()),
        );
        let door_desk = binding.door_desk(&tables, PgWorkoutShares::new(), Arc::new(OsEntropy));
        let door_desk = Arc::new(door_desk.map_err(StartError::Binding)?);
        let read_desk = || binding.read_desk(&tables);
        let [tools_desk, workout_desk, log_desk] = [read_desk(), read_desk(), read_desk()];
        let binding = binding.into_binding(tables).map_err(StartError::Binding)?;

        let host = GymHost::start(settings, clock, binding, &MIGRATOR).await?;
        let store = host.store();
        let clock = host.clock();
        let origin = AppOrigin::new(settings.origins().app().as_str());

        let log_line = Arc::new(LogLine::new(Self::LOGS_AT_ONCE));

        let app_writes = Arc::new(EngineWrites::new(
            host.app_turns(),
            Arc::clone(host.engine()),
            Arc::clone(&door_desk),
        ));
        let shared_reads = SharedReads::new(
            host.heavy_reads(
                SharedReads::AT_ONCE,
                SharedReads::HELD,
                SharedReads::ADDRESS_HELD,
                SharedReads::ADDRESS_REQUESTS,
            ),
            Arc::clone(&log_line),
            host.addresses().clone(),
            ReadSharedWorkoutAction::new(
                Arc::clone(&store),
                workout_desk,
                PgWorkoutShares::new(),
                Arc::clone(clock),
            ),
            ReadSharedLogAction::new(
                Arc::clone(&store),
                log_desk,
                PgLogShares::new(PgFrozenWorkouts::new()),
                Arc::clone(clock),
            ),
        );
        let app = AppRoutes::new(
            host.app_admission(),
            host.app_bodies(LogShareIn::BODY_BYTES),
            origin.clone(),
            Arc::clone(&app_writes),
            ShareLogAction::new(app_writes, Arc::clone(&log_line)),
            ListLogSharesAction::new(
                Arc::clone(&store),
                PgLogShares::new(PgFrozenWorkouts::new()),
                Arc::clone(clock),
            ),
            shared_reads,
        );
        let public = routes::router(app);

        let agent_writes = Arc::new(EngineWrites::new(
            host.agent_turns()?,
            Arc::clone(host.engine()),
            door_desk,
        ));
        let reads = StoreReads::new(store, tools_desk, Arc::clone(&agent_writes), log_line);
        let tools = GymTools::new(reads, agent_writes, origin, contract);
        let running =
            host.with_mcp(tools, Self::TOOLS_AT_ONCE)?.listen(public, Router::new()).await?;

        Ok(running)
    }
}

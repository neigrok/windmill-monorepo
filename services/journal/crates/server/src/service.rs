use std::sync::Arc;

use actions::answer_echoes::AnswerEchoes;
use actions::calls::SignedCalls;
use actions::compare_page::ComparePage;
use actions::cut_page::CutPage;
use actions::derive_echoes::DeriveEchoes;
use actions::explain_page::ExplainPage;
use actions::judge_page::JudgePage;
use actions::list_echoes::ListEchoes;
use actions::measure_owed_work::MeasureOwedWork;
use actions::signal_echoes::SignalEchoes;
use binding::binding::JournalBinding;
use binding::projection::JournalProjection;
use binding::rules::JournalRules;
use models::ai_service::AiServiceClient;
use models::embedder::EmbedderClient;
use models::platform::PlatformClient;
use service_shell::clock::OsEntropy;
use service_shell::errors::ServiceError;
use service_shell::host::Host;
use service_shell::running::Running;
use storage::echo_tables::PgEchoTables;
use storage::schema::MIGRATOR;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{NoCommands, NothingElsewhere};
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::echoes_worker::EchoesWorker;
use crate::errors::StartError;
use crate::internal;
use crate::owed_watch::OwedWatch;
use crate::public::echo_lists::EchoLists;
use crate::public::routes;
use crate::public::routes::EchoRoutes;

// The shared host over journal's binding.
pub type JournalHost<'s> = Host<
    's,
    JournalRules,
    NoCommands,
    NoInverses,
    NothingElsewhere,
    JournalProjection<PgEchoTables>,
>;

// The composition root: what journal adds to the host every product's service starts by.
pub struct Service;

impl Service {
    // Starts and serves until SIGTERM, SIGINT or `stop`, which stop the start too; logs once the failure it ends by.
    pub async fn run(
        config: &Config,
        clock: Arc<dyn Clock>,
        stop: CancellationToken,
    ) -> Result<(), ServiceError<StartError>> {
        Running::run(Self::start(config, clock), stop).await
    }

    // `clock` is the wall time every part reads: the engine, the credentials' cache, the live hub and Echoes' worker.
    pub async fn start(config: &Config, clock: Arc<dyn Clock>) -> Result<Running, StartError> {
        let settings = config.settings();
        let platform = settings.platform();
        let platform = PlatformClient::new(platform.url().clone(), platform.secret().expose())
            .map_err(StartError::Models)?;
        let ai_service =
            AiServiceClient::new(config.ai_service().clone()).map_err(StartError::Models)?;
        let embedder =
            EmbedderClient::new(config.embedder().clone()).map_err(StartError::Models)?;
        let embedder = Arc::new(embedder);

        let binding = JournalBinding::new().map_err(StartError::Binding)?;
        let stored_pages = Arc::new(binding.stored_pages());
        let tables = PgEchoTables::new();
        let binding = binding.into_binding(tables).map_err(StartError::Binding)?;

        let host = JournalHost::start(settings, clock, binding, &MIGRATOR).await?;
        let store = host.store();

        // The worker and the explanation take turns at the passages one page is compared with.
        let compare = Arc::new(ComparePage::new(Arc::clone(&store), tables));

        let public = routes::router(EchoRoutes::new(
            host.app_admission(),
            config.admin_token().cloned(),
            EchoLists::new(
                host.heavy_reads(
                    EchoLists::AT_ONCE,
                    EchoLists::HELD,
                    EchoLists::ACCOUNT_HELD,
                    EchoLists::ACCOUNT_REQUESTS,
                ),
                ListEchoes::new(Arc::clone(&store), Arc::clone(&stored_pages), tables),
            ),
            SignalEchoes::new(Arc::clone(&store), tables),
            ExplainPage::new(Arc::clone(&store), tables, Arc::clone(&compare)),
        ));
        let internal = internal::routes::router(AnswerEchoes::new(Arc::clone(&store), tables));

        let clock = host.clock();
        let calls = SignedCalls::new(
            Arc::new(platform),
            Arc::new(ai_service),
            Arc::new(OsEntropy),
        );
        let calls = Arc::new(calls);
        let cut = CutPage::new(
            Arc::clone(&store),
            stored_pages,
            tables,
            Arc::clone(&calls),
            Arc::clone(&embedder),
            Arc::clone(clock),
        );
        let judge = JudgePage::new(
            Arc::clone(&store),
            tables,
            compare,
            calls,
            Arc::clone(clock),
        );
        let derive = DeriveEchoes::new(
            Arc::clone(&store),
            tables,
            cut,
            judge,
            embedder,
            Arc::clone(clock),
        );
        let worker = EchoesWorker::new(derive, Arc::clone(clock));
        let watch = OwedWatch::new(MeasureOwedWork::new(store, tables, Arc::clone(clock)));

        let running = host.with_worker(worker).with_worker(watch).listen(public, internal).await?;

        Ok(running)
    }
}

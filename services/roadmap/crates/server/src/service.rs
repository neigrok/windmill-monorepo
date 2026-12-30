use std::sync::Arc;
use std::time::Duration;

use actions::block_owner::BlockOwner;
use actions::close_roadmap::CloseRoadmap;
use actions::describe_fork::DescribeFork;
use actions::find_blocks::FindBlocks;
use actions::fork_tree::ForkTree;
use actions::list_blocks::ListBlocks;
use actions::read_activity::ReadActivity;
use actions::read_gallery::ReadGallery;
use actions::read_progress::ReadProgress;
use actions::read_reported_roadmap::ReadReportedRoadmap;
use actions::read_shared_roadmap::ReadSharedRoadmap;
use actions::reopen_roadmap::ReopenRoadmap;
use actions::unblock_owner::UnblockOwner;
use axum::Router;
use binding::binding::{RoadmapBinding, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::hidden_owners::BlockedOwners;
use binding::rules::RoadmapRules;
use domain::addresses::AppOrigin;
use service_shell::errors::ServiceError;
use service_shell::host::Host;
use service_shell::running::Running;
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::blocks::PgBlocks;
use storage::closed_roadmaps::PgClosedRoadmaps;
use storage::forks::PgForks;
use storage::listings::PgListings;
use storage::schema::MIGRATOR;
use sync_server::ports::clock::Clock;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::engine_calls::EngineCalls;
use crate::errors::StartError;
use crate::internal;
use crate::internal::closed_roadmaps::ActionClosings;
use crate::internal::mcp::served_tools;
use crate::internal::signup_forks::ActionForks;
use crate::listing_worker::{ListingWorker, PgListingPass};
use crate::public::pages;
use crate::public::pages::routes::PageRoutes;
use crate::public::pages::shell::WebRoot;
use crate::public::routes;
use crate::public::routes::fork_tree::ForkTreeIn;
use crate::public::routes::{AppRoutes, BlockActions};

// The shared host over the roadmap's binding.
pub type RoadmapHost<'s> = Host<
    's,
    RoadmapRules<PgClosedRoadmaps>,
    RoadmapCommands,
    RoadmapInverses,
    BlockedOwners<PgBlocks>,
    RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
>;

// The composition root: what roadmap adds to the host every product's service starts by.
pub struct Service;

impl Service {
    // How long the listing worker rests while no listing is stale, and after a pass that failed or panicked.
    pub const LISTING_REST: Duration = Duration::from_secs(2);

    // How many calls of its tools run at once: each may hold a whole roadmap, and what two of the fullest take is in RUNBOOK.md.
    pub const TOOLS_AT_ONCE: usize = 2;

    // Starts and serves until SIGTERM, SIGINT or `stop`, which stop the start too; logs once the failure it ends by.
    pub async fn run(
        config: &Config,
        clock: Arc<dyn Clock>,
        stop: CancellationToken,
    ) -> Result<(), ServiceError<StartError>> {
        Running::run(Self::start(config, clock), stop).await
    }

    // `clock` is the wall time every part reads: the engine, the credentials' cache, the live hub and the listings.
    pub async fn start(config: &Config, clock: Arc<dyn Clock>) -> Result<Running, StartError> {
        let web_root = WebRoot::new(config.web_root()).await?;

        let binding = RoadmapBinding::new().map_err(StartError::Binding)?;
        let codec = Arc::clone(binding.codec());
        let projection = RoadmapProjection::new(
            Arc::clone(&codec),
            PgActivity::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );
        let hidden_owners = BlockedOwners::new(PgBlocks::new());
        let binding = binding
            .into_binding(PgClosedRoadmaps::new(), hidden_owners, projection)
            .map_err(StartError::Binding)?;

        let host = RoadmapHost::start(config.settings(), clock, binding, &MIGRATOR).await?;
        let store = host.store();
        let app_origin = AppOrigin::new(config.settings().origins().app().as_str());

        // Forks, by the apps' route and the sign-up plant, share one ceiling, so no long call holds every thread.
        let fork_ceiling = host.ceiling();
        let fork = || {
            let calls = EngineCalls::new(
                host.app_turns(),
                Arc::clone(host.engine()),
                Arc::clone(&codec),
            );
            ForkTree::new(
                Arc::clone(&store),
                calls,
                Arc::clone(&codec),
                Arc::clone(&fork_ceiling),
            )
        };

        let describe = DescribeFork::new(Arc::clone(&store), Arc::clone(&codec));
        let forks = ActionForks::new(describe, fork());

        // A closing or its end is one of the owner's calls, on their turns, and few run at once.
        let closing_ceiling = host.ceiling();
        let closing_calls = || {
            EngineCalls::new(
                host.app_turns(),
                Arc::clone(host.engine()),
                Arc::clone(&codec),
            )
        };
        let closed_roadmaps = ActionClosings::new(
            ReadReportedRoadmap::new(
                Arc::clone(&store),
                Arc::clone(&codec),
                PgClosedRoadmaps::new(),
                PgForks::new(),
            ),
            CloseRoadmap::new(
                Arc::clone(&store),
                closing_calls(),
                Arc::clone(&codec),
                PgBatchWriter::tables(),
                Arc::clone(host.clock()),
                Arc::clone(&closing_ceiling),
            ),
            ReopenRoadmap::new(
                Arc::clone(&store),
                closing_calls(),
                Arc::clone(&codec),
                PgBatchWriter::tables(),
                closing_ceiling,
            ),
        );
        let internal = internal::routes::router(forks, closed_roadmaps);

        // The gallery's page and the apps' route read it alike, as anyone's or as the account's.
        let gallery = || {
            ReadGallery::new(
                Arc::clone(&store),
                Arc::clone(&codec),
                PgListings::new(),
                PgForks::new(),
            )
        };
        // A block or its end closes the reader's sockets, so what they follow is asked for again as they may read it now.
        let blocks = BlockActions::new(
            FindBlocks::new(Arc::clone(&store), PgBlocks::new()),
            ListBlocks::new(Arc::clone(&store), Arc::clone(&codec), PgBlocks::new()),
            BlockOwner::new(
                Arc::clone(&store),
                Arc::clone(&codec),
                PgBlocks::new(),
                PgBatchWriter::tables(),
                Arc::clone(host.clock()),
                Arc::clone(host.hub()),
            ),
            UnblockOwner::new(
                Arc::clone(&store),
                Arc::clone(&codec),
                PgBlocks::new(),
                PgBatchWriter::tables(),
                Arc::clone(host.hub()),
            ),
        );
        let app = AppRoutes::new(
            host.app_admission(),
            host.app_bodies(ForkTreeIn::BODY_BYTES),
            fork(),
            ReadProgress::new(Arc::clone(&store), Arc::clone(&codec)),
            ReadActivity::new(Arc::clone(&store), Arc::clone(&codec), PgActivity::new()),
            gallery(),
            blocks,
        );

        let shared_roadmap =
            ReadSharedRoadmap::new(Arc::clone(&store), Arc::clone(&codec), PgForks::new());
        let pages = PageRoutes::new(web_root, app_origin.clone(), shared_roadmap, gallery());
        let public = Router::new().merge(routes::router(app)).merge(pages::routes::router(pages));

        let tools = served_tools(&host, &codec, app_origin)?;
        let pass = PgListingPass::new(store, codec, Arc::clone(host.clock()));
        let running = host
            .with_mcp(tools, Self::TOOLS_AT_ONCE)?
            .with_worker(ListingWorker::new(pass, Self::LISTING_REST))
            .listen(public, internal)
            .await?;

        Ok(running)
    }
}

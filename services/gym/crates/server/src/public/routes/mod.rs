pub mod create_log_share;
pub mod list_log_shares;
pub mod revoke_log_share;
pub mod revoke_workout_share;
pub mod share_workout;
pub mod shared_log;
pub mod shared_workout;

use std::sync::Arc;
use std::time::Instant;

use actions::list_log_shares::ListLogSharesAction;
use actions::read_shared_log::ReadSharedLogAction;
use actions::read_shared_workout::ReadSharedWorkoutAction;
use actions::share_log::ShareLogAction;
use actions::writes::{DoorAnswer, WriteAction, Writes};
use axum::Router;
use axum::http::header::{CACHE_CONTROL, REFERRER_POLICY};
use axum::http::{HeaderMap, HeaderName};
use axum::response::Response;
use axum::routing::{delete, get, post};
use domain::addresses::AppOrigin;
use domain::ids::AccountId;
use service_shell::host::HostCredentials;
use service_shell::public::app_admission::{AppAdmission, AppInadmissible};
use service_shell::public::body::BodyReader;
use service_shell::public::rest::RestRoute;
use storage::log_shares::PgLogShares;
use storage::sets::PgSets;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_core::id::AccountId as EngineAccount;
use sync_postgres::store::PgStore;

use crate::engine_writes::EngineWrites;
use crate::errors::ApiError;
use crate::product::GYM;

// The links to a workout and to the log: their owner makes and ends them, and whoever has one reads by it.
pub fn router(app: AppRoutes) -> Router {
    Router::new()
        .route(
            "/gym/v1/sessions/{id}/share",
            post(share_workout::share_workout).delete(revoke_workout_share::revoke_workout_share),
        )
        .route(
            "/gym/v1/shared/{token}",
            get(shared_workout::shared_workout),
        )
        .route(
            "/gym/v1/log-shares",
            post(create_log_share::create_log_share).get(list_log_shares::list_log_shares),
        )
        .route(
            "/gym/v1/log-shares/{id}",
            delete(revoke_log_share::revoke_log_share),
        )
        .route("/gym/v1/shared-logs/{token}", get(shared_log::shared_log))
        .with_state(Arc::new(app))
}

// What the routes act through: the credential admission, the bodies' room and the actions.
pub struct AppRoutes {
    admission: AppAdmission<HostCredentials>,
    bodies: BodyReader,
    origin: AppOrigin,
    writes: Arc<EngineWrites>,
    share_log: ShareLogAction<EngineWrites>,
    list_log_shares: ListLogSharesAction<PgStore, PgLogShares>,
    read_shared_workout: ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>,
    read_shared_log: ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>,
}

impl AppRoutes {
    #[expect(
        clippy::too_many_arguments,
        reason = "each is one thing a route acts through"
    )]
    pub fn new(
        admission: AppAdmission<HostCredentials>,
        bodies: BodyReader,
        origin: AppOrigin,
        writes: Arc<EngineWrites>,
        share_log: ShareLogAction<EngineWrites>,
        list_log_shares: ListLogSharesAction<PgStore, PgLogShares>,
        read_shared_workout: ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares>,
        read_shared_log: ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares>,
    ) -> Self {
        Self {
            admission,
            bodies,
            origin,
            writes,
            share_log,
            list_log_shares,
            read_shared_workout,
            read_shared_log,
        }
    }

    // The account whose links the request makes, lists or ends: a request that names none is turned away.
    pub async fn admit(&self, headers: &HeaderMap) -> Result<EngineAccount, AppInadmissible> {
        self.admission.admit(headers).await?.ok_or(AppInadmissible::Unnamed)
    }

    pub async fn owner(&self, headers: &HeaderMap) -> Result<AccountId, AppInadmissible> {
        Ok(AccountId::new(self.admit(headers).await?.as_str()))
    }

    pub async fn write<A: WriteAction + 'static>(
        &self,
        owner: &AccountId,
        action: A,
    ) -> Result<A::Answer, ApiError> {
        Self::done(self.writes.write(owner, action).await?)
    }

    pub fn done<R>(answered: DoorAnswer<R>) -> Result<R, ApiError> {
        match answered {
            DoorAnswer::Done(answer) => Ok(answer),
            DoorAnswer::Refused(refusal) => Err(ApiError::from(refusal)),
            DoorAnswer::Stopped { code } => Err(ApiError::stopped(&code)),
        }
    }

    pub fn bodies(&self) -> &BodyReader {
        &self.bodies
    }

    pub fn origin(&self) -> &AppOrigin {
        &self.origin
    }

    pub fn share_log(&self) -> &ShareLogAction<EngineWrites> {
        &self.share_log
    }

    pub fn list_log_shares(&self) -> &ListLogSharesAction<PgStore, PgLogShares> {
        &self.list_log_shares
    }

    pub fn read_shared_workout(
        &self,
    ) -> &ReadSharedWorkoutAction<PgStore, PgWorkouts, PgSets, PgWorkoutShares> {
        &self.read_shared_workout
    }

    pub fn read_shared_log(
        &self,
    ) -> &ReadSharedLogAction<PgStore, PgWorkouts, PgSets, PgLogShares> {
        &self.read_shared_log
    }
}

// The routes, each by the name its lines carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppRoute {
    ShareWorkout,
    RevokeWorkoutShare,
    SharedWorkout,
    CreateLogShare,
    ListLogShares,
    RevokeLogShare,
    SharedLog,
}

impl AppRoute {
    // What a link opens is kept by no cache, and its address, which holds the token, is told to no other site.
    pub const BY_LINK: [(HeaderName, &str); 2] = [
        (CACHE_CONTROL, "no-store"),
        (REFERRER_POLICY, "no-referrer"),
    ];

    pub fn answer(self, began: Instant, answered: Result<Response, ApiError>) -> Response {
        let name = match self {
            Self::ShareWorkout => "share_workout",
            Self::RevokeWorkoutShare => "revoke_workout_share",
            Self::SharedWorkout => "shared_workout",
            Self::CreateLogShare => "create_log_share",
            Self::ListLogShares => "list_log_shares",
            Self::RevokeLogShare => "revoke_log_share",
            Self::SharedLog => "shared_log",
        };

        RestRoute::new(GYM, name).answer(began, answered.map_err(ApiError::into_failure))
    }
}

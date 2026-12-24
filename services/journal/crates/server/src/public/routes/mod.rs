pub mod dismiss_echo;
pub mod dismiss_page;
pub mod explain_page;
pub mod list_echoes;
pub mod mark_echo_opened;
pub mod mark_echo_useful;

use std::sync::Arc;
use std::time::Instant;

use actions::explain_page::ExplainPage;
use actions::signal_echoes::SignalEchoes;
use axum::Router;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use echoes::ids::AccountId;
use service_shell::failure::Failure;
use service_shell::host::HostCredentials;
use service_shell::public::app_admission::{Admitted, AppAdmission};
use service_shell::public::rest::RestRoute;
use service_shell::settings::Secret;
use storage::echo_tables::PgEchoTables;
use sync_postgres::store::PgStore;
use sync_server::client::Client;

use crate::errors::ApiError;
use crate::product::JOURNAL;
use crate::public::echo_lists::EchoLists;

// The REST the apps read Echoes by, served beside the sync doors.
pub fn router(echoes: EchoRoutes) -> Router {
    Router::new()
        .route("/journal/v1/echoes", get(list_echoes::list_echoes))
        .route(
            "/journal/v1/echoes/{day}/dismiss",
            post(dismiss_page::dismiss_page),
        )
        .route(
            "/journal/v1/echoes/{day}/{match_day}/dismiss",
            post(dismiss_echo::dismiss_echo),
        )
        .route(
            "/journal/v1/echoes/{day}/{match_day}/useful",
            post(mark_echo_useful::mark_echo_useful),
        )
        .route(
            "/journal/v1/echoes/{day}/{match_day}/opened",
            post(mark_echo_opened::mark_echo_opened),
        )
        .route(
            "/journal/v1/admin/echoes/explain/{day}",
            get(explain_page::explain_page),
        )
        .with_state(Arc::new(echoes))
}

// What the apps' REST routes act through: the credential admission, the admin token and one action each.
pub struct EchoRoutes {
    admission: AppAdmission<HostCredentials>,
    admin_token: Option<Secret>,
    lists: EchoLists,
    signal: SignalEchoes<PgStore, PgEchoTables>,
    explain: ExplainPage<PgStore, PgEchoTables>,
}

impl EchoRoutes {
    pub fn new(
        admission: AppAdmission<HostCredentials>,
        admin_token: Option<Secret>,
        lists: EchoLists,
        signal: SignalEchoes<PgStore, PgEchoTables>,
        explain: ExplainPage<PgStore, PgEchoTables>,
    ) -> Self {
        Self {
            admission,
            admin_token,
            lists,
            signal,
            explain,
        }
    }

    // Who the request's credential names. One that names nobody is told what to sign in for.
    pub async fn signed_in(
        &self,
        headers: &HeaderMap,
        sign_in: &'static str,
    ) -> Result<Reader, ApiError> {
        let admitted = self.admission.admit(headers).await?;

        admitted.map(Reader::from).ok_or(ApiError::SignedOut(sign_in))
    }

    // An absent token opens nothing, and neither does one that is not set.
    pub fn is_admin(&self, presented: Option<&str>) -> bool {
        let token = self.admin_token.as_ref();
        token.zip(presented).is_some_and(|(token, presented)| token.admits(presented))
    }

    pub fn lists(&self) -> &EchoLists {
        &self.lists
    }

    pub fn signal(&self) -> &SignalEchoes<PgStore, PgEchoTables> {
        &self.signal
    }

    pub fn explain(&self) -> &ExplainPage<PgStore, PgEchoTables> {
        &self.explain
    }
}

// Whose journal a request reads, and whether its person is the owner of Windmill.
pub struct Reader {
    account: AccountId,
    client: Client,
    is_owner: bool,
}

impl Reader {
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // As the doors' rooms count what it asks for.
    pub fn client(&self) -> &Client {
        &self.client
    }

    pub fn is_owner(&self) -> bool {
        self.is_owner
    }
}

impl From<Admitted> for Reader {
    fn from(admitted: Admitted) -> Self {
        Self {
            account: AccountId::new(admitted.account().as_str()),
            client: Client::Account(admitted.account().clone()),
            is_owner: admitted.is_owner(),
        }
    }
}

// The apps' REST routes, each by the name its lines carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoRoute {
    ListEchoes,
    DismissPage,
    DismissEcho,
    MarkEchoUseful,
    MarkEchoOpened,
    ExplainPage,
}

impl EchoRoute {
    // The route's answer, logged once.
    pub fn answer(self, began: Instant, answered: Result<Response, ApiError>) -> Response {
        let name = match self {
            Self::ListEchoes => "list_echoes",
            Self::DismissPage => "dismiss_page",
            Self::DismissEcho => "dismiss_echo",
            Self::MarkEchoUseful => "mark_echo_useful",
            Self::MarkEchoOpened => "mark_echo_opened",
            Self::ExplainPage => "explain_page",
        };

        RestRoute::new(JOURNAL, name).answer(began, answered.map_err(Failure::from))
    }
}

use std::slice;

use sync_core::clock::EpochMs;
use sync_core::declarations::types::ScopeKind;
use sync_core::jcs::ObjectWriter;
use sync_core::limits::{ByteCount, PULL_MAX_BYTES, PULL_MAX_SCOPES, PULL_PAGE_BYTES};
use sync_core::seq::Seq;

use crate::access::{Access, Reader};
use crate::envelope::{Answer, ErrorCode, Received};
use crate::errors::{ActionFault, StoreFault};
use crate::pages::{PullRequest, Resume, RowsPage, ScopePage, Target, WantedScope};
use crate::ports::before_pull::BeforePull;
use crate::ports::principal::Credentials;
use crate::ports::product::{Elsewhere, HiddenOwners};
use crate::ports::store::{Epoch, ReadTransaction, Store};

// The bounds on a pull, each its constant unless a corpus vector shrinks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PullLimits {
    page_bytes: ByteCount,
    max_bytes: ByteCount,
    max_scopes: usize,
}

impl PullLimits {
    pub fn new() -> Self {
        Self {
            page_bytes: PULL_PAGE_BYTES,
            max_bytes: PULL_MAX_BYTES,
            max_scopes: PULL_MAX_SCOPES,
        }
    }

    pub fn with_page_bytes(self, page_bytes: ByteCount) -> Self {
        Self { page_bytes, ..self }
    }

    pub fn with_max_bytes(self, max_bytes: ByteCount) -> Self {
        Self { max_bytes, ..self }
    }

    pub fn page_bytes(&self) -> ByteCount {
        self.page_bytes
    }

    pub fn max_bytes(&self) -> ByteCount {
        self.max_bytes
    }

    pub fn max_scopes(&self) -> usize {
        self.max_scopes
    }
}

impl Default for PullLimits {
    fn default() -> Self {
        Self::new()
    }
}

// `POST /v1/sync/pull`: each scope's page from stored wire, read in a snapshot of its own.
pub struct Pull<'a, S, C, B, E> {
    store: &'a S,
    credentials: &'a C,
    before_pull: &'a B,
    elsewhere: &'a E,
    limits: PullLimits,
}

impl<'a, S: Store, C: Credentials, B: BeforePull, E: Elsewhere<S::Read>> Pull<'a, S, C, B, E> {
    pub fn new(
        store: &'a S,
        credentials: &'a C,
        before_pull: &'a B,
        elsewhere: &'a E,
        limits: PullLimits,
    ) -> Self {
        Self {
            store,
            credentials,
            before_pull,
            elsewhere,
            limits,
        }
    }

    // The envelope's checks in order, then every scope's page written once into one body, in request order.
    pub async fn run(
        &self,
        received: &Received<'_>,
        server_now: EpochMs,
    ) -> Result<Answer, ActionFault> {
        let envelope = received.envelope(self.store.registry(), self.credentials).await?;
        let epoch = self.store.read().await?.find_epoch().await?;

        let principal = match envelope.principal() {
            Ok(principal) => principal,
            Err(code) => return Ok(Answer::refused(code, &epoch, server_now)),
        };
        let served = principal.account();

        if received.body().len() > self.limits.max_bytes().get() {
            return Ok(Answer::error(
                ErrorCode::RequestTooLarge,
                served,
                &epoch,
                server_now,
            ));
        }
        let request = match PullRequest::new(received.body(), self.limits.max_scopes()) {
            Ok(request) => request,
            Err(error) => {
                tracing::info!(%error, "a pull body is malformed");
                return Ok(Answer::error(
                    ErrorCode::Malformed,
                    served,
                    &epoch,
                    server_now,
                ));
            }
        };

        let reader = Reader::new(served);
        let mut body = ObjectWriter::new();
        body.str_or_null("as", served.map(|account| account.as_str()));
        body.str("epoch", epoch.as_str());
        let mut pages = body.array("pages");
        for wanted in request.scopes() {
            let page = self.serve(reader, wanted, &epoch).await?;
            page.write(wanted.scope(), pages.object());
        }
        body.count("serverTime", server_now.get());

        Ok(Answer::ok(body.finish()))
    }

    // Access in its own snapshot, beforePull with none open, then head and page in a fresh one rechecking access.
    async fn serve(
        &self,
        reader: Reader<'_>,
        wanted: &WantedScope,
        epoch: &Epoch,
    ) -> Result<ScopePage, StoreFault> {
        let Some(target) = Target::new(self.store.registry(), wanted.scope(), reader) else {
            return Ok(ScopePage::NotFound);
        };

        let commands = self.store.registry().before_pull(target.kind());
        if !commands.is_empty() {
            let mut snapshot = self.store.read().await?;
            let heads = snapshot.find_scopes(&target.head_keys()).await?;
            let hidden = HiddenOwners::find(self.elsewhere, reader, &heads, &mut snapshot).await?;
            drop(snapshot);

            let access = target.access(reader.with_hidden(&hidden), &heads);
            if let Access::Readable(Some(head)) = access {
                for &command in commands {
                    let scope = target.reference();
                    let name = self.store.registry().command(command).name();

                    // Whatever a run answers, the page is read after it, from a fresh snapshot.
                    match self.before_pull.run(head.owner(), scope, command).await {
                        Ok(answer) if answer.is_refused() => {
                            let code = answer.code();
                            tracing::warn!(%scope, command = name, code, "a beforePull run refused");
                        }
                        Ok(_) => {}
                        Err(error) => {
                            tracing::warn!(%scope, command = name, %error, "a beforePull run failed");
                        }
                    }
                }
            }
        }

        let mut snapshot = self.store.read().await?;
        let heads = snapshot.find_scopes(&target.head_keys()).await?;
        let hidden = HiddenOwners::find(self.elsewhere, reader, &heads, &mut snapshot).await?;
        let head = match target.access(reader.with_hidden(&hidden), &heads) {
            Access::Readable(head) => head,
            Access::Gone => return Ok(ScopePage::Gone),
            Access::NotFound => return Ok(ScopePage::NotFound),
        };

        let head_seq = head.map_or(Seq::ZERO, |head| head.seq());
        let resume = match Resume::new(self.store.registry(), wanted.cursor(), epoch, head_seq) {
            Ok(resume) => resume,
            Err(cause) => {
                tracing::info!(scope = %target.reference(), %cause, "a pull cursor is reset");
                return Ok(ScopePage::Reset(cause));
            }
        };
        let Some(head) = head else {
            return Ok(ScopePage::Rows(RowsPage::absent(epoch)));
        };

        let budget = self.limits.page_bytes();
        let rows = match &resume {
            Resume::Boot(position) => snapshot.read_boot_page(head.key(), position, budget).await?,
            Resume::Live(after) => snapshot.read_live_page(head.key(), after, budget).await?,
        };
        let total = match &resume {
            Resume::Boot(position) => {
                Some(snapshot.count_boot_rows(head.key(), position.as_of()).await?)
            }
            Resume::Live(_) => None,
        };
        let owner = match target.kind() {
            ScopeKind::Tree => Some(snapshot.find_accounts(slice::from_ref(head.owner())).await?),
            ScopeKind::Product(_) | ScopeKind::Overlay => None,
        };

        let page = RowsPage::new(
            self.store.registry(),
            epoch,
            head,
            &resume,
            rows,
            total,
            owner.as_deref(),
        );
        Ok(ScopePage::Rows(page))
    }
}

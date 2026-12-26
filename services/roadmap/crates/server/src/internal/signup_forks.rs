use std::future::Future;

use actions::calls::ServerCalls;
use actions::describe_fork::DescribeFork;
use actions::errors::{ForkFailure, ReadFailure};
use actions::fork_tree::ForkTree;
use product_roadmap::ids::{AccountId, RequestId, TreeId};
use product_roadmap::plans::fork::{ForkDescription, ForkRequest, Forked};
use product_roadmap::plans::planned::Grant;
use sync_server::ports::store::Store;

// What the sign-up fork doors ask: the actions in the service, a fake in the doors' tests.
pub trait SignupForks: Send + Sync + 'static {
    fn describe(
        &self,
        source: TreeId,
    ) -> impl Future<Output = Result<Option<ForkDescription>, ReadFailure>> + Send;

    fn plant(
        &self,
        account: &AccountId,
        source: TreeId,
    ) -> impl Future<Output = Result<Forked, ForkFailure>> + Send;
}

// The two fork actions behind the sign-up doors.
pub struct ActionForks<S, C> {
    describe: DescribeFork<S>,
    fork: ForkTree<S, C>,
}

impl<S, C> ActionForks<S, C> {
    pub fn new(describe: DescribeFork<S>, fork: ForkTree<S, C>) -> Self {
        Self { describe, fork }
    }
}

impl<S: Store + 'static, C: ServerCalls + 'static> SignupForks for ActionForks<S, C> {
    async fn describe(&self, source: TreeId) -> Result<Option<ForkDescription>, ReadFailure> {
        self.describe.run(source).await
    }

    // Keyed `signup-<source>`, so the same plant again answers the same copy.
    async fn plant(&self, account: &AccountId, source: TreeId) -> Result<Forked, ForkFailure> {
        let Ok(request) = RequestId::new(&format!("signup-{}", source.text())) else {
            unreachable!("a tree id keys a request id");
        };

        let asked = ForkRequest::new(source);
        let grants = [Grant::Write];
        self.fork.run(account, &grants, &request, &asked).await
    }
}

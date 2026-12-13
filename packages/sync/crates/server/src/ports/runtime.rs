use std::future::Future;

use crate::errors::StoreFault;

// CPU-bound work an admission hands off whole, owning what it reads, and taking it back done.
pub trait Compute: Send + 'static {
    type Output: Send + 'static;

    fn compute(self) -> Self::Output;
}

// Where CPU-bound work runs (sync-server.md §7.5): off the engine's I/O, or inline in a test.
pub trait Runtime: Send + Sync {
    fn compute<W: Compute>(
        &self,
        work: W,
    ) -> impl Future<Output = Result<W::Output, StoreFault>> + Send;
}

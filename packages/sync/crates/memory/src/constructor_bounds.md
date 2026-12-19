rustdoc passes a `compile_fail` snippet on any error, whatever code it names, so each snippet below calls its
constructor with the arguments it takes today: one that goes stale passes whether or not the constructor is private.

The store's transactions and its committed tables are `sync_memory`'s own: their constructors are `pub(crate)`.
No code outside the crate begins a write over tables it holds, which no store checked against its registry:

```compile_fail,E0624
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_memory::store::{CommittedTables, MemoryWrite};
use sync_memory::tables::Tables;

fn begin(registry: Arc<Registry>, committed: Arc<CommittedTables<()>>, tables: Tables<()>) {
    let write = MemoryWrite::new(registry, committed, tables);
}
```

Nor commits to tables it holds:

```compile_fail,E0624
use sync_memory::store::CommittedTables;
use sync_memory::tables::Tables;

fn commit_to(tables: Tables<()>) {
    let committed = CommittedTables::new(tables);
}
```

Nor reads them:

```compile_fail,E0624
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_memory::store::MemoryRead;
use sync_memory::tables::Tables;

fn read(registry: Arc<Registry>, tables: Tables<()>) {
    let read = MemoryRead::new(registry, tables);
}
```

What the crate lends is the store, which refuses tables holding a row of another registry than its own:

```rust
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_memory::store::MemoryStore;
use sync_memory::tables::Tables;
use sync_server::errors::StoreFault;

fn start(registry: Arc<Registry>, tables: Tables<()>) -> Result<MemoryStore<()>, StoreFault> {
    MemoryStore::new(registry, tables)
}
```

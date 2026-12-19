rustdoc passes a `compile_fail` snippet on any error, whatever code it names, so each snippet below calls its
constructor with the arguments it takes today: one that goes stale passes whether or not the constructor is private.

The engine's repositories and its write are `sync_postgres`'s own: their constructors are `pub(crate)`. A product
handed a `PgProductStorage` builds no repository on the connection it lends:

```compile_fail,E0624
use sync_core::declarations::registry::Registry;
use sync_postgres::rows::PgRows;
use sync_postgres::store::PgProductStorage;

async fn snoop(storage: &mut PgProductStorage, registry: &Registry) {
    let rows = PgRows::new(storage.connection(), registry);
}
```

Nor does it make the engine's write of a transaction it opens itself:

```compile_fail,E0624
use std::sync::Arc;

use sqlx::PgPool;
use sync_core::declarations::registry::Registry;
use sync_postgres::store::PgWrite;

async fn snoop(pool: &PgPool, registry: Arc<Registry>) {
    let transaction = pool.begin().await.unwrap();
    let write = PgWrite::new(transaction, registry);
}
```

What the storage lends is the connection, for the product's own tables:

```rust
use sync_postgres::store::PgProductStorage;

async fn clear(storage: &mut PgProductStorage) -> Result<u64, sqlx::Error> {
    let cleared = sqlx::query("delete from cards.listed").execute(storage.connection()).await?;
    Ok(cleared.rows_affected())
}
```

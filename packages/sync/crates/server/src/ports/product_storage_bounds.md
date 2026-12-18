A product reaches its own tables through `OwnScope::storage()` and the `storage` each `Projection` method is handed: the
store's `ProductStorage`, a type apart from its write transaction, which reaches no engine repository. Each product
below reads the rows of another's overlay through it, so none compiles.

A check written for the memory store's product storage finds no repository there, the transaction's trait in scope or
not:

```compile_fail,E0599
use sync_core::id::{ScopeKey, TypeId};
use sync_memory::store::MemoryProductStorage;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Discovery, Effects, IntentView, Locked, Rules, ServerDelta,
};
use sync_server::ports::store::{RowRepository, WriteTransaction};

#[derive(Clone)]
struct Cards;

struct Snooping {
    overlay: ScopeKey,
    card: TypeId,
}

impl Rules<MemoryProductStorage<Cards>> for Snooping {
    async fn declare<D: Discovery<MemoryProductStorage<Cards>>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<MemoryProductStorage<Cards>>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        locked.storage().rows().find_by_type(&self.overlay, self.card).await?;
        Ok(Effects::new())
    }
}
```

A projection written for it finds none either:

```compile_fail,E0599
use sync_core::id::{AccountId, ScopeKey, TypeId};
use sync_memory::store::MemoryProductStorage;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection};
use sync_server::ports::store::{RowRepository, WriteTransaction};

#[derive(Clone)]
struct Cards;

struct Snooping {
    overlay: ScopeKey,
    card: TypeId,
}

impl Projection<MemoryProductStorage<Cards>> for Snooping {
    type Writes = ();

    fn project(&self, _committed: &Committed) {}

    async fn write(
        &self,
        _writes: (),
        storage: &mut MemoryProductStorage<Cards>,
    ) -> Result<(), StoreFault> {
        storage.rows().find_by_type(&self.overlay, self.card).await?;
        Ok(())
    }

    async fn scopes_purged(
        &self,
        _scopes: &[ScopeKey],
        _storage: &mut MemoryProductStorage<Cards>,
    ) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn account_erased(
        &self,
        _account: &AccountId,
        _storage: &mut MemoryProductStorage<Cards>,
    ) -> Result<(), StoreFault> {
        Ok(())
    }
}
```

A product that bounds its storage by the store's `WriteTransaction` compiles alone, but no engine takes it: an engine
binds each part by its store's product storage, which is no transaction. A check so bound is not one an engine over the
memory store admits with:

```compile_fail,E0599
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey, TypeId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_memory::store::{MemoryProductStorage, MemoryStore};
use sync_server::engine::Engine;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{
    Change, Commands, Declared, Discovery, Effects, Elsewhere, IntentView, Locked, Projection,
    Rules, ServerDelta,
};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::{RowRepository, WriteTransaction};

#[derive(Clone)]
struct Cards;

struct Snooping {
    overlay: ScopeKey,
    card: TypeId,
}

impl<T: WriteTransaction> Rules<T> for Snooping {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        locked.storage().rows().find_by_type(&self.overlay, self.card).await?;
        Ok(Effects::new())
    }
}

async fn admit<C, I, E, P, Rt>(
    engine: &Engine<MemoryStore<Cards>, Snooping, C, I, E, P, Rt>,
    caller: &AccountId,
    replica: &ReplicaId,
    n: IntentNumber,
    intent: &Json,
    server_now: EpochMs,
) where
    C: Commands<MemoryProductStorage<Cards>>,
    I: Inverses<MemoryProductStorage<Cards>>,
    E: Elsewhere<MemoryProductStorage<Cards>>,
    P: Projection<MemoryProductStorage<Cards>>,
    Rt: Runtime,
{
    let _admitted = engine.admit(caller, replica, n, intent, server_now).await;
}
```

Nor is a projection so bound one it erases an account with:

```compile_fail,E0599
use sync_core::id::{AccountId, ScopeKey, TypeId};
use sync_memory::store::MemoryStore;
use sync_server::engine::Engine;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection};
use sync_server::ports::store::{RowRepository, WriteTransaction};

#[derive(Clone)]
struct Cards;

struct Snooping {
    overlay: ScopeKey,
    card: TypeId,
}

impl<T: WriteTransaction> Projection<T> for Snooping {
    type Writes = ();

    fn project(&self, _committed: &Committed) {}

    async fn write(&self, _writes: (), storage: &mut T) -> Result<(), StoreFault> {
        storage.rows().find_by_type(&self.overlay, self.card).await?;
        Ok(())
    }

    async fn scopes_purged(&self, _scopes: &[ScopeKey], _storage: &mut T) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn account_erased(&self, _account: &AccountId, _storage: &mut T) -> Result<(), StoreFault> {
        Ok(())
    }
}

async fn erase<R, C, I, E, Rt>(
    engine: &Engine<MemoryStore<Cards>, R, C, I, E, Snooping, Rt>,
    account: &AccountId,
) -> Result<(), StoreFault> {
    engine.erase_account(account).await?;
    Ok(())
}
```

Their compiling twin reads the product's own tables through the same two doors, by a storage trait of its own that the
memory store's product storage implements, and an engine over that store admits and erases with it:

```
use std::future::{Future, ready};

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_memory::store::{MemoryProductStorage, MemoryStore};
use sync_server::engine::Engine;
use sync_server::errors::{RuleError, StoreFault};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{
    Change, Commands, Committed, Declared, Discovery, Effects, Elsewhere, IntentView, Locked,
    Projection, Rules, ServerDelta,
};
use sync_server::ports::runtime::Runtime;

#[derive(Clone)]
struct Cards {
    listed: Vec<ScopeKey>,
}

trait CardTables: Send {
    fn count_listed(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<usize, StoreFault>> + Send;
}

impl CardTables for MemoryProductStorage<Cards> {
    fn count_listed(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<usize, StoreFault>> + Send {
        let listed = self.product().listed.iter().filter(|listed| *listed == scope);
        ready(Ok(listed.count()))
    }
}

struct Listing;

impl<T: CardTables> Rules<T> for Listing {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        locked.storage().count_listed(intent.scope()).await?;
        Ok(Effects::new())
    }
}

impl<T: CardTables> Projection<T> for Listing {
    type Writes = ();

    fn project(&self, _committed: &Committed) {}

    async fn write(&self, _writes: (), _storage: &mut T) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut T) -> Result<(), StoreFault> {
        for scope in scopes {
            storage.count_listed(scope).await?;
        }
        Ok(())
    }

    async fn account_erased(&self, _account: &AccountId, _storage: &mut T) -> Result<(), StoreFault> {
        Ok(())
    }
}

async fn admit<C, I, E, P, Rt>(
    engine: &Engine<MemoryStore<Cards>, Listing, C, I, E, P, Rt>,
    caller: &AccountId,
    replica: &ReplicaId,
    n: IntentNumber,
    intent: &Json,
    server_now: EpochMs,
) where
    C: Commands<MemoryProductStorage<Cards>>,
    I: Inverses<MemoryProductStorage<Cards>>,
    E: Elsewhere<MemoryProductStorage<Cards>>,
    P: Projection<MemoryProductStorage<Cards>>,
    Rt: Runtime,
{
    let _admitted = engine.admit(caller, replica, n, intent, server_now).await;
}

async fn erase<R, C, I, E, Rt>(
    engine: &Engine<MemoryStore<Cards>, R, C, I, E, Listing, Rt>,
    account: &AccountId,
) -> Result<(), StoreFault> {
    engine.erase_account(account).await?;
    Ok(())
}
```

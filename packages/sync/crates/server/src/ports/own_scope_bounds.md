A replay rule is handed the intent's own scope at step 7: an `OwnScope`, its locked rows and the product's own
storage, and no other scope. Its answer at step 8 is handed a `Locked`, as a first call's run is. A rule that asks
step 7 for a `Locked` asks for more than the trait gives, which an impl may not; one that asks its `OwnScope` for a
tree the intent names, for a scope step 8 declares, or for id states, which lock global ids, asks for a method it has
not. None of the four compiles.

A `Locked` at step 7:

```compile_fail,E0276
use sync_core::id::{ScopeKey, TreeId};
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Locked, OwnScope,
};

struct Sprouts {
    tree: TreeId,
}

impl<T: Send> Commands<T> for Sprouts {
    type Replay = ();

    async fn find_replay<O: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        let tree = own.readable(&self.tree)?;
        own.find_alive_rows(&tree).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.readable(&self.tree)?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.declared(&ScopeKey::tree(&self.tree))?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }
}
```

A tree the intent names:

```compile_fail,E0599
use sync_core::id::{ScopeKey, TreeId};
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Locked, OwnScope,
};

struct Sprouts {
    tree: TreeId,
}

impl<T: Send> Commands<T> for Sprouts {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        let tree = own.readable(&self.tree)?;
        own.find_alive_rows(&tree).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.readable(&self.tree)?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.declared(&ScopeKey::tree(&self.tree))?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }
}
```

A scope step 8 declares:

```compile_fail,E0599
use sync_core::id::{ScopeKey, TreeId};
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Locked, OwnScope,
};

struct Sprouts {
    tree: TreeId,
}

impl<T: Send> Commands<T> for Sprouts {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        let tree = own.declared(&ScopeKey::tree(&self.tree))?;
        own.find_alive_rows(&tree).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.readable(&self.tree)?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.declared(&ScopeKey::tree(&self.tree))?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }
}
```

Id states, which lock a global id and read its holders in every scope:

```compile_fail,E0599
use std::slice;
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_core::id::RecordId;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Locked, OwnScope,
};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Commands<T> for Pointers {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        let scope = own.own_scope();
        let id = RecordId::named("pointer");
        own.find_id_states(&scope, &self.pointer, slice::from_ref(&id)).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let scope = locked.own_scope();
        let id = RecordId::named("pointer");
        locked.find_id_states(&scope, &self.pointer, slice::from_ref(&id)).await?;
        Ok(CommandOutcome::resolved(None))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        Ok(CommandOutcome::resolved(None))
    }
}
```

The same product reading its own scope at step 7, and the tree under the locks of step 8, compiles:

```
use sync_core::id::{ScopeKey, TreeId};
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Locked, OwnScope,
};

struct Sprouts {
    tree: TreeId,
}

impl<T: Send> Commands<T> for Sprouts {
    type Replay = ();

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<()>, RuleError> {
        let scope = own.own_scope();
        own.find_alive_rows(&scope).await?;
        own.storage();
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        _replay: (),
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.readable(&self.tree)?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let tree = locked.declared(&ScopeKey::tree(&self.tree))?;
        locked.find_alive_rows(&tree).await?;
        Ok(CommandOutcome::resolved(None))
    }
}
```

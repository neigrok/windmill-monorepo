A `declare` is handed a `Discovery`; a replay found at step 7 is handed an `OwnScope`; a check, a replay answered, a
run and an undo are handed a `Locked`. Each of those five below asks for a `Discovery`, more than its trait gives,
which an impl may not, so none compiles.

A check:

```compile_fail,E0276
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Discovery, Effects, IntentView, Rules, ServerDelta,
};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Rules<T> for Pointers {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    async fn check<L: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        locked.find_own_rows(&self.pointer).await?;
        Ok(Effects::new())
    }
}
```

A command's replay, as step 7 finds it:

```compile_fail,E0276
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects, Locked, OwnScope,
};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Commands<T> for Pointers {
    type Replay = CommandOutcome;

    async fn find_replay<L: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        locked.find_own_rows(&self.pointer).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(replay)
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), None))
    }
}
```

A command's replay, as step 8 answers it:

```compile_fail,E0276
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects, Locked, OwnScope,
};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Commands<T> for Pointers {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let scope = own.own_scope();
        own.find_rows(&scope, self.pointer.id()).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    async fn replay<L: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        locked.find_own_rows(&self.pointer).await?;
        Ok(replay)
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), None))
    }
}
```

A command's run:

```compile_fail,E0276
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects, Locked, OwnScope,
};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Commands<T> for Pointers {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let scope = own.own_scope();
        own.find_rows(&scope, self.pointer.id()).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(replay)
    }

    async fn run<L: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        locked.find_own_rows(&self.pointer).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), None))
    }
}
```

An inverse's undo:

```compile_fail,E0276
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{Declared, Discovery, Effects};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Inverses<T> for Pointers {
    async fn declare<D: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    fn proves(&self, _call: &InverseCall<'_>) -> bool {
        true
    }

    async fn undo<L: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        locked.find_own_rows(&self.pointer).await?;
        Ok(Undo::Applied {
            effects: Effects::new(),
            write: Vec::new(),
        })
    }
}
```

The same product with each method bound as its trait bounds it, reading the locked scopes, compiles:

```
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    Change, CommandCall, CommandOutcome, Commands, Declared, Discovery, Effects, IntentView,
    Locked, OwnScope, Rules, ServerDelta,
};

struct Pointers {
    pointer: Arc<TypeDecl>,
}

impl<T: Send> Rules<T> for Pointers {
    async fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        _joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(Effects::new())
    }
}

impl<T: Send> Commands<T> for Pointers {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        _call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let scope = own.own_scope();
        own.find_rows(&scope, self.pointer.id()).await?;
        Ok(None)
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(replay)
    }

    async fn run<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(CommandOutcome::new(Effects::new(), Vec::new(), None))
    }
}

impl<T: Send> Inverses<T> for Pointers {
    async fn declare<D: Discovery<T>>(
        &self,
        _call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        discovery.find_own_rows(&self.pointer).await?;
        Ok(Declared::default())
    }

    fn proves(&self, _call: &InverseCall<'_>) -> bool {
        true
    }

    async fn undo<L: Locked<T>>(
        &self,
        _call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let own = locked.own_scope();
        locked.find_rows(&own, self.pointer.id()).await?;
        Ok(Undo::Applied {
            effects: Effects::new(),
            write: Vec::new(),
        })
    }
}
```

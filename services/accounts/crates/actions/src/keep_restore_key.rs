use domain::batch::Batch;
use domain::restore_key::{MadeKey, RestoreKey};
use domain::session::SessionId;

use crate::action::{Action, AttemptError, Workbench};

pub struct KeyKeeping {
    pub session: SessionId,
    pub made: MadeKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepingOutcome {
    Kept,
    // Another session keeps a key of that name, which nobody else may replace.
    Taken,
}

// Keeps the key a phone made last, in the place of the one its session kept before. A repeat ends as the first did.
pub struct KeepRestoreKey {
    workbench: Workbench,
}

impl KeepRestoreKey {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for KeepRestoreKey {
    type Input = KeyKeeping;
    type Outcome = KeepingOutcome;

    async fn attempt(&self, keeping: &KeyKeeping) -> Result<KeepingOutcome, AttemptError> {
        let database = &self.workbench.database;
        let session = keeping.session;
        let named = database.restore_keys().find(&keeping.made.id).await?;
        if named.is_some_and(|key| key.session() != session) {
            return Ok(KeepingOutcome::Taken);
        }

        let made = keeping.made.clone();
        let key = match database.restore_keys().find_by_session(session).await? {
            Some(standing) => standing.replaced(made),
            None => RestoreKey::new(made, session),
        };

        let mut batch = Batch::new();
        batch.save_restore_key(key);
        database.commit(&batch, self.workbench.clock.now()).await?;

        Ok(KeepingOutcome::Kept)
    }
}

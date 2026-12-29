use domain::batch::Batch;
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

// Ends the session of every token sent, whether or not it was still live.
pub struct SignOut {
    workbench: Workbench,
}

impl SignOut {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SignOut {
    type Input = Vec<Digest>;
    type Outcome = ();

    async fn attempt(&self, tokens: &Vec<Digest>) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let sessions = database.sessions().find_by_digests(tokens).await?;

        let mut batch = Batch::new();
        sessions.into_iter().for_each(|session| batch.end_session(session));
        database.commit(&batch, self.workbench.clock.now()).await?;

        Ok(())
    }
}

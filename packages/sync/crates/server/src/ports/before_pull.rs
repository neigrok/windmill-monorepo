use std::future::{Future, ready};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, CommandId, ScopeRef};

use crate::errors::BindingError;
use crate::refusal::{Refusal, RefusalCode};

// One beforePull command of a scope, run in its own admission as the scope owner's server origin and
// committed before it answers, so the page's snapshot, opened after, sees what it wrote.
pub trait BeforePull: Send + Sync {
    fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
        server_now: EpochMs,
    ) -> impl Future<Output = Result<(), Refusal>> + Send;
}

// The seam of a registry that declares no beforePull command, until commands run (node push). A
// registry that declares one is refused, so no pull serves its pages without the commands.
pub struct UnboundBeforePull(());

impl UnboundBeforePull {
    pub fn new(registry: &Registry) -> Result<Self, BindingError> {
        let declared: Box<[Box<str>]> = registry
            .commands()
            .iter()
            .filter(|command| command.before_pull())
            .map(|command| Box::from(command.name()))
            .collect();
        if !declared.is_empty() {
            return Err(BindingError::UnboundBeforePull(declared));
        }

        Ok(Self(()))
    }
}

impl BeforePull for UnboundBeforePull {
    fn run(
        &self,
        _owner: &AccountId,
        _scope: &ScopeRef,
        _command: CommandId,
        _server_now: EpochMs,
    ) -> impl Future<Output = Result<(), Refusal>> + Send {
        ready(Err(Refusal::new(RefusalCode::Internal)))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;

    #[test]
    fn an_unbound_seam_refuses_a_registry_that_declares_before_pull_commands_naming_them() {
        let documents = [
            include_bytes!("../../../../../api-contract/sync/probe.registry.json").as_slice(),
            include_bytes!("../../../../../api-contract/sync/gym.registry.json").as_slice(),
            include_bytes!("../../../../../api-contract/sync/journal.registry.json").as_slice(),
        ];

        let seams = documents.map(|document| {
            let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
            UnboundBeforePull::new(&registry).map(|_| ())
        });

        assert_eq!(
            seams,
            [
                Err(BindingError::UnboundBeforePull(
                    ["probe.tick".into()].into()
                )),
                Err(BindingError::UnboundBeforePull(
                    ["gym.closeStale".into()].into()
                )),
                Ok(()),
            ]
        );
    }
}

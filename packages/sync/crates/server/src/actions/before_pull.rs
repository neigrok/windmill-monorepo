use std::collections::BTreeMap;

use sync_core::id::{AccountId, CommandId, ScopeRef};
use sync_core::json::{Json, Object};

use crate::admission::result::Admitted;
use crate::engine::Engine;
use crate::errors::CallError;
use crate::ports::before_pull::BeforePull;
use crate::ports::call::{FixedIntent, InOrder};
use crate::ports::inverse::Inverses;
use crate::ports::product::{Commands, Elsewhere, Projection, Rules};
use crate::ports::runtime::Runtime;
use crate::ports::store::Store;

// engine.md §6.7: the command called with no arguments, as any call of the server's is, with no request
// to replay: the next pull runs it again.
impl<S, R, C, I, E, P, Rt> BeforePull for Engine<S, R, C, I, E, P, Rt>
where
    S: Store,
    R: Rules<S::ProductStorage>,
    C: Commands<S::ProductStorage>,
    I: Inverses<S::ProductStorage>,
    E: Elsewhere<S::ProductStorage>,
    P: Projection<S::ProductStorage>,
    Rt: Runtime,
{
    async fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
    ) -> Result<Admitted, CallError> {
        let name = self.binding().registry().command(command).name();
        let args = Json::Object(Object::default());

        let called = BTreeMap::from([
            (Box::from("name"), Json::String(name.into())),
            (Box::from("args"), args.clone()),
        ]);
        let intent = BTreeMap::from([
            (Box::from("scope"), Json::String(scope.to_string().into())),
            (Box::from("cmd"), Json::Object(Object::new(called))),
        ]);
        let intent = Json::Object(Object::new(intent));

        let admits = InOrder::new(FixedIntent::new(&intent));
        self.call(owner, None, name, &args, &admits).await
    }
}

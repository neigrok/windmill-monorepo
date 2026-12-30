use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::{FrameFault, Stopped};
use crate::model::intent::Cmd;
use crate::model::outbox_entry::{EntryState, OutboxEntry};
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The commands the queue holds for a scope of the active replica, as they were committed: what tells a product's function that a command it would make waits already, whether the server took it, and whether a new one may take its place.
#[derive(Debug)]
pub struct QueuedCommandsQuery {
    scope: ScopeRef,
}

impl QueuedCommandsQuery {
    pub const NAME: &'static str = "queuedCommands";

    pub fn new(scope: ScopeRef) -> Self {
        Self { scope }
    }

    // Its arguments: the scope.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["scope"]));
        let members = members.ok_or(FrameFault::shape("args", "a scope and nothing else"))?;

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        Ok(Self::new(scope))
    }
}

impl TypedQuery for QueuedCommandsQuery {
    type Answer = QueuedCommands;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // It asks whether anybody signed in to the replica too, which no change names.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no queue.
        let Some(active) = replicas.active() else {
            return Ok(QueuedCommands::default());
        };

        // Every entry that writes the scope, as its whole view asks: the queue keeps no key for those that carry a command.
        let written = [KeySet::touching_scope(active.handle(), &self.scope)];
        let Some(queue) = Queue::read(reader, registry, &written, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        let commands = QueuedCommands::new(&queue, &self.scope, active.state());
        Ok(commands)
    }
}

// What `queuedCommands` answers: each entry of the scope that carries a command, in the order they were committed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueuedCommands {
    commands: Vec<QueuedCommand>,
}

impl QueuedCommands {
    // Of the entries a queue holds, those a gesture wrote for the scope asked: one that only predicts there is another scope's command.
    pub(crate) fn new(queue: &Queue, scope: &ScopeRef, replica: &ReplicaState) -> Self {
        let of_scope = queue.entries().iter().filter(|entry| entry.intent().scope() == scope);
        let commands = of_scope.filter_map(|entry| QueuedCommand::new(entry, replica));

        Self {
            commands: commands.collect(),
        }
    }

    pub fn commands(&self) -> &[QueuedCommand] {
        &self.commands
    }

    // Its form where it leaves the library, which no step of the corpus answers: each command as a product's kit reads one.
    pub fn canonical(&self) -> Canonical {
        let commands = self.commands.iter().map(QueuedCommand::to_json);
        Canonical::new(&Json::Array(commands.collect()))
    }
}

// One command the queue holds: the gesture that carries it, the command as it was committed, whether a supersede may take its gesture, and whether the server took it.
#[derive(Clone, Debug, PartialEq)]
pub struct QueuedCommand {
    gesture: GestureId,
    command: Cmd,
    can_supersede: bool,
    is_admitted: bool,
}

impl QueuedCommand {
    // The command an entry carries, where it carries one, under the state of its replica: only a replica nobody signed in to holds a gesture a supersede may take.
    pub(crate) fn new(entry: &OutboxEntry, replica: &ReplicaState) -> Option<Self> {
        let intent = entry.intent();
        let command = intent.cmd()?.clone();
        let anonymous = replica.account().is_none();

        Some(Self {
            gesture: intent.gesture().clone(),
            command,
            can_supersede: anonymous && entry.is_unsent(),
            is_admitted: entry.state() == EntryState::Acked,
        })
    }

    pub fn gesture(&self) -> &GestureId {
        &self.gesture
    }

    pub fn command(&self) -> &Cmd {
        &self.command
    }

    pub fn can_supersede(&self) -> bool {
        self.can_supersede
    }

    pub fn is_admitted(&self) -> bool {
        self.is_admitted
    }

    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .str("gestureId", self.gesture.as_str())
            .json("command", self.command.to_json())
            .bool("canSupersede", self.can_supersede)
            .bool("isAdmitted", self.is_admitted)
            .object()
    }
}

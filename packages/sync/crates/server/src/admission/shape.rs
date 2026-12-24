use std::collections::BTreeSet;
use std::sync::Arc;

use sync_core::clock::{EpochMs, SkewBound};
use sync_core::codes::RefusalCode;
use sync_core::declarations::commands::{ArgumentKind, CommandDecl, EngineCommand};
use sync_core::declarations::fields::{FieldKind, Writer};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::ScopeKind;
use sync_core::id::{
    AccountId, CommandId, GestureId, RecordId, RecordKey, ScopeKey, ScopeRef, TreeId,
};
use sync_core::json::{Json, Object};
use sync_core::record::ObjectMembers;
use sync_core::stamp::Stamp;
use sync_core::versions::Slot;

use crate::admission::delta_shape::DeltaShape;
use crate::admission::restore_shape::Restore;
use crate::errors::{FaultCause, RuleError, StoreFault};
use crate::ports::call::Initial;
use crate::ports::inverse::Evidence;
use crate::ports::product::{Guard, IntentDelta, Origin, ServerDelta, WriteStamp};
use crate::refusal::Refusal;

// An intent past steps 1 and 2: its scope, its deltas and guards, and its command, as typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Intent {
    scope: ScopeKey,
    kind: ScopeKind,
    tree: Option<TreeId>,
    deltas: Vec<IntentDelta>,
    guards: Vec<Guard>,
    command: Option<IntentCommand>,
    argument_trees: BTreeSet<TreeId>,
    own_scopes: BTreeSet<ScopeKey>,
    gesture: Option<GestureId>,
}

impl Intent {
    pub fn new(
        scope: ScopeKey,
        kind: ScopeKind,
        tree: Option<TreeId>,
        deltas: Vec<IntentDelta>,
        guards: Vec<Guard>,
        command: Option<IntentCommand>,
    ) -> Self {
        Self {
            scope,
            kind,
            tree,
            deltas,
            guards,
            command,
            argument_trees: BTreeSet::new(),
            own_scopes: BTreeSet::new(),
            gesture: None,
        }
    }

    // The trees its command's arguments name, or those a builder holds for the command it may build.
    pub fn with_argument_trees(self, argument_trees: BTreeSet<TreeId>) -> Self {
        Self {
            argument_trees,
            ..self
        }
    }

    // His product and overlay scopes whose heads its builder reads, as the library keyed them, seen with its trees.
    pub fn with_own_scopes(self, own_scopes: BTreeSet<ScopeKey>) -> Self {
        Self { own_scopes, ..self }
    }

    pub fn with_gesture(self, gesture: Option<GestureId>) -> Self {
        Self { gesture, ..self }
    }

    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    pub fn kind(&self) -> ScopeKind {
        self.kind
    }

    // The tree a tree or overlay intent names.
    pub fn tree(&self) -> Option<&TreeId> {
        self.tree.as_ref()
    }

    pub fn deltas(&self) -> &[IntentDelta] {
        &self.deltas
    }

    pub fn guards(&self) -> &[Guard] {
        &self.guards
    }

    pub fn command(&self) -> Option<&IntentCommand> {
        self.command.as_ref()
    }

    pub fn argument_trees(&self) -> &BTreeSet<TreeId> {
        &self.argument_trees
    }

    // Every scope step 3.4 reads before any lock: the trees its access hangs on, and its builder's own scopes.
    pub fn named_scopes(&self) -> Vec<ScopeKey> {
        let trees: BTreeSet<&TreeId> = self.tree.iter().chain(&self.argument_trees).collect();
        let trees = trees.into_iter().map(ScopeKey::tree);
        trees.chain(self.own_scopes.iter().cloned()).collect()
    }

    pub fn own_scopes(&self) -> &BTreeSet<ScopeKey> {
        &self.own_scopes
    }

    pub fn gesture(&self) -> Option<&GestureId> {
        self.gesture.as_ref()
    }

    // Whether it asks for nothing, as step 2 never lets an intent do: a builder's, before it builds.
    pub fn is_empty(&self) -> bool {
        self.deltas.is_empty() && self.command.is_none()
    }

    // Whether the intent's command answers with a receipt of each scope it reached.
    pub fn scoped_effects(&self) -> bool {
        self.command.as_ref().is_some_and(|command| command.scoped_effects)
    }

    pub fn restore(&self) -> Option<&Restore> {
        self.command.as_ref()?.restore()
    }

    // Every slot its restore may write, none where it calls none.
    pub fn restorable_slots(&self) -> &[(RecordKey, Slot)] {
        self.restore().map_or(&[], Restore::slots)
    }

    pub fn evidence(&self) -> Option<&Evidence> {
        self.command.as_ref()?.evidence()
    }

    // Every record the deltas, guards and a restore touch in the intent's scope, each once, in key order.
    pub fn record_keys(&self) -> BTreeSet<RecordKey> {
        let written = self.deltas.iter().map(|delta| {
            let type_id = delta.type_decl().id();
            RecordKey::new(type_id, delta.id().clone())
        });
        let guarded = self.guards.iter().map(|guard| guard.key().clone());
        let restored = self.restorable_slots().iter().map(|(key, _)| key.clone());
        written.chain(guarded).chain(restored).collect()
    }
}

// A command as the intent calls it, with its arguments as whoever answers it reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct IntentCommand {
    id: CommandId,
    arguments: CommandArguments,
    scoped_effects: bool,
}

// The product, or the engine, which alone runs captures and restores and asks the product's inverse behind evidence.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandArguments {
    // As sent, and with their late times clamped where any is past the bound.
    Product { sent: Json, clamped: Option<Json> },
    Capture,
    Restore(Restore),
    Inverse { args: Json, evidence: Evidence },
}

impl IntentCommand {
    pub fn new(declared: &CommandDecl, arguments: CommandArguments) -> Self {
        Self {
            id: declared.id(),
            arguments,
            scoped_effects: declared.scoped_effects(),
        }
    }

    pub fn id(&self) -> CommandId {
        self.id
    }

    pub fn arguments(&self) -> &CommandArguments {
        &self.arguments
    }

    // The arguments a product declared, none where the engine typed every one.
    pub fn args(&self) -> Option<&Json> {
        match &self.arguments {
            CommandArguments::Product { sent, clamped } => Some(clamped.as_ref().unwrap_or(sent)),
            CommandArguments::Inverse { args, .. } => Some(args),
            CommandArguments::Capture | CommandArguments::Restore(_) => None,
        }
    }

    pub fn restore(&self) -> Option<&Restore> {
        match &self.arguments {
            CommandArguments::Restore(restore) => Some(restore),
            CommandArguments::Product { .. }
            | CommandArguments::Capture
            | CommandArguments::Inverse { .. } => None,
        }
    }

    pub fn evidence(&self) -> Option<&Evidence> {
        match &self.arguments {
            CommandArguments::Inverse { evidence, .. } => Some(evidence),
            CommandArguments::Product { .. }
            | CommandArguments::Capture
            | CommandArguments::Restore(_) => None,
        }
    }

    // Every tree an argument of the governing type names, which step 3 judges before it locks any.
    pub fn argument_trees(&self, registry: &Registry) -> BTreeSet<TreeId> {
        let Some(args) = self.args() else {
            return BTreeSet::new();
        };

        let arguments = registry.command(self.id).arguments().iter();
        let governing = arguments.filter(|argument| match argument.kind() {
            ArgumentKind::Ref(target) => {
                registry.types().get(target.index()).is_some_and(|target| target.governs())
            }
            ArgumentKind::Json | ArgumentKind::Time | ArgumentKind::Instant => false,
        });

        let named = governing.filter_map(|argument| args.get(argument.name())?.as_str());
        named.filter_map(|tree| TreeId::new(tree).ok()).collect()
    }
}

// A call's initial intent: one whole through steps 1 and 2, or the scope a builder opens, its trees and own scopes.
pub fn open(
    registry: &Registry,
    caller: &AccountId,
    origin: &Origin,
    initial: &Initial<'_>,
    server_now: EpochMs,
) -> Result<Intent, RuleError> {
    let (scope, trees, own) = match initial {
        Initial::Intent(intent) => return Ok(check(registry, caller, origin, intent, server_now)?),
        Initial::Scope { scope, trees, own } => (scope, trees, own),
    };

    // His own scopes are the library's to key, each a declared product or an overlay; a tree or a device scope faults.
    let mut own_scopes = BTreeSet::new();
    for own in *own {
        let keyed = match registry.scope_kind(own) {
            Some(ScopeKind::Product(_) | ScopeKind::Overlay) => {
                ScopeKey::new(own, Some(caller)).ok()
            }
            Some(ScopeKind::Tree) | None => None,
        };
        let Some(keyed) = keyed else {
            let scope = Box::new(own.clone());
            return Err(StoreFault::Fault(FaultCause::UndeclaredOwnScope { scope }).into());
        };
        own_scopes.insert(keyed);
    }

    let shape = Shape::new(registry, &scope.to_string(), caller, origin, server_now)?;
    let opened = Intent::new(
        shape.scope().clone(),
        shape.kind(),
        shape.tree().cloned(),
        Vec::new(),
        Vec::new(),
        None,
    );
    let opened = opened.with_argument_trees(trees.iter().cloned().collect());
    Ok(opened.with_own_scopes(own_scopes))
}

// Steps 1 and 2: the scope reference, then every shape and value, then the skew bound and clamps.
pub fn check(
    registry: &Registry,
    caller: &AccountId,
    origin: &Origin,
    intent: &Json,
    server_now: EpochMs,
) -> Result<Intent, Refusal> {
    let members =
        ObjectMembers::new(intent, &Shape::INTENT_MEMBERS).map_err(|_| Shape::invalid())?;
    if intent.holds_nul() {
        return Err(Shape::invalid());
    }

    let scope = members.get("scope").and_then(Json::as_str).ok_or_else(Shape::invalid)?;
    let shape = Shape::new(registry, scope, caller, origin, server_now)?;

    let written = match members.get("d") {
        Some(deltas) => deltas.as_array().ok_or_else(Shape::invalid)?,
        None => &[],
    };
    if written.is_empty() && members.get("cmd").is_none() {
        return Err(Shape::invalid());
    }

    let mut keys = BTreeSet::new();
    let mut deltas = Vec::with_capacity(written.len());
    for delta in written {
        let delta = shape.delta(delta)?;
        let key = RecordKey::new(delta.type_decl().id(), delta.id().clone());
        if !keys.insert(key) {
            return Err(Shape::invalid());
        }
        deltas.push(delta);
    }

    let guarded = match members.get("guard") {
        Some(guards) => guards.as_array().ok_or_else(Shape::invalid)?,
        None => &[],
    };
    let guards = guarded.iter().map(|guard| shape.guard(guard)).collect::<Result<_, _>>()?;

    let command = members.get("cmd").map(|command| shape.command(command)).transpose()?;

    let gesture =
        members.get("gestureId").map(|gesture| gesture.as_str().ok_or_else(Shape::invalid));
    let gesture = gesture.transpose()?.map(GestureId::new);

    let skewed = deltas.iter().any(|delta| shape.is_skewed(delta));
    if skewed {
        return Err(Refusal::new(RefusalCode::ClockSkew));
    }

    let argument_trees = command.as_ref().map(|command| command.argument_trees(registry));
    let scope = shape.scope().clone();
    let tree = shape.tree().cloned();
    let intent = Intent::new(scope, shape.kind(), tree, deltas, guards, command);
    Ok(intent.with_argument_trees(argument_trees.unwrap_or_default()).with_gesture(gesture))
}

// What steps 1 and 2 read every part of an intent against: its scope, its origin and the bound.
pub struct Shape<'r> {
    registry: &'r Registry,
    caller: &'r AccountId,
    scope: ScopeKey,
    kind: ScopeKind,
    tree: Option<TreeId>,
    delta_shape: DeltaShape<'r>,
    from_server: bool,
    skew: SkewBound,
}

impl<'r> Shape<'r> {
    const INTENT_MEMBERS: [&str; 6] = ["cmd", "d", "gestureId", "guard", "n", "scope"];

    pub fn scope(&self) -> &ScopeKey {
        &self.scope
    }

    pub fn kind(&self) -> ScopeKind {
        self.kind
    }

    pub fn tree(&self) -> Option<&TreeId> {
        self.tree.as_ref()
    }

    pub fn invalid() -> Refusal {
        Refusal::new(RefusalCode::Invalid)
    }

    // Step 1: the reference names a declared product, or a tree whose id the governing type mints.
    pub fn new(
        registry: &'r Registry,
        scope: &str,
        caller: &'r AccountId,
        origin: &Origin,
        server_now: EpochMs,
    ) -> Result<Self, Refusal> {
        let reference = ScopeRef::new(scope).map_err(|_| Self::invalid())?;
        let kind = registry.scope_kind(&reference).ok_or_else(Self::invalid)?;
        let scope = ScopeKey::new(&reference, Some(caller)).map_err(|_| Self::invalid())?;
        let tree = scope.place().tree().cloned();

        let (from_server, writer) = match origin {
            Origin::Replica { .. } => (false, Writer::Client),
            Origin::Server { .. } => (true, Writer::Server),
        };

        Ok(Self {
            registry,
            caller,
            scope,
            kind,
            tree,
            delta_shape: DeltaShape::new(registry, kind, writer),
            from_server,
            skew: SkewBound::new(server_now),
        })
    }

    // A delta as its origin may write it, no serial among it, its late times clamped.
    pub fn delta(&self, delta: &Json) -> Result<IntentDelta, Refusal> {
        if delta.get("v").is_some() {
            return Err(Self::invalid());
        }

        let delta = ServerDelta::decode(self.registry, delta).map_err(|_| Self::invalid())?;
        self.delta_shape.check(&delta)?;
        let delta = self.clamp_times(delta)?;

        if self.from_server {
            return Ok(IntentDelta::Server(delta));
        }
        let id = delta.id().clone();
        let delta = delta.stamped(None).map_err(|_| Self::invalid())?;
        Ok(IntentDelta::Replica { id, delta })
    }

    // Step 2: a time past the bound reads `serverNow`.
    pub fn clamp_times(&self, mut delta: ServerDelta) -> Result<ServerDelta, Refusal> {
        let type_decl = Arc::clone(delta.type_decl());
        for field in type_decl.fields() {
            if !matches!(field.kind(), FieldKind::Time) {
                continue;
            }
            let Some(register) = delta.registers().get(&field.id()) else {
                continue;
            };
            let Some(server_now) = self.skew.clamped(register.value()) else {
                continue;
            };

            let stamp = register.stamp();
            delta = delta.with_register(field, server_now, stamp).map_err(|_| Self::invalid())?;
        }
        Ok(delta)
    }

    // D-19: a guard names a register of a type of this scope, at a stamp or unset.
    pub fn guard(&self, guard: &Json) -> Result<Guard, Refusal> {
        let type_name = guard.get("t").and_then(Json::as_str).ok_or_else(Self::invalid)?;
        let type_decl = self.registry.type_decl(type_name).ok_or_else(Self::invalid)?;
        if type_decl.scope() != self.kind {
            return Err(Self::invalid());
        }

        let id = guard.get("id").ok_or_else(Self::invalid)?;
        self.registry.check_id(type_decl, id).map_err(|_| Self::invalid())?;
        let id = RecordId::new(id).map_err(|_| Self::invalid())?;

        let field = guard.get("field").and_then(Json::as_str);
        let field = field.and_then(|name| type_decl.field(name)).ok_or_else(Self::invalid)?;
        if !field.kind().is_lattice() {
            return Err(Self::invalid());
        }

        let stamp = match guard.get("stamp") {
            Some(Json::Null) => None,
            Some(Json::String(stamp)) => Some(Stamp::parse(stamp).map_err(|_| Self::invalid())?),
            Some(_) | None => return Err(Self::invalid()),
        };

        let key = RecordKey::new(type_decl.id(), id);
        Ok(Guard::new(key, field.id(), stamp))
    }

    // A command of this scope's kind, its arguments typed for whoever answers it.
    pub fn command(&self, command: &Json) -> Result<IntentCommand, Refusal> {
        let name = command.get("name").and_then(Json::as_str).ok_or_else(Self::invalid)?;
        let id = self.registry.command_id(name).ok_or_else(Self::invalid)?;
        let declared = self.registry.command(id);
        if declared.scope() != self.kind {
            return Err(Self::invalid());
        }

        let args = command.get("args").ok_or_else(Self::invalid)?;
        let arguments = match declared.engine() {
            Some(EngineCommand::Restore) => {
                let restore = Restore::parse(self.registry, declared, args, &self.skew);
                CommandArguments::Restore(restore.ok_or_else(Self::invalid)?)
            }
            Some(EngineCommand::Capture) => {
                self.clamp_arguments(declared, args)?;
                CommandArguments::Capture
            }
            None if declared.inverse() => self.inverse_arguments(declared, args)?,
            None => CommandArguments::Product {
                sent: args.clone(),
                clamped: self.clamp_arguments(declared, args)?,
            },
        };
        Ok(IntentCommand::new(declared, arguments))
    }

    // An inverse's arguments: the evidence every one carries, and its `input`, whose json holds no time to clamp.
    pub fn inverse_arguments(
        &self,
        declared: &CommandDecl,
        args: &Json,
    ) -> Result<CommandArguments, Refusal> {
        let given = args.as_object().ok_or_else(Self::invalid)?;
        let evidence = given.get("evidence").ok_or_else(Self::invalid)?;
        let evidence = Evidence::parse(self.registry, self.caller, evidence);
        let evidence = evidence.ok_or_else(Self::invalid)?;

        let own_args = given.members().iter().filter(|(name, _)| **name != *"evidence");
        let args = Json::Object(Object::new(own_args.cloned().collect()));
        self.registry.check_arguments(declared.id(), &args).map_err(|_| Self::invalid())?;
        Ok(CommandArguments::Inverse { args, evidence })
    }

    // Declared arguments, each time past the bound read as `serverNow`; an instant past it is invalid.
    pub fn clamp_arguments(
        &self,
        declared: &CommandDecl,
        args: &Json,
    ) -> Result<Option<Json>, Refusal> {
        let given = args.as_object().ok_or_else(Self::invalid)?;
        self.registry.check_arguments(declared.id(), args).map_err(|_| Self::invalid())?;

        let mut late_times = Vec::new();
        for (name, value) in given.members() {
            let Some(server_now) = self.skew.clamped(value) else {
                continue;
            };

            match declared.argument(name).map(|argument| argument.kind()) {
                Some(ArgumentKind::Instant) => return Err(Self::invalid()),
                Some(ArgumentKind::Time) => late_times.push((name.clone(), server_now)),
                Some(ArgumentKind::Json | ArgumentKind::Ref(_)) | None => {}
            }
        }

        Ok((!late_times.is_empty()).then(|| {
            let clamped = given.members().iter().cloned().chain(late_times);
            Json::Object(Object::new(clamped.collect()))
        }))
    }

    // Step 2's skew bound: a stamp a replica sent past `serverNow + MAX_SKEW_MS`.
    pub fn is_skewed(&self, delta: &IntentDelta) -> bool {
        let beyond = |stamp: WriteStamp| match stamp {
            WriteStamp::Carried(stamp) => self.skew.is_past(stamp.ms()),
            WriteStamp::Minted => false,
        };

        let life = delta.life().is_some_and(|life| beyond(life.stamp()));
        let born = delta.born().is_some_and(beyond);
        let registers = delta.type_decl().fields().iter().any(|field| {
            let stamp = delta.register_stamp(field);
            stamp.is_some_and(beyond)
        });
        life || born || registers
    }
}

#[cfg(test)]
mod tests {
    use sync_core::number::Number;

    use super::*;

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn intent(text: &str) -> Json {
        Json::parse(text.as_bytes()).unwrap()
    }

    fn checked(origin: &Origin, text: &str) -> Result<Intent, Refusal> {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        check(&registry, &john, origin, &intent(text), server_now)
    }

    #[test]
    fn a_shape_refusal_outranks_a_skewed_stamp_anywhere_in_the_intent() {
        let replica = Origin::Replica {
            replica: sync_core::id::ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: sync_core::seq::IntentNumber::new(1).unwrap(),
        };

        let skewed_then_unknown = checked(
            &replica,
            r#"{"scope": "self/probe", "d": [
                {"t": "card", "id": "card0001", "born": "1000:0:r_a", "f": {"title": ["Big task", "9000000:0:r_a"]}},
                {"t": "card", "id": "card0002", "born": "1000:0:r_a", "f": {"colour": ["red", "2000:0:r_a"]}}
            ]}"#,
        );
        let skewed = checked(
            &replica,
            r#"{"scope": "self/probe", "d": [
                {"t": "card", "id": "card0001", "born": "1000:0:r_a", "f": {"title": ["Big task", "9000000:0:r_a"]}}
            ]}"#,
        );

        assert_eq!(skewed_then_unknown, Err(Refusal::new(RefusalCode::Invalid)));
        assert_eq!(skewed, Err(Refusal::new(RefusalCode::ClockSkew)));
    }

    #[test]
    fn a_server_intent_leaves_its_null_stamps_to_mint_and_clamps_a_late_time_to_server_now() {
        let server = Origin::Server { request: None };

        let shaped = checked(
            &server,
            r#"{"scope": "self/probe", "d": [
                {"t": "lap", "id": "lap00001", "born": null, "life": ["alive", null],
                 "f": {"runId": ["run00001", null], "at": [9000000, null], "weight": [10, null]}}
            ]}"#,
        )
        .unwrap();

        let [IntentDelta::Server(lap)] = shaped.deltas() else {
            panic!("a server intent shapes server deltas");
        };
        let at = lap.type_decl().field("at").unwrap();
        let at = lap.registers().get(&at.id()).unwrap();
        assert_eq!(lap.born(), Some(WriteStamp::Minted));
        assert_eq!(at.value(), &Json::Number(Number::count(1_000_000)));
        assert_eq!(at.stamp(), WriteStamp::Minted);
    }

    #[test]
    fn an_inverse_reads_its_input_without_the_evidence_and_refuses_one_off_its_domain() {
        let server = Origin::Server { request: None };
        let unbranched = |title: &str| {
            let input =
                format!(r#"{{"parent": "b_00000001", "child": "b_00000002", "title": "{title}"}}"#);
            let shaped = checked(
                &server,
                &format!(
                    r#"{{"scope": "self/probe", "cmd": {{"name": "probe.unbranch", "args": {{"input": {input},
                        "evidence": {{"expectedEpoch": "ep-1", "ownedFields": [], "unchangedCreatedRecords": [],
                            "unchangedCreatedScopes": []}}}}}}}}"#
                ),
            );
            shaped.map(|shaped| shaped.command().and_then(IntentCommand::args).cloned())
        };

        let input =
            r#"{"input": {"parent": "b_00000001", "child": "b_00000002", "title": "Plan"}}"#;
        assert_eq!(unbranched("Plan"), Ok(Some(intent(input))));
        assert_eq!(
            unbranched("A title past its bound"),
            Err(Refusal::new(RefusalCode::Invalid))
        );
    }

    #[test]
    fn a_builders_own_scopes_are_keyed_for_its_caller_and_one_no_product_or_overlay_is_a_fault() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let opened = |own: &[&str]| {
            let scope = ScopeRef::new("tree/b_00000001").unwrap();
            let own: Vec<ScopeRef> = own.iter().map(|own| ScopeRef::new(own).unwrap()).collect();
            let initial = Initial::Scope {
                scope: &scope,
                trees: &[],
                own: &own,
            };
            let server_now = EpochMs::new(1_000_000).unwrap();
            let opened = open(&registry, &john, &server, &initial, server_now);
            opened.map(|intent| {
                intent.own_scopes().iter().map(ScopeKey::to_string).collect::<Vec<_>>()
            })
        };
        let undeclared = |scope: &str| {
            let scope = Box::new(ScopeRef::new(scope).unwrap());
            Err(RuleError::Store(StoreFault::Fault(
                FaultCause::UndeclaredOwnScope { scope },
            )))
        };

        let keyed = opened(&["self/probe", "self/overlay/b_00000002"]);
        let named_tree = opened(&["self/probe", "tree/b_00000002"]);
        let named_device = opened(&["device/probe"]);
        let named_elsewhere = opened(&["self/elsewhere"]);

        assert_eq!(
            keyed,
            Ok(vec![
                "acct:John Doe/overlay/b_00000002".to_string(),
                "acct:John Doe/probe".to_string()
            ])
        );
        assert_eq!(
            [named_tree, named_device, named_elsewhere],
            [
                undeclared("tree/b_00000002"),
                undeclared("device/probe"),
                undeclared("self/elsewhere")
            ]
        );
    }
}

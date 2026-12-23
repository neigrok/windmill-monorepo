use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::errors::{RecordError, RecordFault};
use sync_core::id::{RecordId, ScopeKey, TypeId};
use sync_core::json::{Json, Object};
use sync_core::stamp::Stamp;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::errors::{AdapterReport, FaultCause, RuleError, StoreFault};
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    Change, CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects,
    HistoryWrite, IntentView, Locked, OwnScope, ResolvedPart, Rules, ServerDelta, TextReplacement,
    WriteStamp,
};

// An admit vector's `effectPlan` added to the probe; a wire no server delta holds stands as a delta step 8 refuses.
#[derive(Default)]
pub struct EffectPlan {
    declared: BTreeSet<ScopeKey>,
    command: Vec<(ScopeKey, CommandDelta)>,
    detail: Option<Json>,
    check: Vec<(ScopeKey, ServerDelta)>,
    local_types: BTreeSet<TypeId>,
}

impl EffectPlan {
    pub fn new(plan: Option<&Json>, registry: &Registry) -> Result<Self, &'static str> {
        let Some(plan) = plan else {
            return Ok(Self::default());
        };

        let mut declared = BTreeSet::new();
        for key in plan.get("declared").and_then(Json::as_array).unwrap_or(&[]) {
            let key = key.as_str().and_then(|key| ScopeKey::parse(key).ok());
            declared.insert(key.ok_or("effectPlan.declared holds no scope key")?);
        }

        let mut local_types = BTreeSet::new();
        for name in plan.get("legacyTypes").and_then(Json::as_array).unwrap_or(&[]) {
            let type_id = name.as_str().and_then(|name| registry.type_id(name));
            local_types.insert(type_id.ok_or("effectPlan.legacyTypes names no type")?);
        }

        let refused = Self::refused_delta(registry)?;
        let command = Self::wires(plan.get("command"))?.into_iter().map(|(scope, wire)| {
            let delta = Self::command_delta(wire, registry);
            (
                scope,
                delta.unwrap_or_else(|_| CommandDelta::new(refused.clone())),
            )
        });
        let check = Self::wires(plan.get("check"))?.into_iter().map(|(scope, wire)| {
            let delta = ServerDelta::decode(registry, wire);
            (scope, delta.unwrap_or_else(|_| refused.clone()))
        });
        Ok(Self {
            declared,
            command: command.collect(),
            detail: plan.get("detail").cloned(),
            check: check.collect(),
            local_types,
        })
    }

    // `invalid` in every scope: no delta carries the unset stamp.
    pub fn refused_delta(registry: &Registry) -> Result<ServerDelta, &'static str> {
        let card = registry.type_decl("card").ok_or("the probe declares no card")?;
        let unset = WriteStamp::Carried(Stamp::UNSET);
        let delta = ServerDelta::new(Arc::clone(card), RecordId::named("refused"));
        Ok(delta.with_born(unset))
    }

    // `{<scope key>: [delta]}`, each delta beside its scope.
    pub fn wires(effects: Option<&Json>) -> Result<Vec<(ScopeKey, &Json)>, &'static str> {
        let scopes = effects.and_then(Json::as_object).map_or(&[][..], Object::members);

        let mut wires = Vec::new();
        for (key, deltas) in scopes {
            let key = ScopeKey::parse(key).map_err(|_| "effectPlan writes into no scope key")?;
            let deltas = deltas.as_array().ok_or("effectPlan writes no list of deltas")?;
            wires.extend(deltas.iter().map(|delta| (key.clone(), delta)));
        }
        Ok(wires)
    }

    // A command's wire: `x` holds text writes, beside replacements `{text, replace, archiveNonempty?, archive?}`.
    pub fn command_delta(wire: &Json, registry: &Registry) -> Result<CommandDelta, RecordError> {
        let members = wire.as_object().map_or(&[][..], Object::members);
        let texts = wire.get("x").and_then(Json::as_object).map_or(&[][..], Object::members);
        let (replaced, merged): (Vec<_>, Vec<_>) =
            texts.iter().partition(|(_, write)| write.get("replace") == Some(&Json::Bool(true)));

        let mut written: BTreeMap<Box<str>, Json> = members.iter().cloned().collect();
        if !replaced.is_empty() {
            let merged = merged.into_iter().cloned().collect();
            written.insert(Box::from("x"), Json::Object(Object::new(merged)));
        }
        let delta = ServerDelta::decode(registry, &Json::Object(Object::new(written)))?;

        let type_decl = Arc::clone(delta.type_decl());
        let mut command = CommandDelta::new(delta);
        for (name, write) in replaced {
            let Some(field) = type_decl.field(name) else {
                let fault = RecordFault::UndeclaredField {
                    type_name: type_decl.name().into(),
                    field: name.clone(),
                };
                return Err(RecordError::new("x", fault));
            };
            let text = write.get("text").unwrap_or(&Json::Null);
            let Some(text) = text.as_str() else {
                let fault = RecordFault::NotAString(text.clone());
                return Err(RecordError::new("text", fault));
            };
            let archive = write.get("archive").and_then(Json::as_object).cloned();
            let archive = archive.unwrap_or_default();
            let history = match write.get("archiveNonempty") {
                Some(Json::Bool(true)) => HistoryWrite::ArchiveNonempty(archive),
                Some(_) | None => HistoryWrite::Archive(archive),
            };

            command = command.with_replacement(field, TextReplacement::new(text, history))?;
        }
        Ok(command)
    }

    // A command's or an inverse's own effects, and the planned ones after them.
    pub fn commanded(&self, mut effects: Effects<CommandDelta>) -> Effects<CommandDelta> {
        for (scope, delta) in &self.command {
            effects.push(scope.clone(), delta.clone());
        }
        effects
    }

    // The scopes a rule local to `local_types` would run in, of which it may name one alone.
    pub fn local_scopes<'c>(
        &self,
        intent: &IntentView<'c>,
        joined: &'c [Change],
    ) -> BTreeSet<&'c ScopeKey> {
        let changed = joined
            .iter()
            .filter(|change| self.local_types.contains(&change.after().type_decl().id()))
            .map(Change::scope);
        let written = intent.deltas().iter().any(|delta| {
            let type_id = delta.type_decl().id();
            self.local_types.contains(&type_id)
        });
        changed.chain(written.then_some(intent.scope())).collect()
    }
}

// The probe's commands with a vector's plan added: its deltas after the command's own, its detail.
pub struct PlannedCommands {
    commands: ProbeCommands,
    plan: Arc<EffectPlan>,
}

impl PlannedCommands {
    pub fn new(commands: ProbeCommands, plan: Arc<EffectPlan>) -> Self {
        Self { commands, plan }
    }

    pub fn planned(&self, outcome: &CommandOutcome) -> CommandOutcome {
        let effects = self.plan.commanded(outcome.effects().clone());
        let detail = self.plan.detail.as_ref().or(outcome.detail()).cloned();
        CommandOutcome::new(effects, outcome.write().to_vec(), detail)
    }
}

impl ResolvedPart for PlannedCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        self.commands.registry_fingerprint()
    }
}

impl<T: ProbeTables> Commands<T> for PlannedCommands {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        self.commands.find_replay(call, own).await
    }

    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        self.commands.declare(call, discovery).await
    }

    async fn replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let outcome = self.commands.replay(call, replay, locked).await?;
        Ok(self.planned(&outcome))
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let outcome = self.commands.run(call, locked).await?;
        Ok(self.planned(&outcome))
    }
}

// The probe's inverses plus a vector's plan; a planned detail stands as the contract fault its wire is.
pub struct PlannedInverses {
    inverses: ProbeInverses,
    plan: Arc<EffectPlan>,
}

impl PlannedInverses {
    pub fn new(inverses: ProbeInverses, plan: Arc<EffectPlan>) -> Self {
        Self { inverses, plan }
    }
}

impl ResolvedPart for PlannedInverses {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        self.inverses.registry_fingerprint()
    }
}

impl<T: ProbeTables> Inverses<T> for PlannedInverses {
    async fn declare<D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        self.inverses.declare(call, discovery).await
    }

    fn proves(&self, call: &InverseCall<'_>) -> bool {
        Inverses::<T>::proves(&self.inverses, call)
    }

    async fn undo<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        if self.plan.detail.is_some() {
            let report = AdapterReport::new("effectPlan", "an inverse plans a detail of its own");
            return Err(StoreFault::Fault(FaultCause::Adapter(report)).into());
        }

        match self.inverses.undo(call, locked).await? {
            Undo::Applied { effects, write } => Ok(Undo::Applied {
                effects: self.plan.commanded(effects),
                write,
            }),
            Undo::Skipped(code) => Ok(Undo::Skipped(code)),
        }
    }
}

// The probe's rules with a vector's plan added: its scopes declared, its deltas after the probe's.
pub struct PlannedRules {
    rules: ProbeRules,
    plan: Arc<EffectPlan>,
}

impl PlannedRules {
    pub fn new(rules: ProbeRules, plan: Arc<EffectPlan>) -> Self {
        Self { rules, plan }
    }
}

impl ResolvedPart for PlannedRules {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        self.rules.registry_fingerprint()
    }
}

impl<T: ProbeTables> Rules<T> for PlannedRules {
    async fn declare<D: Discovery<T>>(
        &self,
        intent: &IntentView<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let probe = Rules::<T>::declare(&self.rules, intent, discovery).await?;

        let scopes = probe.scopes().union(&self.plan.declared).cloned().collect();
        Ok(Declared::new(scopes))
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        if let Some(spanned) = self.plan.local_scopes(intent, joined).into_iter().nth(1) {
            let scope = Box::new(spanned.clone());
            let fault = StoreFault::Fault(FaultCause::UnconfinedRead { scope });
            return Err(RuleError::Store(fault));
        }

        let mut effects = Rules::<T>::check(&self.rules, intent, joined, locked).await?;
        for (scope, delta) in &self.plan.check {
            effects.push(scope.clone(), delta.clone());
        }
        Ok(effects)
    }
}

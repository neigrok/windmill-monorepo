use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{RecordId, RecordKey};
use sync_core::record::LifeState;
use sync_core::row::Row;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Discovery, Effects, IntentView, Locked, ResolvedPart, Rules, ServerDelta,
    Source, WriteStamp,
};
use sync_server::ports::store::RowAddress;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::errors::ProbeError;
use crate::tables::ProbeTables;

// The probe's rules, its Appendix A: no reach of their own, and a check on runs.
pub struct ProbeRules {
    run: Arc<TypeDecl>,
    lap: Arc<TypeDecl>,
}

impl ProbeRules {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        let run = registry.type_decl("run").ok_or(ProbeError::NoType("run"))?;
        let lap = registry.type_decl("lap").ok_or(ProbeError::NoType("lap"))?;
        let run_id = lap.parent().filter(|field| field.target() == Some(run.id()));
        if run_id.is_none() {
            return Err(ProbeError::NotItsParent {
                type_name: "lap",
                name: "runId",
            });
        }

        Ok(Self {
            run: Arc::clone(run),
            lap: Arc::clone(lap),
        })
    }

    // A run not probe.start's is `invalid`; the dying runs are alive as stored and dead as joined.
    pub fn dying_runs<'c>(&self, joined: &'c [Change]) -> Result<Vec<&'c Change>, Refusal> {
        let mut dying = Vec::new();
        for change in joined {
            if change.after().record().type_decl().id() != self.run.id() {
                continue;
            }
            if change.created_by().iter().any(|source| *source != Source::Command) {
                return Err(Refusal::new(RefusalCode::Invalid));
            }

            let was_alive = change.before().is_some_and(|row| row.record().is_alive());
            if was_alive && !change.after().record().is_alive() {
                dying.push(change);
            }
        }
        Ok(dying)
    }

    // A dying run kills each lap alive under it as stored, a staged lap counted as it was before.
    pub fn lap_deaths(
        &self,
        run: &Change,
        laps: &BTreeMap<RowAddress, Row>,
        joined: &[Change],
    ) -> Vec<ServerDelta> {
        let staged_laps = joined.iter().filter(|change| {
            let is_lap = change.after().record().type_decl().id() == self.lap.id();
            change.scope() == run.scope() && is_lap
        });
        let staged_ids: BTreeSet<&RecordId> =
            staged_laps.clone().map(|change| change.after().id()).collect();
        let stored_before = staged_laps.filter_map(Change::before);
        let never_staged = laps
            .iter()
            .filter(|(address, lap)| {
                address.scope() == run.scope() && !staged_ids.contains(lap.id())
            })
            .map(|(_, lap)| lap);
        let stored: BTreeMap<&RecordId, &Row> =
            stored_before.chain(never_staged).map(|lap| (lap.id(), lap)).collect();

        let run_id = run.after().id();
        let under_run = stored.into_values().filter(|lap| {
            lap.record().is_alive() && lap.record().parent().as_ref() == Some(run_id)
        });
        under_run
            .map(|lap| {
                let death = ServerDelta::new(Arc::clone(&self.lap), lap.id().clone());
                let death = match lap.record().lattices().born() {
                    Some(born) => death.with_born(WriteStamp::Carried(born.stamp())),
                    None => death,
                };
                death.with_life(LifeState::Dead, WriteStamp::Minted)
            })
            .collect()
    }
}

impl ResolvedPart for ProbeRules {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.run.registry_fingerprint())
    }
}

impl<T: ProbeTables> Rules<T> for ProbeRules {
    fn declare<D: Discovery<T>>(
        &self,
        _intent: &IntentView<'_>,
        _discovery: &mut D,
    ) -> impl Future<Output = Result<Declared, RuleError>> + Send {
        ready(Ok(Declared::default()))
    }

    async fn check<L: Locked<T>>(
        &self,
        _intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let dying = self.dying_runs(joined)?;

        let mut runs = Vec::new();
        for run in &dying {
            let key = RecordKey::new(self.run.id(), run.after().id().clone());
            runs.push((locked.declared(run.scope())?, key));
        }
        let laps = locked.find_children(&runs, &self.lap).await?;

        let mut effects = Effects::new();
        for run in dying {
            for death in self.lap_deaths(run, &laps, joined) {
                effects.push(run.scope().clone(), death);
            }
        }
        Ok(effects)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{AccountId, ProductName, ScopeKey, ScopePlace};
    use sync_core::json::Json;
    use sync_core::stamp::Stamp;

    use super::*;
    use crate::binding::ProbeBinding;

    fn row(registry: &Registry, row: &str) -> Row {
        Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
    }

    fn scope() -> ScopeKey {
        ScopeKey::named(&ScopePlace::Product {
            account: AccountId::new("John Doe").unwrap(),
            product: ProductName::new("probe").unwrap(),
        })
    }

    fn lap(registry: &Registry, id: &str, run: &str, life: &str) -> Row {
        row(
            registry,
            &format!(
                r#"{{"t": "lap", "id": "{id}", "life": ["{life}", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
                    "f": {{"runId": ["{run}", "2000:0:r_aaaaaaaaaaaa"], "at": [2000, "2000:0:r_aaaaaaaaaaaa"]}},
                    "v": {{"no": 1}}, "seq": 2, "rc": 2000, "ru": 2000}}"#
            ),
        )
    }

    fn stored(scope: &ScopeKey, laps: &[Row]) -> BTreeMap<RowAddress, Row> {
        laps.iter()
            .map(|lap| {
                let key = RecordKey::new(lap.type_decl().id(), lap.id().clone());
                (RowAddress::new(scope.clone(), key), lap.clone())
            })
            .collect()
    }

    fn run_death(registry: &Registry, scope: &ScopeKey) -> Change {
        Change::new(
            scope.clone(),
            Some(row(
                registry,
                r#"{"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                    "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000}"#,
            )),
            row(
                registry,
                r#"{"t": "run", "id": "run00001", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"], "born": "1000:0:srv",
                    "seq": 1, "rc": 1000, "ru": 1000}"#,
            ),
            BTreeSet::new(),
        )
    }

    fn death(registry: &Registry, id: &str) -> ServerDelta {
        let born = WriteStamp::Carried(Stamp::parse("2000:0:r_aaaaaaaaaaaa").unwrap());
        let lap_type = registry.type_decl("lap").unwrap();
        let id = RecordId::new(&Json::String(id.into())).unwrap();
        let death = ServerDelta::new(Arc::clone(lap_type), id).with_born(born);
        death.with_life(LifeState::Dead, WriteStamp::Minted)
    }

    #[test]
    fn a_run_any_delta_but_the_command_creates_is_invalid_and_a_run_alive_as_stored_and_dead_as_joined_dies()
     {
        let binding = ProbeBinding::new().unwrap();
        let registry = binding.registry();
        let rules = ProbeRules::new(registry).unwrap();
        let alive = row(
            registry,
            r#"{"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000}"#,
        );
        let dead = row(
            registry,
            r#"{"t": "run", "id": "run00001", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"], "born": "1000:0:srv",
                "seq": 1, "rc": 1000, "ru": 1000}"#,
        );
        let started = Change::new(
            scope(),
            None,
            alive.clone(),
            BTreeSet::from([Source::Command]),
        );
        let pushed = Change::new(
            scope(),
            None,
            alive.clone(),
            BTreeSet::from([Source::Intent]),
        );
        let ended = Change::new(scope(), Some(alive), dead, BTreeSet::new());

        let started_and_ended = [started.clone(), ended.clone()];
        let dying = rules.dying_runs(&started_and_ended).unwrap();
        let dying: Vec<&str> =
            dying.iter().map(|run| run.after().id().canonical().as_str()).collect();

        assert_eq!(dying, [r#""run00001""#]);
        assert_eq!(
            rules.dying_runs(&[started, pushed, ended]).map(|dying| dying.len()),
            Err(Refusal::new(RefusalCode::Invalid))
        );
    }

    #[test]
    fn a_dying_run_kills_each_lap_alive_under_it_as_stored_one_the_intent_deletes_included_and_none_it_creates_or_already_dead()
     {
        let binding = ProbeBinding::new().unwrap();
        let registry = binding.registry();
        let rules = ProbeRules::new(registry).unwrap();
        let run = run_death(registry, &scope());

        let deleted = Change::new(
            scope(),
            Some(lap(registry, "lap00002", "run00001", "alive")),
            lap(registry, "lap00002", "run00001", "dead"),
            BTreeSet::new(),
        );
        let created = Change::new(
            scope(),
            None,
            lap(registry, "lap00003", "run00001", "alive"),
            BTreeSet::from([Source::Intent]),
        );
        let joined = [run.clone(), deleted, created];

        let laps = stored(
            &scope(),
            &[
                lap(registry, "lap00001", "run00001", "alive"),
                lap(registry, "lap00002", "run00001", "dead"),
                lap(registry, "lap00003", "run00001", "alive"),
                lap(registry, "lap00004", "run00002", "alive"),
                lap(registry, "lap00005", "run00001", "dead"),
            ],
        );

        let deaths = rules.lap_deaths(&run, &laps, &joined);

        assert_eq!(
            deaths,
            [death(registry, "lap00001"), death(registry, "lap00002")]
        );
    }

    #[test]
    fn a_dying_run_kills_no_lap_of_another_scope_under_a_run_with_its_id() {
        let binding = ProbeBinding::new().unwrap();
        let registry = binding.registry();
        let rules = ProbeRules::new(registry).unwrap();
        let janes = ScopeKey::named(&ScopePlace::Product {
            account: AccountId::new("Jane Doe").unwrap(),
            product: ProductName::new("probe").unwrap(),
        });
        let run = run_death(registry, &scope());

        let janes_deleted = Change::new(
            janes.clone(),
            Some(lap(registry, "lap00002", "run00001", "alive")),
            lap(registry, "lap00002", "run00001", "dead"),
            BTreeSet::new(),
        );
        let joined = [run.clone(), janes_deleted];

        let mut laps = stored(&scope(), &[lap(registry, "lap00001", "run00001", "alive")]);
        laps.extend(stored(
            &janes,
            &[lap(registry, "lap00003", "run00001", "alive")],
        ));

        let deaths = rules.lap_deaths(&run, &laps, &joined);

        assert_eq!(deaths, [death(registry, "lap00001")]);
    }
}

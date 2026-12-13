use crate::account::Account;
use crate::errors::PlanError;
use crate::ids::{KindId, TreeId};
use crate::intent::{KindRegister, OverlayWrites, RoadmapWrites, Write, Writes};
use crate::plans::planned::{Caller, Grant, GraphProblems, Introduced, Planned};
use crate::records::Life;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindRemoved {
    kind: KindId,
    diagnostics: Introduced,
}

impl KindRemoved {
    pub fn new(kind: KindId, diagnostics: Introduced) -> KindRemoved {
        KindRemoved { kind, diagnostics }
    }

    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    kind: &KindId,
) -> Result<Planned<KindRemoved>, PlanError> {
    caller.require(Grant::Delete)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;

    let Some(held) = roadmap.kind(kind).filter(|held| held.present()) else {
        return Err(PlanError::NoSuchKind { kind: kind.clone() });
    };

    let wearer_count =
        roadmap.steps().iter().filter(|step| step.present() && step.color() == held.hue()).count();
    if wearer_count > 0 {
        return Err(PlanError::KindInUse {
            kind: kind.clone(),
            hue: held.hue(),
            steps: wearer_count,
        });
    }

    let mut roadmap_writes = RoadmapWrites::default();
    let removed = held.clone().with_present(false);
    roadmap_writes.add_kind(Write::new(removed, &[KindRegister::Life]));

    let before = GraphProblems::new(roadmap);
    let writes = Writes::new(tree, roadmap_writes, OverlayWrites::default());
    let after = account.with_writes(&writes);
    let diagnostics = Introduced::new(&before, &after, tree);

    Ok(Planned::new(
        writes,
        KindRemoved::new(kind.clone(), diagnostics),
    ))
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::records::{Hue, Kind, Meta, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn account() -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = |id: &str, ord: &str, color: Hue| {
            Step::new(
                StepId::new(id).unwrap(),
                RecordStamp::Unstamped,
                FracKey::new(ord),
            )
            .with_color(color)
        };
        let steps = vec![
            step("Big task", "a0", Hue::Olive),
            step("Small task", "a1", Hue::Olive),
            step("Gone task", "a2", Hue::Gold).with_present(false),
        ];
        let kind = |id: &str, ord: &str, hue: Hue| {
            Kind::new(
                KindId::new(id).unwrap(),
                RecordStamp::Unstamped,
                FracKey::new(ord),
            )
            .with_hue(hue)
        };
        let kinds = vec![
            kind("build", "a0", Hue::Olive),
            kind("learn", "a1", Hue::Gold),
        ];
        let meta = Some(Meta::new("Original".to_owned()));
        let roadmap = Roadmap::new(tree, meta, steps, vec![], kinds, vec![], vec![]).unwrap();

        Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(tree, None)],
            vec![roadmap],
        )
        .unwrap()
    }

    #[test]
    fn a_kind_only_deleted_steps_wear_dies_and_one_present_steps_wear_stays() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Delete]);

        let removed = plan(account(), &john_doe, tree, &KindId::new("learn").unwrap()).unwrap();
        let worn = plan(account(), &john_doe, tree, &KindId::new("build").unwrap());
        let unknown = plan(account(), &john_doe, tree, &KindId::new("rest").unwrap());

        let written: Vec<(&str, Vec<KindRegister>, bool)> = removed
            .writes()
            .roadmap(tree)
            .unwrap()
            .kinds()
            .writes()
            .into_iter()
            .map(|write| {
                let kind = write.record();
                let registers = write.registers().iter().copied().collect();
                (kind.id().as_str(), registers, kind.present())
            })
            .collect();
        assert_eq!(written, [("learn", vec![KindRegister::Life], false)]);
        assert_eq!(
            worn.map(|planned| planned.receipt().kind().clone()),
            Err(PlanError::KindInUse {
                kind: KindId::new("build").unwrap(),
                hue: Hue::Olive,
                steps: 2,
            })
        );
        assert_eq!(
            unknown.map(|planned| planned.receipt().kind().clone()),
            Err(PlanError::NoSuchKind {
                kind: KindId::new("rest").unwrap()
            })
        );
    }
}

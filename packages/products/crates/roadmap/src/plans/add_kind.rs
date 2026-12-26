use crate::account::Account;
use crate::errors::{Capacity, PlanError};
use crate::ids::{FracKey, KindId, TreeId};
use crate::intent::{OverlayWrites, RoadmapWrites, Writes};
use crate::plans::planned::{Caller, Grant, GraphProblems, Introduced, Planned, SentKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindAdded {
    kind: KindId,
    diagnostics: Introduced,
}

impl KindAdded {
    pub fn new(kind: KindId, diagnostics: Introduced) -> KindAdded {
        KindAdded { kind, diagnostics }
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
    new_kind: &SentKind,
) -> Result<Planned<KindAdded>, PlanError> {
    caller.require(Grant::Write)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;

    let legend = roadmap.present_kinds();
    if legend.iter().any(|kind| kind.id() == new_kind.kind()) {
        return Err(PlanError::KindExists {
            kind: new_kind.kind().clone(),
        });
    }
    roadmap.refuse_growth(Capacity::Kinds, legend.len() + 1)?;
    if let Some(owner) = legend.iter().find(|kind| kind.hue() == new_kind.hue()) {
        return Err(PlanError::HueTaken {
            row: None,
            hue: new_kind.hue(),
            owner: owner.id().clone(),
        });
    }

    let held = roadmap.kind(new_kind.kind());
    let new_ord = held.is_none().then(|| FracKey::after(roadmap.last_kind_ord()));
    let mut roadmap_writes = RoadmapWrites::default();
    if let Some(write) = new_kind.without_empty_texts().kind_write(held, new_ord.as_ref()) {
        roadmap_writes.add_kind(write);
    }

    let before = GraphProblems::new(roadmap);
    let writes = Writes::new(tree, roadmap_writes, OverlayWrites::default());
    let after = account.with_writes(&writes);
    let diagnostics = Introduced::new(&before, &after, tree);

    let added = KindAdded::new(new_kind.kind().clone(), diagnostics);
    Ok(Planned::new(writes, added))
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, StepId};
    use crate::intent::KindRegister;
    use crate::records::{Hue, Kind, Meta, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;
    use crate::values::{KindDescription, KindLabel};

    use super::*;

    fn account(kinds: Vec<Kind>) -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let steps = vec![
            Step::new(StepId::new("Big task").unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new("a0")),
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

    fn kind(id: &str, ord: &str, hue: Hue) -> Kind {
        Kind::new(KindId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new(ord))
            .with_hue(hue)
    }

    #[test]
    fn a_kind_is_placed_after_the_last_one_or_comes_back_where_it_was_keeping_what_it_is_not_sent()
    {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let held = vec![
            kind("build", "a0", Hue::Olive),
            kind("rest", "a3", Hue::Sky)
                .with_label("Rest".to_owned())
                .with_description("Days off".to_owned())
                .with_present(false),
        ];
        let learn = SentKind::new(KindId::new("learn").unwrap(), Hue::Gold)
            .with_label(KindLabel::new("Learn").unwrap());
        let rest = SentKind::new(KindId::new("rest").unwrap(), Hue::Plum)
            .with_label(KindLabel::new("").unwrap())
            .with_description(KindDescription::new("Slow days").unwrap());

        let added = plan(account(held.clone()), &john_doe, tree, &learn).unwrap();
        let revived = plan(account(held), &john_doe, tree, &rest).unwrap();

        let written: Vec<(&str, Vec<KindRegister>, [&str; 3], Hue)> = [&added, &revived]
            .into_iter()
            .flat_map(|planned| planned.writes().roadmap(tree).unwrap().kinds().writes())
            .map(|write| {
                let kind = write.record();
                let registers = write.registers().iter().copied().collect();
                (
                    kind.id().as_str(),
                    registers,
                    [
                        kind.ord().unwrap().as_str(),
                        kind.label(),
                        kind.description(),
                    ],
                    kind.hue(),
                )
            })
            .collect();
        assert_eq!(
            written,
            [
                (
                    "learn",
                    vec![
                        KindRegister::Life,
                        KindRegister::Hue,
                        KindRegister::Label,
                        KindRegister::Ord,
                    ],
                    ["a4", "Learn", ""],
                    Hue::Gold,
                ),
                (
                    "rest",
                    vec![
                        KindRegister::Life,
                        KindRegister::Hue,
                        KindRegister::Description,
                    ],
                    ["a3", "Rest", "Slow days"],
                    Hue::Plum,
                ),
            ]
        );
        assert_eq!(added.receipt().kind(), &KindId::new("learn").unwrap());
    }

    #[test]
    fn a_kind_is_refused_when_its_id_or_hue_is_taken_or_the_legend_is_full() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let full = Hue::palette()
            .into_iter()
            .enumerate()
            .map(|(index, hue)| kind(&format!("kind-{index}"), &format!("a{index}"), hue))
            .collect();

        let same_id = plan(
            account(vec![kind("build", "a0", Hue::Olive)]),
            &john_doe,
            tree,
            &SentKind::new(KindId::new("build").unwrap(), Hue::Gold),
        );
        let hue_taken = plan(
            account(vec![kind("build", "a0", Hue::Olive)]),
            &john_doe,
            tree,
            &SentKind::new(KindId::new("learn").unwrap(), Hue::Olive),
        );
        let legend_full = plan(
            account(full),
            &john_doe,
            tree,
            &SentKind::new(KindId::new("learn").unwrap(), Hue::Olive),
        );

        assert_eq!(
            same_id.map(|planned| planned.writes().is_empty()),
            Err(PlanError::KindExists {
                kind: KindId::new("build").unwrap()
            })
        );
        assert_eq!(
            hue_taken.map(|planned| planned.writes().is_empty()),
            Err(PlanError::HueTaken {
                row: None,
                hue: Hue::Olive,
                owner: KindId::new("build").unwrap(),
            })
        );
        assert_eq!(
            legend_full.map(|planned| planned.writes().is_empty()),
            Err(PlanError::OverCapacity {
                tree,
                capacity: Capacity::Kinds,
                after: 7,
                max: 6,
            })
        );
    }
}

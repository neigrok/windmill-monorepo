use crate::account::Account;
use crate::errors::PlanError;
use crate::ids::{KindId, TreeId};
use crate::intent::{KindRegister, OverlayWrites, RoadmapWrites, StepRegister, Write, Writes};
use crate::plans::planned::{Caller, Grant, GraphProblems, Introduced, Planned};
use crate::records::{Hue, Kind, Life};
use crate::values::{KindDescription, KindLabel};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindEdit {
    kind: KindId,
    label: Option<KindLabel>,
    description: Option<KindDescription>,
    hue: Option<Hue>,
}

impl KindEdit {
    pub fn new(
        kind: KindId,
        label: Option<KindLabel>,
        description: Option<KindDescription>,
        hue: Option<Hue>,
    ) -> Result<KindEdit, PlanError> {
        if label.is_none() && description.is_none() && hue.is_none() {
            return Err(PlanError::NothingToSet { kind });
        }

        Ok(KindEdit {
            kind,
            label,
            description,
            hue,
        })
    }

    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    pub fn hue(&self) -> Option<Hue> {
        self.hue
    }

    pub fn recolor(&self, held: &Kind) -> Option<Hue> {
        self.hue.filter(|&hue| hue != held.hue())
    }

    pub fn kind_write(&self, held: &Kind) -> Option<Write<Kind>> {
        let mut written = held.clone();
        let mut registers = Vec::new();

        if let Some(label) = self.label.as_ref().filter(|label| label.as_str() != held.label()) {
            written = written.with_label(label.as_str().to_owned());
            registers.push(KindRegister::Label);
        }
        let description = self.description.as_ref();
        if let Some(description) =
            description.filter(|description| description.as_str() != held.description())
        {
            written = written.with_description(description.as_str().to_owned());
            registers.push(KindRegister::Description);
        }
        if let Some(hue) = self.recolor(held) {
            written = written.with_hue(hue);
            registers.push(KindRegister::Hue);
        }

        if registers.is_empty() {
            return None;
        }
        Some(Write::new(written, &registers))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindUpdated {
    kind: KindId,
    unchanged: bool,
    repainted_steps: Option<usize>,
    diagnostics: Introduced,
}

impl KindUpdated {
    pub fn new(
        kind: KindId,
        unchanged: bool,
        repainted_steps: Option<usize>,
        diagnostics: Introduced,
    ) -> KindUpdated {
        KindUpdated {
            kind,
            unchanged,
            repainted_steps,
            diagnostics,
        }
    }

    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    pub fn unchanged(&self) -> bool {
        self.unchanged
    }

    pub fn repainted_steps(&self) -> Option<usize> {
        self.repainted_steps
    }

    pub fn diagnostics(&self) -> &Introduced {
        &self.diagnostics
    }
}

pub fn plan(
    account: Account,
    caller: &Caller,
    tree: TreeId,
    edit: &KindEdit,
) -> Result<Planned<KindUpdated>, PlanError> {
    caller.require(Grant::Write)?;
    let roadmap = caller.writable_roadmap(&account, tree)?;

    let Some(held) = roadmap.kind(edit.kind()).filter(|held| held.present()) else {
        return Err(PlanError::NoSuchKind {
            kind: edit.kind().clone(),
        });
    };

    let hue_owner = edit.hue().and_then(|hue| {
        roadmap.present_kinds().into_iter().find(|kind| kind.hue() == hue && kind.id() != held.id())
    });
    if let Some(owner) = hue_owner {
        return Err(PlanError::HueTaken {
            row: None,
            hue: owner.hue(),
            owner: owner.id().clone(),
        });
    }

    let mut roadmap_writes = RoadmapWrites::default();
    let kind_write = edit.kind_write(held);
    let unchanged = kind_write.is_none();
    if let Some(write) = kind_write {
        roadmap_writes.add_kind(write);
    }

    let recolor = edit.recolor(held);
    if let Some(hue) = recolor {
        let holders = roadmap.steps().iter().filter(|step| step.color() == held.hue());
        for holder in holders {
            let repainted = holder.clone().with_color(hue);
            roadmap_writes.add_step(Write::new(repainted, &[StepRegister::Color]));
        }
    }
    let repainted_steps = recolor.map(|_| {
        roadmap.steps().iter().filter(|step| step.present() && step.color() == held.hue()).count()
    });

    let before = GraphProblems::new(roadmap);
    let writes = Writes::new(tree, roadmap_writes, OverlayWrites::default());
    let after = account.with_writes(&writes);
    let diagnostics = Introduced::new(&before, &after, tree);

    let updated = KindUpdated::new(edit.kind().clone(), unchanged, repainted_steps, diagnostics);
    Ok(Planned::new(writes, updated))
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey, StepId};
    use crate::records::{Meta, Step, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;
    use crate::values::KindLabel;

    use super::*;

    fn account() -> Account {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = |id: &str, ord: &str, color: Hue| {
            Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new(ord))
                .with_color(color)
        };
        let steps = vec![
            step("Big task", "a0", Hue::Olive),
            step("Small task", "a1", Hue::Olive),
            step("Gone task", "a2", Hue::Olive).with_present(false),
            step("Last task", "a3", Hue::Gold),
        ];
        let kind = |id: &str, ord: &str, hue: Hue| {
            Kind::new(KindId::new(id).unwrap(), RecordStamp::Unstamped)
                .with_ord(FracKey::new(ord))
                .with_hue(hue)
        };
        let kinds = vec![
            kind("build", "a0", Hue::Olive),
            kind("learn", "a1", Hue::Gold),
            kind("spare", "a2", Hue::Plum).with_present(false),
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
    fn a_recolor_repaints_every_holder_of_the_old_hue_and_counts_the_present_ones() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let edit = KindEdit::new(
            KindId::new("build").unwrap(),
            Some(KindLabel::new("Build").unwrap()),
            None,
            Some(Hue::Sky),
        )
        .unwrap();

        let planned = plan(account(), &john_doe, tree, &edit).unwrap();

        let roadmap_writes = planned.writes().roadmap(tree).unwrap();
        let kinds: Vec<(&str, Vec<KindRegister>, Hue, &str)> = roadmap_writes
            .kinds()
            .writes()
            .into_iter()
            .map(|write| {
                let kind = write.record();
                let registers = write.registers().iter().copied().collect();
                (kind.id().as_str(), registers, kind.hue(), kind.label())
            })
            .collect();
        let repainted: Vec<(&str, Hue)> = roadmap_writes
            .steps()
            .writes()
            .into_iter()
            .map(|write| (write.record().id().as_str(), write.record().color()))
            .collect();
        assert_eq!(
            kinds,
            [(
                "build",
                vec![KindRegister::Hue, KindRegister::Label],
                Hue::Sky,
                "Build"
            )]
        );
        assert_eq!(
            repainted,
            [
                ("Big task", Hue::Sky),
                ("Gone task", Hue::Sky),
                ("Small task", Hue::Sky)
            ]
        );
        assert_eq!(
            (
                planned.receipt().repainted_steps(),
                planned.receipt().unchanged()
            ),
            (Some(2), false)
        );
    }

    #[test]
    fn an_edit_is_refused_for_a_taken_hue_an_unknown_or_removed_kind_and_nothing_sent_and_lands_nothing_as_an_echo()
     {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let john_doe = Caller::new(AccountId::new("john-doe"), &[Grant::Read, Grant::Write]);
        let taken =
            KindEdit::new(KindId::new("build").unwrap(), None, None, Some(Hue::Gold)).unwrap();
        let echo =
            KindEdit::new(KindId::new("build").unwrap(), None, None, Some(Hue::Olive)).unwrap();

        let absent =
            KindEdit::new(KindId::new("draw").unwrap(), None, None, Some(Hue::Plum)).unwrap();
        let removed =
            KindEdit::new(KindId::new("spare").unwrap(), None, None, Some(Hue::Sky)).unwrap();

        let refused = plan(account(), &john_doe, tree, &taken);
        let planned = plan(account(), &john_doe, tree, &echo).unwrap();
        let unknown = plan(account(), &john_doe, tree, &absent);
        let dead = plan(account(), &john_doe, tree, &removed);

        assert_eq!(
            refused.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::HueTaken {
                row: None,
                hue: Hue::Gold,
                owner: KindId::new("learn").unwrap(),
            })
        );
        assert_eq!(planned.writes(), &Writes::default());
        assert_eq!(
            (
                planned.receipt().repainted_steps(),
                planned.receipt().unchanged()
            ),
            (None, true)
        );
        assert_eq!(
            unknown.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::NoSuchKind {
                kind: KindId::new("draw").unwrap()
            })
        );
        assert_eq!(
            dead.map(|planned| planned.receipt().unchanged()),
            Err(PlanError::NoSuchKind {
                kind: KindId::new("spare").unwrap()
            })
        );
        assert_eq!(
            KindEdit::new(KindId::new("build").unwrap(), None, None, None),
            Err(PlanError::NothingToSet {
                kind: KindId::new("build").unwrap()
            })
        );
    }
}

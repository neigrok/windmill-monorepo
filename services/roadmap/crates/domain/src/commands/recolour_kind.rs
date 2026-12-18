use crate::changes::{Change, Changes};
use crate::errors::CommandRefusal;
use crate::ids::{KindId, TreeId};
use crate::records::{Hue, Kind, Life, Step};

// `roadmap.recolourKind {kind, hue}` in a tree: the kind's hue, and the colour of every step that wore its former hue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recolouring {
    tree: TreeId,
    kind: KindId,
    hue: Hue,
}

impl Recolouring {
    pub fn new(tree: TreeId, kind: KindId, hue: Hue) -> Recolouring {
        Recolouring { tree, kind, hue }
    }

    pub fn kind(&self) -> &KindId {
        &self.kind
    }

    // The kind revives where it is dead; every step, alive or dead, keeps its life.
    pub fn recolour(&self, kind: Option<&Kind>, steps: &[Step]) -> Result<Changes, CommandRefusal> {
        let Some(kind) = kind else {
            return Err(CommandRefusal::UnknownKind {
                tree: self.tree,
                kind: self.kind.clone(),
            });
        };

        if kind.hue() == self.hue {
            return Ok(Changes::default());
        }

        let mut changes = Changes::default();
        if !kind.present() {
            changes.add(Change::KindRevived {
                tree: self.tree,
                kind: self.kind.clone(),
            });
        }
        changes.add(Change::KindRecoloured {
            tree: self.tree,
            kind: self.kind.clone(),
            hue: self.hue,
        });

        let mut wearers: Vec<&Step> =
            steps.iter().filter(|step| step.color() == kind.hue()).collect();
        wearers.sort_by_key(|step| step.id());
        for step in wearers {
            changes.add(Change::StepRecoloured {
                tree: self.tree,
                step: step.id().clone(),
                hue: self.hue,
            });
        }

        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{FracKey, StepId};
    use crate::time::RecordStamp;

    use super::*;

    fn tree() -> TreeId {
        TreeId::new("t_0000000000000001").unwrap()
    }

    fn kind(hue: Hue) -> Kind {
        Kind::new(
            KindId::new("build").unwrap(),
            RecordStamp::Unstamped,
            FracKey::new("a0"),
        )
        .with_hue(hue)
    }

    fn step(id: &str) -> Step {
        Step::new(
            StepId::new(id).unwrap(),
            RecordStamp::Unstamped,
            FracKey::new("a0"),
        )
    }

    #[test]
    fn an_unknown_kind_is_refused_and_its_own_hue_changes_nothing() {
        let recolouring = Recolouring::new(tree(), KindId::new("build").unwrap(), Hue::Olive);

        let unknown = recolouring.recolour(None, &[]);
        let same = recolouring.recolour(Some(&kind(Hue::Olive)), &[step("Big task")]);

        let build = KindId::new("build").unwrap();
        assert_eq!(
            unknown,
            Err(CommandRefusal::UnknownKind {
                tree: tree(),
                kind: build
            })
        );
        assert_eq!(same, Ok(Changes::default()));
    }

    #[test]
    fn a_dead_kind_revives_and_every_wearer_alive_or_dead_takes_the_hue() {
        let recolouring = Recolouring::new(tree(), KindId::new("build").unwrap(), Hue::Sky);
        let steps = [
            step("Small task").with_present(false),
            step("Big task"),
            step("Olive task").with_color(Hue::Olive),
            step("Red task").with_color(Hue::Terracotta),
        ];

        let changes =
            recolouring.recolour(Some(&kind(Hue::Terracotta).with_present(false)), &steps).unwrap();

        let build = KindId::new("build").unwrap();
        let recoloured = |id: &str| Change::StepRecoloured {
            tree: tree(),
            step: StepId::new(id).unwrap(),
            hue: Hue::Sky,
        };
        assert_eq!(
            changes.changes(),
            [
                Change::KindRevived {
                    tree: tree(),
                    kind: build.clone(),
                },
                Change::KindRecoloured {
                    tree: tree(),
                    kind: build,
                    hue: Hue::Sky,
                },
                recoloured("Big task"),
                recoloured("Red task"),
                recoloured("Small task"),
            ]
        );
    }
}

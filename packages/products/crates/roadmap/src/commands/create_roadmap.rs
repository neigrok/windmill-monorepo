use crate::changes::{Change, Changes};
use crate::errors::CommandRefusal;
use crate::ids::{FolderId, ProposedId, TreeId};
use crate::records::Kind;

// `roadmap.createRoadmap {tree, title, folder?, kinds}`: a top-level roadmap a server door makes whole in one intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Founding {
    tree: TreeId,
    title: String,
    folder: Option<FolderId>,
    kinds: Vec<Kind>,
}

impl Founding {
    pub fn new(
        tree: TreeId,
        title: String,
        folder: Option<FolderId>,
        kinds: Vec<Kind>,
    ) -> Founding {
        Founding {
            tree,
            title,
            folder,
            kinds,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn folder(&self) -> Option<FolderId> {
        self.folder
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    // A free id takes the roadmap's record, filed where a folder is named, then into its scope its title and its kinds.
    pub fn create(&self, proposed: ProposedId) -> Result<Changes, CommandRefusal> {
        match proposed {
            ProposedId::Free => {}
            ProposedId::Taken => return Err(CommandRefusal::TreeIdTaken { tree: self.tree }),
        }

        let mut changes = Changes::new(vec![
            Change::RoadmapFounded {
                tree: self.tree,
                folder: self.folder,
            },
            Change::MetaFounded {
                tree: self.tree,
                title: self.title.clone(),
            },
        ]);
        for kind in &self.kinds {
            changes.add(Change::KindPlanted {
                tree: self.tree,
                kind: kind.clone(),
            });
        }

        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{FracKey, KindId};
    use crate::records::Hue;
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn a_founding_makes_its_record_in_the_folder_it_names_then_its_title_and_kinds_and_a_taken_id_makes_nothing()
     {
        let tree = TreeId::new("t_00000000000000a1").unwrap();
        let folder = FolderId::new("f_0000000000000001").unwrap();
        let sailing = Kind::new(KindId::new("sailing").unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(Hue::Sky)
            .with_label("Sailing".to_owned())
            .with_description("Time on the water".to_owned());
        let founding = Founding::new(
            tree,
            "Learn to sail".to_owned(),
            Some(folder),
            vec![sailing.clone()],
        );

        let created = founding.create(ProposedId::Free).unwrap();
        let taken = founding.create(ProposedId::Taken);

        assert_eq!(
            created.changes(),
            [
                Change::RoadmapFounded {
                    tree,
                    folder: Some(folder),
                },
                Change::MetaFounded {
                    tree,
                    title: "Learn to sail".to_owned(),
                },
                Change::KindPlanted {
                    tree,
                    kind: sailing,
                },
            ]
        );
        assert_eq!(taken, Err(CommandRefusal::TreeIdTaken { tree }));
    }
}

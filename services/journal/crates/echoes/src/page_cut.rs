use crate::echo_page::{BodyHash, EchoPage};
use crate::errors::NoStartNamed;
use crate::passages::{Atoms, Passage};
use crate::reconcile::StoredPassage;
use crate::versions::SegmentVersion;

// What a body is cut into, and whether the segmenter was asked, which is what a cut costs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageCut {
    body: BodyHash,
    passages: Vec<Passage>,
    is_paid: bool,
}

impl PageCut {
    // The cut that nobody has to be asked for: the last one while it stands, or the only one there is.
    pub fn free(
        page: &EchoPage,
        atoms: &Atoms,
        stored: &[StoredPassage],
        segment: &SegmentVersion,
    ) -> Option<PageCut> {
        let passages = if page.is_segmented(segment) {
            stored.iter().map(|stored| stored.passage().clone()).collect()
        } else {
            atoms.settled()?
        };

        Some(PageCut {
            body: BodyHash::new(atoms.body()),
            passages,
            is_paid: false,
        })
    }

    // The atoms grouped at the starts that the segmenter named.
    pub fn paid(atoms: &Atoms, starts: &[i64]) -> Result<PageCut, NoStartNamed> {
        let units = atoms.units(starts)?;

        Ok(PageCut {
            body: BodyHash::new(atoms.body()),
            passages: units.into_passages(),
            is_paid: true,
        })
    }

    pub fn body(&self) -> BodyHash {
        self.body
    }

    pub fn passages(&self) -> &[Passage] {
        &self.passages
    }

    pub fn is_paid(&self) -> bool {
        self.is_paid
    }
}

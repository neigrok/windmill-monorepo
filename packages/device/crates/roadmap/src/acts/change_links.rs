use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::Link;
use product_roadmap::typed_address::TypedAddress;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::change_step::ChangeStep;
use crate::errors::{ActError, Refusal, WordsError};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;
use crate::words::StepWords;

// What a person does to one of the links a step itself carries. One that stands goes by its address and its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkChange {
    Add { url: String, title: String },
    Retitle { link: Link, title: String },
    Drop(Link),
}

impl LinkChange {
    // The links with it, and just as they are where the one it names is gone. One whose title was changed elsewhere is the first of its address.
    pub fn onto(&self, links: &[Link]) -> Result<Vec<Link>, Refusal> {
        let mut links = links.to_vec();

        match self {
            LinkChange::Add { url, title } => {
                let address = TypedAddress::new(url).ok_or(WordsError::NotAnAddress)?;
                links.push(Link::new(
                    address.text().to_owned(),
                    title.trim().to_owned(),
                ));
            }
            LinkChange::Retitle { link, title } => {
                let exact = links.iter().position(|held| held == link);
                let place =
                    exact.or_else(|| links.iter().position(|held| held.url() == link.url()));
                let Some(held) = place.and_then(|place| links.get_mut(place)) else {
                    return Ok(links);
                };

                let title = title.trim();
                if exact.is_none() && held.label() != title {
                    let now = held.label().to_owned();
                    return Err(Refusal::Overtaken { now });
                }
                *held = Link::new(link.url().to_owned(), title.to_owned());
            }
            LinkChange::Drop(link) => {
                if let Some(place) = links.iter().position(|held| held == link) {
                    links.remove(place);
                }
            }
        }

        Ok(links)
    }
}

#[derive(Clone)]
pub struct ChangeLinks {
    tree: TreeId,
    step: StepId,
    change: LinkChange,
}

impl ChangeLinks {
    pub fn new(tree: TreeId, step: StepId, change: LinkChange) -> ChangeLinks {
        ChangeLinks { tree, step, change }
    }

    pub fn decision(&self, held: HeldStep) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;

        let links = held.step().map_or(&[][..], |step| step.links());
        let links = self.change.onto(links)?;
        let words = StepWords::default().with_links(links)?;
        ChangeStep::new(self.tree, self.step.clone(), words).decision(held)
    }
}

impl RoadmapAct for ChangeLinks {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.step(self.tree, &self.step)?;

        Ok(self.decision(held)?)
    }
}

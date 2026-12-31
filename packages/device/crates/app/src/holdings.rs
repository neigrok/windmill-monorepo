use device_gym::holding::GymHolding;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::Turn;

// What a phone holds that nobody is signed in on, one count for each room that holds something, and whether an account that signed out left changes on it. A store that does not say what it holds counts for nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhoneHoldings {
    pages: usize,
    gym: Option<GymHolding>,
    roadmaps: usize,
    is_work_kept: bool,
}

impl PhoneHoldings {
    pub fn pages(&self) -> usize {
        self.pages
    }

    pub fn gym(&self) -> Option<GymHolding> {
        self.gym
    }

    pub fn roadmaps(&self) -> usize {
        self.roadmaps
    }

    pub fn is_work_kept(&self) -> bool {
        self.is_work_kept
    }
}

impl Device {
    pub fn holdings(&self) -> (PhoneHoldings, Turn) {
        let (room, journal_read) = self.journal_room();
        let (gym, gym_read) =
            self.gym.read(CallName::new("gym.holding"), |gym| Ok(gym.holding()?.ok()));
        let (list, roadmaps_read) = self.roadmaps();
        let call = CallName::new("account.is_work_kept");
        let (is_work_kept, stores_read) = self.read_stores(call, |stores| stores.is_work_kept());

        let holdings = PhoneHoldings {
            pages: room.map_or(0, |room| room.shown().written_count()),
            gym: gym.flatten(),
            roadmaps: list.map_or(0, |list| list.answer().shown().listings().len()),
            is_work_kept: is_work_kept.unwrap_or_default(),
        };
        let turn = journal_read.followed_by(gym_read).followed_by(roadmaps_read);
        (holdings, turn.followed_by(stores_read))
    }
}

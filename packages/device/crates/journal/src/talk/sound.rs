use std::fmt;
use std::mem;

use crate::talk::take::Take;

struct SoundFrame {
    number: u64,
    bytes: Vec<u8>,
}

// The frames of a take that wait for a door, by their numbers in it. They are in memory alone, and what prints them learns how many they are.
#[derive(Default)]
pub struct HeldSound(Vec<SoundFrame>);

impl HeldSound {
    // As much as the service reads at once when it begins to listen.
    const MOST: usize = (Take::BRIDGE_WAIT / Take::FRAME) as usize;

    // The oldest goes where there is no room.
    pub fn hold(&mut self, number: u64, bytes: Vec<u8>) {
        if self.0.len() == HeldSound::MOST {
            self.0.remove(0);
        }
        self.0.push(SoundFrame { number, bytes });
    }

    // The frames of a run that are still here, in their order. They are held no longer.
    pub fn take(&mut self, first: u64, last: u64) -> Vec<Vec<u8>> {
        let is_taken = |frame: &SoundFrame| (first..=last).contains(&frame.number);
        let (taken, left) = mem::take(&mut self.0).into_iter().partition(is_taken);
        self.0 = left;

        let taken: Vec<SoundFrame> = taken;
        taken.into_iter().map(|frame| frame.bytes).collect()
    }

    pub fn let_go(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for HeldSound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "HeldSound({})", self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_seconds_of_sound_wait_and_a_run_leaves_once_in_its_order() {
        let mut sound = HeldSound::default();
        for number in 1..=102_u8 {
            sound.hold(u64::from(number), vec![number]);
        }
        assert_eq!(format!("{sound:?}"), "HeldSound(100)");

        assert_eq!(sound.take(1, 5), [[3], [4], [5]]);
        assert_eq!(sound.take(1, 5), Vec::<Vec<u8>>::new());
        assert_eq!(sound.take(101, 102), [[101], [102]]);

        sound.let_go();
        assert!(sound.is_empty());
    }
}

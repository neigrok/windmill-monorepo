use device_kit::acts::Held;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::records::chat::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::{ReadError, Unreadable};
use crate::records::{GymScope, HeldGym};

// Whether a gym is so new that Coach speaks first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetupPicture {
    has_training: bool,
    has_conversation: bool,
    has_caught_up: bool,
}

impl SetupPicture {
    // Any one of these means that the person has been here before.
    const TRAINING: [&'static str; 5] = [
        GymScope::ROUTINE,
        GymScope::WORKOUT,
        GymScope::WEIGH_IN,
        GymScope::NOTE,
        GymScope::OWN_MOVEMENT,
    ];

    pub fn new(has_training: bool, has_conversation: bool, has_caught_up: bool) -> SetupPicture {
        SetupPicture {
            has_training,
            has_conversation,
            has_caught_up,
        }
    }

    // Of a gym that has not come whole yet nobody can say that it is empty. Whether the setup was answered is the phone's to know, and the shell knows whether the person is on their way elsewhere.
    pub fn offers_setup(self, is_answered: bool) -> bool {
        self.has_caught_up && !self.has_training && !self.has_conversation && !is_answered
    }
}

#[derive(Clone)]
pub struct ReadSetup;

impl ReadSetup {
    // What was just deleted and may still be undone counts, for its gym is not new.
    fn picture(store: &mut LentStore<'_, '_>) -> Result<SetupPicture, ReadError> {
        let gym = HeldGym::read(store)?;
        let has_training = gym.stored().shows_any(&SetupPicture::TRAINING);
        let has_thread = gym.stored().shows_any(&[GymScope::THREAD]);

        let mut reading = CoachReading::new(store)?;
        let is_typing = !reading.chat_row(&Chat::New)?.is_empty();
        Ok(SetupPicture::new(
            has_training,
            has_thread || is_typing,
            reading.has_caught_up()?,
        ))
    }
}

impl ReadingFunction for ReadSetup {
    type Answer = Result<Held<SetupPicture>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let picture = ReadSetup::picture(store);

        ReadError::answered(picture.map(|picture| Held::new(binding, picture)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_waits_until_the_whole_gym_is_here() {
        let empty = SetupPicture::new(false, false, true);
        let still_coming = SetupPicture::new(false, false, false);

        assert!(empty.offers_setup(false));
        assert!(!empty.offers_setup(true));
        assert!(!still_coming.offers_setup(false));
    }
}

use device_kit::acts::Held;
use product_roadmap::coach::CoachMessage;
use product_roadmap::ids::{MessageId, TreeId};
use product_roadmap::records::Life;
use sync_core::json::Json;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::ability::ReadAbility;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::running_mark::RunningMark;
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_reading::StandingReading;
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// What a read of Coach's came to, over the roadmaps it was answered from.
pub struct AnsweredRead {
    standing: StandingRoadmaps,
    answer: Result<Json, CoachRefusal>,
}

impl AnsweredRead {
    pub fn standing(&self) -> &StandingRoadmaps {
        &self.standing
    }

    pub fn answer(&self) -> Result<&Json, &CoachRefusal> {
        self.answer.as_ref()
    }
}

// One read of Coach's, answered in the one turn of the store that reads what it needs.
#[derive(Clone)]
pub struct AnswerRead {
    ability: ReadAbility,
    input: Json,
    about: Option<TreeId>,
    reading: StandingReading,
}

impl AnswerRead {
    pub fn new(
        ability: ReadAbility,
        input: Json,
        about: Option<TreeId>,
        reading: StandingReading,
    ) -> AnswerRead {
        AnswerRead {
            ability,
            input,
            about,
            reading,
        }
    }
}

impl ReadingFunction for AnswerRead {
    type Answer = Result<Held<AnsweredRead>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let read = RoadmapReading::new(store).and_then(|mut reading| {
            let standing = self.reading.standing(&mut reading)?;
            let answer = self.ability.answer(&self.input, &standing, self.about);
            let read = AnsweredRead { standing, answer };
            Ok(Held::new(reading.binding().cloned(), read))
        });

        ReadingError::answered(read)
    }
}

// Whether a roadmap is on the person's own list.
#[derive(Clone)]
pub struct ReadListed {
    tree: TreeId,
}

impl ReadListed {
    pub fn new(tree: TreeId) -> ReadListed {
        ReadListed { tree }
    }
}

impl ReadingFunction for ReadListed {
    type Answer = Result<bool, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let listed = RoadmapReading::new(store)
            .and_then(|mut reading| Ok(reading.listed(self.tree)?.is_some_and(|it| it.present())));

        ReadingError::answered(listed)
    }
}

// Coach's message of a turn as its record holds it, and the phone's row of the turn while it has one.
pub struct TurnRecord {
    message: Option<CoachMessage>,
    mark: Option<RunningMark>,
}

impl TurnRecord {
    pub fn message(&self) -> Option<&CoachMessage> {
        self.message.as_ref()
    }

    pub fn mark(&self) -> Option<&RunningMark> {
        self.mark.as_ref()
    }
}

#[derive(Clone)]
pub struct ReadTurn {
    message: MessageId,
}

impl ReadTurn {
    pub fn new(message: MessageId) -> ReadTurn {
        ReadTurn { message }
    }
}

impl ReadingFunction for ReadTurn {
    type Answer = Result<TurnRecord, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let record = RoadmapReading::new(store).and_then(|mut reading| {
            let mut reading = CoachReading::new(&mut reading);
            let message = reading.message(&self.message)?;
            let row = reading.row(&RunningMark::key(&self.message))?;

            let mark = row.and_then(|row| RunningMark::from_row(self.message, &row));
            Ok(TurnRecord { message, mark })
        });

        ReadingError::answered(record)
    }
}

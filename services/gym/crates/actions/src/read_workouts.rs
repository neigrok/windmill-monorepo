use binding::door::read_account::ReadAccount;
use domain::ids::WorkoutId;
use domain::reads::review::Review;
use domain::workout::LoggedWorkout;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// A workout whole, with what it came to where that was asked.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutRead {
    workout: LoggedWorkout,
    review: Option<Review>,
}

impl WorkoutRead {
    pub fn new(workout: LoggedWorkout, review: Option<Review>) -> Self {
        Self { workout, review }
    }

    pub fn workout(&self) -> &LoggedWorkout {
        &self.workout
    }

    pub fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }
}

// Workouts by their ids, in the ids' order. An id that names none is left out.
pub struct ReadWorkoutsAction {
    workouts: Vec<WorkoutId>,
    reviews: bool,
    is_after_write: bool,
}

impl ReadWorkoutsAction {
    pub fn new(workouts: Vec<WorkoutId>, reviews: bool) -> Self {
        Self {
            workouts,
            reviews,
            is_after_write: false,
        }
    }

    // A workout as a write has just left it: closing it here would end a past one before its sets are logged.
    pub fn written(workout: WorkoutId) -> Self {
        Self {
            workouts: vec![workout],
            reviews: false,
            is_after_write: true,
        }
    }
}

impl ReadAction for ReadWorkoutsAction {
    type Answer = Vec<WorkoutRead>;

    fn closes_stale(&self) -> bool {
        !self.is_after_write
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Vec<WorkoutRead>, ReadFailure> {
        let found = account.find_workouts(&self.workouts).await?;
        if !self.reviews {
            return Ok(found.into_iter().map(|workout| WorkoutRead::new(workout, None)).collect());
        }

        let log = account.find_log().await?;
        let reviewed = found.into_iter().map(|workout| {
            let review = Review::new(&workout, &log);
            WorkoutRead::new(workout, Some(review))
        });
        Ok(reviewed.collect())
    }
}

use binding::door::read_account::ReadAccount;
use product_gym::ids::WorkoutId;
use product_gym::reads::review::Review;
use product_gym::workout::NotedWorkout;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// A workout whole, with what it came to where that was asked.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutRead {
    workout: NotedWorkout,
    review: Option<Review>,
}

impl WorkoutRead {
    pub fn new(workout: NotedWorkout, review: Option<Review>) -> Self {
        Self { workout, review }
    }

    pub fn workout(&self) -> &NotedWorkout {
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
}

impl ReadWorkoutsAction {
    pub fn new(workouts: Vec<WorkoutId>, reviews: bool) -> Self {
        Self { workouts, reviews }
    }
}

impl ReadAction for ReadWorkoutsAction {
    type Answer = Vec<WorkoutRead>;

    fn closes_stale(&self) -> bool {
        true
    }

    fn reads_whole_log(&self) -> bool {
        self.reviews
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<Vec<WorkoutRead>, ReadFailure> {
        let found = account.find_workouts(&self.workouts).await?;
        if !self.reviews {
            return Ok(found.into_iter().map(|workout| WorkoutRead::new(workout, None)).collect());
        }

        let log = account.find_log().await?;
        let reviewed = found.into_iter().map(|workout| {
            let review = Review::new(&workout.logged(), &log);
            WorkoutRead::new(workout, Some(review))
        });
        Ok(reviewed.collect())
    }
}

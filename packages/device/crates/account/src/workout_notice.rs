// Whether a person was asked to have their workout on the lock screen. They are asked once, in the first workout they are in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NoticeQuestion {
    #[default]
    Unasked,
    AskedIn(String),
    Answered,
}

// The notification of a workout, as its person has it on this phone. A workout goes by the id it is kept under.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkoutNotice {
    question: NoticeQuestion,
    // The workout whose notification was swiped away last.
    off_in: Option<String>,
}

impl WorkoutNotice {
    pub fn new(question: NoticeQuestion, off_in: Option<String>) -> WorkoutNotice {
        WorkoutNotice { question, off_in }
    }

    pub fn question(&self) -> &NoticeQuestion {
        &self.question
    }

    pub fn off_in(&self) -> Option<&str> {
        self.off_in.as_deref()
    }

    // Left unanswered, the question goes with the workout it was asked in.
    pub fn asks_in(&self, workout: &str) -> bool {
        match &self.question {
            NoticeQuestion::Unasked => true,
            NoticeQuestion::AskedIn(asked) => asked == workout,
            NoticeQuestion::Answered => false,
        }
    }

    pub fn is_off_in(&self, workout: &str) -> bool {
        self.off_in() == Some(workout)
    }

    // The question stands in this workout from now on.
    pub fn asking_in(self, workout: &str) -> WorkoutNotice {
        let question = match self.question {
            NoticeQuestion::Unasked => NoticeQuestion::AskedIn(workout.to_owned()),
            asked @ (NoticeQuestion::AskedIn(_) | NoticeQuestion::Answered) => asked,
        };

        WorkoutNotice { question, ..self }
    }

    pub fn answered(self) -> WorkoutNotice {
        WorkoutNotice {
            question: NoticeQuestion::Answered,
            ..self
        }
    }

    pub fn switched_off_in(self, workout: &str) -> WorkoutNotice {
        WorkoutNotice {
            off_in: Some(workout.to_owned()),
            ..self
        }
    }

    pub fn switched_on(self) -> WorkoutNotice {
        WorkoutNotice {
            off_in: None,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_asked_in_their_first_workout_alone_and_until_they_answer() {
        let asked = WorkoutNotice::default().asking_in("first-workout");
        assert!(asked.asks_in("first-workout"));
        assert!(!asked.asks_in("second-workout"));
        assert_eq!(asked.clone().asking_in("second-workout"), asked);

        let answered = asked.answered();
        assert!(!answered.asks_in("first-workout"));
        assert_eq!(answered.clone().asking_in("second-workout"), answered);
    }
}

use std::collections::BTreeSet;

use crate::coach::{Call, CallOutcome, CallRead, Created, Round, Tally, TurnReceipt, WeekInstant};
use crate::ids::{SetId, WorkoutId};

// What names one call of a turn: the round it came in, and the id the model gave it there. A call written before calls named their round has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallIdentity {
    round: Option<Round>,
    id: String,
}

impl CallIdentity {
    pub fn new(round: Option<Round>, id: String) -> CallIdentity {
        CallIdentity { round, id }
    }

    fn names(&self, call: &Call) -> bool {
        self.round.as_ref() == call.round() && self.id == call.id()
    }
}

// How many calls the register of a message has room for, which is measured in the form it keeps them in.
pub trait CallsRoom {
    fn holds(&self, calls: &[Call]) -> bool;
}

// What recording a call came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    // None where the calls stay as they stood.
    calls: Option<TurnCalls>,
    // Only the call's name had room, so nothing it would write may stand.
    is_full: bool,
}

impl Recording {
    pub fn calls(&self) -> Option<&TurnCalls> {
        self.calls.as_ref()
    }

    pub fn is_full(&self) -> bool {
        self.is_full
    }
}

// The calls a turn ran, in the order its message holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnCalls(Vec<Call>);

impl TurnCalls {
    pub fn new(calls: Vec<Call>) -> TurnCalls {
        TurnCalls(calls)
    }

    pub fn all(&self) -> &[Call] {
        &self.0
    }

    pub fn call(&self, identity: &CallIdentity) -> Option<&Call> {
        self.0.iter().find(|call| identity.names(call))
    }

    // Which of the turn's records a call makes, counted from one. Every call that was let through to make one holds its number, whatever came of it, and one that runs again keeps its own.
    pub fn ordinal(&self, identity: &CallIdentity, making: &[&str]) -> u64 {
        let own = self.0.iter().position(|call| identity.names(call) && call.is_admitted());
        let before = &self.0[..own.unwrap_or(self.0.len())];

        let numbered = before.iter().filter(|call| {
            !identity.names(call) && call.is_admitted() && making.contains(&call.name())
        });
        1 + numbered.count() as u64
    }

    // The calls with this one among them, in the fullest form there is room for. None where there is none even for its name. A call that runs again keeps one record, and one that answered before is not told of as refused.
    pub fn recording(&self, call: Call, room: &dyn CallsRoom) -> Option<Recording> {
        let identity = CallIdentity::new(call.round().cloned(), call.id().to_owned());
        let held_at = self.0.iter().position(|held| identity.names(held));
        let held = held_at.and_then(|at| self.0.get(at));
        let was_answered = held.is_some_and(|held| held.outcome() == CallOutcome::Ok);
        let was_admitted = held.is_some_and(Call::is_admitted);
        if was_answered && call.outcome() != CallOutcome::Ok || was_admitted && !call.is_admitted()
        {
            return Some(Recording {
                calls: None,
                is_full: false,
            });
        }

        let mut calls: Vec<Call> =
            self.0.iter().filter(|held| !identity.names(held)).cloned().collect();
        let outcome = call.outcome();
        let form = TurnCalls::forms(call.after(held), &calls).into_iter().find(|form| {
            let with_it: Vec<Call> = calls.iter().chain([form]).cloned().collect();
            room.holds(&with_it)
        })?;
        let is_full = form.outcome() != outcome;
        if was_answered && is_full {
            return Some(Recording {
                calls: None,
                is_full,
            });
        }

        let place = held_at.filter(|_| was_admitted).unwrap_or(calls.len());
        calls.insert(place, form);
        let calls = TurnCalls(calls);
        Some(Recording {
            calls: (calls != *self).then_some(calls),
            is_full,
        })
    }

    // What the answer rests on: every row once, however many calls read it, and what the calls made, in the order they made it. A refused call counts for nothing.
    pub fn receipt(&self) -> TurnReceipt {
        let answered = self.0.iter().filter(|call| call.outcome() == CallOutcome::Ok);

        let mut rows = ReadRows::default();
        let mut counted = Tally::default();
        let mut is_truncated = false;
        let mut results: Vec<Created> = Vec::new();
        for call in answered {
            match call.read() {
                CallRead::Served { .. } => rows.see(call.read()),
                CallRead::Counted(tally) => {
                    counted = counted.plus(*tally);
                    is_truncated = true;
                }
            }
            for made in call.created() {
                if !results.contains(made) {
                    results.push(made.clone());
                }
            }
        }

        TurnReceipt::new(rows.tally().plus(counted), results, is_truncated)
    }

    // From the whole of a call to its name alone. What it read is told without the rows that an earlier call holds.
    fn forms(call: Call, earlier: &[Call]) -> Vec<Call> {
        let mut held = ReadRows::default();
        for call in earlier.iter().filter(|call| call.outcome() == CallOutcome::Ok) {
            held.see(call.read());
        }

        let read = held.unseen(call.read());
        let whole = call.with_read(read);
        let without_input = whole.clone().without_input();
        let mut forms = vec![whole, without_input.clone()];
        if let CallRead::Served { .. } = without_input.read() {
            let mut rows = ReadRows::default();
            rows.see(without_input.read());
            if rows.tally() != Tally::default() {
                let counted = CallRead::Counted(rows.tally());
                forms.push(without_input.clone().with_read(counted));
            }
        }

        forms.push(without_input.refused(CallOutcome::CoachTurnVolume));
        forms
    }
}

// The rows of the log that some calls hold, each once.
#[derive(Default)]
struct ReadRows {
    workouts: BTreeSet<WorkoutId>,
    sets: BTreeSet<SetId>,
    weeks: BTreeSet<WeekInstant>,
}

impl ReadRows {
    fn see(&mut self, read: &CallRead) {
        match read {
            CallRead::Served {
                workouts,
                sets,
                weeks,
            } => {
                self.workouts.extend(workouts.iter().cloned());
                self.sets.extend(sets.iter().cloned());
                self.weeks.extend(weeks);
            }
            CallRead::Counted(_) => {}
        }
    }

    fn unseen(&self, read: &CallRead) -> CallRead {
        match read {
            CallRead::Served {
                workouts,
                sets,
                weeks,
            } => {
                let workouts = workouts.iter().filter(|workout| !self.workouts.contains(workout));
                let sets = sets.iter().filter(|set| !self.sets.contains(set));
                let weeks = weeks.iter().filter(|week| !self.weeks.contains(week));

                CallRead::Served {
                    workouts: workouts.cloned().collect(),
                    sets: sets.cloned().collect(),
                    weeks: weeks.copied().collect(),
                }
            }
            CallRead::Counted(tally) => CallRead::Counted(*tally),
        }
    }

    fn tally(&self) -> Tally {
        Tally::new(
            self.sets.len() as u32,
            self.workouts.len() as u32,
            self.weeks.len() as u32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::CreatedKind;

    // Room for so many calls and for so many letters of what they were sent and read.
    struct Shelf {
        calls: usize,
        letters: usize,
    }

    impl CallsRoom for Shelf {
        fn holds(&self, calls: &[Call]) -> bool {
            let letters = calls.iter().map(|call| {
                let read = match call.read() {
                    CallRead::Served { workouts, .. } => workouts.len() * 10,
                    CallRead::Counted(_) => 1,
                };
                call.input().map_or(0, str::len) + call.created().len() * 10 + read
            });

            calls.len() <= self.calls && letters.sum::<usize>() <= self.letters
        }
    }

    fn call(id: &str, name: &str, outcome: CallOutcome, made: &[&str], read: &[&str]) -> Call {
        let made = made.iter().map(|id| Created::new(CreatedKind::Note, id).unwrap());
        let read = CallRead::Served {
            workouts: read.iter().map(|id| WorkoutId::new(id).unwrap()).collect(),
            sets: Vec::new(),
            weeks: Vec::new(),
        };
        let round = Round::new("round00000000000000001").unwrap();

        Call::new(
            id.to_owned(),
            name.to_owned(),
            Some("{}".to_owned()),
            outcome,
            made.collect(),
            read,
            Some(round),
        )
    }

    fn told(calls: &TurnCalls) -> Vec<String> {
        let told = calls.all().iter().map(|call| {
            let made = call.created().iter().map(Created::id).collect::<Vec<&str>>();
            let read = match call.read() {
                CallRead::Served { workouts, .. } => workouts.len().to_string(),
                CallRead::Counted(tally) => format!("counted {}", tally.workouts()),
            };
            let input = call.input().unwrap_or("-");
            format!(
                "{} {} {input} [{}] {read}",
                call.id(),
                call.outcome().name(),
                made.join(" ")
            )
        });
        told.collect()
    }

    #[test]
    fn a_call_holds_its_number_whatever_came_of_it_and_keeps_it_when_it_runs_again() {
        let calls = TurnCalls::new(vec![
            call("one", "make", CallOutcome::Refused, &[], &[]),
            call("two", "look", CallOutcome::Ok, &[], &[]),
            call("three", "make", CallOutcome::InvalidInput, &[], &[]),
            call("four", "make", CallOutcome::Ok, &["note-0002"], &[]),
        ]);

        let numbers = ["one", "three", "four", "five"].map(|id| {
            let round = Round::new("round00000000000000001").unwrap();
            let identity = CallIdentity::new(Some(round), id.to_owned());
            calls.ordinal(&identity, &["make"])
        });

        assert_eq!(numbers, [1, 3, 2, 3]);
    }

    #[test]
    fn a_call_that_runs_again_keeps_one_record_with_all_that_it_made() {
        let room = Shelf {
            calls: 9,
            letters: 900,
        };
        let calls = TurnCalls::new(vec![
            call("one", "make", CallOutcome::Ok, &["note-0001"], &[]),
            call("two", "make", CallOutcome::Refused, &[], &[]),
            call("three", "make", CallOutcome::InvalidInput, &[], &[]),
        ]);
        let again = |id: &str, outcome: CallOutcome, made: &[&str]| {
            let recorded = calls.recording(call(id, "make", outcome, made, &[]), &room).unwrap();
            assert!(!recorded.is_full());
            recorded.calls().map(told)
        };

        assert_eq!(again("one", CallOutcome::Ok, &[]), None);
        assert_eq!(again("one", CallOutcome::Refused, &[]), None);
        assert_eq!(again("two", CallOutcome::InvalidInput, &[]), None);
        assert_eq!(
            again("two", CallOutcome::Ok, &["note-0002"]).unwrap(),
            [
                "one ok {} [note-0001] 0",
                "two ok {} [note-0002] 0",
                "three invalid-input {} [] 0",
            ]
        );
        assert_eq!(
            again("one", CallOutcome::Ok, &["note-0003"]).unwrap()[0],
            "one ok {} [note-0001 note-0003] 0"
        );

        // One that was not let through at first is told of where it was.
        let calls = TurnCalls::new(vec![
            call("one", "make", CallOutcome::InvalidInput, &[], &[]),
            call("two", "make", CallOutcome::Refused, &[], &[]),
        ]);
        let let_through = call("one", "make", CallOutcome::Ok, &["note-0002"], &[]);
        let recorded = calls.recording(let_through, &room).unwrap();
        assert_eq!(
            told(recorded.calls().unwrap()),
            ["two refused {} [] 0", "one ok {} [note-0002] 0"]
        );
    }

    #[test]
    fn a_call_is_recorded_in_the_fullest_form_there_is_room_for() {
        let calls = TurnCalls::new(vec![call(
            "one",
            "look",
            CallOutcome::Ok,
            &[],
            &["workout-1"],
        )]);
        let read = ["workout-1", "workout-2", "workout-3"];
        let recorded = |letters: usize, slots: usize| {
            let room = Shelf {
                calls: slots,
                letters,
            };
            let second = call("two", "look", CallOutcome::Ok, &[], &read);
            let recorded = calls.recording(second, &room)?;
            Some((
                told(recorded.calls().unwrap())[1].clone(),
                recorded.is_full(),
            ))
        };

        let told = |text: &str, is_full: bool| Some((text.to_owned(), is_full));
        assert_eq!(recorded(34, 2), told("two ok {} [] 2", false));
        assert_eq!(recorded(33, 2), told("two ok - [] 2", false));
        assert_eq!(recorded(31, 2), told("two ok - [] counted 2", false));
        assert_eq!(recorded(12, 2), told("two coach-turn-volume - [] 0", true));
        assert_eq!(recorded(34, 1), None);
    }

    // It said what it made, so it is not told of as refused.
    #[test]
    fn a_call_that_answered_stands_where_there_is_no_room_for_it_again() {
        let made = ["note-0001"];
        let calls = TurnCalls::new(vec![call("one", "make", CallOutcome::Ok, &made, &[])]);
        let room = Shelf {
            calls: 1,
            letters: 5,
        };

        let again = call("one", "make", CallOutcome::Ok, &["note-0002"], &[]);
        let recorded = calls.recording(again, &room).unwrap();

        assert_eq!((recorded.calls(), recorded.is_full()), (None, true));
    }

    #[test]
    fn a_receipt_counts_each_row_once_and_says_where_only_counts_are_left() {
        let counted = CallRead::Counted(Tally::new(5, 2, 1));
        let calls = TurnCalls::new(vec![
            call("one", "look", CallOutcome::Ok, &[], &["workout-1"]),
            call(
                "two",
                "look",
                CallOutcome::Ok,
                &["note-0002", "note-0001"],
                &["workout-1", "workout-2"],
            ),
            call(
                "three",
                "make",
                CallOutcome::Refused,
                &["note-0003"],
                &["workout-3"],
            ),
            call("four", "make", CallOutcome::Ok, &["note-0001"], &[]),
        ]);
        let with_counts = [
            calls.all(),
            &[call("five", "look", CallOutcome::Ok, &[], &[]).with_read(counted)],
        ];
        let with_counts = TurnCalls::new(with_counts.concat());

        let told = [calls, with_counts].map(|calls| {
            let receipt = calls.receipt();
            let made: Vec<String> =
                receipt.results().iter().map(|made| made.id().to_owned()).collect();
            (receipt.read(), made.join(" "), receipt.is_truncated())
        });

        let made = "note-0002 note-0001".to_owned();
        assert_eq!(
            told,
            [
                (Tally::new(0, 2, 0), made.clone(), false),
                (Tally::new(5, 4, 1), made, true),
            ]
        );
    }
}

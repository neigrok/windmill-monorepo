use std::any::Any;
use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use crate::report::{CallName, Cause, PanicPlace, Report};

static HOOK: Once = Once::new();

thread_local! {
    static WATCH: RefCell<Watch> = const { RefCell::new(Watch::Off) };
}

// Whether this thread is inside a call, and where that call panicked.
enum Watch {
    Off,
    On,
    Panicked(PanicPlace),
}

impl Watch {
    // Begins to watch a call, and answers the watch over the call around it. Like the two that end it, it is one function for every answer: what stands in `Entry::run` itself stands in the library once for each call.
    fn begin() -> Watch {
        WATCH.replace(Watch::On)
    }

    // Goes back to the watch around, where a call has answered.
    fn end(outer: Watch) {
        WATCH.replace(outer);
    }

    // Goes back to the watch around, and tells of the call that panicked. What the panic itself carries is let go of unread, since its words may be a person's.
    fn report(outer: Watch, call: CallName, _panicked: Box<dyn Any + Send>) -> Report {
        let place = WATCH.replace(outer).place();

        Report::new(call, Cause::Panic(place))
    }

    // Answers whether the panic belongs to a call, which then answers for it.
    fn note(&mut self, place: Option<PanicPlace>) -> bool {
        match (&*self, place) {
            (Watch::Off, _) => false,
            (Watch::On, Some(place)) => {
                *self = Watch::Panicked(place);
                true
            }
            (Watch::On, None) | (Watch::Panicked(_), _) => true,
        }
    }

    fn place(self) -> Option<PanicPlace> {
        match self {
            Watch::Off | Watch::On => None,
            Watch::Panicked(place) => Some(place),
        }
    }
}

// The one way into the library: every call runs in it, and one that panics is a call that failed.
#[derive(Debug)]
pub struct Entry(());

impl Entry {
    pub fn new() -> Entry {
        HOOK.call_once(|| {
            let outside_calls = panic::take_hook();
            panic::set_hook(Box::new(move |panicked| {
                let place = panicked.location().map(PanicPlace::from);
                let is_a_call_s =
                    WATCH.try_with(|watch| watch.borrow_mut().note(place)).unwrap_or(false);
                // Nothing should panic outside a call, and what a phone runs says no word of one that does.
                if !is_a_call_s && cfg!(debug_assertions) {
                    outside_calls(panicked);
                }
            }));
        });

        Entry(())
    }

    pub fn run<Answer>(
        &self,
        call: CallName,
        work: impl FnOnce() -> Answer,
    ) -> Result<Answer, Report> {
        let outer = Watch::begin();

        match panic::catch_unwind(AssertUnwindSafe(work)) {
            Ok(answer) => {
                Watch::end(outer);
                Ok(answer)
            }
            Err(panicked) => Err(Watch::report(outer, call, panicked)),
        }
    }
}

impl Default for Entry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::process::Command;

    use super::*;

    fn panicked_at(report: &Report) -> Option<(&str, u32)> {
        match report.cause() {
            Cause::Panic(place) => place.as_ref().map(|place| (place.file(), place.line())),
            Cause::Failure { .. } => None,
        }
    }

    #[test]
    fn a_call_that_panics_answers_its_name_and_the_place_and_none_of_the_panic_s_words() {
        let entry = Entry::new();
        let line = line!() + 2;
        let failed: Result<(), Report> = entry.run(CallName::new("gym.log_set"), || {
            panic!("Bench press at John Doe's");
        });

        let report = failed.unwrap_err();
        assert_eq!(report.call().as_str(), "gym.log_set");
        assert_eq!(panicked_at(&report), Some((file!(), line)));
        assert!(!format!("{report:?}").contains("John Doe"));
    }

    #[test]
    fn a_call_that_panics_writes_nothing_beside_its_answer() {
        let panicking =
            "a_call_that_panics_answers_its_name_and_the_place_and_none_of_the_panic_s_words";
        let ran = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("entry::tests::{panicking}"),
                "--nocapture",
            ])
            .output()
            .unwrap();

        assert!(String::from_utf8(ran.stdout).unwrap().contains("1 passed"));
        assert_eq!(String::from_utf8(ran.stderr).unwrap(), "");
    }

    #[test]
    fn a_call_that_panics_after_one_inside_it_answers_its_own_place() {
        let entry = Entry::new();
        let line = line!() + 4;
        let failed: Result<(), Report> = entry.run(CallName::new("gym.finish"), || {
            entry.run(CallName::new("gym.log_set"), || ()).unwrap();

            panic!("Bench press at John Doe's");
        });

        let report = failed.unwrap_err();
        assert_eq!(report.call().as_str(), "gym.finish");
        assert_eq!(panicked_at(&report), Some((file!(), line)));
    }

    #[test]
    fn a_call_that_panics_as_it_drops_what_it_held_answers_its_place() {
        struct FailsAsItGoes;

        impl Drop for FailsAsItGoes {
            fn drop(&mut self) {
                panic!("Bench press at John Doe's");
            }
        }

        let entry = Entry::new();
        let line = line!() - 5;
        let failed: Result<(), Report> = entry.run(CallName::new("gym.finish"), || {
            let _held = FailsAsItGoes;
        });

        let report = failed.unwrap_err();
        assert_eq!(report.call().as_str(), "gym.finish");
        assert_eq!(panicked_at(&report), Some((file!(), line)));
    }

    #[test]
    fn a_call_made_as_another_one_unwinds_fails_by_itself_and_both_answer_their_places() {
        struct CallsAsItGoes<'c> {
            entry: &'c Entry,
            told: &'c RefCell<Option<Report>>,
        }

        impl Drop for CallsAsItGoes<'_> {
            fn drop(&mut self) {
                let failed: Result<(), Report> =
                    self.entry.run(CallName::new("gym.log_set"), || panic!("Squat"));
                *self.told.borrow_mut() = failed.err();
            }
        }

        let entry = Entry::new();
        let told = RefCell::new(None);
        let line = line!() + 6;
        let failed: Result<(), Report> = entry.run(CallName::new("gym.finish"), || {
            let _held = CallsAsItGoes {
                entry: &entry,
                told: &told,
            };
            panic!("Bench press at John Doe's");
        });

        let inner = told.into_inner().unwrap();
        assert_eq!(inner.call().as_str(), "gym.log_set");
        assert_eq!(panicked_at(&inner), Some((file!(), line - 13)));

        let outer = failed.unwrap_err();
        assert_eq!(outer.call().as_str(), "gym.finish");
        assert_eq!(panicked_at(&outer), Some((file!(), line)));
    }

    #[test]
    fn the_call_after_a_failed_one_answers_as_if_nothing_had_happened() {
        let entry = Entry::new();
        let failed: Result<u32, Report> = entry.run(CallName::new("journal.save"), || {
            let days: Vec<u32> = Vec::new();
            days[0]
        });
        let answered = entry.run(CallName::new("journal.save"), || 100);

        assert!(failed.is_err());
        assert_eq!(answered, Ok(100));
    }
}

use std::hint::black_box;
use std::time::Instant;

use uniffi::{Lift, Lower, LowerReturn, RustBuffer};

use crate::UniFfiTag;
use crate::gym::*;
use crate::testing::Folder;
use crate::workout::{RackSetIn, WorkoutEditIn, WorkoutStateOut};

// The one function whose instructions are counted: what stands around a call is not.
#[unsafe(no_mangle)]
#[inline(never)]
fn counted_calls(call: &mut dyn FnMut()) {
    for _ in 0..4 {
        call();
    }
}

fn measured(rounds: u32, mut call: impl FnMut()) -> Vec<f64> {
    call();
    if std::env::var_os("COUNTED").is_some() {
        counted_calls(&mut call);
        return Vec::new();
    }

    let batches = (0..15).map(|_| {
        let started = Instant::now();
        for _ in 0..rounds {
            call();
        }
        started.elapsed().as_secs_f64() * 1e6 / f64::from(rounds)
    });
    batches.collect()
}

fn told<T>(name: &str, rounds: u32, mut read: impl FnMut() -> T)
where
    T: LowerReturn<UniFfiTag, ReturnType = RustBuffer>,
{
    let mut bytes = 0;
    let whole = measured(rounds, || {
        let Ok(buffer) = T::lower_return(read()) else { panic!("{name} failed") };
        bytes = black_box(&buffer).len();
        buffer.destroy();
    });
    let reading = measured(rounds, || drop(black_box(read())));
    println!("\nCASE|{name}|{bytes}|{whole:?}|{reading:?}");
}

fn passed(text: &str) -> String {
    let buffer = <String as Lower<UniFfiTag>>::lower(text.to_owned());
    <String as Lift<UniFfiTag>>::try_lift(buffer).unwrap()
}

#[test]
#[ignore = "it measures"]
fn what_the_largest_answers_cost_is_told() {
    let folder = Folder::new("lowering");
    let device = folder.device();

    let words = "Synthetic words of a long page. ".repeat(1500);
    let mut before = String::new();
    let mut turn = 0;
    let mut save = |day: &str, words: &str, before: &str| {
        let room = device.journal().room.unwrap();
        device.save_page(room, passed(day), passed(words), passed(before))
    };
    for day in 1..=28 {
        save(&format!("2026-02-{day:02}"), &words[..3200], "");
    }
    let short = &words[..3200];
    told("K Journal, a page of 3 KB typed", 3, || {
        turn += 1;
        let typed = format!("{short}{turn}");
        let answer = save("2026-03-01", &typed, &before);
        before = typed;
        answer
    });
    let gym = || device.gym().gym.unwrap();
    let begin = |sets: u32| {
        device.start_workout(gym(), None);
        let WorkoutStateOut::Open { rack } = gym().workout().unwrap() else { panic!("none open") };
        for movement in ["bench-press", "barbell-row"] {
            let add = WorkoutEditIn::Add { movement: movement.to_owned() };
            device.edit_workout(gym(), rack.workout.clone(), add, None);
            for number in 1..=sets {
                let set = RackSetIn { movement: movement.to_owned(), number, load_kg: 60.0, reps: 5 };
                assert_eq!(
                    device.log_set(gym(), rack.workout.clone(), set, false).end,
                    GymEndOut::Done
                );
            }
        }
        rack.workout
    };
    for _ in 0..60 {
        let workout = begin(4);
        device.finish_workout(gym(), workout);
    }
    let history = device.history(gym(), "Europe/Berlin".to_owned()).history.unwrap();
    told("Log, a page", 20, || history.log(1));
    told("Log, three pages", 10, || history.log(3));
    let workout = begin(5);
    let mut number = 5;
    told("K Gym, a set logged and shown", 1, || {
        number += 1;
        let set = RackSetIn { movement: passed("bench-press"), number, load_kg: 60.0, reps: 5 };
        device.log_set(gym(), passed(&workout), set, false);
        gym().workout()
    });
}

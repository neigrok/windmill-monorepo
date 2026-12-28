use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use uniffi::{Lift, Lower, LowerReturn, RustBuffer};

use crate::UniFfiTag;
use crate::graph::*;
use crate::gym::*;
use crate::gym_coach::*;
use crate::roadmap::*;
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

    let list = || device.roadmaps().roadmaps.unwrap();
    let lines: String = (1..5000)
        .map(|step| match step % 4 {
            1 => format!("- Task {step}\n"),
            _ => format!("  - Task {step} of a big plan\n"),
        })
        .collect();
    let plan = read_plan(format!("# Big roadmap\n\n{lines}")).unwrap();
    let RoadmapEndOut::Done { made: MadeOut::Roadmap { id } } = device.mint_roadmap_id(list()).end
    else {
        panic!("no id")
    };
    device.create_roadmap(list(), id.clone(), plan, String::new());
    let AskedRoadmapOut::Open { roadmap } = device.open_roadmap(id).roadmap else {
        panic!("not open")
    };
    let query = |words: &str| BoardQueryIn {
        order: BoardOrderIn::Nearest,
        hues: Vec::new(),
        words: words.to_owned(),
        branch: None,
        is_done_expanded: true,
        revealed: None,
    };
    let board = roadmap.board(query("")).unwrap();
    told("F Board, a window of 40", 200, || board.window(BoardColumnName::Locked, 0, 40));
    told("Board, a window of 1000", 10, || board.window(BoardColumnName::Locked, 0, 1000));
    told("K Board searched, and its window of 40", 1, || {
        let found = roadmap.board(query(&passed("task 12"))).unwrap();
        found.window(BoardColumnName::Locked, 0, 40)
    });

    let graph = Arc::new(device.roadmap_graph(roadmap.clone(), None).graph.unwrap());
    told("Graph's seats, 5000 steps", 10, || graph.seats());
    told("Graph's states", 100, || graph.states());
    told("Graph's hues", 100, || graph.hues());
    told("Graph's steps, all 5000", 1, || graph.steps((0..5000).collect()));
    let mut wrapping = graph.wrap_names(NameSizeIn { line: 14.0, widest: 120.0 }, None).unwrap();
    told("Graph, the words to be measured", 5, || wrapping.asked());
    while wrapping.names().is_none() {
        let widths = wrapping.asked().iter().map(|text| text.len() as f64 * 6.0).collect();
        wrapping = wrapping.told(widths).unwrap().unwrap();
    }
    let names = wrapping.names().unwrap();
    let canvas = || GraphCanvasIn {
        width: 412.0,
        height: 915.0,
        top: 100.0,
        right: 0.0,
        bottom: 100.0,
        left: 0.0,
        disc: 48.0,
    };
    let framing = graph.framing(canvas()).unwrap();
    let seats = graph.seats().unwrap().seats;
    let across = |at: usize| f64::from_le_bytes(seats[at * 8..at * 8 + 8].try_into().unwrap());
    let mut now = 0;
    let mut last = None;
    told("F Graph, a frame's names placed", 2, || {
        now += 16;
        let camera = GraphCamera {
            x: across(400) + (now % 640) as f64 / 8.0,
            y: across(401),
            zoom: framing.readable,
        };
        let moment = GraphMomentIn { canvas: canvas(), camera, now, selected: None, additions: Vec::new() };
        let placed = graph.place_names(names.clone(), moment, last.take()).unwrap();
        let shown = placed.names();
        last = Some(placed);
        shown
    });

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
    save("2026-03-02", &words, "");
    let room = device.journal().room.unwrap();
    told("Journal, a page of 48 KB", 100, || room.page(passed("2026-03-02")));
    let earlier = room.earlier("2026-03-01".to_owned()).unwrap().unwrap();
    told("Journal, a month of 28 pages", 50, || earlier.window(0, 28));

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
    told("Record of a movement", 10, || {
        history.record("bench-press".to_owned(), crate::history::ChartWindowIn::All)
    });

    let workout = begin(5);
    let held = gym();
    told("Gym, the open workout", 100, || held.workout());
    let mut number = 5;
    told("K Gym, a set logged and shown", 1, || {
        number += 1;
        let set = RackSetIn { movement: passed("bench-press"), number, load_kg: 60.0, reps: 5 };
        device.log_set(gym(), passed(&workout), set, false);
        gym().workout()
    });
    told("K Gym, movements searched", 50, || held.movements(passed("press")));
    told("Gym, all the movements", 20, || held.movements(String::new()));
    told("Gym, 20 routines of 12 lines", 20, || {
        let line = || PlanLine {
            movement: "bench-press".to_owned(),
            sets: Some((0..5).map(|_| PlanSet { reps: Some(5), load_kg: Some(60.0) }).collect()),
            rest_seconds: Some(90),
        };
        let routine = |at: usize| RoutineOut {
            id: format!("rt_{at:012}"),
            name: format!("Routine {at}"),
            lines: (0..12).map(|_| line()).collect(),
        };
        (0..20).map(routine).collect::<Vec<_>>()
    });

    told("F Coach, a window of 40 messages", 50, || {
        let message = |at: usize| match at % 2 {
            0 => GymMessageOut::Question {
                id: format!("msg_{at:012}"),
                text: "How did my bench press go this month?".to_owned(),
                pictures: Vec::new(),
                at_ms: 1_000,
            },
            _ => GymMessageOut::Answer {
                id: format!("msg_{at:012}"),
                text: words[..1200].to_owned(),
                at_ms: 1_000,
                standing: GymAnswerStanding::Whole,
                read: None,
                made: Vec::new(),
                needs_account: false,
            },
        };
        (0..40).map(message).collect::<Vec<_>>()
    });
}

use std::collections::BTreeSet;
use std::rc::Rc;

use device_journal::talk::pause_rule::Energy;
use device_journal::talk::step::{SentFrame, TakeInput, TakeOrder, TakeStep};
use device_journal::talk::takes::Takes;
use device_kit::day::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, ObjectBuilder};

use crate::passage_witness::PassageWitness;
use crate::phone::StoryPhone;
use crate::story::{Happening, Story, StoryStep, Told};

// A story as it is played, with what its last step gave.
struct StoryRun {
    phone: StoryPhone,
    witness: PassageWitness,
    given: Json,
}

impl StoryRun {
    fn new(story: &Story, registry: &Rc<Registry>) -> StoryRun {
        StoryRun {
            phone: StoryPhone::new(story, registry),
            witness: PassageWitness::default(),
            given: Json::Null,
        }
    }

    // Plays a step, and names what of it is not as the story tells it.
    fn play(&mut self, step: &StoryStep) -> Vec<String> {
        let Some(input) = self.phone.happen(&step.happening) else {
            self.given = self.unmoved();
            return self.differing(&step.out);
        };
        let is_checked = matches!(input, TakeInput::Checked { .. });
        if matches!(input, TakeInput::Unsaved) {
            self.witness.see_unsaved(&self.phone);
        }

        let pressed_before = self.phone.pressed_at();
        let stepped = self.phone.step(input, step.at);
        self.witness.begin_step();
        for save in stepped.saves() {
            self.phone.save(save);
            self.witness.see_save(save, &self.phone);
        }
        self.witness.end_step(&self.phone);

        let opens_first = self.phone.has_opened_first(&stepped);
        if self.phone.pressed_at() != pressed_before || (is_checked && opens_first) {
            self.witness.see_begun(opens_first, &self.phone);
        }

        self.given = StoryRun::told(&stepped, &self.phone);
        let mut differing = self.differing(&step.out);
        if !self.witness.agrees_with(&stepped, &self.phone) {
            differing.push("the passage".to_owned());
        }
        differing
    }

    fn differing(&self, out: &Json) -> Vec<String> {
        let members = out.as_object().unwrap().members().iter();
        let differing = members.filter(|(name, value)| self.given.get(name) != Some(value));

        differing.map(|(name, _)| name.to_string()).collect()
    }

    // Another hand wrote the page: of what the step before gave the page that is saved is another one, and nothing is asked for.
    fn unmoved(&self) -> Json {
        let none = Json::Array(Box::new([]));
        let given = self.given.as_object().unwrap();
        let given = given.with_member("do", none.clone()).with_member("send", none);

        Json::Object(given.with_member("saved", self.phone.page.clone()))
    }

    // All that a step gives, as the stories write it.
    fn told(step: &TakeStep, phone: &StoryPhone) -> Json {
        let page = step.page().map(|page| {
            let unsettled = page.unsettled().iter().map(|range| Told::range(*range));
            ObjectBuilder::new()
                .str("text", page.text().as_str())
                .json("unsettled", Json::Array(unsettled.collect()))
                .object()
        });
        let orders = step.orders().iter().map(Told::order);
        let sent = step.sent().iter().map(Told::sent);
        let wake_at = step.wake_at().map(|at| Told::integer(at.millis()));

        ObjectBuilder::new()
            .str_or_null("phase", step.phase().map(Told::phase))
            .json("do", Json::Array(orders.collect()))
            .json("send", Json::Array(sent.collect()))
            .json("page", page.unwrap_or(Json::Null))
            .json("saved", phone.page.clone())
            .json("mark", phone.mark.clone())
            .json("wakeAt", wake_at.unwrap_or(Json::Null))
            .object()
    }
}

#[test]
fn a_take_goes_as_every_shared_story_says() {
    let registry = StoryPhone::registry();
    let stories = Story::all();
    let mut wrong = Vec::new();
    let mut steps = 0;

    for story in &stories {
        let mut run = StoryRun::new(story, &registry);

        for (number, step) in (1..).zip(story.steps()) {
            steps += 1;
            let differing = run.play(&step);
            if !differing.is_empty() {
                wrong.push(format!(
                    "{} step {number}: {}",
                    story.name(),
                    differing.join(", ")
                ));
            }
        }

        let takes = &run.phone.takes;
        let ended = Told::end(takes.take().and_then(|take| take.ended()));
        let recovered = takes.recovery().and_then(|recovery| recovery.ended());
        let recovered = Told::recovered(recovered);
        if ended != *story.end() || recovered != *story.recovered() {
            wrong.push(format!("{}: how it ended", story.name()));
        }
        if !run.phone.has_made_its_calls() {
            wrong.push(format!("{}: the calls it made", story.name()));
        }
    }

    assert_eq!(wrong, Vec::<String>::new());
    assert_eq!((stories.len(), steps), (180, 1_223));
}

// The ways a take stops listening that a person or the phone brings about at any instant.
#[derive(Clone, Copy, Debug)]
enum Stop {
    // Home, the lock, or another app in front.
    LeftFront,
    // The person's own, and the room's when it is left.
    End,
    // A call that rings, or another app that listens.
    MicrophoneTaken,
    CaptureFailed,
    // The app is ended, and opened again later.
    Killed,
}

impl Stop {
    const ALL: [Stop; 5] = [
        Stop::LeftFront,
        Stop::End,
        Stop::MicrophoneTaken,
        Stop::CaptureFailed,
        Stop::Killed,
    ];

    // Whether a frame that was captured before it may still be sent: the person's last words are, but not from a phone that was left.
    fn lets_go_out(self) -> bool {
        match self {
            Stop::LeftFront | Stop::Killed => false,
            Stop::End | Stop::MicrophoneTaken | Stop::CaptureFailed => true,
        }
    }
}

// A phone whose microphone and connection are watched, by a take's orders alone.
struct WatchedPhone {
    phone: StoryPhone,
    is_microphone_open: bool,
    captured: u64,
}

impl WatchedPhone {
    // Answers the last frame that was sent, by its number in the take.
    fn play(&mut self, happening: &Happening, at: EpochMillis) -> Option<u64> {
        let input = self.phone.happen(happening)?;
        if self.is_microphone_open {
            self.captured += happening.frames();
        }

        let stepped = self.phone.step(input, at);
        for save in stepped.saves() {
            self.phone.save(save);
        }
        for order in stepped.orders() {
            match order {
                TakeOrder::OpenMicrophone => self.is_microphone_open = true,
                TakeOrder::CloseMicrophone => self.is_microphone_open = false,
                TakeOrder::CloseDoor(_) | TakeOrder::OpenDoor(_) | TakeOrder::ReadResult(_) => {}
            }
        }

        let sent = stepped.sent().iter().filter_map(|frame| match frame {
            SentFrame::Audio { last, .. } => Some(*last),
            SentFrame::Commit | SentFrame::End => None,
        });
        sent.max()
    }

    fn stop(&mut self, stop: Stop, at: EpochMillis) -> Option<u64> {
        let input = match stop {
            Stop::LeftFront => TakeInput::LeftFront,
            Stop::End => TakeInput::End,
            Stop::MicrophoneTaken => TakeInput::MicrophoneTaken,
            Stop::CaptureFailed => TakeInput::CaptureFailed,
            Stop::Killed => {
                self.phone.takes = Takes::default();
                self.is_microphone_open = false;
                TakeInput::Recover
            }
        };

        self.play(&Happening::Input(input), at)
    }
}

// INV-3, at every step of every story: from the stop on the microphone is closed and stays closed, and nothing captured later is sent. A phone that was left sends nothing captured before it either.
#[test]
fn once_a_take_is_stopped_nothing_listens_and_no_sound_goes_out() {
    let registry = StoryPhone::registry();
    let speech = || Happening::Input(TakeInput::Frames(vec![Energy::new(1_000_000); 3]));
    let mut wrong = Vec::new();
    let mut stopped_while_listening = 0;

    for story in Story::all() {
        let steps = story.steps();

        for (last, stop) in (0..steps.len()).flat_map(|last| Stop::ALL.map(|stop| (last, stop))) {
            let mut phone = WatchedPhone {
                phone: StoryPhone::new(&story, &registry),
                is_microphone_open: false,
                captured: 0,
            };
            for step in &steps[..=last] {
                phone.play(&step.happening, step.at);
            }
            stopped_while_listening += usize::from(phone.is_microphone_open);

            let stopped_at = steps[last].ends_at();
            let captured = phone.captured;
            let mut sent = vec![phone.stop(stop, stopped_at)];
            let mut is_open = phone.is_microphone_open;

            let after = steps[last + 1..].iter().filter(|step| step.at >= stopped_at);
            for step in after.take_while(|step| !step.happening.is_press()) {
                sent.push(phone.play(&step.happening, step.at));
                sent.push(phone.play(&speech(), step.at));
                is_open = is_open || phone.is_microphone_open;
            }

            let goes_out = |frame: &u64| !stop.lets_go_out() || *frame > captured;
            if is_open || sent.iter().flatten().any(goes_out) {
                wrong.push(format!("{} after step {last}: {stop:?}", story.name()));
            }
        }
    }

    assert_eq!(wrong, Vec::<String>::new());
    assert!(stopped_while_listening > 1_000);
}

// INV-4: whoever prints a take, what came to it or what it asks for learns lengths and counts alone. A digest would tell a short page to whoever guesses it.
#[test]
fn no_word_no_level_no_digest_and_no_name_of_a_call_is_printed() {
    let registry = StoryPhone::registry();
    let mut printed = String::new();
    let mut calls = Vec::new();
    let mut digests = BTreeSet::new();

    for story in Story::all() {
        let mut phone = StoryPhone::new(&story, &registry);
        calls.extend(story.calls());

        for step in story.steps() {
            let Some(input) = phone.happen(&step.happening) else {
                continue;
            };
            printed.push_str(&format!("{input:?}"));

            let stepped = phone.step(input, step.at);
            for save in stepped.saves() {
                phone.save(save);
            }
            printed.push_str(&format!("{stepped:?}{:?}", phone.takes));
            if let Some(digest) = phone.mark.get("pageDigest").and_then(Json::as_str) {
                let number = u64::from_str_radix(digest, 16).unwrap();
                digests.extend([digest.to_owned(), number.to_string()]);
            }
        }
    }

    for secret in ["Up early", "Walked", "river", "Cold", "aaaaaa", "(1000000)"] {
        assert!(!printed.contains(secret), "{secret} is printed");
    }
    assert!(calls.iter().all(|call| !printed.contains(call.as_str())));
    assert!(digests.iter().all(|digest| !printed.contains(digest.as_str())));
    assert!(printed.contains("Words(20 bytes)"));
}

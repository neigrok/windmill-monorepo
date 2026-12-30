use std::mem;

use device_account::event_queue::{Event, EventValue};
use device_journal::talk::recovery::RecoveryCause;
use device_journal::talk::take::{EndCause, TakeEnd};
use device_kit::day::EpochMillis;

use crate::talk::orders::MicrophoneStop;
use crate::talk::refusal::TalkRefusal;

// How a finger made a take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Touch {
    #[default]
    Tap,
    // Its lift ends the take.
    Hold,
    Lock,
}

// What a take did while it ran, for our figures.
#[derive(Debug, Default)]
struct TakeFigures {
    touch: Touch,
    is_quick: bool,
    // By the clock that counts sleep.
    touched_at: u64,
    has_started: bool,
    // From its press until its microphone closed last.
    listened_ms: Option<i64>,
    stop: Option<MicrophoneStop>,
    bridged_by: Vec<&'static str>,
    unread_pages: u32,
}

#[derive(Debug, Default)]
struct RecoveryFigures {
    sessions: usize,
    gone: u32,
    written: u32,
}

// What Talk tells of itself, without a word that anybody said. It waits here until it is recorded.
#[derive(Debug, Default)]
pub struct TalkFigures {
    take: TakeFigures,
    // There until its end is told, once.
    recovery: Option<RecoveryFigures>,
    has_recovered: bool,
    waits_told: Vec<&'static str>,
    events: Vec<Event>,
}

impl TalkFigures {
    // Of a wait in milliseconds, or of a take in seconds: the last of each, and the name it goes by.
    const WAITS: [(u64, &'static str); 5] = [
        (500, "0-0.5"),
        (1_000, "0.5-1"),
        (2_000, "1-2"),
        (5_000, "2-5"),
        (10_000, "5-10"),
    ];
    const LENGTHS: [(i64, &'static str); 5] = [
        (10, "0-10"),
        (30, "11-30"),
        (60, "31-60"),
        (120, "61-120"),
        (300, "121-300"),
    ];
    const BRIDGES: [&'static str; 3] = ["bridge_1", "bridge_2", "bridge_3"];

    pub fn press(&mut self, now: u64) {
        self.take = TakeFigures {
            touched_at: now,
            ..TakeFigures::default()
        };
    }

    pub fn listen_at_once(&mut self) {
        self.take.is_quick = true;
    }

    pub fn hold(&mut self, touch: Touch) {
        self.take.touch = touch;
    }

    pub fn stop_microphone(&mut self, stop: MicrophoneStop) {
        self.take.stop = Some(stop);
    }

    pub fn close_microphone(&mut self, pressed_at: EpochMillis, at: EpochMillis) {
        self.take.listened_ms = Some(at.millis() - pressed_at.millis());
    }

    pub fn miss_page(&mut self) {
        self.take.unread_pages += 1;
    }

    pub fn bridge(&mut self, cause: &'static str) {
        self.take.bridged_by.push(cause);
    }

    fn opening(&self) -> EventValue {
        EventValue::Label(if self.take.is_quick { "quick" } else { "slow" })
    }

    pub fn cancel(&mut self) {
        self.tell(
            "journal_talk_cancelled",
            vec![("step", EventValue::Label("checking"))],
        );
    }

    pub fn refuse(&mut self, why: TalkRefusal, code: Option<&'static str>, phase: &'static str) {
        let mut told = vec![
            ("reason", EventValue::Label(why.name())),
            ("phase", EventValue::Label(phase)),
            ("open", self.opening()),
        ];
        told.extend(code.map(|code| ("code", EventValue::Label(code))));

        self.tell("journal_talk_refused", told);
    }

    // Once a take, as its first session says that it listens.
    pub fn start(&mut self, now: u64) {
        if mem::replace(&mut self.take.has_started, true) {
            return;
        }

        let waited = now.saturating_sub(self.take.touched_at);
        let bucket = TalkFigures::WAITS.into_iter().find(|(last, _)| waited <= *last);
        let wait = bucket.map_or("10+", |(_, name)| name);
        self.tell(
            "journal_talk_started",
            vec![("open", self.opening()), ("wait", EventValue::Label(wait))],
        );
    }

    pub fn end(&mut self, end: TakeEnd) {
        let cause = match end.cause() {
            EndCause::Person => "person",
            EndCause::Limit => "limit",
            EndCause::DayEnd => "dayEnd",
            EndCause::LeftFront => "background",
            EndCause::Microphone => "microphone",
            EndCause::Capture => "capture",
            EndCause::PageFull => "pageFull",
            EndCause::Refused => "refused",
            EndCause::Service => "service",
            EndCause::Bridge => "bridge",
            EndCause::Defect => "defect",
        };
        let mut told = self.ended(cause, end.bridges());
        told.push(("turns", EventValue::count(end.turns())));
        told.push(("commits", EventValue::count(end.commits())));
        told.extend(end.code().map(|code| ("code", EventValue::Label(code.code()))));

        let stop = self.take.stop.filter(|_| end.cause() == EndCause::Microphone);
        told.extend(stop.and_then(|stop| match stop {
            MicrophoneStop::Taken => Some(("microphone", EventValue::Label("taken"))),
            MicrophoneStop::Gone => Some(("microphone", EventValue::Label("gone"))),
            MicrophoneStop::Failed => None,
        }));
        self.tell("journal_talk_ended", told);
    }

    // The phone went to somebody else before the take had ended.
    pub fn end_with_seat(&mut self) {
        let told = self.ended("seat", self.take.bridged_by.len());

        self.tell("journal_talk_ended", told);
    }

    fn ended(&self, cause: &'static str, bridges: usize) -> Vec<(&'static str, EventValue)> {
        let touch = match self.take.touch {
            Touch::Tap => "tap",
            Touch::Hold => "hold",
            Touch::Lock => "lock",
        };
        let mut told = vec![
            ("pressed", EventValue::Label(touch)),
            ("open", self.opening()),
            ("cause", EventValue::Label(cause)),
            ("bridges", EventValue::count(bridges)),
            ("reads_failed", EventValue::Number(self.take.unread_pages)),
        ];

        let length = self.take.listened_ms.map(|listened| {
            let bucket =
                TalkFigures::LENGTHS.into_iter().find(|(last, _)| listened / 1_000 <= *last);
            (
                "seconds",
                EventValue::Label(bucket.map_or("301-600", |(_, name)| name)),
            )
        });
        told.extend(length);
        let bridged_by = TalkFigures::BRIDGES.into_iter().zip(&self.take.bridged_by);
        told.extend(bridged_by.map(|(bridge, cause)| (bridge, EventValue::Label(cause))));
        told
    }

    // Why a mark still stands, once for each reason and only until something was recovered.
    pub fn wait_to_recover(&mut self, reason: &'static str) {
        if self.has_recovered || self.waits_told.contains(&reason) {
            return;
        }

        self.waits_told.push(reason);
        self.tell(
            "journal_talk_recovery_waiting",
            vec![("reason", EventValue::Label(reason))],
        );
    }

    pub fn begin_recovery(&mut self, sessions: usize) {
        self.has_recovered = true;
        self.recovery = Some(RecoveryFigures {
            sessions,
            ..RecoveryFigures::default()
        });
    }

    pub fn miss_words(&mut self) {
        if let Some(recovery) = &mut self.recovery {
            recovery.gone += 1;
        }
    }

    pub fn write_recovered(&mut self) {
        if let Some(recovery) = &mut self.recovery {
            recovery.written += 1;
        }
    }

    // `answered` are the sessions whose words came.
    pub fn end_recovery(&mut self, cause: RecoveryCause, answered: usize) {
        let cause = match cause {
            RecoveryCause::Recovered => "recovered",
            RecoveryCause::Dropped => "dropped",
            RecoveryCause::Press => "press",
            RecoveryCause::Undo => "undo",
        };

        self.tell_recovered(cause, answered);
    }

    pub fn end_recovery_with_seat(&mut self, answered: usize) {
        self.tell_recovered("seat", answered);
    }

    fn tell_recovered(&mut self, cause: &'static str, answered: usize) {
        let Some(recovery) = self.recovery.take() else {
            return;
        };

        let told = vec![
            ("cause", EventValue::Label(cause)),
            ("sessions", EventValue::count(recovery.sessions)),
            ("answered", EventValue::count(answered)),
            ("gone", EventValue::Number(recovery.gone)),
            ("written", EventValue::Number(recovery.written)),
        ];

        self.tell("journal_talk_recovered", told);
    }

    // The live door did not open, and said so by its status alone.
    pub fn miss_door(&mut self, status: u16, took_ms: u64) {
        let took = u32::try_from(took_ms).unwrap_or(u32::MAX);

        self.tell(
            "api_request_failed",
            vec![
                ("method", EventValue::Label("GET")),
                ("route", EventValue::Label("/v1/calls")),
                ("operation", EventValue::Label("ai_live")),
                ("failure_kind", EventValue::Label("http")),
                ("duration_ms", EventValue::Number(took)),
                ("status", EventValue::Number(status.into())),
            ],
        );
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.events)
    }

    fn tell(&mut self, name: &'static str, properties: Vec<(&'static str, EventValue)>) {
        self.events.push(Event::new(name, properties));
    }
}

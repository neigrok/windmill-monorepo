use product_journal::clock::EpochMillis;

// Why a call of a derivation brought no result, in the AI service's words, the platform's or the embedder's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    Declined,
    // The page's own: an answer cut short, rejected, too large, invalid or not to be read.
    Unusable,
    ProviderFailed,
    EmbedderFailed,
    // The answer was made and paid for, and is held no more.
    ResultGone,
    SubjectExhausted,
    // Another of the account's calls holds its slot, or it asked too often.
    AccountBusy,
    // The service refuses everyone, or was not reached.
    ServiceUnavailable,
    // The call reached the service and was never answered, so it may have been paid for.
    NoAnswer,
    // Met once it is signed for again and asked anew. Met twice it is a refused pass.
    PassExpired,
    PassRefused,
    Unexpected,
    // The platform signs no pass: the person said no to Echoes, or nothing yet.
    EchoesOff,
    // The platform knows no such account now, which one in its grace is too. It may be revived, so its answer stands.
    AccountGone,
    // The service was told to stop, so the call was not made.
    Stopping,
}

// How a refusal is told to Sentry, where each name has its own history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Report {
    Derivation,
    PassRefused,
    UnexpectedAnswer,
}

impl Report {
    pub fn name(self) -> &'static str {
        match self {
            Report::Derivation => "journal.echo.derive",
            Report::PassRefused => "journal.echo.pass_refused",
            Report::UnexpectedAnswer => "journal.echo.unexpected_answer",
        }
    }
}

impl Refusal {
    // As a line names it.
    pub fn code(self) -> &'static str {
        match self {
            Refusal::Declined => "declined",
            Refusal::Unusable => "unusable",
            Refusal::ProviderFailed => "provider_failed",
            Refusal::EmbedderFailed => "embedder_failed",
            Refusal::ResultGone => "result_gone",
            Refusal::SubjectExhausted => "subject_exhausted",
            Refusal::AccountBusy => "account_busy",
            Refusal::ServiceUnavailable => "service_unavailable",
            Refusal::NoAnswer => "no_answer",
            Refusal::PassExpired => "pass_expired",
            Refusal::PassRefused => "pass_refused",
            Refusal::Unexpected => "unexpected",
            Refusal::EchoesOff => "echoes_off",
            Refusal::AccountGone => "account_gone",
            Refusal::Stopping => "stopping",
        }
    }

    // Whether the call was made and may have been paid for. One that was not is no judgement and no cut.
    pub fn is_charged(self) -> bool {
        match self {
            Refusal::Declined
            | Refusal::Unusable
            | Refusal::ProviderFailed
            | Refusal::EmbedderFailed
            | Refusal::ResultGone
            | Refusal::NoAnswer => true,
            Refusal::SubjectExhausted
            | Refusal::AccountBusy
            | Refusal::ServiceUnavailable
            | Refusal::PassExpired
            | Refusal::PassRefused
            | Refusal::Unexpected
            | Refusal::EchoesOff
            | Refusal::AccountGone
            | Refusal::Stopping => false,
        }
    }

    // Whether the next page would meet it too.
    pub fn pauses_worker(self) -> bool {
        match self {
            Refusal::ProviderFailed
            | Refusal::EmbedderFailed
            | Refusal::ServiceUnavailable
            | Refusal::NoAnswer
            | Refusal::PassExpired
            | Refusal::PassRefused
            | Refusal::Unexpected => true,
            Refusal::Declined
            | Refusal::Unusable
            | Refusal::ResultGone
            | Refusal::SubjectExhausted
            | Refusal::AccountBusy
            | Refusal::EchoesOff
            | Refusal::AccountGone
            | Refusal::Stopping => false,
        }
    }

    pub fn report(self) -> Option<Report> {
        match self {
            Refusal::Unusable | Refusal::ProviderFailed | Refusal::EmbedderFailed => {
                Some(Report::Derivation)
            }
            Refusal::PassExpired | Refusal::PassRefused => Some(Report::PassRefused),
            Refusal::Unexpected => Some(Report::UnexpectedAnswer),
            Refusal::Declined
            | Refusal::ResultGone
            | Refusal::SubjectExhausted
            | Refusal::AccountBusy
            | Refusal::ServiceUnavailable
            | Refusal::NoAnswer
            | Refusal::EchoesOff
            | Refusal::AccountGone
            | Refusal::Stopping => None,
        }
    }
}

// How long the worker asks nothing for anyone: twice as long after each pause that did not help, until a call is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerPause {
    millis: u64,
    until: EpochMillis,
}

impl WorkerPause {
    pub const FIRST_MILLIS: u64 = 10 * 60 * 1_000;
    pub const LONGEST_MILLIS: u64 = 6 * 60 * 60 * 1_000;
    pub const NONE: WorkerPause = WorkerPause {
        millis: 0,
        until: EpochMillis::new(0),
    };

    pub fn until(self) -> EpochMillis {
        self.until
    }

    // Two calls that fail together are one failure: the later one meets the pause the first began.
    pub fn after(self, refusal: Refusal, now: EpochMillis) -> WorkerPause {
        if !refusal.pauses_worker() || now < self.until {
            return self;
        }

        let millis =
            (self.millis * 2).clamp(WorkerPause::FIRST_MILLIS, WorkerPause::LONGEST_MILLIS);

        WorkerPause {
            millis,
            until: now.plus_millis(millis),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_refusal() -> [Refusal; 15] {
        [
            Refusal::Declined,
            Refusal::Unusable,
            Refusal::ProviderFailed,
            Refusal::EmbedderFailed,
            Refusal::ResultGone,
            Refusal::SubjectExhausted,
            Refusal::AccountBusy,
            Refusal::ServiceUnavailable,
            Refusal::NoAnswer,
            Refusal::PassExpired,
            Refusal::PassRefused,
            Refusal::Unexpected,
            Refusal::EchoesOff,
            Refusal::AccountGone,
            Refusal::Stopping,
        ]
    }

    #[test]
    fn a_call_the_model_never_saw_is_not_charged() {
        let charged: Vec<Refusal> =
            every_refusal().into_iter().filter(|refusal| refusal.is_charged()).collect();

        assert_eq!(
            charged,
            [
                Refusal::Declined,
                Refusal::Unusable,
                Refusal::ProviderFailed,
                Refusal::EmbedderFailed,
                Refusal::ResultGone,
                Refusal::NoAnswer,
            ]
        );
    }

    #[test]
    fn a_refusal_is_told_where_someone_has_to_act_on_it() {
        let told: Vec<(Refusal, Report)> = every_refusal()
            .into_iter()
            .filter_map(|refusal| Some((refusal, refusal.report()?)))
            .collect();

        assert_eq!(
            told,
            [
                (Refusal::Unusable, Report::Derivation),
                (Refusal::ProviderFailed, Report::Derivation),
                (Refusal::EmbedderFailed, Report::Derivation),
                (Refusal::PassExpired, Report::PassRefused),
                (Refusal::PassRefused, Report::PassRefused),
                (Refusal::Unexpected, Report::UnexpectedAnswer),
            ]
        );
    }

    #[test]
    fn a_refusal_the_next_page_would_meet_too_pauses_the_worker() {
        let now = EpochMillis::new(1_000);

        let pausing: Vec<Refusal> = every_refusal()
            .into_iter()
            .filter(|refusal| WorkerPause::NONE.after(*refusal, now) != WorkerPause::NONE)
            .collect();

        assert_eq!(
            pausing,
            [
                Refusal::ProviderFailed,
                Refusal::EmbedderFailed,
                Refusal::ServiceUnavailable,
                Refusal::NoAnswer,
                Refusal::PassExpired,
                Refusal::PassRefused,
                Refusal::Unexpected,
            ]
        );
    }

    #[test]
    fn a_pause_doubles_from_ten_minutes_to_six_hours() {
        let mut pause = WorkerPause::NONE;
        let mut minutes = Vec::new();

        for _ in 0..8 {
            let now = pause.until();
            pause = pause.after(Refusal::NoAnswer, now);
            minutes.push((pause.until().millis() - now.millis()) / 60_000);
        }

        assert_eq!(minutes, [10, 20, 40, 80, 160, 320, 360, 360]);
    }

    #[test]
    fn two_calls_that_fail_together_pause_the_worker_once() {
        let paused = WorkerPause::NONE.after(Refusal::NoAnswer, EpochMillis::new(0));

        let last_moment = EpochMillis::new(WorkerPause::FIRST_MILLIS - 1);
        assert_eq!(paused.after(Refusal::NoAnswer, last_moment), paused);
        assert_eq!(paused.after(Refusal::Unusable, paused.until()), paused);
    }
}

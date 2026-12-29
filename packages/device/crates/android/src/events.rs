use std::sync::Arc;

use device_account::event_queue::{Event, EventBatch, EventSeat, EventSource, EventValue};

use crate::device::Device;
use crate::sync::LaneIo;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // Keeps what happened until it is sent.
    pub fn record(&self, event: AppEvent, build: AppBuild) -> TurnOut {
        let source = EventSource::new(
            &build.version,
            &build.build,
            &build.release,
            &build.environment,
        );

        TurnOut::from(&self.0.record(&Event::from(event), &source))
    }

    // The batch to post now, or none until more happens or time goes by.
    pub fn next_events(&self) -> NextEventsOut {
        let (batch, turn) = self.0.next_events();

        NextEventsOut {
            batch: batch.map(|batch| Arc::new(WaitingEvents(batch))),
            turn: TurnOut::from(&turn),
        }
    }

    // What the service answered to a batch, or none of either where no answer came.
    pub fn hear_events(
        &self,
        batch: &WaitingEvents,
        status: Option<u16>,
        body: Vec<u8>,
    ) -> TurnOut {
        let answer = status.map(|status| (status, body.as_slice()));

        TurnOut::from(&self.0.hear_events(&batch.0, answer))
    }
}

// The build of the app an event happened in.
#[derive(uniffi::Record)]
pub struct AppBuild {
    pub version: String,
    pub build: String,
    pub release: String,
    pub environment: String,
}

#[derive(uniffi::Record)]
#[uniffi(name = "NextEvents")]
pub struct NextEventsOut {
    pub batch: Option<Arc<WaitingEvents>>,
    pub turn: TurnOut,
}

// Events that wait for the service, as one request carries them.
#[derive(uniffi::Object)]
pub struct WaitingEvents(EventBatch);

#[uniffi::export]
impl WaitingEvents {
    // Whose credential the request carries, and none where it carries no credential at all.
    pub fn account(&self) -> Option<String> {
        match self.0.seat() {
            EventSeat::SignedOut => None,
            EventSeat::Person(account) => Some(account.as_str().to_owned()),
        }
    }

    pub fn body(&self) -> String {
        self.0.body().to_owned()
    }
}

// Everything the app tells of itself (docs/ANDROID_OBSERVABILITY.md). No property is a text, so nothing a person wrote can be told.
#[derive(uniffi::Enum)]
pub enum AppEvent {
    // What a start found of the account that was signed in.
    AuthRestore {
        outcome: RestoreOutcome,
    },
    AuthCodeRequested,
    AuthCodeSent {
        is_sent: bool,
    },
    AuthSignInStarted,
    AuthSignedIn {
        outcome: SignInOutcome,
    },
    // What became of what was made signed out in one room.
    RoomAdoptionAnswered {
        room: LaneIo,
        is_added: bool,
    },
    // One that is done goes unsaid: whatever its person told leaves with them.
    AuthSignOutRefused,
    ClientUpdateRequired {
        trigger: UpdateTrigger,
        step: UpdateStep,
    },
    FirstRunScreenViewed {
        screen: AccountScreen,
    },
    FirstRunChoice {
        screen: AccountScreen,
        action: AccountAction,
    },
    ApiRequestFailed {
        operation: ApiOperation,
        failure: ApiFailure,
        status: Option<u16>,
        duration_millis: u32,
    },
    // What a sign-in on a new phone brings back.
    SignInRestore {
        stage: RestoreStage,
    },
    ClientError {
        operation: ClientOperation,
    },
}

#[derive(uniffi::Enum)]
pub enum RestoreStage {
    Started,
    RoomOpened,
    Complete,
}

#[derive(uniffi::Enum)]
pub enum RestoreOutcome {
    Anonymous,
    SignedIn,
    Paused,
    Failed,
}

#[derive(uniffi::Enum)]
pub enum SignInOutcome {
    Ok,
    Failed,
    Cancelled,
}

#[derive(uniffi::Enum)]
pub enum UpdateTrigger {
    Sync,
    SignIn,
}

#[derive(uniffi::Enum)]
pub enum UpdateStep {
    Shown,
    Update,
    Keep,
    Failed,
}

#[derive(uniffi::Enum)]
pub enum AccountScreen {
    You,
    Account,
    Keep,
    Address,
    Code,
    RoomSignIn,
    Adoption,
    DiscardAdoption,
    AuthPending,
}

#[derive(uniffi::Enum)]
pub enum AccountAction {
    SignIn,
    Email,
    Back,
    ChangeEmail,
    Resend,
    Close,
    Add,
    Discard,
    Cancel,
    Retry,
    SignOut,
    Keep,
}

#[derive(uniffi::Enum)]
pub enum ApiOperation {
    RequestCode,
    VerifyCode,
    Logout,
    Hello,
}

#[derive(uniffi::Enum)]
pub enum ApiFailure {
    // The request came to no answer.
    Transport,
    Http,
    Decode,
}

#[derive(uniffi::Enum)]
pub enum ClientOperation {
    SignIn,
    SignOut,
    Restore,
    KeepSession,
}

impl From<AppEvent> for Event {
    fn from(event: AppEvent) -> Self {
        let label = |name: &'static str, value: &'static str| (name, EventValue::Label(value));
        let by_email = label("method", "email");

        match event {
            AppEvent::AuthRestore { outcome } => {
                Event::new("auth_restore", vec![label("outcome", outcome.word())])
            }
            AppEvent::AuthCodeRequested => Event::new("auth_code_requested", vec![by_email]),
            AppEvent::AuthCodeSent { is_sent } => {
                let outcome = if is_sent { "ok" } else { "failed" };
                Event::new("auth_code_sent", vec![by_email, label("outcome", outcome)])
            }
            AppEvent::AuthSignInStarted => Event::new("auth_sign_in_started", vec![by_email]),
            AppEvent::AuthSignedIn { outcome } => {
                let outcome = label("outcome", outcome.word());
                Event::new("auth_signed_in", vec![by_email, outcome])
            }
            AppEvent::RoomAdoptionAnswered { room, is_added } => {
                let room = match room {
                    LaneIo::Journal => "journal",
                    LaneIo::Gym => "gym",
                    LaneIo::Roadmap => "roadmap",
                };
                let action = if is_added { "add" } else { "discard" };
                let answered = vec![label("room", room), label("action", action)];
                Event::new("room_adoption_answered", answered)
            }
            AppEvent::AuthSignOutRefused => {
                Event::new("auth_signed_out", vec![label("outcome", "refused")])
            }
            AppEvent::SignInRestore { stage } => {
                let stage = match stage {
                    RestoreStage::Started => "started",
                    RestoreStage::RoomOpened => "room_opened",
                    RestoreStage::Complete => "complete",
                };
                Event::new("sign_in_restore", vec![label("stage", stage)])
            }
            AppEvent::ClientUpdateRequired { trigger, step } => {
                let trigger = match trigger {
                    UpdateTrigger::Sync => "sync",
                    UpdateTrigger::SignIn => "sign_in",
                };
                let mut told = vec![label("trigger", trigger)];
                match step {
                    UpdateStep::Shown => {
                        told.push(label("state", "shown"));
                        told.push(("status", EventValue::Number(426)));
                    }
                    UpdateStep::Update => told.push(label("action", "update")),
                    UpdateStep::Keep => told.push(label("action", "keep")),
                    UpdateStep::Failed => told.push(label("outcome", "failed")),
                }
                Event::new("client_update_required", told)
            }
            AppEvent::FirstRunScreenViewed { screen } => Event::new(
                "first_run_screen_viewed",
                vec![label("screen", screen.word())],
            ),
            AppEvent::FirstRunChoice { screen, action } => {
                let chosen = vec![
                    label("screen", screen.word()),
                    label("action", action.word()),
                ];
                Event::new("first_run_choice", chosen)
            }
            AppEvent::ApiRequestFailed {
                operation,
                failure,
                status,
                duration_millis,
            } => {
                let (route, operation) = operation.words();
                let mut failed = vec![
                    label("method", "POST"),
                    label("route", route),
                    label("operation", operation),
                    label("failure_kind", failure.word()),
                    ("duration_ms", EventValue::Number(duration_millis)),
                ];
                failed.extend(status.map(|status| ("status", EventValue::Number(status.into()))));
                Event::new("api_request_failed", failed)
            }
            AppEvent::ClientError { operation } => {
                let (operation, failure) = operation.words();
                let failed = vec![
                    label("operation", operation),
                    label("failure_kind", failure),
                ];
                Event::new("client_error", failed)
            }
        }
    }
}

impl RestoreOutcome {
    fn word(&self) -> &'static str {
        match self {
            RestoreOutcome::Anonymous => "anonymous",
            RestoreOutcome::SignedIn => "signed_in",
            RestoreOutcome::Paused => "paused",
            RestoreOutcome::Failed => "failed",
        }
    }
}

impl SignInOutcome {
    fn word(&self) -> &'static str {
        match self {
            SignInOutcome::Ok => "ok",
            SignInOutcome::Failed => "failed",
            SignInOutcome::Cancelled => "cancelled",
        }
    }
}

impl AccountScreen {
    fn word(&self) -> &'static str {
        match self {
            AccountScreen::You => "you",
            AccountScreen::Account => "account",
            AccountScreen::Keep => "keep",
            AccountScreen::Address => "address",
            AccountScreen::Code => "code",
            AccountScreen::RoomSignIn => "room_sign_in",
            AccountScreen::Adoption => "adoption",
            AccountScreen::DiscardAdoption => "discard_adoption",
            AccountScreen::AuthPending => "auth_pending",
        }
    }
}

impl AccountAction {
    fn word(&self) -> &'static str {
        match self {
            AccountAction::SignIn => "sign_in",
            AccountAction::Email => "email",
            AccountAction::Back => "back",
            AccountAction::ChangeEmail => "change_email",
            AccountAction::Resend => "resend",
            AccountAction::Close => "close",
            AccountAction::Add => "add",
            AccountAction::Discard => "discard",
            AccountAction::Cancel => "cancel",
            AccountAction::Retry => "retry",
            AccountAction::SignOut => "sign_out",
            AccountAction::Keep => "keep",
        }
    }
}

impl ApiOperation {
    fn words(&self) -> (&'static str, &'static str) {
        match self {
            ApiOperation::RequestCode => ("/v1/auth", "auth_request_code"),
            ApiOperation::VerifyCode => ("/v1/auth", "auth_verify_code"),
            ApiOperation::Logout => ("/v1/auth", "auth_logout"),
            ApiOperation::Hello => ("/v1/sync", "sync_hello"),
        }
    }
}

impl ApiFailure {
    fn word(&self) -> &'static str {
        match self {
            ApiFailure::Transport => "transport",
            ApiFailure::Http => "http",
            ApiFailure::Decode => "decode",
        }
    }
}

impl ClientOperation {
    fn words(&self) -> (&'static str, &'static str) {
        match self {
            ClientOperation::SignIn => ("auth_sign_in", "storage"),
            ClientOperation::SignOut => ("auth_sign_out", "storage"),
            ClientOperation::Restore => ("auth_restore", "storage"),
            ClientOperation::KeepSession => ("keychain_save", "storage"),
        }
    }
}

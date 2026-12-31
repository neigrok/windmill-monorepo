use std::sync::Arc;

use device_account::event_queue::{Event, EventBatch, EventSeat, EventSource, EventValue};
use device_ai::wire::allowance::Allowance;

use crate::ai_answers::{AiChoiceIn, AiFeatureIo};
use crate::coach_turn::CoachTurn;
use crate::device::Device;
use crate::sync::LaneIo;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // Keeps what happened until it is sent.
    pub fn record(&self, event: AppEvent, build: AppBuild) -> TurnOut {
        TurnOut::from(&self.0.record(&Event::from(event), &EventSource::from(build)))
    }

    // Keeps what a turn of a Coach told of itself, once it is over.
    pub fn record_turn(&self, turn: &CoachTurn, build: AppBuild) -> TurnOut {
        TurnOut::from(&self.0.record_turn(&turn.0, &EventSource::from(build)))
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

impl From<AppBuild> for EventSource {
    fn from(build: AppBuild) -> Self {
        EventSource::new(
            &build.version,
            &build.build,
            &build.release,
            &build.environment,
        )
    }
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
        is_new_phone: bool,
    },
    AuthCodeRequested,
    AuthCodeSent {
        is_sent: bool,
    },
    AuthSignInStarted {
        door: SignInDoor,
    },
    AuthSignedIn {
        door: SignInDoor,
        outcome: SignInOutcome,
    },
    // The accounts service keeps the key of this phone, which opens the account on its person's next one.
    RestoreKeyKept {
        is_in_cloud: bool,
    },
    // What became of what was made signed out in one room.
    RoomAdoptionAnswered {
        room: LaneIo,
        is_added: bool,
    },
    // One that is done goes unsaid: whatever its person told leaves with them.
    AuthSignOutRefused,
    // One that is done goes unsaid here too.
    AccountDelete {
        step: DeletionStep,
    },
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
    AiConsentShown {
        feature: AiFeatureIo,
    },
    AiConsentAnswered {
        feature: AiFeatureIo,
        choice: AiChoiceIn,
    },
    AiConsentChanged {
        feature: AiFeatureIo,
        is_on: bool,
        place: AiChangePlace,
    },
    // An answer that waited for somebody who is signed in no more.
    AiConsentDropped {
        feature: AiFeatureIo,
    },
    JournalEcho {
        step: EchoStep,
    },
    JournalTalkBand {
        step: TalkBandStep,
    },
}

// Where a person followed what Talk said to.
#[derive(uniffi::Enum)]
pub enum TalkBandStep {
    Update,
    Settings,
}

// What a person does with the echoes on a page. None of it says which page, which words, or how many.
#[derive(uniffi::Enum)]
pub enum EchoStep {
    SheetOpened,
    SheetClosed,
    // Out of an earlier page.
    WentBack,
    // Its row was drawn, for the first time since the app came to the front.
    Shown,
    // The sheet stands over the whole window, with every echo of its page by year.
    ReaderOpened,
    Followed,
    Useful,
    Dismissed,
}

// Where a person changed whether a feature is on.
#[derive(uniffi::Enum)]
pub enum AiChangePlace {
    Ask,
    Settings,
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

// By which door somebody comes in, or adds one.
#[derive(Clone, Copy, uniffi::Enum)]
pub enum SignInDoor {
    Email,
    Google,
    Apple,
    // The key from the last phone, which asks its person nothing.
    RestoreKey,
}

#[derive(uniffi::Enum)]
pub enum SignInOutcome {
    Ok,
    // A door was added to the account that is signed in.
    Linked,
    Failed,
    Cancelled,
    // The key from the last phone may be here, and could not say so in its time.
    NotYet,
}

// What became of the page on which an account is deleted.
#[derive(uniffi::Enum)]
pub enum DeletionStep {
    Shown,
    // Its person left it with the account still there.
    Cancelled,
    Failed,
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
    RemoveMethod,
    MethodInUse,
    AppleQuestion,
    AppleAddress,
    AppleAdded,
    AppleNoAccount,
    AppleExpired,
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
    RemoveGoogle,
    RemoveApple,
    UseAccount,
    CreateAccount,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum ApiOperation {
    RequestCode,
    VerifyCode,
    Logout,
    Hello,
    ReadAiAnswers,
    WriteAiAnswer,
    RequestInstallation,
    BindInstallation,
    RequestPass,
    ReadAllowance,
    ReadSignInMethods,
    RemoveGoogle,
    RemoveApple,
    CloseAccount,
    ReadSubscription,
    RequestGoogleNonce,
    SendGoogleStatement,
    SendAppleReturn,
    CreateAppleAccount,
    KeepRestoreKey,
    RequestRestoreChallenge,
    SendRestoreSignature,
    ReadEchoes,
    MarkEchoes,
    Report,
    ForkRoadmap,
    RoadmapProgress,
    BlockPerson,
    UnblockPerson,
    AskAboutBlock,
    ReadBlockedPeople,
    ShareWorkout,
    RevokeWorkoutLink,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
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
            AppEvent::AuthRestore {
                outcome,
                is_new_phone,
            } => {
                let phone = if is_new_phone { "new" } else { "same" };
                let outcome = label("outcome", outcome.word());
                Event::new("auth_restore", vec![outcome, label("phone", phone)])
            }
            AppEvent::AuthCodeRequested => Event::new("auth_code_requested", vec![by_email]),
            AppEvent::AuthCodeSent { is_sent } => {
                let outcome = if is_sent { "ok" } else { "failed" };
                Event::new("auth_code_sent", vec![by_email, label("outcome", outcome)])
            }
            AppEvent::AuthSignInStarted { door } => {
                Event::new("auth_sign_in_started", vec![label("method", door.word())])
            }
            AppEvent::AuthSignedIn { door, outcome } => {
                let method = label("method", door.word());
                Event::new(
                    "auth_signed_in",
                    vec![method, label("outcome", outcome.word())],
                )
            }
            AppEvent::RestoreKeyKept { is_in_cloud } => {
                let backup = if is_in_cloud { "cloud" } else { "none" };
                Event::new("restore_key_kept", vec![label("backup", backup)])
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
            AppEvent::AccountDelete { step } => {
                let told = match step {
                    DeletionStep::Shown => label("state", "shown"),
                    DeletionStep::Cancelled => label("outcome", "cancelled"),
                    DeletionStep::Failed => label("outcome", "failed"),
                };
                Event::new("account_delete", vec![told])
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
                let (method, route, operation) = operation.words();
                let mut failed = vec![
                    label("method", method),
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
            AppEvent::AiConsentShown { feature } => {
                Event::new("ai_consent_shown", vec![label("feature", feature.name())])
            }
            AppEvent::AiConsentAnswered { feature, choice } => Event::new(
                "ai_consent_answered",
                vec![
                    label("feature", feature.name()),
                    label("answer", choice.word()),
                ],
            ),
            AppEvent::AiConsentChanged {
                feature,
                is_on,
                place,
            } => {
                let place = match place {
                    AiChangePlace::Ask => "ask",
                    AiChangePlace::Settings => "settings",
                };
                let changed = vec![
                    label("feature", feature.name()),
                    label("to", if is_on { "on" } else { "off" }),
                    label("where", place),
                ];
                Event::new("ai_consent_changed", changed)
            }
            AppEvent::AiConsentDropped { feature } => {
                Event::new("ai_consent_dropped", vec![label("feature", feature.name())])
            }
            AppEvent::JournalEcho { step } => {
                let on_sheet =
                    |action| Event::new("journal_echo_ink", vec![label("action", action)]);
                match step {
                    EchoStep::SheetOpened => on_sheet("open"),
                    EchoStep::SheetClosed => on_sheet("close"),
                    EchoStep::WentBack => on_sheet("back"),
                    EchoStep::Shown => Event::new("journal_echo_shown", vec![]),
                    EchoStep::ReaderOpened => Event::new("journal_echo_reader_opened", vec![]),
                    EchoStep::Followed => Event::new("journal_echo_opened", vec![]),
                    EchoStep::Useful => Event::new("journal_echo_useful", vec![]),
                    EchoStep::Dismissed => Event::new("journal_echo_dismissed", vec![]),
                }
            }
            AppEvent::JournalTalkBand { step } => {
                let step = match step {
                    TalkBandStep::Update => "update",
                    TalkBandStep::Settings => "settings",
                };
                let followed = vec![label("step", step), label("door", "band")];
                Event::new("journal_talk_band", followed)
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

impl SignInDoor {
    fn word(self) -> &'static str {
        match self {
            SignInDoor::Email => "email",
            SignInDoor::Google => "google",
            SignInDoor::Apple => "apple",
            SignInDoor::RestoreKey => "restore_key",
        }
    }
}

impl SignInOutcome {
    fn word(&self) -> &'static str {
        match self {
            SignInOutcome::Ok => "ok",
            SignInOutcome::Linked => "linked",
            SignInOutcome::Failed => "failed",
            SignInOutcome::Cancelled => "cancelled",
            SignInOutcome::NotYet => "not_yet",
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
            AccountScreen::RemoveMethod => "24c",
            AccountScreen::MethodInUse => "24d",
            AccountScreen::AppleQuestion => "23a",
            AccountScreen::AppleAddress => "23b",
            AccountScreen::AppleAdded => "23c",
            AccountScreen::AppleNoAccount => "apple_no_account",
            AccountScreen::AppleExpired => "apple_expired",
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
            AccountAction::RemoveGoogle => "remove_google",
            AccountAction::RemoveApple => "remove_apple",
            AccountAction::UseAccount => "use_account",
            AccountAction::CreateAccount => "create_account",
        }
    }
}

impl ApiOperation {
    fn words(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            ApiOperation::RequestCode => ("POST", "/v1/auth", "auth_request_code"),
            ApiOperation::VerifyCode => ("POST", "/v1/auth", "auth_verify_code"),
            ApiOperation::Logout => ("POST", "/v1/auth", "auth_logout"),
            ApiOperation::Hello => ("POST", "/v1/sync", "sync_hello"),
            ApiOperation::ReadAiAnswers => ("GET", "/v1/me", "ai_services_read"),
            ApiOperation::WriteAiAnswer => ("PUT", "/v1/me", "ai_services_write"),
            ApiOperation::RequestInstallation => ("POST", "/v1/ai", "ai_installation"),
            ApiOperation::BindInstallation => ("POST", "/v1/ai", "ai_installation_bind"),
            ApiOperation::RequestPass => ("POST", "/v1/ai", "ai_pass"),
            ApiOperation::ReadAllowance => ("GET", Allowance::PATH, "ai_allowance"),
            ApiOperation::ReadSignInMethods => ("GET", "/v1/me", "auth_methods"),
            ApiOperation::RemoveGoogle => ("DELETE", "/v1/me", "auth_google_remove"),
            ApiOperation::RemoveApple => ("DELETE", "/v1/me", "auth_apple_remove"),
            ApiOperation::CloseAccount => ("DELETE", "/v1/me", "account_delete"),
            ApiOperation::ReadSubscription => ("GET", "/v1/subscription", "subscription_read"),
            ApiOperation::RequestGoogleNonce => ("POST", "/v1/auth", "auth_google_nonce"),
            ApiOperation::SendGoogleStatement => ("POST", "/v1/auth", "auth_google"),
            ApiOperation::SendAppleReturn => ("POST", "/v1/auth", "auth_apple"),
            ApiOperation::CreateAppleAccount => ("POST", "/v1/auth", "auth_apple_create"),
            ApiOperation::KeepRestoreKey => ("PUT", "/v1/me", "auth_restore_key_keep"),
            ApiOperation::RequestRestoreChallenge => {
                ("POST", "/v1/auth", "auth_restore_key_challenge")
            }
            ApiOperation::SendRestoreSignature => ("POST", "/v1/auth", "auth_restore_key"),
            ApiOperation::ReadEchoes => ("GET", "/journal/v1", "journal_echoes"),
            ApiOperation::MarkEchoes => ("POST", "/journal/v1", "journal_echoes"),
            ApiOperation::Report => ("POST", "/v1/feedback", "feedback"),
            ApiOperation::ForkRoadmap => ("POST", "/v1/trees", "roadmap_fork"),
            ApiOperation::RoadmapProgress => ("GET", "/v1/trees", "roadmap_progress"),
            ApiOperation::BlockPerson => ("PUT", "/v1/trees", "roadmap_block"),
            ApiOperation::UnblockPerson => ("DELETE", "/v1/trees", "roadmap_block"),
            ApiOperation::AskAboutBlock => ("GET", "/v1/trees", "roadmap_block"),
            ApiOperation::ReadBlockedPeople => ("GET", "/v1/blocks", "roadmap_blocks"),
            ApiOperation::ShareWorkout => ("POST", "/gym/v1", "gym_rest"),
            ApiOperation::RevokeWorkoutLink => ("DELETE", "/gym/v1", "gym_rest"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_events_about_ai_services_say_what_the_list_of_events_says() {
        let label = |name: &'static str, value: &'static str| (name, EventValue::Label(value));
        let feature = AiFeatureIo::Echoes;

        let shown = Event::from(AppEvent::AiConsentShown { feature });
        let expected = Event::new("ai_consent_shown", vec![label("feature", "echoes")]);
        assert_eq!(shown, expected);

        let choice = AiChoiceIn::LeaveOff;
        let answered = Event::from(AppEvent::AiConsentAnswered { feature, choice });
        let said = vec![label("feature", "echoes"), label("answer", "leave_off")];
        assert_eq!(answered, Event::new("ai_consent_answered", said));

        let changed = Event::from(AppEvent::AiConsentChanged {
            feature,
            is_on: false,
            place: AiChangePlace::Settings,
        });
        let said = vec![
            label("feature", "echoes"),
            label("to", "off"),
            label("where", "settings"),
        ];
        assert_eq!(changed, Event::new("ai_consent_changed", said));

        let failed = Event::from(AppEvent::ApiRequestFailed {
            operation: ApiOperation::WriteAiAnswer,
            failure: ApiFailure::Http,
            status: Some(503),
            duration_millis: 10,
        });
        let said = vec![
            label("method", "PUT"),
            label("route", "/v1/me"),
            label("operation", "ai_services_write"),
            label("failure_kind", "http"),
            ("duration_ms", EventValue::Number(10)),
            ("status", EventValue::Number(503)),
        ];
        assert_eq!(failed, Event::new("api_request_failed", said));
    }

    #[test]
    fn what_is_done_with_an_echo_is_told_by_its_name_alone() {
        let told = |step: EchoStep| Event::from(AppEvent::JournalEcho { step });
        let on_sheet = |action: &'static str| {
            let action = ("action", EventValue::Label(action));
            Event::new("journal_echo_ink", vec![action])
        };

        assert_eq!(told(EchoStep::SheetOpened), on_sheet("open"));
        assert_eq!(told(EchoStep::SheetClosed), on_sheet("close"));
        assert_eq!(told(EchoStep::WentBack), on_sheet("back"));

        let without_a_property = [
            (EchoStep::Shown, "journal_echo_shown"),
            (EchoStep::ReaderOpened, "journal_echo_reader_opened"),
            (EchoStep::Followed, "journal_echo_opened"),
            (EchoStep::Useful, "journal_echo_useful"),
            (EchoStep::Dismissed, "journal_echo_dismissed"),
        ];
        for (step, name) in without_a_property {
            assert_eq!(told(step), Event::new(name, vec![]));
        }
    }

    #[test]
    fn a_start_tells_what_it_found_and_whether_the_phone_is_a_new_one() {
        let told = |is_new_phone: bool| {
            let outcome = RestoreOutcome::Paused;
            Event::from(AppEvent::AuthRestore {
                outcome,
                is_new_phone,
            })
        };
        let said = |phone: &'static str| {
            let outcome = ("outcome", EventValue::Label("paused"));
            Event::new(
                "auth_restore",
                vec![outcome, ("phone", EventValue::Label(phone))],
            )
        };

        assert_eq!(told(true), said("new"));
        assert_eq!(told(false), said("same"));
    }

    #[test]
    fn a_restore_key_is_told_as_it_is_kept_as_it_answers_and_as_its_door_fails() {
        let label = |name: &'static str, value: &'static str| (name, EventValue::Label(value));

        let kept = |is_in_cloud: bool| Event::from(AppEvent::RestoreKeyKept { is_in_cloud });
        let said =
            |backup: &'static str| Event::new("restore_key_kept", vec![label("backup", backup)]);
        assert_eq!(kept(true), said("cloud"));
        assert_eq!(kept(false), said("none"));

        let asked = |outcome: SignInOutcome| {
            let door = SignInDoor::RestoreKey;
            Event::from(AppEvent::AuthSignedIn { door, outcome })
        };
        let said = |outcome: &'static str| {
            let said = vec![label("method", "restore_key"), label("outcome", outcome)];
            Event::new("auth_signed_in", said)
        };
        assert_eq!(asked(SignInOutcome::Ok), said("ok"));
        assert_eq!(asked(SignInOutcome::NotYet), said("not_yet"));

        let failed = Event::from(AppEvent::ApiRequestFailed {
            operation: ApiOperation::SendRestoreSignature,
            failure: ApiFailure::Http,
            status: Some(401),
            duration_millis: 10,
        });
        let said = vec![
            label("method", "POST"),
            label("route", "/v1/auth"),
            label("operation", "auth_restore_key"),
            label("failure_kind", "http"),
            ("duration_ms", EventValue::Number(10)),
            ("status", EventValue::Number(401)),
        ];
        assert_eq!(failed, Event::new("api_request_failed", said));
    }

    #[test]
    fn a_deletion_is_told_as_it_is_shown_left_and_not_done() {
        let steps = [
            (DeletionStep::Shown, ("state", "shown")),
            (DeletionStep::Cancelled, ("outcome", "cancelled")),
            (DeletionStep::Failed, ("outcome", "failed")),
        ];

        for (step, (name, value)) in steps {
            let told = Event::from(AppEvent::AccountDelete { step });
            let said = vec![(name, EventValue::Label(value))];
            assert_eq!(told, Event::new("account_delete", said));
        }
    }

    #[test]
    fn a_door_that_is_added_or_removed_is_told_by_its_name_alone() {
        let label = |name: &'static str, value: &'static str| (name, EventValue::Label(value));

        let added = Event::from(AppEvent::AuthSignedIn {
            door: SignInDoor::Google,
            outcome: SignInOutcome::Linked,
        });
        let said = vec![label("method", "google"), label("outcome", "linked")];
        assert_eq!(added, Event::new("auth_signed_in", said));

        let removed = Event::from(AppEvent::FirstRunChoice {
            screen: AccountScreen::RemoveMethod,
            action: AccountAction::RemoveGoogle,
        });
        let said = vec![label("screen", "24c"), label("action", "remove_google")];
        assert_eq!(removed, Event::new("first_run_choice", said));
    }
}

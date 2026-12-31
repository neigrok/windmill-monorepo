use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use device_account::apple_walk::{self, AppleEnd, AppleStep, AppleWish, QuestionRefusal, WalkHint};
use device_app::report::{CallName, Cause, Report};
use device_app::turn::Turn;
use device_kit::service_call::{Secret, ServiceAnswer};
use sync_core::id::AccountId;

use crate::account_doors::{DoorSession, ProviderRefusalOut};
use crate::device::Device;
use crate::door_call::DoorCall;
use crate::events::ApiFailure;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // Of whoever is signed in, or of nobody.
    pub fn begin_apple_walk(&self, wish: AppleWishIo, account: Option<String>) -> BegunWalkOut {
        let Ok(seat) = account.as_deref().map(AccountId::new).transpose() else {
            let call = CallName::new("apple_walk.begin");
            let unread = Report::new(call, Cause::word("account.unreadable_name"));
            return BegunWalkOut {
                walk: None,
                turn: TurnOut::from(&Turn::default().with_report(unread)),
            };
        };
        let (walk, turn) = self.0.begin_apple_walk(wish.into(), seat);

        BegunWalkOut {
            walk: walk.map(|walk| Arc::new(AppleWalk(Mutex::new(walk)))),
            turn: TurnOut::from(&turn),
        }
    }

    // The walk that this attempt is of, with the link that may have started the app. None is one to forget.
    pub fn resume_apple_walk(
        &self,
        attempt: &str,
        account: Option<String>,
        link: Option<String>,
    ) -> Option<Arc<AppleWalk>> {
        let seat = account.as_deref().map(AccountId::new).transpose().ok()?;
        let attempt = Secret::new(attempt);
        let walk = self.0.resume_apple_walk(&attempt, seat.as_ref(), link.as_deref())?;

        Some(Arc::new(AppleWalk(Mutex::new(walk))))
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "BegunWalk")]
pub struct BegunWalkOut {
    pub walk: Option<Arc<AppleWalk>>,
    pub turn: TurnOut,
}

// The way to Apple's page and back. It says what to do now, and hears what came of that.
#[derive(uniffi::Object)]
pub struct AppleWalk(Mutex<apple_walk::AppleWalk>);

#[uniffi::export]
impl AppleWalk {
    pub fn next(&self) -> AppleNextOut {
        match self.walk().step() {
            AppleStep::KeepsAttempt => AppleNextOut::KeepsAttempt,
            AppleStep::OpensBrowser { path } => AppleNextOut::OpensBrowser { path: path.clone() },
            AppleStep::AwaitsLink { hint } => AppleNextOut::AwaitsLink {
                hint: hint.map(WalkHintOut::from),
            },
            AppleStep::Calls(call) => AppleNextOut::Calls {
                call: Arc::new(DoorCall::from(call)),
            },
            AppleStep::AsksWhose { refusal } => AppleNextOut::AsksWhose {
                refusal: refusal.map(QuestionRefusalOut::from),
            },
            AppleStep::Rests(why) => AppleNextOut::Rests { why: (*why).into() },
            AppleStep::Over(end) => AppleNextOut::Over {
                end: end.clone().into(),
            },
        }
    }

    pub fn wish(&self) -> AppleWishIo {
        self.walk().wish().into()
    }

    // What `KeepsAttempt` writes. It is in no step, since a step may be printed.
    pub fn attempt(&self) -> String {
        self.walk().attempt().as_str().to_owned()
    }

    pub fn hear_kept(&self, is_kept: bool) {
        self.walk().hear_kept(is_kept);
    }

    pub fn hear_browser(&self, is_open: bool) {
        self.walk().hear_browser(is_open);
    }

    // Whether the walk goes on by this link. An account that is none is nobody's, so the walk ends as somebody else's would.
    pub fn hear_link(&self, link: &str, account: Option<String>) -> bool {
        let seat = account.and_then(|account| AccountId::new(&account).ok());

        self.walk().hear_link(link, seat.as_ref())
    }

    pub fn go_on(&self, account: Option<String>) {
        let seat = account.and_then(|account| AccountId::new(&account).ok());

        self.walk().go_on(seat.as_ref());
    }

    pub fn create_account(&self) {
        self.walk().create_account();
    }

    pub fn prove_account(&self, email: &str, code: &str) {
        self.walk().prove_account(email, code);
    }

    // What the service answered to the call, or neither where no answer came. It says what of that there is to report.
    pub fn hear_call(&self, status: Option<u16>, body: Vec<u8>) -> Option<ApiFailure> {
        let answer = status.map(|status| (status, body.as_slice()));

        self.walk().hear_call(ServiceAnswer::new(answer)).map(ApiFailure::from)
    }
}

impl AppleWalk {
    fn walk(&self) -> MutexGuard<'_, apple_walk::AppleWalk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "AppleWish")]
pub enum AppleWishIo {
    KeepPages,
    KeepLog,
    KeepRoutines,
    PickUp,
    Talk,
    ShareRoadmap,
    ForkRoadmap,
    OpenRoadmap,
    BlockPerson,
    SignInAgain,
    // A second door to the account that is signed in.
    Add,
}

impl From<AppleWishIo> for AppleWish {
    fn from(wish: AppleWishIo) -> Self {
        match wish {
            AppleWishIo::KeepPages => AppleWish::KeepPages,
            AppleWishIo::KeepLog => AppleWish::KeepLog,
            AppleWishIo::KeepRoutines => AppleWish::KeepRoutines,
            AppleWishIo::PickUp => AppleWish::PickUp,
            AppleWishIo::Talk => AppleWish::Talk,
            AppleWishIo::ShareRoadmap => AppleWish::ShareRoadmap,
            AppleWishIo::ForkRoadmap => AppleWish::ForkRoadmap,
            AppleWishIo::OpenRoadmap => AppleWish::OpenRoadmap,
            AppleWishIo::BlockPerson => AppleWish::BlockPerson,
            AppleWishIo::SignInAgain => AppleWish::SignInAgain,
            AppleWishIo::Add => AppleWish::Add,
        }
    }
}

impl From<AppleWish> for AppleWishIo {
    fn from(wish: AppleWish) -> Self {
        match wish {
            AppleWish::KeepPages => AppleWishIo::KeepPages,
            AppleWish::KeepLog => AppleWishIo::KeepLog,
            AppleWish::KeepRoutines => AppleWishIo::KeepRoutines,
            AppleWish::PickUp => AppleWishIo::PickUp,
            AppleWish::Talk => AppleWishIo::Talk,
            AppleWish::ShareRoadmap => AppleWishIo::ShareRoadmap,
            AppleWish::ForkRoadmap => AppleWishIo::ForkRoadmap,
            AppleWish::OpenRoadmap => AppleWishIo::OpenRoadmap,
            AppleWish::BlockPerson => AppleWishIo::BlockPerson,
            AppleWish::SignInAgain => AppleWishIo::SignInAgain,
            AppleWish::Add => AppleWishIo::Add,
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "AppleNext")]
pub enum AppleNextOut {
    // Writes the attempt where no backup sees it, over the one before.
    KeepsAttempt,
    // The address is one of ours, which leads on to Apple.
    OpensBrowser { path: String },
    AwaitsLink { hint: Option<WalkHintOut> },
    Calls { call: Arc<DoorCall> },
    AsksWhose { refusal: Option<QuestionRefusalOut> },
    Rests { why: ProviderRefusalOut },
    // Forgets the attempt.
    Over { end: AppleEndOut },
}

#[derive(uniffi::Enum)]
#[uniffi(name = "WalkHint")]
pub enum WalkHintOut {
    Cancelled,
    Failed,
    Expired,
}

impl From<WalkHint> for WalkHintOut {
    fn from(hint: WalkHint) -> Self {
        match hint {
            WalkHint::Cancelled => WalkHintOut::Cancelled,
            WalkHint::Failed => WalkHintOut::Failed,
            WalkHint::Expired => WalkHintOut::Expired,
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "QuestionRefusal")]
pub enum QuestionRefusalOut {
    WrongCode,
    TooManyCodes,
    NoAccount,
    Provider { why: ProviderRefusalOut },
}

impl From<QuestionRefusal> for QuestionRefusalOut {
    fn from(refusal: QuestionRefusal) -> Self {
        match refusal {
            QuestionRefusal::WrongCode => QuestionRefusalOut::WrongCode,
            QuestionRefusal::TooManyCodes => QuestionRefusalOut::TooManyCodes,
            QuestionRefusal::NoAccount => QuestionRefusalOut::NoAccount,
            QuestionRefusal::Provider(why) => QuestionRefusalOut::Provider { why: why.into() },
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "AppleEnd")]
pub enum AppleEndOut {
    SignedIn { session: Arc<DoorSession> },
    Added,
    Expired,
    Refused { why: ProviderRefusalOut },
    // Somebody else is signed in than when the walk began.
    Dropped,
}

impl From<AppleEnd> for AppleEndOut {
    fn from(end: AppleEnd) -> Self {
        match end {
            AppleEnd::SignedIn(session) => AppleEndOut::SignedIn {
                session: Arc::new(DoorSession::new(session)),
            },
            AppleEnd::Added => AppleEndOut::Added,
            AppleEnd::Expired => AppleEndOut::Expired,
            AppleEnd::Refused(why) => AppleEndOut::Refused { why: why.into() },
            AppleEnd::Dropped => AppleEndOut::Dropped,
        }
    }
}

use std::sync::Arc;

use device_ai::doors::{DoorAnswer, DoorFault, DoorRequest};
use device_ai::installation::{Binding, InstallationCredential};
use device_ai::passes::{AskedPass, Pass, PassNumber, PassSeat, PassUse};
use device_ai::refusals::PassRefusal;
use device_app::ai_passes::PassStep;
use device_app::report::{CallName, Cause, Report};
use device_app::turn::Turn;
use sync_core::id::AccountId;

use crate::device::Device;
use crate::events::ApiFailure;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // What a call needs next before it goes under a pass. `expired` is the number of the pass that the service would not take any more.
    pub fn next_pass_step(
        &self,
        usage: PassUseIo,
        is_installed: bool,
        expired: Option<u64>,
    ) -> PassStepTurnOut {
        let Some(usage) = usage.read() else {
            return PassStepTurnOut {
                step: PassStep::Refused(PassRefusal::Unreadable).into(),
                turn: TurnOut::from(&PassUseIo::unread()),
            };
        };
        let (step, turn) = self.0.next_pass_step(usage, is_installed, expired.map(PassNumber::new));

        PassStepTurnOut {
            step: step.into(),
            turn: TurnOut::from(&turn),
        }
    }

    // A pass states the plan that its person had as it was signed, so whoever asks about their plan asks under a new one.
    pub fn forget_pass(&self) {
        self.0.forget_pass();
    }

    // What came of a request for an installation, with neither status nor body where no answer came.
    pub fn hear_installation(&self, status: Option<u16>, body: Vec<u8>) -> InstallationTurnOut {
        let answer = status.map(|status| DoorAnswer::new(status, &body));
        let (given, turn) = self.0.hear_installation(answer);

        InstallationTurnOut {
            fault: given.as_ref().err().copied().map(DoorFaultOut::from),
            installation: given.ok().map(|given| Arc::new(GivenInstallation(given))),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn hear_pass(&self, asked: &PassAsked, status: Option<u16>, body: Vec<u8>) -> PassTurnOut {
        let answer = status.map(|status| DoorAnswer::new(status, &body));
        let (signed, turn) = self.0.hear_pass(&asked.0, answer);

        PassTurnOut {
            fault: signed.as_ref().err().copied().map(DoorFaultOut::from),
            pass: signed.ok().map(|pass| Arc::new(SignedPass(pass))),
            turn: TurnOut::from(&turn),
        }
    }

    // What tells the backend whose this phone's installation is. It goes with both credentials.
    pub fn binding_request(&self) -> DoorRequestOut {
        DoorRequestOut::from(&Binding::request())
    }

    // Without a fault there is nothing more to tell.
    pub fn hear_binding(&self, status: Option<u16>, body: Vec<u8>) -> BindingTurnOut {
        let answer = status.map(|status| DoorAnswer::new(status, &body));
        let (settled, turn) = self.0.hear_binding(answer);

        BindingTurnOut {
            fault: settled.err().map(DoorFaultOut::from),
            turn: TurnOut::from(&turn),
        }
    }
}

// Which use of ours asks, at which version, and for whom.
#[derive(uniffi::Record)]
#[uniffi(name = "PassUse")]
pub struct PassUseIo {
    // None where nobody is signed in.
    pub account: Option<String>,
    pub name: String,
    pub version: u64,
}

impl PassUseIo {
    // None where the account's name is in a form the server never gives.
    pub(crate) fn read(&self) -> Option<PassUse> {
        let seat = match &self.account {
            Some(account) => PassSeat::Account(AccountId::new(account).ok()?),
            None => PassSeat::Installation,
        };

        Some(PassUse::new(seat, &self.name, self.version))
    }

    pub(crate) fn unread() -> Turn {
        let word = Cause::word("account.unreadable_name");

        Turn::default().with_report(Report::new(CallName::new("ai.pass"), word))
    }
}

impl From<&PassUse> for PassUseIo {
    fn from(usage: &PassUse) -> Self {
        PassUseIo {
            account: match usage.seat() {
                PassSeat::Account(account) => Some(account.as_str().to_owned()),
                PassSeat::Installation => None,
            },
            name: usage.name().to_owned(),
            version: usage.version(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "PassStepTurn")]
pub struct PassStepTurnOut {
    pub step: PassStepOut,
    pub turn: TurnOut,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "PassStep")]
pub enum PassStepOut {
    Serves { pass: Arc<SignedPass> },
    // The phone asks for an installation, keeps it, and steps again.
    NeedsInstallation { request: DoorRequestOut },
    // It goes with whichever credentials the phone has.
    NeedsPass { asked: Arc<PassAsked> },
    // The code of why there is no pass.
    Refused { code: String },
}

impl From<PassStep> for PassStepOut {
    fn from(step: PassStep) -> Self {
        match step {
            PassStep::Serves(pass) => PassStepOut::Serves {
                pass: Arc::new(SignedPass(pass)),
            },
            PassStep::NeedsInstallation(request) => PassStepOut::NeedsInstallation {
                request: DoorRequestOut::from(&request),
            },
            PassStep::NeedsPass(asked) => PassStepOut::NeedsPass {
                asked: Arc::new(PassAsked(asked)),
            },
            PassStep::Refused(refusal) => PassStepOut::Refused {
                code: refusal.code().to_owned(),
            },
        }
    }
}

// A pass that is asked for. Its life is counted from here.
#[derive(uniffi::Object)]
pub struct PassAsked(AskedPass);

#[uniffi::export]
impl PassAsked {
    pub fn request(&self) -> DoorRequestOut {
        DoorRequestOut::from(&self.0.request())
    }
}

// A request to the backend that is posted.
#[derive(uniffi::Record)]
#[uniffi(name = "DoorRequest")]
pub struct DoorRequestOut {
    pub path: String,
    pub body: String,
}

impl From<&DoorRequest> for DoorRequestOut {
    fn from(request: &DoorRequest) -> Self {
        DoorRequestOut {
            path: request.path().to_owned(),
            body: request.body().to_owned(),
        }
    }
}

// A pass and what it is known by. It is no record, since one of those prints what it holds.
#[derive(uniffi::Object)]
pub struct SignedPass(Pass);

#[uniffi::export]
impl SignedPass {
    pub fn number(&self) -> u64 {
        self.0.number().value()
    }

    pub fn token(&self) -> String {
        self.0.token().to_owned()
    }
}

// The installation that the backend gave this phone, which is no record either.
#[derive(uniffi::Object)]
pub struct GivenInstallation(InstallationCredential);

#[uniffi::export]
impl GivenInstallation {
    pub fn credential(&self) -> String {
        self.0.as_str().to_owned()
    }
}

// Why a door did not do what was asked.
#[derive(uniffi::Record)]
#[uniffi(name = "DoorFault")]
pub struct DoorFaultOut {
    // The code of a refusal, or none where no answer of the door's came.
    pub code: Option<String>,
    pub failure: ApiFailure,
}

impl From<DoorFault> for DoorFaultOut {
    fn from(fault: DoorFault) -> Self {
        match fault {
            DoorFault::Lost => DoorFaultOut {
                code: None,
                failure: ApiFailure::Transport,
            },
            DoorFault::Refused(refusal) => DoorFaultOut {
                code: Some(refusal.code().to_owned()),
                failure: match refusal == PassRefusal::Unreadable {
                    true => ApiFailure::Decode,
                    false => ApiFailure::Http,
                },
            },
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "InstallationTurn")]
pub struct InstallationTurnOut {
    pub installation: Option<Arc<GivenInstallation>>,
    pub fault: Option<DoorFaultOut>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "PassTurn")]
pub struct PassTurnOut {
    pub pass: Option<Arc<SignedPass>>,
    pub fault: Option<DoorFaultOut>,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "BindingTurn")]
pub struct BindingTurnOut {
    pub fault: Option<DoorFaultOut>,
    pub turn: TurnOut,
}

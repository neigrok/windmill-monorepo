use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use device_account::account_call::AccountCall;
use device_account::restore_key::{self, KeyAnswer, KeyTask, RestoreStep, Restored};
use device_kit::service_call::ServiceAnswer;

use crate::account::known;
use crate::account_doors::DoorSession;
use crate::device::Device;
use crate::door_call::DoorCall;
use crate::events::ApiFailure;
use crate::turn::TurnOut;

// Every call names the accounts whose credential the phone keeps.
#[uniffi::export]
impl Device {
    // Asked wherever the account came to rest, in each start and after each change, and again once a task is done.
    pub fn key_task(&self, credentials: Vec<String>) -> KeyTaskTurnOut {
        let (task, turn) = self.0.key_task(&known(&credentials));

        KeyTaskTurnOut {
            task: task.map(KeyTaskOut::from),
            turn: TurnOut::from(&turn),
        }
    }

    // What the account's service answered to the call of the making, or no status where no answer came.
    pub fn hear_key_kept(&self, making: &KeyMaking, status: Option<u16>) -> KeyKeptTurnOut {
        let answer = ServiceAnswer::new(status.map(|status| (status, [].as_slice())));
        let (turn, fault) = self.0.hear_key_kept(&making.0, answer);

        KeyKeptTurnOut {
            turn: TurnOut::from(&turn),
            failure: fault.map(ApiFailure::from),
        }
    }

    // Google's services have forgotten the key.
    pub fn key_let_go(&self, credentials: Vec<String>) -> TurnOut {
        TurnOut::from(&self.0.key_let_go(&known(&credentials)))
    }

    // What came of a door that is over. Its session is had by this call alone.
    pub fn end_restore(&self, door: &RestoreDoor, credentials: Vec<String>) -> RestoredTurnOut {
        let (restored, turn) = self.0.end_restore(&door.held(), &known(&credentials));

        RestoredTurnOut {
            restored: restored.into(),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "KeyTaskTurn")]
pub struct KeyTaskTurnOut {
    pub task: Option<KeyTaskOut>,
    pub turn: TurnOut,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "KeyTask")]
pub enum KeyTaskOut {
    // For its person's next phone.
    Makes { making: Arc<KeyMaking> },
    // By the key that came along from the last phone.
    Opens { door: Arc<RestoreDoor> },
    // Google's services forget the key, and the phone says so by `key_let_go`.
    LetsGo,
}

impl From<KeyTask> for KeyTaskOut {
    fn from(task: KeyTask) -> Self {
        match task {
            KeyTask::Makes(making) => KeyTaskOut::Makes {
                making: Arc::new(KeyMaking(making)),
            },
            KeyTask::Opens(door) => KeyTaskOut::Opens {
                door: Arc::new(RestoreDoor(Mutex::new(door))),
            },
            KeyTask::LetsGo => KeyTaskOut::LetsGo,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "KeyKeptTurn")]
pub struct KeyKeptTurnOut {
    pub turn: TurnOut,
    pub failure: Option<ApiFailure>,
}

#[derive(uniffi::Record)]
#[uniffi(name = "RestoredTurn")]
pub struct RestoredTurnOut {
    pub restored: RestoredOut,
    pub turn: TurnOut,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "Restored")]
pub enum RestoredOut {
    SignsIn { session: Arc<DoorSession> },
    // Nobody waits for the session any more, so the phone ends it.
    EndsSession { session: Arc<DoorSession> },
    Nothing,
}

impl From<Restored> for RestoredOut {
    fn from(restored: Restored) -> Self {
        match restored {
            Restored::SignsIn(session) => RestoredOut::SignsIn {
                session: Arc::new(DoorSession::new(session)),
            },
            Restored::EndsSession(session) => RestoredOut::EndsSession {
                session: Arc::new(DoorSession::new(session)),
            },
            Restored::Nothing => RestoredOut::Nothing,
        }
    }
}

// A key that Google's services make on this phone, for its person's next one.
#[derive(uniffi::Object)]
pub struct KeyMaking(restore_key::KeyMaking);

#[uniffi::export]
impl KeyMaking {
    // Whose session the call goes with.
    pub fn account(&self) -> String {
        self.0.account().as_str().to_owned()
    }

    // What Google's services make it of, exactly as it is.
    pub fn request(&self) -> String {
        self.0.request()
    }

    // The call that has the public half kept, or none where Google's services answered with something else.
    pub fn call(&self, answer: &str) -> Option<Arc<DoorCall>> {
        let made = KeyAnswer::parse(answer)?;

        Some(Arc::new(DoorCall::from(&AccountCall::KeepRestoreKey(made))))
    }
}

// The way in by the key that came along from another phone. It says what to do now, and hears what came of that. None of it is shown to anybody.
#[derive(uniffi::Object)]
pub struct RestoreDoor(Mutex<restore_key::RestoreDoor>);

#[uniffi::export]
impl RestoreDoor {
    pub fn next(&self) -> RestoreNextOut {
        let door = self.held();
        let call = match door.step() {
            RestoreStep::AsksChallenge => AccountCall::MintRestoreChallenge,
            RestoreStep::SendsSignature(signed) => {
                AccountCall::SendRestoreSignature(signed.clone())
            }
            RestoreStep::LooksForKey { request } | RestoreStep::Signs { request } => {
                return RestoreNextOut::Signs {
                    request: request.clone(),
                };
            }
            RestoreStep::Over(_) => return RestoreNextOut::Over,
        };

        RestoreNextOut::Calls {
            call: Arc::new(DoorCall::from(&call)),
        }
    }

    // What the key signed, or none where none is here or nothing could be signed.
    pub fn hear_key(&self, answer: Option<String>) {
        let answer = answer.and_then(|answer| KeyAnswer::parse(&answer));

        self.held().hear_key(answer);
    }

    // What the service answered to the call, or neither where no answer came. It says what of that there is to report.
    pub fn hear_call(&self, status: Option<u16>, body: Vec<u8>) -> Option<ApiFailure> {
        let answer = status.map(|status| (status, body.as_slice()));

        self.held().hear_call(ServiceAnswer::new(answer)).map(ApiFailure::from)
    }
}

impl RestoreDoor {
    fn held(&self) -> MutexGuard<'_, restore_key::RestoreDoor> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "RestoreNext")]
pub enum RestoreNextOut {
    // Google's services sign with the key that is here, by this request exactly as it is.
    Signs { request: String },
    // Without a session.
    Calls { call: Arc<DoorCall> },
    // The phone goes on by `end_restore`.
    Over,
}

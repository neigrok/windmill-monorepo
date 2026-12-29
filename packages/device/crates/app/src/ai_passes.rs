use std::sync::PoisonError;

use device_account::phone_file::PhoneFile;
use device_account::shut_door::ShutDoor;
use device_ai::doors::{DoorAnswer, DoorFault, DoorRequest};
use device_ai::installation::{Binding, InstallationCredential};
use device_ai::passes::{Pass, PassNumber, PassSeat, PassUse};
use device_ai::refusals::PassRefusal;
use device_kit::day::EpochMillis;

use crate::device::Device;
use crate::report::{CallName, Cause, Report};
use crate::turn::Turn;

// A pass that is asked for, and since when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedPass {
    usage: PassUse,
    asked_at: u64,
}

impl AskedPass {
    pub fn request(&self) -> DoorRequest {
        self.usage.request()
    }
}

// What a call needs before it goes under a pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassStep {
    Serves(Pass),
    // The phone has none and nobody is signed in, so it asks for one and then steps again.
    NeedsInstallation(DoorRequest),
    NeedsPass(AskedPass),
    Refused(PassRefusal),
}

// The passes to the AI service, and the installation a phone asks with where nobody is signed in. Credentials stay with the phone.
impl Device {
    // `expired` is the pass that the service would not take any more.
    pub fn next_pass_step(
        &self,
        usage: PassUse,
        is_installed: bool,
        expired: Option<PassNumber>,
    ) -> (PassStep, Turn) {
        let now = self.clock.now();
        let asked_at = now.mono();
        let passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
        let serving = passes.serving(&usage, expired, asked_at);
        drop(passes);
        if let Some(pass) = serving {
            return (PassStep::Serves(pass), Turn::default());
        }

        match usage.seat() {
            PassSeat::Account(_) => {
                let asked = AskedPass { usage, asked_at };
                (PassStep::NeedsPass(asked), Turn::default())
            }
            PassSeat::Installation => {
                let (shut, turn) = self.phone.ask(CallName::new("ai.door"), PhoneFile::shut_door);
                let today = EpochMillis::new(i64::try_from(now.wall()).unwrap_or(i64::MAX));
                let is_shut =
                    shut.flatten().is_some_and(|door| door.is_shut(today, &self.app_version));

                let step = match (is_shut, is_installed) {
                    (true, _) => PassStep::Refused(PassRefusal::AnonymousAiUnavailable),
                    (false, false) => {
                        PassStep::NeedsInstallation(InstallationCredential::request())
                    }
                    (false, true) => PassStep::NeedsPass(AskedPass { usage, asked_at }),
                };
                (step, turn)
            }
        }
    }

    // What the door answered that gives an installation, or none where no answer came.
    pub fn hear_installation(
        &self,
        answer: Option<DoorAnswer<'_>>,
    ) -> (Result<InstallationCredential, DoorFault>, Turn) {
        let given = answer.map_or(Err(DoorFault::Lost), InstallationCredential::given);
        let turn = self.told(CallName::new("ai.installation"), &given, true);

        (given, turn)
    }

    // What the door answered that signs passes, or none where no answer came.
    pub fn hear_pass(
        &self,
        asked: &AskedPass,
        answer: Option<DoorAnswer<'_>>,
    ) -> (Result<Pass, DoorFault>, Turn) {
        let mut passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
        let signed = answer.map_or(Err(DoorFault::Lost), |answer| {
            passes.signed(&asked.usage, asked.asked_at, answer)
        });
        drop(passes);
        let is_signed_out = *asked.usage.seat() == PassSeat::Installation;
        let turn = self.told(CallName::new("ai.pass"), &signed, is_signed_out);

        (signed, turn)
    }

    // Whether the backend knows whose the installation is, or none where no answer came.
    pub fn hear_binding(&self, answer: Option<DoorAnswer<'_>>) -> (Result<(), DoorFault>, Turn) {
        let settled = answer.map_or(Err(DoorFault::Lost), Binding::settled);
        let turn = self.told(CallName::new("ai.binding"), &settled, false);

        (settled, turn)
    }

    // What a pass says of its person may have changed, or its person.
    pub fn forget_pass(&self) {
        self.passes.lock().unwrap_or_else(PoisonError::into_inner).forget();
    }

    // A door that is shut for whoever is signed out is not asked again today, and what we asked wrongly is reported.
    fn told<Made>(
        &self,
        call: CallName,
        came: &Result<Made, DoorFault>,
        is_signed_out: bool,
    ) -> Turn {
        let Err(DoorFault::Refused(refusal)) = came else {
            return Turn::default();
        };
        if *refusal == PassRefusal::AnonymousAiUnavailable && is_signed_out {
            let now = i64::try_from(self.clock.now().wall()).unwrap_or(i64::MAX);
            let shut = ShutDoor::new(EpochMillis::new(now), &self.app_version);
            let (_, turn) = self.phone.ask(call, |phone| phone.keep_shut_door(&shut));
            return turn;
        }
        if refusal.is_defect() {
            let told = Report::new(call, Cause::word(refusal.code()));
            return Turn::default().with_report(told);
        }

        Turn::default()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_kit::store::DataPlace;
    use sync_core::id::AccountId;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::device::DeviceStart;

    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            let folder = env::temp_dir().join(format!("device_ai_passes_{test}_{}", process::id()));
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        // As a process of this version of the app does that starts.
        fn device(&self, version: &str) -> Device {
            let zones = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", version, zones);
            Device::new(&DataPlace::new(&self.0, &self.0), &start)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn coach(seat: PassSeat) -> PassUse {
        PassUse::new(seat, "gym-coach", 1)
    }

    fn john() -> PassUse {
        coach(PassSeat::Account(AccountId::new("John Doe").unwrap()))
    }

    fn asked(device: &Device, usage: PassUse, is_installed: bool) -> AskedPass {
        match device.next_pass_step(usage, is_installed, None).0 {
            PassStep::NeedsPass(asked) => asked,
            step
            @ (PassStep::Serves(_) | PassStep::NeedsInstallation(_) | PassStep::Refused(_)) => {
                unreachable!("{step:?}")
            }
        }
    }

    #[test]
    fn whoever_is_signed_out_needs_an_installation_first_and_an_account_needs_none() {
        let folder = Folder::new("steps");
        let device = folder.device("1.0.0");

        let (step, _) = device.next_pass_step(coach(PassSeat::Installation), false, None);
        assert_eq!(
            step,
            PassStep::NeedsInstallation(InstallationCredential::request())
        );
        let signed_out = asked(&device, coach(PassSeat::Installation), true);
        let signed_in = asked(&device, john(), false);
        assert_eq!(signed_out.request(), signed_in.request());

        let signed = DoorAnswer::new(200, br#"{"expiresIn":300000,"pass":"one"}"#);
        let pass = device.hear_pass(&signed_in, Some(signed)).0.unwrap();
        let (step, _) = device.next_pass_step(john(), false, None);
        assert_eq!(step, PassStep::Serves(pass));

        device.forget_pass();
        asked(&device, john(), false);
    }

    #[test]
    fn a_door_that_is_shut_signed_out_is_left_alone_today_by_this_version_and_by_nobody_signed_in()
    {
        let folder = Folder::new("shut");
        let device = folder.device("1.0.0");
        let shut = DoorAnswer::new(503, br#"{"error":"No.","code":"anonymous_ai_unavailable"}"#);
        let refused = PassRefusal::AnonymousAiUnavailable;

        let signed_in = asked(&device, john(), true);
        let (heard, _) = device.hear_pass(&signed_in, Some(shut));
        assert_eq!(heard, Err(DoorFault::Refused(refused)));
        let (step, _) = device.next_pass_step(coach(PassSeat::Installation), false, None);
        assert_eq!(
            step,
            PassStep::NeedsInstallation(InstallationCredential::request())
        );

        let (heard, _) = device.hear_installation(Some(shut));
        assert_eq!(heard, Err(DoorFault::Refused(refused)));
        for is_installed in [false, true] {
            let again = folder.device("1.0.0");
            let (step, _) = again.next_pass_step(coach(PassSeat::Installation), is_installed, None);
            assert_eq!(step, PassStep::Refused(refused));
            asked(&again, john(), is_installed);
        }

        asked(&folder.device("1.0.1"), coach(PassSeat::Installation), true);
    }

    #[test]
    fn a_request_of_ours_that_is_wrong_is_reported_and_a_refusal_to_be_expected_is_not() {
        let folder = Folder::new("reports");
        let device = folder.device("1.0.0");
        let asked = asked(&device, john(), false);
        let told = |answer: Option<(u16, &str)>| {
            let answer = answer.map(|(status, body)| DoorAnswer::new(status, body.as_bytes()));
            let (_, turn) = device.hear_pass(&asked, answer);
            turn.reports().iter().map(|report| report.cause().clone()).collect::<Vec<_>>()
        };

        let wrong = r#"{"error":"No.","code":"invalid_request"}"#;
        assert_eq!(told(Some((400, wrong))), [Cause::word("invalid_request")]);
        assert_eq!(told(Some((200, "{}"))), [Cause::word("invalid-answer")]);

        let ended = r#"{"error":"No.","code":"unauthenticated"}"#;
        assert_eq!(told(Some((401, ended))), []);
        assert_eq!(told(None), []);
    }
}

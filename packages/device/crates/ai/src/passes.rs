use std::fmt;

use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::ObjectBuilder;

use crate::doors::{DoorAnswer, DoorFault, DoorRequest};
use crate::refusals::PassRefusal;

// Who asks the AI service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassSeat {
    Account(AccountId),
    // The phone itself, where nobody is signed in.
    Installation,
}

// What a pass is asked for: who asks, and which use of ours at which version. A pass for one serves no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassUse {
    seat: PassSeat,
    name: Box<str>,
    version: u64,
}

impl PassUse {
    pub fn new(seat: PassSeat, name: &str, version: u64) -> PassUse {
        PassUse {
            seat,
            name: name.into(),
            version,
        }
    }

    pub fn seat(&self) -> &PassSeat {
        &self.seat
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn request(&self) -> DoorRequest {
        let body = ObjectBuilder::new()
            .str("client", "android")
            .str("use", &self.name)
            .count("version", self.version)
            .object();

        DoorRequest::new("/v1/ai/passes", Canonical::new(&body).into_string())
    }
}

// Which pass a call went under, so that it can say which one the service let expire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassNumber(u64);

impl PassNumber {
    pub fn new(number: u64) -> PassNumber {
        PassNumber(number)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Pass {
    number: PassNumber,
    token: Box<str>,
}

impl Pass {
    pub fn number(&self) -> PassNumber {
        self.number
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

// Whoever holds it is let in.
impl fmt::Debug for Pass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Pass({})", self.number.0)
    }
}

// A pass that is asked for: for whom, since when, and how often the desk had forgotten one by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedPass {
    usage: PassUse,
    asked_at: u64,
    forgotten: u64,
}

impl AskedPass {
    pub fn usage(&self) -> &PassUse {
        &self.usage
    }

    pub fn request(&self) -> DoorRequest {
        self.usage.request()
    }
}

struct Held {
    pass: Pass,
    usage: PassUse,
    until: u64,
}

// The one pass the phone holds, in memory alone. Moments are milliseconds of a clock that goes on while the phone sleeps.
#[derive(Default)]
pub struct PassDesk {
    held: Option<Held>,
    signed: u64,
    forgotten: u64,
}

impl PassDesk {
    // One with less than this left may end on the way.
    const LEAST_LEFT_MS: u64 = 60_000;
    const LONGEST_LIFE_MS: u64 = 600_000;

    pub fn new() -> PassDesk {
        PassDesk::default()
    }

    // The pass that serves now. `expired` is the one the service would not take any more: if another was signed since, that one serves.
    pub fn serving(&self, usage: &PassUse, expired: Option<PassNumber>, now: u64) -> Option<Pass> {
        let held = self.held.as_ref()?;
        let serves = held.usage == *usage
            && expired != Some(held.pass.number)
            && held.until.saturating_sub(now) >= PassDesk::LEAST_LEFT_MS;

        serves.then(|| held.pass.clone())
    }

    pub fn ask(&self, usage: PassUse, now: u64) -> AskedPass {
        AskedPass {
            usage,
            asked_at: now,
            forgotten: self.forgotten,
        }
    }

    // What the door answered. The pass's life is counted from when it was asked for, so it ends here no later than there. One that was on its way while the desk forgot goes to its own caller alone.
    pub fn signed(&mut self, asked: &AskedPass, answer: DoorAnswer<'_>) -> Result<Pass, DoorFault> {
        let signed = answer.done(200)?;
        let token = signed.get("pass").and_then(|pass| pass.as_str());
        let life = signed.get("expiresIn").and_then(|life| life.as_number()?.safe_count());
        let (Some(token), Some(life)) = (token, life) else {
            return Err(DoorFault::Refused(PassRefusal::Unreadable));
        };
        if token.is_empty() || !(1..=PassDesk::LONGEST_LIFE_MS).contains(&life) {
            return Err(DoorFault::Refused(PassRefusal::Unreadable));
        }

        self.signed += 1;
        let pass = Pass {
            number: PassNumber(self.signed),
            token: token.into(),
        };
        if asked.forgotten == self.forgotten {
            self.held = Some(Held {
                pass: pass.clone(),
                usage: asked.usage.clone(),
                until: asked.asked_at.saturating_add(life),
            });
        }
        Ok(pass)
    }

    // Somebody else asks from now on, or what the pass says of its person may have changed.
    pub fn forget(&mut self) {
        self.held = None;
        self.forgotten += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn john() -> PassUse {
        let account = AccountId::new("John Doe").unwrap();
        PassUse::new(PassSeat::Account(account), "gym-coach", 3)
    }

    fn signed(desk: &mut PassDesk, usage: &PassUse, asked_at: u64, token: &str) -> Pass {
        let body = format!(r#"{{"expiresIn":300000,"pass":"{token}"}}"#);
        let asked = desk.ask(usage.clone(), asked_at);
        desk.signed(&asked, DoorAnswer::new(200, body.as_bytes())).unwrap()
    }

    #[test]
    fn a_pass_is_asked_for_by_client_use_and_version() {
        let request = john().request();

        assert_eq!(request.path(), "/v1/ai/passes");
        assert_eq!(
            request.body(),
            r#"{"client":"android","use":"gym-coach","version":3}"#
        );
    }

    #[test]
    fn a_pass_serves_its_own_seat_and_use_until_less_than_a_minute_is_left() {
        let mut desk = PassDesk::new();
        let pass = signed(&mut desk, &john(), 1_000, "first");
        assert_eq!(desk.serving(&john(), None, 241_000), Some(pass));
        assert_eq!(desk.serving(&john(), None, 241_001), None);

        let jane = PassSeat::Account(AccountId::new("Jane Doe").unwrap());
        let others = [
            PassUse::new(jane, "gym-coach", 3),
            PassUse::new(PassSeat::Installation, "gym-coach", 3),
            PassUse::new(john().seat().clone(), "roadmap-coach", 3),
            PassUse::new(john().seat().clone(), "gym-coach", 4),
        ];
        for other in others {
            assert_eq!(desk.serving(&other, None, 1_000), None, "{other:?}");
        }

        desk.forget();
        assert_eq!(desk.serving(&john(), None, 1_000), None);
    }

    #[test]
    fn two_calls_whose_pass_expired_need_one_new_pass_between_them() {
        let mut desk = PassDesk::new();
        let first = signed(&mut desk, &john(), 0, "first");
        assert_eq!(desk.serving(&john(), Some(first.number()), 0), None);

        let second = signed(&mut desk, &john(), 0, "second");
        assert_eq!(
            desk.serving(&john(), Some(first.number()), 0),
            Some(second.clone())
        );
        assert_eq!(desk.serving(&john(), Some(second.number()), 0), None);
        assert_eq!(second.token(), "second");
    }

    #[test]
    fn a_pass_that_was_on_its_way_while_the_account_changed_serves_its_own_caller_alone() {
        let mut desk = PassDesk::new();
        let body = br#"{"expiresIn":300000,"pass":"first"}"#;
        let asked = desk.ask(john(), 0);
        desk.forget();

        let pass = desk.signed(&asked, DoorAnswer::new(200, body)).unwrap();
        assert_eq!(pass.token(), "first");
        assert_eq!(desk.serving(&john(), None, 0), None);

        let next = signed(&mut desk, &john(), 0, "second");
        assert_ne!(next.number(), pass.number());
        assert_eq!(desk.serving(&john(), None, 0), Some(next.clone()));

        desk.signed(&asked, DoorAnswer::new(200, body)).unwrap();
        assert_eq!(desk.serving(&john(), None, 0), Some(next));
    }

    #[test]
    fn an_answer_that_is_no_pass_takes_none_away() {
        let mut desk = PassDesk::new();
        let pass = signed(&mut desk, &john(), 0, "first");
        let mut heard = |status: u16, body: &str| {
            let answer = DoorAnswer::new(status, body.as_bytes());
            let asked = desk.ask(john(), 0);
            desk.signed(&asked, answer).unwrap_err()
        };

        let unreadable = [
            (200, "<html>"),
            (201, r#"{"expiresIn":300000,"pass":"one"}"#),
            (200, r#"{"expiresIn":300000}"#),
            (200, r#"{"expiresIn":300000,"pass":""}"#),
            (200, r#"{"expiresIn":0,"pass":"one"}"#),
            (200, r#"{"expiresIn":600001,"pass":"one"}"#),
        ];
        for (status, body) in unreadable {
            let expected = DoorFault::Refused(PassRefusal::Unreadable);
            assert_eq!(heard(status, body), expected, "{body}");
        }

        for refusal in PassRefusal::ALL {
            let Some(status) = refusal.status() else {
                continue;
            };
            let body = format!(r#"{{"error":"No.","code":"{}"}}"#, refusal.code());
            assert_eq!(heard(status, &body), DoorFault::Refused(refusal), "{body}");
            assert_eq!(heard(418, &body), DoorFault::Lost, "{body}");
        }
        assert_eq!(heard(404, ""), DoorFault::Refused(PassRefusal::NotFound));
        assert_eq!(heard(502, "<html>"), DoorFault::Refused(PassRefusal::Proxy));
        assert_eq!(heard(302, "<html>"), DoorFault::Lost);

        assert_eq!(desk.serving(&john(), None, 0), Some(pass));
    }
}

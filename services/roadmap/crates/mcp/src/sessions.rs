use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use domain::ids::AccountId;

use crate::protocol_version::ProtocolVersion;

// A session's id: 128 bits from the OS, as lowercase hex.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(text: &str) -> SessionId {
        SessionId(text.to_owned())
    }

    pub fn mint() -> Result<SessionId, getrandom::Error> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)?;

        let mut hex = String::with_capacity(32);
        for byte in bytes {
            let _ = write!(hex, "{byte:02x}");
        }
        Ok(SessionId(hex))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The platform's id of the credential a session was opened with, which its revocation names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialKey(Box<str>);

impl CredentialKey {
    pub fn new(id: &str) -> CredentialKey {
        CredentialKey(id.into())
    }
}

// Who holds a session: the account, through the credential that opened it. A session is its holder's alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    account: AccountId,
    credential: CredentialKey,
}

impl Holder {
    pub fn new(account: AccountId, credential: CredentialKey) -> Holder {
        Holder {
            account,
            credential,
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn credential(&self) -> &CredentialKey {
        &self.credential
    }
}

struct Held {
    holder: Holder,
    version: ProtocolVersion,
    idle_until: Instant,
}

// A session's place in an idle order: by when it idles out, then by id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct IdleKey {
    idle_until: Instant,
    session: SessionId,
}

// The sessions and the order they idle out in, the table's and each credential's own, changed only together.
#[derive(Default)]
struct Table {
    held: HashMap<SessionId, Held>,
    idlest: BTreeSet<IdleKey>,
    idlest_by_credential: HashMap<CredentialKey, BTreeSet<IdleKey>>,
}

impl Table {
    pub fn insert(&mut self, id: SessionId, held: Held) {
        let order = IdleKey {
            idle_until: held.idle_until,
            session: id.clone(),
        };
        let credential = held.holder.credential().clone();

        self.idlest.insert(order.clone());
        self.idlest_by_credential.entry(credential).or_default().insert(order);
        self.held.insert(id, held);
    }

    pub fn remove(&mut self, id: &SessionId) -> Option<Held> {
        let held = self.held.remove(id)?;
        let order = IdleKey {
            idle_until: held.idle_until,
            session: id.clone(),
        };
        let credential = held.holder.credential();

        self.idlest.remove(&order);
        let Some(own) = self.idlest_by_credential.get_mut(credential) else {
            return Some(held);
        };
        own.remove(&order);
        if own.is_empty() {
            self.idlest_by_credential.remove(credential);
        }
        Some(held)
    }
}

// Sessions in memory: idle ones end after `IDLE`, past its cap a credential's own idlest goes, past `MAX` the idlest of all.
pub struct Sessions {
    table: Mutex<Table>,
}

impl Sessions {
    pub const IDLE: Duration = Duration::from_secs(30 * 60);
    pub const PER_CREDENTIAL: usize = 100;
    pub const MAX: usize = 10_000;

    pub fn new() -> Sessions {
        Sessions {
            table: Mutex::new(Table::default()),
        }
    }

    pub fn open(
        &self,
        holder: Holder,
        version: ProtocolVersion,
        now: Instant,
    ) -> Result<SessionId, getrandom::Error> {
        let id = SessionId::mint()?;
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);

        let idled: Vec<SessionId> = table
            .idlest
            .iter()
            .take_while(|idled| idled.idle_until <= now)
            .map(|idled| idled.session.clone())
            .collect();
        for idled in &idled {
            table.remove(idled);
        }

        let own_idlest = table
            .idlest_by_credential
            .get(holder.credential())
            .filter(|own| own.len() >= Self::PER_CREDENTIAL)
            .and_then(|own| own.first())
            .map(|own_idlest| own_idlest.session.clone());
        if let Some(own_idlest) = own_idlest {
            table.remove(&own_idlest);
        }

        let idlest = table
            .idlest
            .first()
            .filter(|_| table.held.len() >= Self::MAX)
            .map(|idlest| idlest.session.clone());
        if let Some(idlest) = idlest {
            table.remove(&idlest);
        }

        let held = Held {
            holder,
            version,
            idle_until: now + Self::IDLE,
        };
        table.insert(id.clone(), held);
        Ok(id)
    }

    // The version of a live session of the holder's, which keeps it from idling out; another's is as unknown.
    pub fn touch(&self, id: &SessionId, holder: &Holder, now: Instant) -> Option<ProtocolVersion> {
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        if table.held.get(id)?.holder != *holder {
            return None;
        }

        let held = table.remove(id)?;
        if held.idle_until <= now {
            return None;
        }

        let version = held.version;
        let touched = Held {
            idle_until: now + Self::IDLE,
            ..held
        };
        table.insert(id.clone(), touched);
        Some(version)
    }

    // The version a session of the holder's agreed, live or idled out; another's is as unknown.
    pub fn agreed(&self, id: &SessionId, holder: &Holder) -> Option<ProtocolVersion> {
        let table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let held = table.held.get(id).filter(|held| held.holder == *holder)?;
        Some(held.version)
    }

    // Whether the holder's session was there to end; another's is left as it is.
    pub fn end(&self, id: &SessionId, holder: &Holder) -> bool {
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let owned = table.held.get(id).is_some_and(|held| held.holder == *holder);
        if owned {
            table.remove(id);
        }
        owned
    }

    // How many sessions the credential had opened, each ended now.
    pub fn revoke(&self, credential: &CredentialKey) -> usize {
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let own = table.idlest_by_credential.remove(credential).unwrap_or_default();
        for idled in &own {
            table.remove(&idled.session);
        }
        own.len()
    }
}

impl Default for Sessions {
    fn default() -> Sessions {
        Sessions::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_its_holders_alone_idles_out_and_ends_with_its_credential() {
        let start = Instant::now();
        let version = ProtocolVersion::V2025_03_26;
        let john = Holder::new(AccountId::new("john-doe"), CredentialKey::new("k-john"));
        let jane = Holder::new(AccountId::new("jane-roe"), CredentialKey::new("k-jane"));
        let sessions = Sessions::new();

        let johns = sessions.open(john.clone(), version, start).unwrap();
        let janes = sessions.open(jane.clone(), version, start).unwrap();
        let touched = [
            sessions.touch(&johns, &john, start + Duration::from_secs(60)),
            sessions.touch(&johns, &jane, start + Duration::from_secs(60)),
        ];
        let ended_by_another = sessions.end(&johns, &jane);
        let revoked = sessions.revoke(&CredentialKey::new("k-john"));
        let after_revoke = sessions.touch(&johns, &john, start + Duration::from_secs(120));
        let idled_out = sessions.touch(&janes, &jane, start + Sessions::IDLE);

        assert_eq!(touched, [Some(ProtocolVersion::V2025_03_26), None]);
        assert!(!ended_by_another);
        assert_eq!(revoked, 1);
        assert_eq!([after_revoke, idled_out], [None, None]);
    }

    #[test]
    fn past_its_cap_a_credential_loses_its_own_idlest_session_and_no_one_elses() {
        let start = Instant::now();
        let at = |second: u64| start + Duration::from_secs(second);
        let version = ProtocolVersion::V2025_06_18;
        let john = Holder::new(AccountId::new("john-doe"), CredentialKey::new("k-john"));
        let jane = Holder::new(AccountId::new("jane-roe"), CredentialKey::new("k-jane"));
        let sessions = Sessions::new();

        let janes = sessions.open(jane.clone(), version, at(0)).unwrap();

        let johns: Vec<SessionId> = (1..=100)
            .map(|second| sessions.open(john.clone(), version, at(second)).unwrap())
            .collect();
        sessions.touch(&johns[0], &john, at(200));
        let johns_newest = sessions.open(john.clone(), version, at(300)).unwrap();

        let live = |id: &SessionId, holder: &Holder| sessions.touch(id, holder, at(400)).is_some();
        let johns_live = johns.iter().filter(|id| live(id, &john)).count();
        assert_eq!(Sessions::PER_CREDENTIAL, 100);
        assert_eq!(
            [
                live(&janes, &jane),
                live(&johns[0], &john),
                live(&johns[1], &john),
                live(&johns_newest, &john)
            ],
            [true, true, false, true]
        );
        assert_eq!(johns_live, 99);
    }

    #[test]
    fn past_the_tables_cap_the_session_idle_longest_goes_whoever_holds_it() {
        let start = Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let version = ProtocolVersion::V2025_06_18;
        let holder = |number: u64| {
            Holder::new(
                AccountId::new(&format!("john-doe-{number}")),
                CredentialKey::new(&format!("k-john-{number}")),
            )
        };
        let sessions = Sessions::new();

        let opened: Vec<SessionId> = (0..10_000)
            .map(|number| sessions.open(holder(number), version, at(number)).unwrap())
            .collect();
        sessions.touch(&opened[0], &holder(0), at(20_000));
        let latest = sessions.open(holder(30_000), version, at(30_000)).unwrap();

        let live =
            |id: &SessionId, number: u64| sessions.touch(id, &holder(number), at(40_000)).is_some();
        assert_eq!(Sessions::MAX, 10_000);
        assert_eq!(
            [
                live(&opened[0], 0),
                live(&opened[1], 1),
                live(&opened[2], 2),
                live(&latest, 30_000)
            ],
            [true, false, true, true]
        );
    }
}

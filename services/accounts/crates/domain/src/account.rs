use std::time::Duration;

use uuid::Uuid;

use crate::clock::EpochMillis;
use crate::version::Version;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(Uuid);

impl AccountId {
    pub fn new(id: Uuid) -> Self {
        Self(id)
    }

    pub fn uuid(self) -> Uuid {
        self.0
    }
}

// An address as every row and answer spells it: trimmed, in lower case, with one `@` and a dot inside its domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Email(String);

impl Email {
    // Where Apple's Hide My Email sends a person's mail on from.
    const RELAY: &str = "@privaterelay.appleid.com";
    const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];

    pub fn parse(typed: &str) -> Option<Self> {
        let address = typed.trim_matches(Self::BLANKS).to_ascii_lowercase();
        let has_space = address.bytes().any(|byte| byte.is_ascii_whitespace() || byte == b'\x0b');
        let (local, domain) = address.split_once('@')?;

        let is_whole = !has_space
            && !local.is_empty()
            && !domain.contains('@')
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.');
        is_whole.then_some(Self(address))
    }

    pub fn stored(address: String) -> Self {
        Self(address)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_relay(&self) -> bool {
        self.0.ends_with(Self::RELAY)
    }

    pub fn local_part(&self) -> &str {
        self.0.split('@').next().unwrap_or_default()
    }
}

// The addresses that hold Windmill One without paying, as the deployment lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owners(Vec<String>);

impl Owners {
    pub fn new(listed: &str) -> Self {
        let addresses = listed.split(',').map(|address| address.trim().to_ascii_lowercase());
        Self(addresses.filter(|address| !address.is_empty()).collect())
    }

    pub fn contains(&self, email: &Email) -> bool {
        self.0.contains(&email.0)
    }
}

// The name a person goes by. A typed one is trimmed, 80 bytes at most, and holds nothing that hides or turns its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayName(String);

impl DisplayName {
    pub const MOST_BYTES: usize = 80;

    pub fn parse(typed: &str) -> Option<Self> {
        let name = typed.trim_matches(Email::BLANKS);
        let is_shown = !name.chars().any(|letter| {
            letter.is_control()
                || matches!(letter, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        });

        let is_name = !name.is_empty() && name.len() <= Self::MOST_BYTES && is_shown;
        is_name.then(|| Self(name.to_owned()))
    }

    pub fn from_email(email: &Email) -> Self {
        Self(email.local_part().to_owned())
    }

    pub fn stored(name: String) -> Self {
        Self(name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// When an account was closed, and the instant from which nothing brings it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Close {
    closed_at: EpochMillis,
    final_at: EpochMillis,
}

impl Close {
    pub const GRACE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    pub fn new(closed_at: EpochMillis) -> Self {
        Self {
            closed_at,
            final_at: closed_at.after(Self::GRACE),
        }
    }

    pub fn stored(closed_at: EpochMillis, final_at: EpochMillis) -> Self {
        Self {
            closed_at,
            final_at,
        }
    }

    pub fn closed_at(self) -> EpochMillis {
        self.closed_at
    }

    pub fn final_at(self) -> EpochMillis {
        self.final_at
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    id: AccountId,
    email: Email,
    name: DisplayName,
    close: Option<Close>,
    version: Version,
}

impl Account {
    pub fn new(id: AccountId, email: Email, name: Option<DisplayName>) -> Self {
        Self {
            id,
            name: name.unwrap_or_else(|| DisplayName::from_email(&email)),
            email,
            close: None,
            version: Version::NEW,
        }
    }

    pub fn stored(
        id: AccountId,
        email: Email,
        name: DisplayName,
        close: Option<Close>,
        version: Version,
    ) -> Self {
        Self {
            id,
            email,
            name,
            close,
            version,
        }
    }

    pub fn id(&self) -> AccountId {
        self.id
    }

    pub fn email(&self) -> &Email {
        &self.email
    }

    pub fn name(&self) -> &DisplayName {
        &self.name
    }

    pub fn close(&self) -> Option<Close> {
        self.close
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn renamed(self, name: DisplayName) -> Self {
        Self { name, ..self }
    }

    // A second close keeps the first one's end.
    pub fn closed(self, close: Close) -> Self {
        Self {
            close: self.close.or(Some(close)),
            ..self
        }
    }

    // What a sign-in finds: the account, open again where it was closing, or one that is only waiting to be erased.
    pub fn welcomed(self, now: EpochMillis) -> Welcome {
        match self.close {
            None => Welcome::Standing(self),
            Some(close) if now >= close.final_at => Welcome::Erasing(self),
            Some(_) => Welcome::Revived(Self {
                close: None,
                ..self
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Welcome {
    Standing(Account),
    Revived(Account),
    Erasing(Account),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_one_spelling_and_an_unfinished_one_is_none() {
        let typed = [
            " John.Doe@Example.com\r\n",
            "john@localhost",
            "john@example.",
            "john@.example.com",
            "@example.com",
            "john@doe@example.com",
            "john doe@example.com",
            "john.doe",
            "",
        ];

        let parsed = typed.map(|address| Email::parse(address).map(|email| email.0));

        let mut expected: [Option<String>; 9] = Default::default();
        expected[0] = Some("john.doe@example.com".to_owned());
        assert_eq!(parsed, expected);
    }

    #[test]
    fn a_name_is_kept_as_typed_unless_it_is_blank_too_long_or_hides_its_text() {
        let long = "x".repeat(81);
        let typed = [
            "  John Doe ",
            "Jörg 🚲",
            " ",
            &long,
            "John\u{202e}Doe",
            "John\nDoe",
            "John\u{85}Doe",
        ];

        let parsed = typed.map(|name| DisplayName::parse(name).map(|name| name.0));

        assert_eq!(
            parsed,
            [
                Some("John Doe".to_owned()),
                Some("Jörg 🚲".to_owned()),
                None,
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn a_sign_in_brings_a_closing_account_back_until_its_close_is_final() {
        let closed_at = EpochMillis::new(1_000);
        let account = Account::new(
            AccountId::new(Uuid::from_u128(1)),
            Email::parse("john.doe@example.com").unwrap(),
            None,
        );

        let closed = account.clone().closed(Close::new(closed_at));
        let closed_again = closed.clone().closed(Close::new(EpochMillis::new(2_000)));
        let final_at = closed_at.after(Close::GRACE);

        assert_eq!(closed_again, closed);
        assert_eq!(
            account.clone().welcomed(final_at),
            Welcome::Standing(account.clone())
        );
        assert_eq!(
            closed.clone().welcomed(EpochMillis::new(final_at.get() - 1)),
            Welcome::Revived(account)
        );
        assert_eq!(closed.clone().welcomed(final_at), Welcome::Erasing(closed));
    }
}

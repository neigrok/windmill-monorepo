use std::error::Error;
use std::fmt;
use std::time::Duration;

use crate::account::Email;
use crate::clock::EpochMillis;
use crate::secrets::{Digest, SignInCode};
use crate::version::Version;

// The roadmap whose copy a sign-in brings with it, by its id. Anything longer than an id is dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkSource(String);

impl ForkSource {
    pub const MOST_BYTES: usize = 64;

    pub fn parse(source: &str) -> Option<Self> {
        let is_id = (1..=Self::MOST_BYTES).contains(&source.len())
            && !source.bytes().any(|byte| byte.is_ascii_control());
        is_id.then(|| Self(source.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// One mail that signs a person in, by its link or by its code. Either spends both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInMail {
    link: Digest,
    code: Option<Digest>,
    email: Email,
    ordinal: i64,
    fork_source: Option<ForkSource>,
    created_at: EpochMillis,
    expires_at: EpochMillis,
    spent_at: Option<EpochMillis>,
    tries: u32,
    version: Version,
}

impl SignInMail {
    pub const LIFETIME: Duration = Duration::from_secs(15 * 60);
    pub const MOST_TRIES: u32 = 5;

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        link: Digest,
        code: Option<Digest>,
        email: Email,
        ordinal: i64,
        fork_source: Option<ForkSource>,
        created_at: EpochMillis,
        expires_at: EpochMillis,
        spent_at: Option<EpochMillis>,
        tries: u32,
        version: Version,
    ) -> Self {
        Self {
            link,
            code,
            email,
            ordinal,
            fork_source,
            created_at,
            expires_at,
            spent_at,
            tries,
            version,
        }
    }

    pub fn link(&self) -> &Digest {
        &self.link
    }

    pub fn code(&self) -> Option<&Digest> {
        self.code.as_ref()
    }

    pub fn email(&self) -> &Email {
        &self.email
    }

    pub fn ordinal(&self) -> i64 {
        self.ordinal
    }

    pub fn fork_source(&self) -> Option<&ForkSource> {
        self.fork_source.as_ref()
    }

    pub fn created_at(&self) -> EpochMillis {
        self.created_at
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }

    pub fn spent_at(&self) -> Option<EpochMillis> {
        self.spent_at
    }

    pub fn tries(&self) -> u32 {
        self.tries
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // The link outlives the code's tries: only a use or the clock ends it.
    pub fn spend_link(self, now: EpochMillis) -> Result<Self, LinkRefused> {
        if self.spent_at.is_some() || now >= self.expires_at {
            return Err(LinkRefused);
        }

        Ok(Self {
            spent_at: Some(now),
            ..self
        })
    }

    fn takes_code(&self, now: EpochMillis) -> bool {
        self.code.is_some()
            && self.spent_at.is_none()
            && now < self.expires_at
            && self.tries < Self::MOST_TRIES
    }
}

// A link that signs nobody in: unknown, used or late, which its sender is not told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkRefused;

impl fmt::Display for LinkRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the link is unknown, used or late")
    }
}

impl Error for LinkRefused {}

// What a typed code comes to. A wrong one costs the mail a try, and that is stored before it is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeTry {
    Right(SignInMail),
    Wrong(SignInMail),
    NoneWaiting,
}

// Every mail of one address that is kept, in the order they were sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mailbox {
    email: Email,
    mails: Vec<SignInMail>,
}

impl Mailbox {
    pub const WINDOW: Duration = Duration::from_secs(10 * 60);
    pub const MOST_UNSPENT: usize = 9;

    pub fn new(email: Email, mut mails: Vec<SignInMail>) -> Self {
        mails.sort_by_key(|mail| (mail.created_at, mail.ordinal));
        Self { email, mails }
    }

    // The next mail, numbered after the last: of two written at once the store takes one, so the other counts again.
    pub fn next_mail(
        &self,
        link: Digest,
        code: &SignInCode,
        fork_source: Option<ForkSource>,
        now: EpochMillis,
    ) -> Result<SignInMail, TooManyMails> {
        let since = now.before(Self::WINDOW);
        let unspent = self
            .mails
            .iter()
            .filter(|mail| mail.spent_at.is_none() && mail.created_at >= since)
            .count();
        if unspent >= Self::MOST_UNSPENT {
            return Err(TooManyMails);
        }

        let last = self.mails.iter().map(|mail| mail.ordinal).max().unwrap_or_default();
        Ok(SignInMail {
            link,
            code: Some(code.digest()),
            email: self.email.clone(),
            ordinal: last + 1,
            fork_source,
            created_at: now,
            expires_at: now.after(SignInMail::LIFETIME),
            spent_at: None,
            tries: 0,
            version: Version::NEW,
        })
    }

    // Only the newest mail that still takes a code is tried, so a resend replaces the code before it.
    pub fn try_code(self, typed: &str, now: EpochMillis) -> CodeTry {
        let Some(mail) = self.mails.into_iter().rev().find(|mail| mail.takes_code(now)) else {
            return CodeTry::NoneWaiting;
        };

        if mail.code.as_ref() != Some(&Digest::new(typed)) {
            return CodeTry::Wrong(SignInMail {
                tries: mail.tries + 1,
                ..mail
            });
        }
        CodeTry::Right(SignInMail {
            spent_at: Some(now),
            ..mail
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyMails;

impl fmt::Display for TooManyMails {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the address has {} unused mails of the last {} minutes",
            Mailbox::MOST_UNSPENT,
            Mailbox::WINDOW.as_secs() / 60
        )
    }
}

impl Error for TooManyMails {}

// The one account a store's reviewer signs in to: its code is always this one, and no mail is sent there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    email: Email,
    code: SignInCode,
}

impl Reviewer {
    pub fn new(email: Email, code: SignInCode) -> Self {
        Self { email, code }
    }

    pub fn code_at(&self, email: &Email) -> Option<&SignInCode> {
        (self.email == *email).then_some(&self.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn john() -> Email {
        Email::parse("john.doe@example.com").unwrap()
    }

    fn mail(mailbox: &Mailbox, code: &str, now: EpochMillis) -> SignInMail {
        let link = Digest::new(&format!("link of {code}"));
        mailbox.next_mail(link, &SignInCode::parse(code).unwrap(), None, now).unwrap()
    }

    #[test]
    fn a_link_signs_in_once_within_fifteen_minutes() {
        let start = EpochMillis::new(1_000);
        let late = start.after(SignInMail::LIFETIME);
        let sent = mail(&Mailbox::new(john(), vec![]), "111111", start);

        let spent = sent.clone().spend_link(start).unwrap();

        assert_eq!(spent.spent_at(), Some(start));
        assert_eq!(spent.spend_link(start), Err(LinkRefused));
        assert_eq!(sent.spend_link(late), Err(LinkRefused));
    }

    #[test]
    fn the_newest_mail_takes_five_tries_and_the_one_before_it_none() {
        let start = EpochMillis::new(1_000);
        let first = mail(&Mailbox::new(john(), vec![]), "111111", start);
        let mut second = mail(
            &Mailbox::new(john(), vec![first.clone()]),
            "222222",
            start.after(Duration::from_secs(1)),
        );
        let now = start.after(Duration::from_secs(2));
        let mailbox = Mailbox::new(john(), vec![second.clone(), first.clone()]);

        let right = mailbox.clone().try_code("222222", now);
        for tries in 1..=5 {
            let CodeTry::Wrong(tried) =
                Mailbox::new(john(), vec![second.clone()]).try_code("111111", now)
            else {
                panic!("try {tries} is judged");
            };
            assert_eq!(tried.tries(), tries);
            second = tried;
        }
        let guessed_out = Mailbox::new(john(), vec![second]).try_code("222222", now);

        let CodeTry::Right(spent) = right else {
            panic!("the newest code is right");
        };
        assert_eq!((spent.ordinal(), spent.spent_at()), (2, Some(now)));
        assert_eq!(guessed_out, CodeTry::NoneWaiting);
    }

    #[test]
    fn an_address_has_nine_unused_mails_in_ten_minutes() {
        let start = EpochMillis::new(1_000_000);
        let mut mails = Vec::new();
        for _ in 0..9 {
            mails.push(mail(&Mailbox::new(john(), mails.clone()), "111111", start));
        }
        let code = SignInCode::parse("222222").unwrap();
        let next = |mails: &[SignInMail], now| {
            Mailbox::new(john(), mails.to_vec())
                .next_mail(Digest::new("next"), &code, None, now)
                .map(|mail| mail.ordinal())
        };

        let mut one_used = mails.clone();
        one_used[0] = one_used[0].clone().spend_link(start).unwrap();

        assert_eq!(next(&mails, start), Err(TooManyMails));
        assert_eq!(next(&one_used, start), Ok(10));
        assert_eq!(
            next(
                &mails,
                start.after(Mailbox::WINDOW).after(Duration::from_millis(1))
            ),
            Ok(10)
        );
    }
}

use crate::account::{Account, AccountId, Email, Welcome};
use crate::batch::Batch;
use crate::clock::EpochMillis;
use crate::owed::Owing;
use crate::secrets::Token;
use crate::session::{Session, SessionId, UserAgent};
use crate::sign_in::ForkSource;

// A person who has proven an address, with the ids and the token their sign-in uses where it needs them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub email: Email,
    pub fork_source: Option<ForkSource>,
    pub user_agent: UserAgent,
    pub new_account: AccountId,
    pub session: SessionId,
    pub token: Token,
}

// How an arrival ends: in the account at its address, or turned away until that account is erased everywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    SignedIn { account: Account, batch: Batch },
    Erasing { batch: Batch },
}

impl Arrival {
    pub fn open(self, found: Option<Account>, now: EpochMillis) -> Opening {
        let mut batch = Batch::new();

        // The account is saved though it may not change, so a close written meanwhile makes this sign-in begin again.
        let account = match found.map(|account| account.welcomed(now)) {
            None => {
                let account = Account::new(self.new_account, self.email);
                batch.save_named_account(account.clone());
                account
            }
            Some(Welcome::Standing(account) | Welcome::Revived(account)) => {
                batch.save_account(account.clone());
                account
            }
            Some(Welcome::Erasing(account)) => {
                batch.owe(Owing::AccountEnded {
                    account: account.id(),
                });
                return Opening::Erasing { batch };
            }
        };

        let digest = self.token.digest();
        batch.save_session(Session::new(
            self.session,
            digest,
            account.id(),
            self.user_agent,
            now,
        ));
        if let Some(source) = self.fork_source {
            batch.owe(Owing::fork_followed(account.id(), source, now));
        }

        Opening::SignedIn { account, batch }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::account::{Close, DisplayName};

    fn john_arrives() -> Arrival {
        Arrival {
            email: Email::parse("john.doe@example.com").unwrap(),
            fork_source: ForkSource::parse("learn-to-sail"),
            user_agent: UserAgent::new("Phone".to_owned()),
            new_account: AccountId::new(Uuid::from_u128(1)),
            session: SessionId::new(Uuid::from_u128(2)),
            token: Token::new("john-phone".to_owned()),
        }
    }

    #[test]
    fn a_new_address_makes_its_account_named_to_the_services_with_the_fork_it_followed() {
        let now = EpochMillis::new(1_000);

        let Opening::SignedIn { account, batch } = john_arrives().open(None, now) else {
            panic!("a new address signs in");
        };

        assert_eq!(account.name().as_str(), "john.doe");
        assert_eq!(batch.accounts(), std::slice::from_ref(&account));
        assert_eq!(batch.sessions()[0].account(), account.id());
        assert_eq!(
            batch.owings(),
            [
                Owing::AccountNamed {
                    account: account.id(),
                    name: DisplayName::stored("john.doe".to_owned()),
                },
                Owing::ForkFollowed {
                    account: account.id(),
                    source: ForkSource::parse("learn-to-sail").unwrap(),
                    held_until: EpochMillis::new(16_000),
                },
            ]
        );
    }

    #[test]
    fn an_account_whose_close_is_final_opens_to_nobody_and_owes_its_erasure() {
        let closed_at = EpochMillis::new(1_000);
        let arrival = john_arrives();
        let closed = Account::new(arrival.new_account, arrival.email.clone()).closed(closed_at);
        let mut expected = Batch::new();
        expected.owe(Owing::AccountEnded {
            account: closed.id(),
        });

        let opening = arrival.open(Some(closed), closed_at.after(Close::GRACE));

        assert_eq!(opening, Opening::Erasing { batch: expected });
    }
}

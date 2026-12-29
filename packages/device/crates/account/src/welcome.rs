use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductName};
use sync_replica::sender::server_answer::{ServerAnswer, Tally};

// Why a sign-in does not go on by itself. It stays where it is, and is taken up again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    // A service that has to be asked did not answer.
    Service,
    // One serves a newer app alone.
    Update,
    // The credential is worth nothing any more: the person signs in again.
    Credential,
}

// What a service said to a hello of an account that is not signed in here yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Welcome {
    Known {
        // The products it holds records of the account's in.
        products: BTreeSet<ProductName>,
        // How much of those it counts.
        tallies: BTreeMap<ProductName, Tally>,
    },
    Unknown(Waiting),
}

impl Welcome {
    // None is an answer that did not come. A page that a network puts in the service's place is no answer of it either.
    pub fn new(answer: Option<&ServerAnswer>, account: &AccountId, registry: &Registry) -> Welcome {
        let Some(answer) = answer.filter(|answer| answer.check_body().is_ok()) else {
            return Welcome::Unknown(Waiting::Service);
        };

        if answer.refuses_build() {
            return Welcome::Unknown(Waiting::Update);
        }
        if answer.registry_stop(registry).is_some() {
            return Welcome::Unknown(Waiting::Service);
        }
        if answer.outgrows(registry) {
            return Welcome::Unknown(Waiting::Update);
        }
        if answer.is_unauthenticated(Some(account)) {
            return Welcome::Unknown(Waiting::Credential);
        }

        match answer.holds_records() {
            Some(products) => Welcome::Known {
                products,
                tallies: answer.holdings(),
            },
            None => Welcome::Unknown(Waiting::Service),
        }
    }

    // Whether the account holds records of a product. It counts as if it did where the service did not say: nothing joins an account unasked on a guess.
    pub fn holds(&self, product: &ProductName) -> bool {
        match self {
            Welcome::Known { products, .. } => products.contains(product),
            Welcome::Unknown(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;
    use sync_replica::clock::ClockReading;

    use super::*;

    #[test]
    fn only_the_service_s_own_word_about_this_account_says_what_it_holds() {
        let registry = include_str!("../../../../api-contract/journal/sync/journal.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let account = AccountId::new("John Doe").unwrap();
        let welcome = |status: u16, body: &str| {
            let moment = ClockReading::new(5000, 1000, "first boot");
            let answer = ServerAnswer::new(status, body.as_bytes(), moment.clone(), moment);
            Welcome::new(Some(&answer), &account, &registry)
        };
        let journal = ProductName::new("journal").unwrap();
        let known = |products: &[&ProductName], tally: Option<Tally>| Welcome::Known {
            products: products.iter().map(|product| (*product).clone()).collect(),
            tallies: tally.map(|tally| (journal.clone(), tally)).into_iter().collect(),
        };

        let hello = |of: &str, registry: &str, least: u64, holds: &str| {
            format!(
                r#"{{"as":"{of}","registry":"{registry}","minSchema":{least},"holdsRecords":{{"journal":{holds}}}}}"#
            )
        };
        assert_eq!(
            welcome(200, &hello("John Doe", "journal", 0, "true")),
            known(&[&journal], None)
        );
        assert_eq!(
            welcome(200, &hello("John Doe", "journal", 0, "false")),
            known(&[], None)
        );

        let counted = |holdings: &str| {
            format!(
                r#"{{"as":"John Doe","registry":"journal","minSchema":0,"holdsRecords":{{"journal":true}},"holdings":{holdings}}}"#
            )
        };
        assert_eq!(
            [
                welcome(
                    200,
                    &counted(r#"{"journal":{"count":142,"lastWrittenAt":9000}}"#)
                ),
                welcome(
                    200,
                    &counted(r#"{"journal":{"count":142,"lastWrittenAt":null}}"#)
                ),
                welcome(200, &counted(r#"{"journal":{"count":-1}}"#)),
                welcome(200, &counted("7")),
            ],
            [
                known(&[&journal], Some(Tally::new(142, Some(9000)))),
                known(&[&journal], Some(Tally::new(142, None))),
                known(&[&journal], None),
                known(&[&journal], None),
            ]
        );

        let unknown = [
            welcome(200, &hello("Jane Doe", "journal", 0, "true")),
            welcome(401, r#"{"error":"unauthenticated"}"#),
            welcome(200, &hello("John Doe", "journal", 1_000_000, "true")),
            welcome(426, r#"{"error":"upgrade-required"}"#),
            welcome(200, &hello("John Doe", "gym", 0, "true")),
            welcome(200, "<title>Welcome to the Big Hotel</title>"),
            welcome(200, &hello("John Doe", "journal", 0, "7")),
            welcome(503, r#"{"error":"unavailable"}"#),
            Welcome::new(None, &account, &registry),
        ];
        let why = unknown.map(|welcome| match welcome {
            Welcome::Known { .. } => panic!("the service said nothing of John Doe"),
            Welcome::Unknown(waiting) => waiting,
        });
        assert_eq!(
            why,
            [
                Waiting::Credential,
                Waiting::Credential,
                Waiting::Update,
                Waiting::Update,
                Waiting::Service,
                Waiting::Service,
                Waiting::Service,
                Waiting::Service,
                Waiting::Service,
            ]
        );
        assert!(Welcome::Unknown(Waiting::Service).holds(&journal));
    }
}

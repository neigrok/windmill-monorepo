use std::fmt;

use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};

// Somebody with an account, by the name and the address that their own pages show. Neither is for anybody else, so nothing prints them.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    account: AccountId,
    name: String,
    email: String,
}

impl Person {
    pub fn new(account: AccountId, name: &str, email: &str) -> Person {
        Person {
            account,
            name: name.to_owned(),
            email: email.to_owned(),
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // Some accounts have none.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub(crate) fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .str("account", self.account.as_str())
            .str("name", &self.name)
            .str("email", &self.email)
            .object()
    }

    // None of what a newer build wrote in a form of its own.
    pub(crate) fn parse(kept: &Json) -> Option<Person> {
        let kept =
            kept.as_object().filter(|kept| kept.holds_only(&["account", "name", "email"]))?;
        let text = |member: &str| kept.get(member)?.as_str();

        let account = AccountId::new(text("account")?).ok()?;
        Some(Person::new(account, text("name")?, text("email")?))
    }
}

impl fmt::Debug for Person {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Person")
    }
}

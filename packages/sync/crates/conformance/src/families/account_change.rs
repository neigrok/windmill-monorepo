use sync_core::id::AccountId;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::account_change::change::{AccountChange, Question, SignOutAnswer};
use sync_replica::account_change::standing::StoreStanding;
use sync_replica::account_change::step::{AccountStep, Leaving, Otherwise};
use sync_replica::account_change::stores::{AccountStores, RememberedBy, StandingStore, StoreName};
use sync_replica::model::session::{SessionId, SignInAs};

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

// `account-changes/order.json`: the step one change over several stores takes next, from where each of them stands.
pub fn next_steps(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let Some(stores) = account_stores(input) else {
            return Err(file.malformed(vector, "holds no stores of a host as they stand"));
        };
        let Some(change) = input.get("change").and_then(account_change) else {
            return Err(file.malformed(vector, "change is none a host asks for"));
        };

        let step = said_step(&stores.next_step(&change));
        let answer = ObjectBuilder::new().json("step", step).object();
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

fn account_stores(input: &Json) -> Option<AccountStores> {
    let remembered_by = match input.get("remembers")?.as_str()? {
        "stores" => RememberedBy::EveryStore,
        "seat" => RememberedBy::TheSeat,
        _ => return None,
    };
    let credentials = input.get("credentials")?.as_array()?.iter().map(account_id);
    let credentials = credentials.collect::<Option<Vec<AccountId>>>()?;

    let stores = input.get("stores")?.as_array()?.iter().map(|store| {
        let name = StoreName::new(store.get("name")?.as_str()?);
        Some(StandingStore::new(
            name,
            StoreStanding::decode(store.get("standing")?)?,
        ))
    });
    let mut stores = stores.collect::<Option<Vec<StandingStore>>>()?.into_iter();
    let seat = stores.next()?;
    Some(AccountStores::new(
        remembered_by,
        seat,
        stores.collect(),
        credentials,
    ))
}

fn account_change(change: &Json) -> Option<AccountChange> {
    let account = change.get("account").and_then(account_id);
    let session = change.get("session").and_then(Json::as_str).map(SessionId::new);
    let signing_in = account.clone().map(SignInAs::Account).or(session.map(SignInAs::Session));
    let question = match change.get("question") {
        Some(question) => Some(put_question(question)?),
        None => None,
    };

    match change.get("change")?.as_str()? {
        "resume" => Some(AccountChange::Resume),
        "signIn" => Some(AccountChange::SignIn {
            signing_in: signing_in?,
            question,
        }),
        "cancelSignIn" => Some(AccountChange::CancelSignIn {
            turned_away: signing_in?,
            asked: store_names(change.get("asked")?)?,
        }),
        "signOut" => {
            let answer = match change.get("choice")?.as_str()? {
                "keep" => SignOutAnswer::Keep,
                "discard" => SignOutAnswer::Discard,
                _ => return None,
            };
            Some(AccountChange::SignOut {
                account: account?,
                answered: question.map(|question| (question, answer)),
            })
        }
        "close" => Some(AccountChange::Close(account?)),
        _ => None,
    }
}

fn put_question(question: &Json) -> Option<Question> {
    let answered = Question::answered(store_names(question.get("asked")?)?);
    Some(match question.get("stands")?.as_bool()? {
        true => answered.standing(),
        false => answered,
    })
}

fn account_id(account: &Json) -> Option<AccountId> {
    AccountId::new(account.as_str()?).ok()
}

fn store_names(names: &Json) -> Option<Vec<StoreName>> {
    names.as_array()?.iter().map(|name| name.as_str().map(StoreName::new)).collect()
}

fn said_step(step: &AccountStep) -> Json {
    let said = |name: &str| ObjectBuilder::new().str("step", name);
    let named = |stores: &[StoreName]| {
        Json::Array(stores.iter().map(|store| Json::String(store.as_str().into())).collect())
    };

    let step = match step {
        AccountStep::CancelSignIn { store, turned_away } => {
            let cancelled = said("cancelSignIn").str("store", store.as_str());
            match turned_away {
                SignInAs::Account(account) => cancelled.str("account", account.as_str()),
                SignInAs::Session(session) => cancelled.str("session", session.as_str()),
            }
        }
        AccountStep::ForgetCredential(account) => {
            said("forgetCredential").str("account", account.as_str())
        }
        AccountStep::SignOut { store, leaving } => {
            let left = said("signOut").str("store", store.as_str());
            match leaving {
                Leaving::Keep => left.str("leaves", "keep"),
                Leaving::Discard(Otherwise::Ask) => {
                    left.str("leaves", "discard").str("otherwise", "ask")
                }
                Leaving::Discard(Otherwise::Keep) => {
                    left.str("leaves", "discard").str("otherwise", "keep")
                }
                Leaving::DiscardAll => left.str("leaves", "discardAll"),
            }
        }
        AccountStep::Clear { store, owed } => said("clear")
            .str("store", store.as_str())
            .str("account", owed.account().as_str())
            .str("token", owed.token().as_str()),
        AccountStep::BeginSignIn { store, account } => {
            said("beginSignIn").str("store", store.as_str()).str("account", account.as_str())
        }
        AccountStep::AskSignIn { account, stores } => {
            said("askSignIn").str("account", account.as_str()).json("stores", named(stores))
        }
        AccountStep::CheckSignIn { account, stores } => {
            said("checkSignIn").str("account", account.as_str()).json("stores", named(stores))
        }
        AccountStep::SignIn {
            store,
            account,
            asks,
        } => said("signIn")
            .str("store", store.as_str())
            .str("account", account.as_str())
            .bool("asks", *asks),
        AccountStep::BeginSignOut(stores) => said("beginSignOut").json("stores", named(stores)),
        AccountStep::CheckSignOut(stores) => said("checkSignOut").json("stores", named(stores)),
        AccountStep::DiscardUnsent { store, replica } => {
            said("discardUnsent").str("store", store.as_str()).str("replica", replica.as_str())
        }
        AccountStep::EndSession { store, session } => {
            said("endSession").str("store", store.as_str()).str("session", session.as_str())
        }
        AccountStep::SignedIn(account) => said("signedIn").str("account", account.as_str()),
        AccountStep::SignOutOpen(store) => said("signOutOpen").str("store", store.as_str()),
        AccountStep::Overtaken => said("overtaken"),
        AccountStep::Done => said("done"),
    };
    step.object()
}

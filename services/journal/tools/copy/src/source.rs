use std::collections::BTreeMap;

use echoes::echo_account::EchoesAnswer;
use product_journal::clock::EpochMillis;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool};
use sync_core::digest::{Digest, RowHash};
use sync_core::id::{AccountId, AccountName, RecordId, ScopeKey};
use sync_core::json::Json;
use sync_core::seq::{NameOrder, Seq};
use sync_server::ports::store::Account;

use crate::errors::{CopyError, Finding};
use crate::pulls::{PulledRow, PulledScopes, RecordName};

// One journal scope as the C++ server's own tables tell it: whose it is, and its head.
pub struct SourceScope {
    account: Account,
    seq: Seq,
    digest: Digest,
}

impl SourceScope {
    pub fn account(&self) -> &Account {
        &self.account
    }
}

// A record's values as its C++ table holds them, stamped or not: a pull says nothing of one that has no stamp.
#[derive(Clone, PartialEq)]
pub struct HeldValues(Json);

impl HeldValues {
    // Those a pull tells, and in place of one it does not the table's own default. A body is told by its hash.
    pub fn pulled(name: &RecordName, row: &PulledRow) -> HeldValues {
        let value = |field: &str, unset: Json| row.register(field).cloned().unwrap_or(unset);
        let invitation = |field: &str| value(field, Json::String("pending".into()));

        let values: Box<[Json]> = if name.is_page() {
            let body_hash = RowHash::sha256(row.body().as_bytes()).to_string();
            Box::new([
                Json::String(body_hash.into()),
                value("mood", Json::Null),
                value("energy", Json::Null),
                value("source", Json::String("typed".into())),
            ])
        } else {
            ["placeholder", "privacyLine", "firstPage", "scales"].map(invitation).into()
        };
        HeldValues(Json::Array(values))
    }
}

// The database of the C++ server that answered the pulls.
pub struct SourceDatabase {
    pool: PgPool,
}

impl SourceDatabase {
    pub fn new(connect: PgConnectOptions) -> SourceDatabase {
        SourceDatabase {
            pool: PgPoolOptions::new().max_connections(1).connect_lazy_with(connect),
        }
    }

    // All of it at one instant, in a transaction that cannot write.
    pub async fn read(&self) -> Result<SourceJournal, CopyError> {
        let snapshot = "begin isolation level repeatable read, read only";
        let mut read = self.pool.begin_with(snapshot).await?;

        Ok(SourceJournal {
            scopes: SourceDatabase::read_scopes(&mut read).await?,
            records: SourceDatabase::read_records(&mut read).await?,
            spent: SourceDatabase::read_spent(&mut read).await?,
            answers: SourceDatabase::read_answers(&mut read).await?,
        })
    }

    pub async fn read_scopes(
        connection: &mut PgConnection,
    ) -> Result<BTreeMap<ScopeKey, SourceScope>, CopyError> {
        let found: Vec<(String, i64, String, String, String)> = sqlx::query_as(
            "select scope.key, scope.seq, encode(scope.digest, 'hex'), owner.id::text, owner.name
             from sync_scopes scope join users owner on owner.id = scope.owner
             where scope.key like 'acct:%/journal'",
        )
        .fetch_all(connection)
        .await?;

        let mut scopes = BTreeMap::new();
        for (key, seq, digest, owner, name) in found {
            let unread = |column| CopyError::UnreadSource {
                place: key.as_str().into(),
                column,
            };
            let account = Account::new(
                AccountId::new(&owner).map_err(|_| unread("owner"))?,
                AccountName::new(&name).map_err(|_| unread("owner's name"))?,
                NameOrder::ZERO,
            );
            let scope = SourceScope {
                account,
                seq: Seq::new(seq.cast_unsigned()).ok_or_else(|| unread("seq"))?,
                digest: Digest::parse(&digest).map_err(|_| unread("digest"))?,
            };
            let key = ScopeKey::parse(&key).map_err(|_| unread("key"))?;
            scopes.insert(key, scope);
        }
        Ok(scopes)
    }

    // Every page and every first run's invitations, one the engine never took too, which no pull shows.
    pub async fn read_records(
        connection: &mut PgConnection,
    ) -> Result<BTreeMap<(ScopeKey, RecordName), HeldValues>, CopyError> {
        let found: Vec<(String, String, String, String)> = sqlx::query_as(
            "select 'acct:' || user_id || '/journal', 'page', to_char(day, 'YYYY-MM-DD'),
               json_build_array(encode(sha256(convert_to(body, 'UTF8')), 'hex'), mood, energy,
                 case source when 'spoken' then 'spoken' else 'typed' end)::text
             from journal_page
             union all
             select 'acct:' || user_id || '/journal', 'journalState', 'journalState',
               json_build_array(placeholder, privacy_line, first_page, scales)::text
             from journal_sync_state",
        )
        .fetch_all(connection)
        .await?;

        let mut records = BTreeMap::new();
        for (key, type_name, id, values) in found {
            let unread = |column| CopyError::UnreadSource {
                place: format!("{key} {type_name} {id}").into(),
                column,
            };
            let scope = ScopeKey::parse(&key).map_err(|_| unread("owner"))?;
            let id = Json::String(id.as_str().into());
            let id = RecordId::new(&id).map_err(|_| unread("id"))?;
            let values = Json::parse(values.as_bytes()).map_err(|_| unread("values"))?;
            records.insert(
                (scope, RecordName::new(&type_name, &id)),
                HeldValues(values),
            );
        }
        Ok(records)
    }

    // The spent ids the server holds of the journal. No type of journal's has a life, so it should hold none.
    pub async fn read_spent(
        connection: &mut PgConnection,
    ) -> Result<Vec<(ScopeKey, RecordName)>, CopyError> {
        let found: Vec<(String, String, String)> = sqlx::query_as(
            "select scope_key, type, id from sync_spent
             where scope_key like 'acct:%/journal' order by scope_key, type, id",
        )
        .fetch_all(connection)
        .await?;

        let mut spent = Vec::new();
        for (key, type_name, id) in found {
            let unread = |column| CopyError::UnreadSource {
                place: format!("{key} {type_name} {id}").into(),
                column,
            };
            let scope = ScopeKey::parse(&key).map_err(|_| unread("scope_key"))?;
            let id = Json::String(id.as_str().into());
            let id = RecordId::new(&id).map_err(|_| unread("id"))?;
            spent.push((scope, RecordName::new(&type_name, &id)));
        }
        Ok(spent)
    }

    // What each person asked about Echoes said, one who has written nothing yet too.
    pub async fn read_answers(
        connection: &mut PgConnection,
    ) -> Result<BTreeMap<AccountId, EchoesAnswer>, CopyError> {
        let found: Vec<(String, bool, i64)> = sqlx::query_as(
            "select user_id::text, answer = 'on', answered_at_ms from ai_consent where feature = 'echoes'",
        )
        .fetch_all(connection)
        .await?;

        let mut answers = BTreeMap::new();
        for (owner, is_on, answered_at) in found {
            let account = AccountId::new(&owner).map_err(|_| CopyError::UnreadSource {
                place: format!("the answer of {owner}").into(),
                column: "user_id",
            })?;
            let answered_at = EpochMillis::new(answered_at.cast_unsigned());
            answers.insert(account, EchoesAnswer::new(is_on, answered_at));
        }
        Ok(answers)
    }
}

// What the C++ server's tables say of the journal beside the pulls, which are held to it.
pub struct SourceJournal {
    scopes: BTreeMap<ScopeKey, SourceScope>,
    records: BTreeMap<(ScopeKey, RecordName), HeldValues>,
    spent: Vec<(ScopeKey, RecordName)>,
    answers: BTreeMap<AccountId, EchoesAnswer>,
}

impl SourceJournal {
    pub fn scopes(&self) -> &BTreeMap<ScopeKey, SourceScope> {
        &self.scopes
    }

    pub fn answers(&self) -> &BTreeMap<AccountId, EchoesAnswer> {
        &self.answers
    }

    // Every scope pulled and no other, each pull summing to the digest the server keeps, and no value left out of it.
    pub fn prove(&self, pulled: &PulledScopes) -> Result<(), CopyError> {
        for (key, source) in &self.scopes {
            let Some(scope) = pulled.scopes().get(key) else {
                return Err(CopyError::NotPulled { scope: key.clone() });
            };

            let summed = scope.summed_digest();
            if summed != scope.digest() {
                return Err(CopyError::Unproven {
                    scope: key.clone(),
                    told: scope.digest(),
                    summed,
                });
            }
            let pulled_head = (scope.seq(), scope.digest());
            let held_head = (source.seq, source.digest);
            if pulled_head != held_head {
                return Err(CopyError::Moved {
                    scope: key.clone(),
                    pulled: pulled_head,
                    held: held_head,
                });
            }
        }
        if let Some(other) = pulled.scopes().keys().find(|key| !self.scopes.contains_key(key)) {
            return Err(CopyError::NotHeld {
                scope: other.clone(),
            });
        }

        let mut unmatched = self.records.clone();
        let mut findings = Vec::new();
        for (key, scope) in pulled.scopes() {
            for (name, row) in scope.rows() {
                let held = unmatched.remove(&(key.clone(), name.clone()));
                if held != Some(HeldValues::pulled(name, row)) {
                    let rule = "its C++ table holds other values than were pulled";
                    findings.push(Finding::record(key, name, rule));
                }
            }
        }
        for (key, name) in unmatched.keys() {
            findings.push(Finding::record(
                key,
                name,
                "its C++ table holds it, and it was not pulled",
            ));
        }
        for (key, name) in &self.spent {
            let rule = "sync_spent holds it, and no type of journal's has a life";
            findings.push(Finding::record(key, name, rule));
        }

        if !findings.is_empty() {
            return Err(CopyError::PulledOtherwise(findings));
        }
        Ok(())
    }
}

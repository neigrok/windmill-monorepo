use std::collections::BTreeMap;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use sync_core::digest::Digest;
use sync_core::id::{AccountId, AccountName, ScopeKey};
use sync_core::seq::{NameOrder, Seq};
use sync_server::ports::store::Account;

use crate::counts::RecordCounts;
use crate::errors::CopyError;
use crate::pulls::PulledScopes;

// One gym scope as the C++ server's own tables tell it: whose it is, and its head.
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

// The database of the C++ server that answered the pulls, read after them: a pull closes a workout left open for hours.
pub struct SourceDatabase {
    pool: PgPool,
}

impl SourceDatabase {
    // Each of gym's types, the table that server keeps it in, and that table's owner column.
    pub const TYPED_TABLES: [(&str, &str, &str); 13] = [
        ("exercise", "gym_exercises", "created_by"),
        ("exerciseName", "gym_exercise_names", "user_id"),
        ("message", "gym_messages", "user_id"),
        ("note", "gym_notes", "user_id"),
        ("prefs", "gym_preferences", "user_id"),
        ("proposal", "gym_proposals", "user_id"),
        ("routine", "gym_routines", "user_id"),
        ("routineCreation", "gym_routine_creations", "user_id"),
        ("session", "gym_sessions", "user_id"),
        ("set", "gym_sets", "user_id"),
        ("thread", "gym_threads", "user_id"),
        ("weighin", "gym_bodyweight", "user_id"),
        ("workoutProposal", "gym_workout_proposals", "user_id"),
    ];

    pub fn new(connect: PgConnectOptions) -> SourceDatabase {
        SourceDatabase {
            pool: PgPoolOptions::new().max_connections(1).connect_lazy_with(connect),
        }
    }

    // All of it at one instant, in a transaction that cannot write.
    pub async fn read(&self) -> Result<SourceGym, CopyError> {
        let snapshot = "begin isolation level repeatable read, read only";
        let mut read = self.pool.begin_with(snapshot).await?;

        Ok(SourceGym {
            scopes: SourceDatabase::read_scopes(&mut read).await?,
            counts: SourceDatabase::read_counts(&mut read).await?,
            unstamped: SourceDatabase::count_unstamped(&mut read).await?,
            links: SourceDatabase::count_links(&mut read).await?,
        })
    }

    pub async fn read_scopes(
        connection: &mut PgConnection,
    ) -> Result<BTreeMap<ScopeKey, SourceScope>, CopyError> {
        let found: Vec<(String, i64, String, String, String)> = sqlx::query_as(
            "select scope.key, scope.seq, encode(scope.digest, 'hex'), owner.id::text, owner.name
             from sync_scopes scope join users owner on owner.id = scope.owner
             where scope.key like 'acct:%/gym'",
        )
        .fetch_all(connection)
        .await?;

        let mut scopes = BTreeMap::new();
        for (key, seq, digest, owner, name) in found {
            let unread = |column| CopyError::UnreadHead {
                key: key.as_str().into(),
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

    // Every owned row of the typed tables, one the engine never took too, which no pull shows; and every spent id.
    pub async fn read_counts(connection: &mut PgConnection) -> Result<RecordCounts, CopyError> {
        let owned_rows = SourceDatabase::TYPED_TABLES.map(|(type_name, table, owner)| {
            format!(
                "select 'acct:' || {owner} || '/gym', '{type_name}', count(*), 0::bigint
                 from {table} where {owner} is not null group by {owner}"
            )
        });
        let spent_ids = "select scope_key, type, 0::bigint, count(*)
             from sync_spent where scope_key like 'acct:%/gym' group by scope_key, type";
        let counting = format!("{} union all {spent_ids}", owned_rows.join(" union all "));
        let counted: Vec<(String, String, i64, i64)> =
            sqlx::query_as(AssertSqlSafe(counting)).fetch_all(connection).await?;

        let mut counts = RecordCounts::new();
        for (key, type_name, alive, spent) in counted {
            let scope = ScopeKey::parse(&key).map_err(|_| CopyError::UnreadHead {
                key: key.as_str().into(),
                column: "key",
            })?;
            counts.add(
                &scope,
                &type_name,
                alive.cast_unsigned(),
                spent.cast_unsigned(),
            );
        }
        Ok(counts)
    }

    // Each column's values beside no stamp, which no pull shows; `text_stamp` has no `text`, so every row counts there.
    pub async fn count_unstamped(
        connection: &mut PgConnection,
    ) -> Result<Vec<UnstampedColumn>, CopyError> {
        let unstamped = SourceDatabase::TYPED_TABLES.map(|(_, table, owner)| {
            format!(
                "select '{table}', left(stamp.key, -6), count(*)
                 from {table} typed, jsonb_each(to_jsonb(typed)) stamp
                 where {owner} is not null and stamp.key like '%\\_stamp' and stamp.value in ('null', '\"\"')
                   and coalesce(to_jsonb(typed) -> left(stamp.key, -6), '\"\"') <> 'null'
                 group by stamp.key"
            )
        });
        let counting = format!("{} order by 1, 2", unstamped.join(" union all "));
        let counted: Vec<(String, String, i64)> =
            sqlx::query_as(AssertSqlSafe(counting)).fetch_all(connection).await?;

        let columns = counted.into_iter().map(|(table, column, values)| UnstampedColumn {
            table: table.into(),
            column: column.into(),
            values: values.cast_unsigned(),
        });
        Ok(columns.collect())
    }

    // Every share link, ended or expired too: one that was revoked still says so to whoever opens it.
    pub async fn count_links(connection: &mut PgConnection) -> Result<u64, CopyError> {
        let links: i64 = sqlx::query_scalar(
            "select (select count(*) from gym_session_shares) + (select count(*) from gym_log_shares)",
        )
        .fetch_one(connection)
        .await?;
        Ok(links.cast_unsigned())
    }
}

// How many values of one column the engine never stamped, so the copy leaves them behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnstampedColumn {
    table: Box<str>,
    column: Box<str>,
    values: u64,
}

impl UnstampedColumn {
    pub fn place(&self) -> Box<str> {
        format!("{}.{}", self.table, self.column).into()
    }

    pub fn values(&self) -> u64 {
        self.values
    }
}

// What the C++ server's tables say of gym beside the pulls, which are held to it.
pub struct SourceGym {
    scopes: BTreeMap<ScopeKey, SourceScope>,
    counts: RecordCounts,
    unstamped: Vec<UnstampedColumn>,
    links: u64,
}

impl SourceGym {
    pub fn scopes(&self) -> &BTreeMap<ScopeKey, SourceScope> {
        &self.scopes
    }

    pub fn unstamped(&self) -> &[UnstampedColumn] {
        &self.unstamped
    }

    // Every scope pulled and no other, each pull summing to the digest the server keeps, no row or spent id left out.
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

        let pulled_counts = pulled.counts();
        if let Some((scope, type_name)) = self.counts.find_difference(&pulled_counts) {
            return Err(CopyError::CountOther {
                scope: scope.clone(),
                type_name: type_name.into(),
                held: self.counts.type_counts(scope, type_name),
                pulled: pulled_counts.type_counts(scope, type_name),
            });
        }
        if let Some(other) = pulled.scopes().keys().find(|key| !self.scopes.contains_key(key)) {
            return Err(CopyError::NotHeld {
                scope: other.clone(),
            });
        }

        Ok(())
    }

    // A link is never left behind unsaid: whoever was sent one still opens it, so a table must take it first.
    pub fn refuse_links(&self) -> Result<(), CopyError> {
        if self.links > 0 {
            return Err(CopyError::LinksUntaken { links: self.links });
        }
        Ok(())
    }
}

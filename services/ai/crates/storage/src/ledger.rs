use crate::{Cause, LedgerError, rows};
use ai_domain::*;
use sqlx::{
    Acquire, ConnectOptions, Connection, PgConnection, PgPool, Postgres,
    pool::PoolConnection,
    postgres::{PgConnectOptions, PgPoolOptions, PgRow},
};
use std::{str::FromStr, sync::Arc, time::Duration};
use tokio::sync::Mutex;

const SERVICE_LOCK: i64 = 6_291_402_738_116_021;
const RETENTION_MS: i64 = 90 * 86_400_000;
const ABANDONED_REPLIES: usize = 3;
pub const STATEMENT_TIMEOUT: Duration = Duration::from_millis(4500);

struct Session {
    connection: PoolConnection<Postgres>,
    abandoned: bool,
}

impl Session {
    async fn alive(&mut self) -> bool {
        for _ in 0..ABANDONED_REPLIES {
            if self.connection.ping().await.is_ok() {
                if self.abandoned {
                    self.abandoned = sqlx::raw_sql("ROLLBACK")
                        .execute(&mut *self.connection)
                        .await
                        .is_err();
                }
                return !self.abandoned;
            }
        }
        false
    }
}

#[derive(Clone)]
pub struct Ledger {
    pool: PgPool,
    writer: Arc<Mutex<Option<Session>>>,
    tiers: Arc<TierTable>,
    prices: Arc<PriceBook>,
    instance: Arc<String>,
}

impl Ledger {
    pub async fn connect(
        url: &str,
        tiers: TierTable,
        prices: PriceBook,
    ) -> Result<Self, LedgerError> {
        tiers
            .validate(&prices)
            .map_err(|_| StaticCode::InvalidRequest)?;
        let options = PgConnectOptions::from_str(url)?.disable_statement_logging();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(STATEMENT_TIMEOUT)
            .after_connect(|connection, _| {
                Box::pin(async move {
                    sqlx::query(sqlx::AssertSqlSafe(format!(
                        "SET statement_timeout = '{}ms'",
                        STATEMENT_TIMEOUT.as_millis()
                    )))
                    .execute(&mut *connection)
                    .await?;
                    sqlx::query("SET lock_timeout = '2s'")
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query("SET idle_in_transaction_session_timeout = '10s'")
                        .execute(&mut *connection)
                        .await?;
                    Ok(())
                })
            })
            .connect_with(options)
            .await?;
        sqlx::migrate!("../../migrations").run(&pool).await?;
        Ok(Self {
            pool,
            writer: Arc::new(Mutex::new(None)),
            tiers: Arc::new(tiers),
            prices: Arc::new(prices),
            instance: Arc::new(uuid::Uuid::new_v4().to_string()),
        })
    }

    pub async fn acquire_lock(&self) -> Result<bool, LedgerError> {
        let mut writer = self.writer.lock().await;
        if let Some(session) = writer.as_mut()
            && session.alive().await
        {
            return Ok(true);
        }
        *writer = None;
        let mut connection = self.pool.acquire().await?;
        let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(SERVICE_LOCK)
            .fetch_one(&mut *connection)
            .await?;
        if held {
            connection.close_on_drop();
            *writer = Some(Session {
                connection,
                abandoned: false,
            });
        }
        Ok(held)
    }

    pub async fn lock_alive(&self) -> bool {
        let mut writer = self.writer.lock().await;
        let Some(session) = writer.as_mut() else {
            return false;
        };
        if session.alive().await {
            return true;
        }
        *writer = None;
        false
    }

    async fn write<T>(
        &self,
        operation: impl AsyncFnOnce(&mut PoolConnection<Postgres>) -> Result<T, LedgerError>,
    ) -> Result<T, LedgerError> {
        let mut writer = self.writer.lock().await;
        let session = writer.as_mut().ok_or(Cause::LockNotHeld)?;
        if session.abandoned && !session.alive().await {
            *writer = None;
            return Err(Cause::LockNotHeld.into());
        }
        session.abandoned = true;
        let result = operation(&mut session.connection).await;
        session.abandoned = session.connection.ping().await.is_err();
        result
    }

    pub async fn prepare(&self, identity: &Identity, now: i64) -> Result<Preparation, LedgerError> {
        let mut result = Preparation::default();
        if identity.background() {
            return Ok(result);
        }
        let Principal::Account(account) = &identity.principal else {
            return Ok(result);
        };
        if let Some(installation) = &identity.installation {
            Principal::new("installation", installation.clone())?;
            let binding = "SELECT account_id FROM ai_bindings WHERE installation_id=$1";
            let mut bound: Option<String> = sqlx::query_scalar(binding)
                .bind(installation)
                .fetch_optional(&self.pool)
                .await?;
            if bound.is_none() {
                bound = self.write(async |connection| {
                    let inserted = sqlx::query("INSERT INTO ai_bindings(installation_id,account_id,bound_at) VALUES($1,$2,$3) ON CONFLICT(installation_id) DO NOTHING").bind(installation).bind(account).bind(now).execute(&mut **connection).await?;
                    if inserted.rows_affected() == 1 {
                        result
                            .events
                            .push(LedgerEvent::InstallationBind { outcome: "ok" });
                    }
                    Ok(sqlx::query_scalar(binding)
                        .bind(installation)
                        .fetch_optional(&mut **connection)
                        .await?)
                })
                .await?;
            }
            if bound.is_some_and(|existing| existing != *account) {
                result.events.push(LedgerEvent::InstallationBind {
                    outcome: "binding_contradiction",
                });
            }
        }
        if !(identity.owner_grant && identity.plan == Plan::One) {
            return Ok(result);
        }
        let mut connection = self.pool.acquire().await?;
        if !grants_in_force(&mut connection, account, now, Purpose::Read)
            .await?
            .is_empty()
        {
            return Ok(result);
        }
        drop(connection);
        let month = Period::month(now)?;
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let active = !grants_in_force(&mut tx, account, now, Purpose::Read)
                .await?
                .is_empty();
            let prior: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_grants WHERE account_id=$1 AND source='owner' AND period_start=$2)").bind(account).bind(month.start).fetch_one(&mut *tx).await?;
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM ai_grants WHERE source='owner' AND period_start=$1",
            )
            .bind(month.start)
            .fetch_one(&mut *tx)
            .await?;
            match owner_grant(
                active,
                prior,
                u64::try_from(count).map_err(|_| Cause::Decode)?,
                self.tiers.owner_grants_max,
            ) {
                OwnerGrantDecision::Existing => {}
                OwnerGrantDecision::Cap => result.events.push(LedgerEvent::OwnerGrant {
                    outcome: "owner_grant_cap",
                }),
                OwnerGrantDecision::Fund => {
                    let reference = format!("{}:{}:{}", account.len(), account, month.start);
                    create_grant(
                        &mut tx,
                        &reference,
                        account,
                        GrantSource::Owner,
                        month,
                        self.tiers.row(Tier::One)?.amount,
                    )
                    .await?;
                    result
                        .events
                        .push(LedgerEvent::OwnerGrant { outcome: "ok" });
                }
            }
            tx.commit().await?;
            Ok(result)
        })
        .await
    }

    pub async fn lookup(
        &self,
        principal: &Principal,
        caller: &CallerId,
    ) -> Result<Option<Call>, LedgerError> {
        let mut connection = self.pool.acquire().await?;
        lookup(&mut connection, principal, caller).await
    }

    pub async fn allowance(&self, identity: &Identity, now: i64) -> Result<Allowance, LedgerError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?;
        let scope = scope(&mut tx, &self.tiers, identity, now, Purpose::Read).await?;
        let own = scope.own.balance()?;
        let row = self.tiers.row(scope.tier)?;
        let mut code = StaticCode::Ok;
        let mut budget_resets_at = None;
        if scope.bound {
            code = StaticCode::DeviceBound;
        } else if scope.in_flight >= i64::from(row.in_flight) {
            code = StaticCode::ConcurrencyExhausted;
        } else if own.remaining == NanoUsd::ZERO {
            code = own.kind.refusal();
            budget_resets_at = own.resets_at;
        } else {
            for budget in scope.month.iter().chain(&scope.day) {
                if budget.limit.remaining(budget.spent, budget.held)? == NanoUsd::ZERO {
                    code = budget.kind.refusal();
                    budget_resets_at = budget.period.map(|period| period.end);
                    break;
                }
            }
            if code == StaticCode::Ok
                && scope
                    .hour
                    .as_ref()
                    .map(BackgroundCeiling::remaining)
                    .transpose()?
                    == Some(NanoUsd::ZERO)
            {
                code = StaticCode::BackgroundHour;
            }
        }
        let result = Allowance {
            tier: scope.tier,
            period: scope.period,
            limit: own.limit,
            used: own.spent,
            reserved: own.held,
            remaining: own.remaining,
            resets_at: own.resets_at,
            budget_resets_at,
            code,
            text: row.text,
            transcription: row.transcription,
        };
        tx.commit().await?;
        Ok(result)
    }

    pub async fn admit(
        &self,
        request: Admission,
        now: i64,
    ) -> Result<AdmissionOutcome, LedgerError> {
        let capability = request.reservation.capability();
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            if let Some(call) = lookup(&mut tx, &request.identity.principal, &request.caller_id).await?
            {
                replay_call(call.capability, capability)?;
                return Ok(AdmissionOutcome::Existing(call));
            }
            let scope = scope(&mut tx, &self.tiers, &request.identity, now, Purpose::Admit).await?;
            let rule = self.tiers.row(scope.tier)?;
            admission_gate(
                scope.bound,
                capability,
                rule,
                u64::try_from(scope.in_flight).map_err(|_| Cause::Decode)?,
            )?;
            let route = match capability {
                Capability::Text => self.tiers.route(scope.tier, request.requested)?,
                Capability::Transcription => ModelRoute {
                    provider: self.tiers.transcription.provider,
                    model: self.tiers.transcription.model.clone(),
                    served: request.requested,
                },
            };
            if route != request.expected_route {
                return Err(Cause::StaleRoute.into());
            }
            if fuse(&mut tx, route.provider, self.tiers.hourly_fuse, now)
                .await?
                .paused
            {
                return Err(StaticCode::Paused.into());
            }
            let price = self.prices.model(route.provider, &route.model)?;
            let (max_tokens, reservation, slices, own) = match request.reservation {
                Reservation::Text(text) => {
                    let text = price.reserve_text(text, rule.output_ceiling)?;
                    let own = scope.own.draw(text.least()?)?;
                    let (cap, cost) = text.fit(&scope.limits(&own)?)?;
                    (
                        Some(i32::try_from(cap).map_err(|_| StaticCode::InvalidRequest)?),
                        cost,
                        0_i32,
                        own,
                    )
                }
                Reservation::Transcription => {
                    let cost = price.audio_rate()?;
                    let own = scope.own.draw(cost)?;
                    for (remaining, refusal) in &scope.limits(&own)? {
                        if cost > *remaining {
                            return Err((*refusal).into());
                        }
                    }
                    (None, cost, 1_i32, own)
                }
            };
            let month = Period::month(now)?;
            let row = sqlx::query("INSERT INTO ai_calls(principal_kind,principal_id,caller_id,capability,tier,requested,provider,model,served,price_version,label,client,state,reservation,held,max_tokens,slices,month_start,instance,created_at,attempt) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'reserved',$13,$13,$14,$15,$16,$17,$18,$19) RETURNING *")
                .bind(request.identity.principal.kind()).bind(request.identity.principal.id()).bind(request.caller_id.as_str()).bind(capability.as_str()).bind(scope.tier.as_str()).bind(request.requested.as_str()).bind(route.provider.as_str()).bind(&route.model).bind(route.served.as_str()).bind(&self.prices.version).bind(self.tiers.label(&request.label)).bind(request.identity.client.as_str()).bind(reservation.nanos()).bind(max_tokens).bind(slices).bind(month.start).bind(self.instance.as_str()).bind(now).bind(request.attempt.as_str()).fetch_one(&mut *tx).await?;
            let call = rows::call(&row)?;
            for budget in scope.budgets(&own) {
                sqlx::query("INSERT INTO ai_call_budgets(call_id,budget_id) VALUES($1,$2)")
                    .bind(call.id)
                    .bind(budget.id.ok_or(Cause::Invariant)?)
                    .execute(&mut *tx)
                    .await?;
            }
            snapshot_price(&mut tx, call.id, price).await?;
            move_money(
                &mut tx,
                &self.tiers,
                &call,
                month.start,
                Draw::default(),
                Draw {
                    spent: NanoUsd::ZERO,
                    held: reservation,
                },
                now,
            )
            .await?;
            tx.commit().await?;
            Ok(AdmissionOutcome::Admitted(call))
        })
        .await
    }

    pub async fn withdraw(
        &self,
        admission: &Admission,
        now: i64,
    ) -> Result<Option<i64>, LedgerError> {
        let principal = &admission.identity.principal;
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let Some(row) = sqlx::query("SELECT * FROM ai_calls WHERE principal_kind=$1 AND principal_id=$2 AND caller_id=$3 AND attempt=$4 AND state='reserved' AND instance=$5 FOR UPDATE").bind(principal.kind()).bind(principal.id()).bind(admission.caller_id.as_str()).bind(admission.attempt.as_str()).bind(self.instance.as_str()).fetch_optional(&mut *tx).await? else {
                return Ok(None);
            };
            let id: i64 = rows::value(&row, "id")?;
            settle(
                &mut tx,
                &self.tiers,
                &row,
                Settlement {
                    charge: Charge::Unconsumed,
                    stop: None,
                    code: Some(StaticCode::AccountingUnavailable),
                    provider_request_id: None,
                },
                now,
            )
            .await?;
            sqlx::query("DELETE FROM ai_calls WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(Some(id))
        })
        .await
    }

    pub async fn dispatch(&self, id: i64, now: i64) -> Result<(), LedgerError> {
        self.write(async |connection| {
            let result = sqlx::query("UPDATE ai_calls SET state='dispatched',dispatched_at=$2 WHERE id=$1 AND state='reserved' AND instance=$3").bind(id).bind(now).bind(self.instance.as_str()).execute(&mut **connection).await?;
            if result.rows_affected() != 1 {
                return Err(StaticCode::Conflict.into());
            }
            Ok(())
        })
        .await
    }

    pub async fn fund(&self, request: Fund, _now: i64) -> Result<GrantOutcome, LedgerError> {
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let existing = subscription_grant(&mut tx, &request.reference).await?;
            let decision = request.decide(existing.as_ref())?;
            match decision {
                FundDecision::Fund => {
                    create_grant(
                        &mut tx,
                        &request.reference,
                        &request.account_id,
                        GrantSource::Subscription,
                        request.period,
                        self.tiers.row(Tier::One)?.amount,
                    )
                    .await?
                }
                FundDecision::Record { grant, period } => {
                    let budget_id: i64 = sqlx::query_scalar("UPDATE ai_grants SET period_start=$2,requested_start=$2 WHERE id=$1 RETURNING budget_id").bind(grant).bind(period.start).fetch_one(&mut *tx).await?;
                    sqlx::query("UPDATE ai_budgets SET period_start=$2,budget_key=$3 WHERE id=$1")
                        .bind(budget_id)
                        .bind(period.start)
                        .bind(rows::grant_budget_key(
                            GrantSource::Subscription,
                            &request.reference,
                            period,
                        ))
                        .execute(&mut *tx)
                        .await?;
                }
                FundDecision::Replay | FundDecision::Conflict => return Ok(decision.outcome()),
            }
            tx.commit().await?;
            Ok(decision.outcome())
        })
        .await
    }

    pub async fn close(
        &self,
        reference: &str,
        closed_at: i64,
    ) -> Result<GrantOutcome, LedgerError> {
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let Some(grant) = subscription_grant(&mut tx, reference).await? else {
                return Ok(GrantOutcome::NotFound);
            };
            sqlx::query("UPDATE ai_grants SET closed_at=$2 WHERE id=$1")
                .bind(grant.id)
                .bind(grant.close_at(closed_at)?)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(GrantOutcome::Ok)
        })
        .await
    }

    pub async fn reopen(&self, reference: &str) -> Result<GrantOutcome, LedgerError> {
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let Some(grant) = subscription_grant(&mut tx, reference).await? else {
                return Ok(GrantOutcome::NotFound);
            };
            sqlx::query("UPDATE ai_grants SET closed_at=NULL WHERE id=$1")
                .bind(grant.id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(GrantOutcome::Ok)
        })
        .await
    }

    pub async fn settle(
        &self,
        id: i64,
        settlement: Settlement,
        now: i64,
    ) -> Result<SettlementOutcome, LedgerError> {
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let row = call_row(&mut tx, id).await?;
            let result = settle(&mut tx, &self.tiers, &row, settlement, now).await?;
            tx.commit().await?;
            Ok(result)
        })
        .await
    }

    pub async fn extend_live(
        &self,
        id: i64,
        progress: LiveProgress,
        now: i64,
    ) -> Result<Call, LedgerError> {
        validate_audio(progress.audio_bytes, progress.audio_seconds, progress.turns)?;
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let row = call_row(&mut tx, id).await?;
            let call = rows::call(&row)?;
            if call.state != CallState::Dispatched || call.capability != Capability::Transcription {
                return Err(StaticCode::Conflict.into());
            }
            if progress.is_replay(&call) {
                return Ok(call);
            }
            let grants = match (&call.principal, call.tier) {
                (Principal::Account(account), Tier::One) => {
                    grants_in_force(&mut tx, account, now, Purpose::Admit).await?
                }
                _ => GrantsInForce::default(),
            };
            let fuse_open = fuse(&mut tx, call.route.provider, self.tiers.hourly_fuse, now)
                .await?
                .paused;
            let price_row = sqlx::query("SELECT * FROM ai_call_prices WHERE call_id=$1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
            let price = rows::price(&price_row, &call)?;
            let slice = progress.reserve(
                &call,
                &price,
                LiveCapacity {
                    applied: rows::money(&row, "applied")?,
                    held: rows::money(&row, "held")?,
                    grants,
                    fuse_open,
                },
            )?;
            let last_leg: i64 = sqlx::query_scalar("SELECT budget_id FROM ai_call_budgets WHERE call_id=$1 ORDER BY reserved_before DESC LIMIT 1").bind(id).fetch_one(&mut *tx).await?;
            if last_leg != slice.budget_id {
                sqlx::query("INSERT INTO ai_call_budgets(call_id,budget_id,reserved_before) VALUES($1,$2,$3)").bind(id).bind(slice.budget_id).bind(call.reservation.nanos()).execute(&mut *tx).await?;
            }
            move_money(
                &mut tx,
                &self.tiers,
                &call,
                rows::value(&row, "month_start")?,
                slice.from,
                slice.to,
                now,
            )
            .await?;
            let row = sqlx::query("UPDATE ai_calls SET reservation=$2,applied=$3,held=$4,audio_bytes=$5,audio_seconds=$6,turns=$7,slices=$8 WHERE id=$1 AND state='dispatched' RETURNING *").bind(id).bind(slice.reservation.nanos()).bind(slice.to.spent.nanos()).bind(slice.to.held.nanos()).bind(i64::try_from(progress.audio_bytes).map_err(|_| StaticCode::InvalidRequest)?).bind(i64::try_from(progress.audio_seconds).map_err(|_| StaticCode::InvalidRequest)?).bind(i32::try_from(progress.turns).map_err(|_| StaticCode::InvalidRequest)?).bind(i32::try_from(progress.slice).map_err(|_| StaticCode::InvalidRequest)?).fetch_one(&mut *tx).await?;
            let call = rows::call(&row)?;
            tx.commit().await?;
            Ok(call)
        })
        .await
    }

    pub async fn correct(
        &self,
        id: i64,
        cost: NanoUsd,
        _now: i64,
    ) -> Result<SettlementOutcome, LedgerError> {
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let row = call_row(&mut tx, id).await?;
            let call = rows::call(&row)?;
            let delta = call.correction(cost)?;
            let replay = delta == 0 && call.original_charge.is_some();
            if !replay {
                move_money(
                    &mut tx,
                    &self.tiers,
                    &call,
                    rows::value(&row, "month_start")?,
                    Draw {
                        spent: call.charged.ok_or(Cause::Invariant)?,
                        held: NanoUsd::ZERO,
                    },
                    Draw {
                        spent: cost,
                        held: NanoUsd::ZERO,
                    },
                    call.ended_at.ok_or(Cause::Invariant)?,
                )
                .await?;
                sqlx::query("UPDATE ai_calls SET original_charge=COALESCE(original_charge,charged),charged=$2,applied=$2 WHERE id=$1 AND state='assumed'").bind(id).bind(cost.nanos()).execute(&mut *tx).await?;
            }
            let legs = legs(&mut tx, call.id).await?.count();
            tx.commit().await?;
            Ok(SettlementOutcome {
                state: CallState::Assumed,
                charged: cost,
                excess: if replay {
                    NanoUsd::ZERO
                } else {
                    NanoUsd::new(cost.nanos().saturating_sub(call.reservation.nanos()).max(0))?
                },
                replay,
                legs,
            })
        })
        .await
    }

    pub async fn call(&self, id: i64) -> Result<Option<Call>, LedgerError> {
        let row = sqlx::query("SELECT * FROM ai_calls WHERE id=$1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(rows::call).transpose()
    }

    pub async fn calls(
        &self,
        state: Option<CallState>,
        since: Option<i64>,
        caller: Option<&CallerId>,
        before: Option<i64>,
    ) -> Result<Vec<Call>, LedgerError> {
        let rows = sqlx::query("SELECT * FROM ai_calls WHERE ($1::text IS NULL OR state=$1) AND ($2::bigint IS NULL OR ended_at>=$2) AND ($3::text IS NULL OR caller_id=$3) AND ($4::bigint IS NULL OR id<$4) ORDER BY id DESC LIMIT 1001").bind(state.map(CallState::as_str)).bind(since).bind(caller.map(CallerId::as_str)).bind(before).fetch_all(&self.pool).await?;
        rows.iter().map(rows::call).collect()
    }

    pub async fn principal(
        &self,
        principal: &Principal,
        now: i64,
        before: Option<i64>,
    ) -> Result<PrincipalLedger, LedgerError> {
        let budget_rows = sqlx::query(
            "SELECT * FROM ai_budgets WHERE principal_kind=$1 AND principal_id=$2 ORDER BY id",
        )
        .bind(principal.kind())
        .bind(principal.id())
        .fetch_all(&self.pool)
        .await?;
        let grant_rows = sqlx::query("SELECT g.*,b.limit_nanos,b.spent,b.held FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE $1='account' AND account_id=$2 ORDER BY g.id").bind(principal.kind()).bind(principal.id()).fetch_all(&self.pool).await?;
        let installations = sqlx::query_scalar("SELECT installation_id FROM ai_bindings WHERE ($1='account' AND account_id=$2) OR ($1='installation' AND installation_id=$2) ORDER BY installation_id").bind(principal.kind()).bind(principal.id()).fetch_all(&self.pool).await?;
        let calls = sqlx::query("SELECT c.* FROM ai_calls c WHERE ((c.principal_kind=$1 AND c.principal_id=$2) OR ($1='account' AND c.principal_kind='installation' AND EXISTS(SELECT 1 FROM ai_bindings b WHERE b.installation_id=c.principal_id AND b.account_id=$2))) AND ($3::bigint IS NULL OR c.id<$3) ORDER BY id DESC LIMIT 1001").bind(principal.kind()).bind(principal.id()).bind(before).fetch_all(&self.pool).await?;
        Ok(PrincipalLedger {
            budgets: budget_rows
                .iter()
                .map(|row| rows::budget(row, &self.tiers, now))
                .collect::<Result<_, _>>()?,
            grants: grant_rows
                .iter()
                .map(rows::grant)
                .collect::<Result<_, _>>()?,
            installations,
            calls: calls.iter().map(rows::call).collect::<Result<_, _>>()?,
        })
    }

    pub async fn fuse(&self, provider: Provider, now: i64) -> Result<ProviderFuse, LedgerError> {
        let mut connection = self.pool.acquire().await?;
        fuse(&mut connection, provider, self.tiers.hourly_fuse, now).await
    }

    pub async fn shared(&self, now: i64) -> Result<SharedLedger, LedgerError> {
        let rows = sqlx::query("SELECT * FROM ai_budgets WHERE kind=ANY($1) ORDER BY id")
            .bind(BudgetKind::SHARED.map(BudgetKind::as_str))
            .fetch_all(&self.pool)
            .await?;
        let budgets = rows
            .iter()
            .map(|row| rows::budget(row, &self.tiers, now))
            .collect::<Result<_, _>>()?;
        let mut fuses = Vec::new();
        for provider in [Provider::Anthropic, Provider::OpenAi] {
            fuses.push(self.fuse(provider, now).await?);
        }
        let mut connection = self.pool.acquire().await?;
        Ok(SharedLedger {
            budgets,
            fuses,
            background_hour: background_hour(&mut connection, self.tiers.background_hour, now)
                .await?,
        })
    }

    pub async fn drain_events(&self) -> Result<Vec<LedgerEvent>, LedgerError> {
        self.write(async |connection| {
            let mut tx = connection.begin().await?;
            let thresholds = sqlx::query("DELETE FROM ai_threshold_outbox o USING ai_budgets b WHERE b.id=o.budget_id RETURNING o.budget_id,b.kind,o.limit_nanos,o.percent")
                .fetch_all(&mut *tx)
                .await?;
            let ends = sqlx::query("DELETE FROM ai_sweep_outbox RETURNING call_id,state")
                .fetch_all(&mut *tx)
                .await?;
            let threshold = |row: &PgRow| -> Result<LedgerEvent, LedgerError> {
                Ok(LedgerEvent::Threshold {
                    budget_id: rows::value(row, "budget_id")?,
                    kind: rows::parsed(row, "kind", BudgetKind::parse)?,
                    limit: rows::money(row, "limit_nanos")?,
                    percent: u8::try_from(rows::value::<i16>(row, "percent")?)
                        .map_err(|_| Cause::Decode)?,
                })
            };
            let mut events = thresholds
                .iter()
                .map(|row| threshold(row).unwrap_or(LedgerEvent::ThresholdUnreadable))
                .collect::<Vec<_>>();
            for row in &ends {
                events.push(LedgerEvent::SweepEnd {
                    call_id: rows::value(row, "call_id")?,
                    state: rows::parsed(row, "state", CallState::parse)?,
                });
            }
            tx.commit().await?;
            Ok(events)
        })
        .await
    }

    pub async fn sweep(&self, active: &[i64], now: i64) -> Result<SweepOutcome, LedgerError> {
        self.write(async |connection| {
            let mut result = SweepOutcome::default();
            let mut tx = connection.begin().await?;
            result.deleted = sqlx::query("DELETE FROM ai_calls WHERE ended_at<=$1")
                .bind(now.saturating_sub(RETENTION_MS))
                .execute(&mut *tx)
                .await?
                .rows_affected();
            sqlx::query("DELETE FROM ai_spend_events WHERE at<=$1")
                .bind(now.saturating_sub(RETENTION_MS))
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            let orphans: Vec<i64> = sqlx::query_scalar("SELECT id FROM ai_calls WHERE state IN ('reserved','dispatched') AND (instance<>$1 OR NOT(id=ANY($2))) ORDER BY id").bind(self.instance.as_str()).bind(active).fetch_all(&mut **connection).await?;
            for id in orphans {
                let ended = async {
                    let mut tx = connection.begin().await?;
                    let Some(row) = sqlx::query("SELECT * FROM ai_calls WHERE id=$1 AND state IN ('reserved','dispatched') FOR UPDATE").bind(id).fetch_optional(&mut *tx).await? else {
                        return Ok(());
                    };
                    let charge = if rows::call(&row)?.state == CallState::Reserved {
                        Charge::Unconsumed
                    } else {
                        Charge::Assumed
                    };
                    let outcome = settle(
                        &mut tx,
                        &self.tiers,
                        &row,
                        Settlement {
                            charge,
                            stop: None,
                            code: Some(StaticCode::ProviderFailed),
                            provider_request_id: None,
                        },
                        now,
                    )
                    .await?;
                    sqlx::query("INSERT INTO ai_sweep_outbox(call_id,state) VALUES($1,$2)")
                        .bind(id)
                        .bind(outcome.state.as_str())
                        .execute(&mut *tx)
                        .await?;
                    tx.commit().await?;
                    Ok::<_, LedgerError>(())
                }
                .await;
                match ended {
                    Ok(()) => {}
                    Err(LedgerError::Unavailable(cause)) if cause.ends_session() => return Err(cause.into()),
                    Err(LedgerError::Refused(code)) => result.failures.push(LedgerEvent::SweepFailed {
                        call_id: id,
                        code,
                        cause: None,
                    }),
                    Err(LedgerError::Unavailable(cause)) => result.failures.push(LedgerEvent::SweepFailed {
                        call_id: id,
                        code: StaticCode::AccountingUnavailable,
                        cause: Some(cause.as_str().to_owned()),
                    }),
                }
            }
            Ok(result)
        })
        .await
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Admit,
    Read,
}

enum Owner<'a> {
    Principal(&'a Principal),
    Pool(&'a str),
}

enum Own {
    Budget(Budget),
    Grants(GrantsInForce),
}

impl Own {
    fn balance(&self) -> Result<Balance, LedgerError> {
        match self {
            Self::Budget(budget) => Ok(Balance::of(budget)?),
            Self::Grants(grants) => grants.balance()?.ok_or_else(|| Cause::Invariant.into()),
        }
    }

    fn draw(&self, reservation: NanoUsd) -> Result<Budget, LedgerError> {
        match self {
            Self::Budget(budget) => Ok(budget.clone()),
            Self::Grants(grants) => Ok(grants
                .draw(reservation)?
                .ok_or(StaticCode::SubjectExhausted)?
                .budget()),
        }
    }
}

struct Scope {
    tier: Tier,
    period: AllowancePeriod,
    own: Own,
    month: Option<Budget>,
    day: Option<Budget>,
    hour: Option<BackgroundCeiling>,
    in_flight: i64,
    bound: bool,
}

impl Scope {
    fn budgets<'a>(&'a self, own: &'a Budget) -> Vec<&'a Budget> {
        [Some(own), self.month.as_ref(), self.day.as_ref()]
            .into_iter()
            .flatten()
            .collect()
    }

    fn limits(&self, own: &Budget) -> Result<Vec<(NanoUsd, StaticCode)>, LedgerError> {
        let mut limits = self
            .budgets(own)
            .into_iter()
            .map(|budget| {
                Ok((
                    budget.limit.remaining(budget.spent, budget.held)?,
                    budget.kind.refusal(),
                ))
            })
            .collect::<Result<Vec<_>, LedgerError>>()?;
        if let Some(hour) = &self.hour {
            limits.push((hour.remaining()?, StaticCode::BackgroundHour));
        }
        Ok(limits)
    }
}

async fn scope(
    connection: &mut PgConnection,
    tiers: &TierTable,
    identity: &Identity,
    now: i64,
    purpose: Purpose,
) -> Result<Scope, LedgerError> {
    if identity.background() {
        return background_scope(connection, tiers, &identity.principal, now, purpose).await;
    }
    let month = Period::month(now)?;
    let day = Period::day(now)?;
    let principal = &identity.principal;
    let in_flight = in_flight(connection, principal, false).await?;
    if let Principal::Account(account) = principal
        && identity.plan == Plan::One
    {
        let grants = grants_in_force(connection, account, now, purpose).await?;
        if let Some(source) = grants.resetting().map(|grant| grant.source) {
            return Ok(Scope {
                tier: Tier::One,
                period: if source == GrantSource::Owner {
                    AllowancePeriod::CalendarMonthUtc
                } else {
                    AllowancePeriod::BillingPeriod
                },
                own: Own::Grants(grants),
                month: None,
                day: None,
                hour: None,
                in_flight,
                bound: false,
            });
        }
    }
    let (own_kind, own_period, period) = match principal {
        Principal::Installation(_) => (BudgetKind::Installation, None, AllowancePeriod::Lifetime),
        Principal::Account(_) => (
            BudgetKind::AccountMonth,
            Some(month),
            AllowancePeriod::CalendarMonthUtc,
        ),
    };
    let tier = own_kind.tier().ok_or(Cause::Invariant)?;
    let rule = tiers.row(tier)?;
    let mut own = configured_budget(
        connection,
        tiers,
        own_kind,
        Owner::Principal(principal),
        own_period,
        now,
        purpose,
    )
    .await?;
    if tier == Tier::Free {
        let row = sqlx::query("SELECT COALESCE(sum(m.spent),0)::bigint AS spent,COALESCE(sum(m.held),0)::bigint AS held FROM ai_installation_months m JOIN ai_bindings b ON b.installation_id=m.installation_id WHERE b.account_id=$1 AND m.month_start=$2").bind(principal.id()).bind(month.start).fetch_one(&mut *connection).await?;
        own.spent = own.spent.checked_add(rows::money(&row, "spent")?)?;
        own.held = own.held.checked_add(rows::money(&row, "held")?)?;
    }
    let month_budget = pool_budget(
        connection,
        tiers,
        BudgetKind::FreeMonth,
        rule.month_pool.as_ref().map(|pool| pool.name.as_str()),
        month,
        now,
        purpose,
    )
    .await?;
    let day_budget = pool_budget(
        connection,
        tiers,
        BudgetKind::FreeDay,
        rule.day_pool.as_ref().map(|pool| pool.name.as_str()),
        day,
        now,
        purpose,
    )
    .await?;
    let bound = if tier == Tier::Anonymous {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_bindings WHERE installation_id=$1)")
            .bind(principal.id())
            .fetch_one(&mut *connection)
            .await?
    } else {
        false
    };
    Ok(Scope {
        tier,
        period,
        own: Own::Budget(own),
        month: month_budget,
        day: day_budget,
        hour: None,
        in_flight,
        bound,
    })
}

async fn background_scope(
    connection: &mut PgConnection,
    tiers: &TierTable,
    principal: &Principal,
    now: i64,
    purpose: Purpose,
) -> Result<Scope, LedgerError> {
    let month = Period::month(now)?;
    let rule = tiers.row(Tier::Background)?;
    let own = configured_budget(
        connection,
        tiers,
        BudgetKind::BackgroundAccountMonth,
        Owner::Principal(principal),
        Some(month),
        now,
        purpose,
    )
    .await?;
    let month_budget = pool_budget(
        connection,
        tiers,
        BudgetKind::BackgroundMonth,
        rule.month_pool.as_ref().map(|pool| pool.name.as_str()),
        month,
        now,
        purpose,
    )
    .await?;
    let day_budget = pool_budget(
        connection,
        tiers,
        BudgetKind::BackgroundDay,
        rule.day_pool.as_ref().map(|pool| pool.name.as_str()),
        Period::day(now)?,
        now,
        purpose,
    )
    .await?;
    Ok(Scope {
        tier: Tier::Background,
        period: AllowancePeriod::CalendarMonthUtc,
        own: Own::Budget(own),
        month: month_budget,
        day: day_budget,
        hour: Some(background_hour(connection, tiers.background_hour, now).await?),
        in_flight: in_flight(connection, principal, true).await?,
        bound: false,
    })
}

async fn background_hour(
    connection: &mut PgConnection,
    limit: NanoUsd,
    now: i64,
) -> Result<BackgroundCeiling, LedgerError> {
    let row = sqlx::query("SELECT (SELECT GREATEST(COALESCE(sum(e.delta),0),0) FROM ai_spend_events e JOIN ai_calls c ON c.id=e.call_id WHERE c.tier='background' AND e.at>$1 AND e.at<=$2)::bigint AS spent,(SELECT COALESCE(sum(held),0) FROM ai_calls WHERE tier='background' AND state IN ('reserved','dispatched'))::bigint AS held").bind(now.saturating_sub(3_600_000)).bind(now).fetch_one(connection).await?;
    Ok(BackgroundCeiling {
        spent: rows::money(&row, "spent")?,
        held: rows::money(&row, "held")?,
        limit,
    })
}

async fn in_flight(
    connection: &mut PgConnection,
    principal: &Principal,
    background: bool,
) -> Result<i64, LedgerError> {
    sqlx::query_scalar("SELECT count(*) FROM ai_calls c WHERE c.state IN ('reserved','dispatched') AND (c.tier='background')=$3 AND ((c.principal_kind=$1 AND c.principal_id=$2) OR ($1='account' AND c.principal_kind='installation' AND EXISTS(SELECT 1 FROM ai_bindings b WHERE b.installation_id=c.principal_id AND b.account_id=$2)))").bind(principal.kind()).bind(principal.id()).bind(background).fetch_one(connection).await.map_err(LedgerError::from)
}

async fn pool_budget(
    connection: &mut PgConnection,
    tiers: &TierTable,
    kind: BudgetKind,
    pool: Option<&str>,
    period: Period,
    now: i64,
    purpose: Purpose,
) -> Result<Option<Budget>, LedgerError> {
    let Some(pool) = pool else {
        return Ok(None);
    };
    Ok(Some(
        configured_budget(
            connection,
            tiers,
            kind,
            Owner::Pool(pool),
            Some(period),
            now,
            purpose,
        )
        .await?,
    ))
}

async fn configured_budget(
    connection: &mut PgConnection,
    tiers: &TierTable,
    kind: BudgetKind,
    owner: Owner<'_>,
    period: Option<Period>,
    now: i64,
    purpose: Purpose,
) -> Result<Budget, LedgerError> {
    let (name, principal, pool) = match owner {
        Owner::Principal(principal) => (principal.id(), Some(principal), None),
        Owner::Pool(name) => (name, None, Some(name.to_owned())),
    };
    let key = rows::budget_key(kind, name, period);
    let mut unused = Budget {
        id: None,
        kind,
        pool,
        period,
        limit: NanoUsd::ZERO,
        spent: NanoUsd::ZERO,
        held: NanoUsd::ZERO,
    };
    unused.limit = tiers.limit_in_force(&unused, now);
    if purpose == Purpose::Read {
        let row = sqlx::query("SELECT * FROM ai_budgets WHERE budget_key=$1")
            .bind(key)
            .fetch_optional(&mut *connection)
            .await?;
        return match row {
            Some(row) => rows::budget(&row, tiers, now),
            None => Ok(unused),
        };
    }
    let row = sqlx::query("INSERT INTO ai_budgets(budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(budget_key) DO UPDATE SET limit_nanos=EXCLUDED.limit_nanos RETURNING *").bind(key).bind(kind.as_str()).bind(principal.map(Principal::kind)).bind(principal.map(Principal::id)).bind(period.map(|period| period.start)).bind(period.map(|period| period.end)).bind(unused.limit.nanos()).fetch_one(&mut *connection).await?;
    rows::budget(&row, tiers, now)
}

async fn grants_in_force(
    connection: &mut PgConnection,
    account: &str,
    now: i64,
    purpose: Purpose,
) -> Result<GrantsInForce, LedgerError> {
    let statement = match purpose {
        Purpose::Admit => {
            "SELECT g.*,b.limit_nanos,b.spent,b.held FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE g.account_id=$1 AND g.period_start<=$2 AND LEAST(g.period_end,COALESCE(g.closed_at,g.period_end))>$2 ORDER BY g.id FOR UPDATE OF b"
        }
        Purpose::Read => {
            "SELECT g.*,b.limit_nanos,b.spent,b.held FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE g.account_id=$1 AND g.period_start<=$2 AND LEAST(g.period_end,COALESCE(g.closed_at,g.period_end))>$2 ORDER BY g.id"
        }
    };
    let rows = sqlx::query(statement)
        .bind(account)
        .bind(now)
        .fetch_all(connection)
        .await?;
    Ok(GrantsInForce::new(
        rows.iter().map(rows::grant).collect::<Result<_, _>>()?,
        now,
    ))
}

async fn create_grant(
    connection: &mut PgConnection,
    reference: &str,
    account: &str,
    source: GrantSource,
    period: Period,
    amount: NanoUsd,
) -> Result<(), LedgerError> {
    let budget_id: i64 = sqlx::query_scalar("INSERT INTO ai_budgets(budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos) VALUES($1,$2,'account',$3,$4,$5,$6) RETURNING id").bind(rows::grant_budget_key(source, reference, period)).bind(BudgetKind::Grant.as_str()).bind(account).bind(period.start).bind(period.end).bind(amount.nanos()).fetch_one(&mut *connection).await?;
    sqlx::query("INSERT INTO ai_grants(reference,account_id,source,plan,requested_start,period_start,period_end,budget_id) VALUES($1,$2,$3,'one',$4,$4,$5,$6)").bind(reference).bind(account).bind(source.as_str()).bind(period.start).bind(period.end).bind(budget_id).execute(connection).await?;
    Ok(())
}

async fn subscription_grant(
    connection: &mut PgConnection,
    reference: &str,
) -> Result<Option<Grant>, LedgerError> {
    let row = sqlx::query("SELECT g.*,b.limit_nanos,b.spent,b.held FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE g.source='subscription' AND g.reference=$1 FOR UPDATE OF g").bind(reference).fetch_optional(connection).await?;
    row.as_ref().map(rows::grant).transpose()
}

async fn lookup(
    connection: &mut PgConnection,
    principal: &Principal,
    caller: &CallerId,
) -> Result<Option<Call>, LedgerError> {
    let row = sqlx::query("SELECT c.* FROM ai_calls c WHERE c.caller_id=$3 AND ((c.principal_kind=$1 AND c.principal_id=$2) OR ($1='account' AND c.principal_kind='installation' AND EXISTS(SELECT 1 FROM ai_bindings b WHERE b.installation_id=c.principal_id AND b.account_id=$2))) ORDER BY CASE WHEN c.principal_kind=$1 AND c.principal_id=$2 THEN 0 ELSE 1 END,c.id LIMIT 1").bind(principal.kind()).bind(principal.id()).bind(caller.as_str()).fetch_optional(connection).await?;
    row.as_ref().map(rows::call).transpose()
}

async fn snapshot_price(
    connection: &mut PgConnection,
    id: i64,
    price: &ModelPrice,
) -> Result<(), LedgerError> {
    let long = price.long_prompt.map(|(_, rates)| rates);
    sqlx::query("INSERT INTO ai_call_prices(call_id,input_rate,output_rate,cache_write_rate,cache_write_1h_rate,cache_read_rate,long_threshold,long_input_rate,long_output_rate,long_cache_write_rate,long_cache_write_1h_rate,long_cache_read_rate,audio_rate,source,checked_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)")
        .bind(id).bind(price.tokens.map(|rates| rates.input.nanos())).bind(price.tokens.map(|rates| rates.output.nanos())).bind(price.tokens.map(|rates| rates.cache_write.nanos())).bind(price.tokens.map(|rates| rates.cache_write_1h.nanos())).bind(price.tokens.map(|rates| rates.cache_read.nanos())).bind(price.long_prompt.map(|(threshold, _)| i64::try_from(threshold).map_err(|_| StaticCode::InvalidRequest)).transpose()?).bind(long.map(|rates| rates.input.nanos())).bind(long.map(|rates| rates.output.nanos())).bind(long.map(|rates| rates.cache_write.nanos())).bind(long.map(|rates| rates.cache_write_1h.nanos())).bind(long.map(|rates| rates.cache_read.nanos())).bind(price.audio_per_minute.map(NanoUsd::nanos)).bind(&price.source).bind(&price.checked_at).execute(connection).await?;
    Ok(())
}

async fn legs(connection: &mut PgConnection, call: i64) -> Result<Legs, LedgerError> {
    let reserved_before: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT reserved_before FROM ai_call_budgets WHERE call_id=$1 ORDER BY reserved_before").bind(call).fetch_all(connection).await?;
    Legs::new(
        reserved_before
            .into_iter()
            .map(NanoUsd::new)
            .collect::<Result<_, _>>()?,
    )
    .map_err(|_| Cause::Invariant.into())
}

async fn move_money(
    connection: &mut PgConnection,
    tiers: &TierTable,
    call: &Call,
    month: i64,
    from: Draw,
    to: Draw,
    at: i64,
) -> Result<(), LedgerError> {
    for leg in legs(connection, call.id).await?.moves(from, to)? {
        sqlx::query("UPDATE ai_budgets SET spent=spent+$3,held=held+$4 WHERE id IN (SELECT budget_id FROM ai_call_budgets WHERE call_id=$1 AND reserved_before=$2)").bind(call.id).bind(leg.reserved_before.nanos()).bind(leg.spent).bind(leg.held).execute(&mut *connection).await?;
    }
    let spent_delta = to.spent.nanos() - from.spent.nanos();
    let held_delta = to.held.nanos() - from.held.nanos();
    if let Principal::Installation(installation) = &call.principal {
        sqlx::query("INSERT INTO ai_installation_months(installation_id,month_start) VALUES($1,$2) ON CONFLICT DO NOTHING").bind(installation).bind(month).execute(&mut *connection).await?;
        sqlx::query("UPDATE ai_installation_months SET spent=spent+$3,held=held+$4 WHERE installation_id=$1 AND month_start=$2").bind(installation).bind(month).bind(spent_delta).bind(held_delta).execute(&mut *connection).await?;
    }
    if spent_delta != 0 {
        sqlx::query("INSERT INTO ai_spend_events(call_id,provider,at,delta) VALUES($1,$2,$3,$4)")
            .bind(call.id)
            .bind(call.route.provider.as_str())
            .bind(at)
            .bind(spent_delta)
            .execute(&mut *connection)
            .await?;
    }
    let pools = sqlx::query("SELECT * FROM ai_budgets WHERE id IN (SELECT budget_id FROM ai_call_budgets WHERE call_id=$1) AND kind=ANY($2) ORDER BY id").bind(call.id).bind(BudgetKind::SHARED.map(BudgetKind::as_str)).fetch_all(&mut *connection).await?;
    for row in &pools {
        let pool = rows::budget(row, tiers, at)?;
        let reached: Vec<i16> = pool
            .thresholds_reached()
            .into_iter()
            .map(i16::from)
            .collect();
        if reached.is_empty() {
            continue;
        }
        sqlx::query("WITH crossed AS (INSERT INTO ai_thresholds(budget_id,limit_nanos,percent) SELECT $1,$2,unnest($3::smallint[]) ON CONFLICT DO NOTHING RETURNING budget_id,limit_nanos,percent) INSERT INTO ai_threshold_outbox(budget_id,limit_nanos,percent) SELECT budget_id,limit_nanos,percent FROM crossed").bind(pool.id.ok_or(Cause::Invariant)?).bind(pool.limit.nanos()).bind(reached).execute(&mut *connection).await?;
    }
    Ok(())
}

async fn fuse(
    connection: &mut PgConnection,
    provider: Provider,
    limit: NanoUsd,
    now: i64,
) -> Result<ProviderFuse, LedgerError> {
    let spent: i64 = sqlx::query_scalar("SELECT GREATEST(COALESCE(sum(delta),0),0)::bigint FROM ai_spend_events WHERE provider=$1 AND at>$2 AND at<=$3").bind(provider.as_str()).bind(now.saturating_sub(3_600_000)).bind(now).fetch_one(connection).await?;
    let spent = NanoUsd::new(spent)?;
    Ok(ProviderFuse {
        provider,
        spent,
        limit,
        paused: spent > limit,
    })
}

async fn call_row(connection: &mut PgConnection, id: i64) -> Result<PgRow, LedgerError> {
    sqlx::query("SELECT * FROM ai_calls WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(connection)
        .await?
        .ok_or(LedgerError::Refused(StaticCode::CallUnknown))
}

async fn settle(
    connection: &mut PgConnection,
    tiers: &TierTable,
    row: &PgRow,
    settlement: Settlement,
    now: i64,
) -> Result<SettlementOutcome, LedgerError> {
    let call = rows::call(row)?;
    if !call.state.is_open() {
        return Ok(SettlementOutcome {
            state: call.state,
            charged: call.charged.ok_or(Cause::Invariant)?,
            excess: NanoUsd::ZERO,
            replay: true,
            legs: legs(connection, call.id).await?.count(),
        });
    }
    if call.state == CallState::Reserved && !matches!(settlement.charge, Charge::Unconsumed) {
        return Err(StaticCode::Conflict.into());
    }
    if let Some(id) = &settlement.provider_request_id
        && (id.len() > 256
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':')))
    {
        return Err(StaticCode::InvalidRequest.into());
    }
    let price_row = sqlx::query("SELECT * FROM ai_call_prices WHERE call_id=$1")
        .bind(call.id)
        .fetch_one(&mut *connection)
        .await?;
    let price = rows::price(&price_row, &call)?;
    let change = call.settlement(
        settlement.charge,
        &price,
        rows::money(row, "applied")?,
        rows::money(row, "held")?,
    )?;
    let state = change.state;
    let cost = change.cost;
    let usage = change.usage;
    let audio = (change.audio_bytes, change.audio_seconds, change.turns);
    move_money(
        connection,
        tiers,
        &call,
        rows::value(row, "month_start")?,
        change.from,
        change.to,
        now,
    )
    .await?;
    sqlx::query("DELETE FROM ai_spend_events WHERE call_id=$1")
        .bind(call.id)
        .execute(&mut *connection)
        .await?;
    if cost != NanoUsd::ZERO {
        sqlx::query("INSERT INTO ai_spend_events(call_id,provider,at,delta) VALUES($1,$2,$3,$4)")
            .bind(call.id)
            .bind(call.route.provider.as_str())
            .bind(now)
            .bind(cost.nanos())
            .execute(&mut *connection)
            .await?;
    }
    sqlx::query("UPDATE ai_calls SET state=$2,charged=$3,applied=$3,held=0,input_tokens=$4,output_tokens=$5,cache_write_tokens=$6,cache_write_1h_tokens=$7,cache_read_tokens=$8,audio_bytes=$9,audio_seconds=$10,turns=$11,provider_request_id=$12,stop=$13,code=$14,ended_at=$15 WHERE id=$1 AND state=$16")
        .bind(call.id).bind(state.as_str()).bind(cost.nanos()).bind(usage.map(|usage| i64::try_from(usage.input)).transpose().map_err(|_| StaticCode::UnpricedUsage)?).bind(usage.map(|usage| i64::try_from(usage.output)).transpose().map_err(|_| StaticCode::UnpricedUsage)?).bind(usage.map(|usage| i64::try_from(usage.cache_write)).transpose().map_err(|_| StaticCode::UnpricedUsage)?).bind(usage.map(|usage| i64::try_from(usage.cache_write_1h)).transpose().map_err(|_| StaticCode::UnpricedUsage)?).bind(usage.map(|usage| i64::try_from(usage.cache_read)).transpose().map_err(|_| StaticCode::UnpricedUsage)?).bind(i64::try_from(audio.0).map_err(|_| StaticCode::InvalidRequest)?).bind(i64::try_from(audio.1).map_err(|_| StaticCode::InvalidRequest)?).bind(i32::try_from(audio.2).map_err(|_| StaticCode::InvalidRequest)?).bind(settlement.provider_request_id).bind(settlement.stop.map(Stop::as_str)).bind(settlement.code.map(StaticCode::as_str)).bind(now).bind(call.state.as_str()).execute(&mut *connection).await?;
    Ok(SettlementOutcome {
        state,
        charged: cost,
        excess: NanoUsd::new(cost.nanos().saturating_sub(call.reservation.nanos()).max(0))?,
        replay: false,
        legs: legs(connection, call.id).await?.count(),
    })
}

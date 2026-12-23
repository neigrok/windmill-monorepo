use ai_domain::*;
use ai_storage::{Cause, Ledger, LedgerError, LockClaim};

struct Database {
    url: String,
    name: String,
    admin: sqlx::PgPool,
}

impl Database {
    async fn new() -> Self {
        let source = std::env::var("AI_TEST_DATABASE_URL")
            .expect("AI_TEST_DATABASE_URL is required for ledger PostgreSQL tests");
        let admin = sqlx::PgPool::connect(&source).await.unwrap();
        let name = format!("ai_ledger_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&source).unwrap();
        url.set_path(&name);
        Self {
            url: url.to_string(),
            name,
            admin,
        }
    }

    async fn conservation(&self) -> Vec<String> {
        let control = sqlx::PgPool::connect(&self.url).await.unwrap();
        let mut broken = vec![];
        let budgets: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as("SELECT b.budget_key, b.spent, b.held, COALESCE(s.spent,0)::bigint, COALESCE(s.held,0)::bigint FROM ai_budgets b LEFT JOIN (SELECT budget_id, sum(spent) spent, sum(filled-spent) held FROM (SELECT p.budget_id, GREATEST(LEAST(c.applied,n.next)-p.reserved_before,0) spent, GREATEST(LEAST(c.applied+c.held,n.next)-p.reserved_before,0) filled FROM ai_call_budgets p JOIN ai_calls c ON c.id=p.call_id LEFT JOIN LATERAL (SELECT min(q.reserved_before) next FROM ai_call_budgets q WHERE q.call_id=p.call_id AND q.reserved_before>p.reserved_before) n ON true) legs GROUP BY budget_id) s ON s.budget_id=b.id WHERE b.spent<>COALESCE(s.spent,0) OR b.held<>COALESCE(s.held,0)").fetch_all(&control).await.unwrap();
        broken.extend(budgets.iter().map(|budget| format!("budget {budget:?}")));
        let months: Vec<(String, i64, i64, i64, i64, i64)> = sqlx::query_as("SELECT m.installation_id, m.month_start, m.spent, m.held, COALESCE(s.applied,0)::bigint, COALESCE(s.held,0)::bigint FROM ai_installation_months m LEFT JOIN (SELECT principal_id, month_start, sum(applied) applied, sum(held) held FROM ai_calls WHERE principal_kind='installation' GROUP BY 1,2) s ON s.principal_id=m.installation_id AND s.month_start=m.month_start WHERE m.spent<>COALESCE(s.applied,0) OR m.held<>COALESCE(s.held,0)").fetch_all(&control).await.unwrap();
        broken.extend(months.iter().map(|month| format!("month {month:?}")));
        let events: Vec<(i64, i64, i64)> = sqlx::query_as("SELECT c.id, c.applied, COALESCE(e.d,0)::bigint FROM ai_calls c LEFT JOIN (SELECT call_id, sum(delta) d FROM ai_spend_events GROUP BY call_id) e ON e.call_id=c.id WHERE COALESCE(e.d,0)<>c.applied").fetch_all(&control).await.unwrap();
        broken.extend(events.iter().map(|event| format!("spend events {event:?}")));
        let strays: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM ai_spend_events WHERE call_id NOT IN (SELECT id FROM ai_calls)) + (SELECT count(*) FROM ai_call_budgets WHERE call_id NOT IN (SELECT id FROM ai_calls)) + (SELECT count(*) FROM ai_call_prices WHERE call_id NOT IN (SELECT id FROM ai_calls))").fetch_one(&control).await.unwrap();
        if strays > 0 {
            broken.push(format!("{strays} events or pins without a call"));
        }
        control.close().await;
        broken
    }

    async fn finish(self, ledger: Ledger) {
        drop(ledger);
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER DATABASE {} ALLOW_CONNECTIONS false",
            self.name
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        self.admin.close().await;
    }
}

// The database behind a proxy that can hold its answers back, so a write is abandoned inside its transaction every run.
struct HeldAnswers {
    url: String,
    hold: tokio::sync::watch::Sender<bool>,
}

impl HeldAnswers {
    const WRITER: &str = "SELECT state FROM pg_stat_activity WHERE pid=(SELECT pid FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database()))";

    async fn new(database_url: &str) -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let direct = url::Url::parse(database_url).unwrap();
        let upstream = format!(
            "{}:{}",
            direct.host_str().unwrap(),
            direct.port().unwrap_or(5432)
        );
        let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut proxied = direct.clone();
        proxied.set_host(Some("127.0.0.1")).unwrap();
        proxied
            .set_port(Some(proxy.local_addr().unwrap().port()))
            .unwrap();

        let (hold, held) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            loop {
                let (ledger_side, _) = proxy.accept().await.unwrap();
                let database_side = tokio::net::TcpStream::connect(&upstream).await.unwrap();
                let mut held = held.clone();
                tokio::spawn(async move {
                    let (mut from_ledger, mut to_ledger) = ledger_side.into_split();
                    let (mut from_database, mut to_database) = database_side.into_split();
                    let requests = tokio::io::copy(&mut from_ledger, &mut to_database);
                    let answers = async {
                        let mut chunk = vec![0; 64 * 1024];
                        loop {
                            let read = from_database.read(&mut chunk).await?;
                            if read == 0 || held.wait_for(|held| !held).await.is_err() {
                                return Ok(());
                            }
                            to_ledger.write_all(&chunk[..read]).await?;
                        }
                    };
                    let _: (std::io::Result<u64>, std::io::Result<()>) =
                        tokio::join!(requests, answers);
                });
            }
        });

        Self {
            url: proxied.into(),
            hold,
        }
    }

    // Drops the write once its transaction stands open and unanswered, and says the state it was dropped in.
    async fn abandon<W: Future>(&self, control: &sqlx::PgPool, write: W) -> String {
        self.hold.send_replace(true);
        let abandoned_in = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::select! {
                _ = write => "a finished write".to_owned(),
                state = async {
                    loop {
                        let state: String = sqlx::query_scalar(Self::WRITER).fetch_one(control).await.unwrap();
                        if state == "idle in transaction" {
                            break state;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                } => state,
            }
        })
        .await
        .expect("the write's transaction did not open within ten seconds");
        self.hold.send_replace(false);

        abandoned_in
    }
}

#[derive(Debug, PartialEq)]
struct StoredGrant {
    reference: String,
    account_id: String,
    source: GrantSource,
    period: Period,
    closed_at: Option<i64>,
    amount: NanoUsd,
    spent: NanoUsd,
    held: NanoUsd,
}

impl StoredGrant {
    fn funded(account: &str, reference: &str, period: (i64, i64), closed_at: Option<i64>) -> Self {
        Self {
            reference: reference.to_owned(),
            account_id: account.to_owned(),
            source: GrantSource::Subscription,
            period: Period::new(period.0, period.1).unwrap(),
            closed_at,
            amount: NanoUsd::new(7_000_000_000).unwrap(),
            spent: NanoUsd::ZERO,
            held: NanoUsd::ZERO,
        }
    }

    async fn of(ledger: &Ledger, account: &str) -> Vec<Self> {
        ledger
            .principal(&Principal::Account(account.to_owned()), 0, None)
            .await
            .unwrap()
            .grants
            .into_iter()
            .map(|grant| Self {
                reference: grant.reference,
                account_id: grant.account_id,
                source: grant.source,
                period: grant.period,
                closed_at: grant.closed_at,
                amount: grant.amount,
                spent: grant.spent,
                held: grant.held,
            })
            .collect()
    }
}

async fn budgets_out_of_step_with_their_calls(pool: &sqlx::PgPool, account: &str) -> Vec<String> {
    let calls: Vec<(i64, String, i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT id,state,applied,held,charged FROM ai_calls WHERE principal_id=$1 ORDER BY id",
    )
    .bind(account)
    .fetch_all(pool)
    .await
    .unwrap();
    let legs: Vec<(i64, i64, i64)> = sqlx::query_as("SELECT p.call_id,p.reserved_before,p.budget_id FROM ai_call_budgets p JOIN ai_calls c ON c.id=p.call_id WHERE c.principal_id=$1 ORDER BY p.call_id,p.reserved_before,p.budget_id")
        .bind(account)
        .fetch_all(pool)
        .await
        .unwrap();
    let budgets: Vec<(i64, i64, i64, i64)> = sqlx::query_as("SELECT id,spent,held,limit_nanos FROM ai_budgets WHERE kind='grant' AND principal_id=$1 ORDER BY id")
        .bind(account)
        .fetch_all(pool)
        .await
        .unwrap();
    let mut drawn = std::collections::BTreeMap::<i64, (i64, i64)>::new();
    for (id, state, applied, held, charged) in calls {
        let draw = if state == "reserved" || state == "dispatched" {
            (applied, held)
        } else {
            (charged.unwrap(), 0)
        };
        let call_legs: Vec<(i64, i64)> = legs
            .iter()
            .filter(|leg| leg.0 == id)
            .map(|leg| (leg.1, leg.2))
            .collect();
        let mut starts: Vec<NanoUsd> = call_legs
            .iter()
            .map(|leg| NanoUsd::new(leg.0).unwrap())
            .collect();
        starts.dedup();
        let moves = Legs::new(starts)
            .unwrap()
            .moves(
                Draw::default(),
                Draw {
                    spent: NanoUsd::new(draw.0).unwrap(),
                    held: NanoUsd::new(draw.1).unwrap(),
                },
            )
            .unwrap();
        for leg in moves {
            for (_, budget) in call_legs
                .iter()
                .filter(|(reserved_before, _)| *reserved_before == leg.reserved_before.nanos())
            {
                let entry = drawn.entry(*budget).or_default();
                *entry = (entry.0 + leg.spent, entry.1 + leg.held);
            }
        }
    }
    budgets
        .into_iter()
        .filter_map(|(id, spent, held, limit)| {
            let calls = drawn.get(&id).copied().unwrap_or_default();
            ((spent, held) != calls || spent + held > limit).then(|| {
                format!("budget {id} stores spent {spent} held {held} of {limit}, its calls drew {calls:?}")
            })
        })
        .collect()
}

fn account(name: &str, plan: Plan) -> Identity {
    Identity {
        principal: Principal::Account(name.to_owned()),
        plan,
        owner_grant: false,
        installation: None,
        client: Client::Web,
    }
}

fn text(identity: &Identity, name: &str, input: u64, output: u32) -> Admission {
    Admission {
        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
        identity: identity.clone(),
        caller_id: CallerId::new(format!("call_identifier_{name:0>12}")).unwrap(),
        label: "other".to_owned(),
        requested: ModelClass::Small,
        expected_route: ModelRoute {
            provider: Provider::Anthropic,
            model: "claude-haiku-4-5".to_owned(),
            served: ModelClass::Small,
        },
        reservation: Reservation::Text(TextBudget {
            input_tokens: input,
            max_tokens: output,
            min_tokens: None,
            cache: false,
        }),
    }
}

fn admitted(outcome: AdmissionOutcome) -> Call {
    match outcome {
        AdmissionOutcome::Admitted(call) => call,
        AdmissionOutcome::Existing(_) => panic!("new call required"),
    }
}

fn settlement(charge: Charge) -> Settlement {
    Settlement {
        charge,
        stop: Some(Stop::Completed),
        code: None,
        provider_request_id: None,
    }
}

fn tiers() -> TierTable {
    let month_pool = PoolRule {
        name: "free".to_owned(),
        limit: NanoUsd::new(100_000_000_000).expect("fixed money"),
    };
    let day_pool = PoolRule {
        name: "free".to_owned(),
        limit: NanoUsd::new(5_000_000_000).expect("fixed money"),
    };
    TierTable {
        rows: vec![
            TierRule {
                tier: Tier::Anonymous,
                amount: NanoUsd::new(250_000_000).expect("fixed money"),
                month_pool: Some(month_pool.clone()),
                day_pool: Some(day_pool.clone()),
                in_flight: 1,
                calls_per_minute: 30,
                output_ceiling: 2000,
                text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
                transcription: false,
            },
            TierRule {
                tier: Tier::Free,
                amount: NanoUsd::new(500_000_000).expect("fixed money"),
                month_pool: Some(month_pool),
                day_pool: Some(day_pool),
                in_flight: 1,
                calls_per_minute: 30,
                output_ceiling: 16000,
                text: [ModelClass::Large, ModelClass::Medium, ModelClass::Small],
                transcription: false,
            },
            TierRule {
                tier: Tier::One,
                amount: NanoUsd::new(7_000_000_000).expect("fixed money"),
                month_pool: None,
                day_pool: None,
                in_flight: 2,
                calls_per_minute: 60,
                output_ceiling: 16000,
                text: [ModelClass::Large, ModelClass::Medium, ModelClass::Small],
                transcription: true,
            },
            TierRule {
                tier: Tier::Background,
                amount: NanoUsd::new(2_000_000_000).expect("fixed money"),
                month_pool: Some(PoolRule {
                    name: "background".to_owned(),
                    limit: NanoUsd::new(30_000_000_000).expect("fixed money"),
                }),
                day_pool: Some(PoolRule {
                    name: "background".to_owned(),
                    limit: NanoUsd::new(3_000_000_000).expect("fixed money"),
                }),
                in_flight: 1,
                calls_per_minute: 30,
                output_ceiling: 16000,
                text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
                transcription: false,
            },
        ],
        models: vec![
            TextModel {
                class: ModelClass::Large,
                provider: Provider::Anthropic,
                model: "claude-opus-5".to_owned(),
            },
            TextModel {
                class: ModelClass::Medium,
                provider: Provider::Anthropic,
                model: "claude-sonnet-5".to_owned(),
            },
            TextModel {
                class: ModelClass::Small,
                provider: Provider::Anthropic,
                model: "claude-haiku-4-5".to_owned(),
            },
        ],
        transcription: LiveModel {
            provider: Provider::OpenAi,
            model: "gpt-live-transcribe".to_owned(),
            delay: "medium".to_owned(),
        },
        labels: vec!["other".to_owned()],
        owner_grants_max: 25,
        hourly_fuse: NanoUsd::new(20_000_000_000).expect("fixed money"),
        background_hour: NanoUsd::new(1_000_000_000).expect("fixed money"),
    }
}

fn prices() -> PriceBook {
    PriceBook {
        version: "test-1".to_owned(),
        models: [
            (
                Provider::Anthropic,
                "claude-opus-5",
                Some((5000, 25000, 6250, 10000, 500)),
                None,
            ),
            (
                Provider::Anthropic,
                "claude-sonnet-5",
                Some((2000, 10000, 2500, 4000, 200)),
                None,
            ),
            (
                Provider::Anthropic,
                "claude-haiku-4-5",
                Some((1000, 5000, 1250, 2000, 100)),
                None,
            ),
            (
                Provider::OpenAi,
                "gpt-live-transcribe",
                None,
                Some(17_000_000),
            ),
        ]
        .into_iter()
        .map(|(provider, model, tokens, audio)| ModelPrice {
            provider,
            model: model.to_owned(),
            tokens: tokens.map(|(input, output, cache_write, cache_write_1h, cache_read)| {
                TokenRates {
                    input: NanoUsd::new(input).unwrap(),
                    output: NanoUsd::new(output).unwrap(),
                    cache_write: NanoUsd::new(cache_write).unwrap(),
                    cache_write_1h: NanoUsd::new(cache_write_1h).unwrap(),
                    cache_read: NanoUsd::new(cache_read).unwrap(),
                }
            }),
            long_prompt: None,
            audio_per_minute: audio.map(|amount| NanoUsd::new(amount).unwrap()),
            source: "https://example.test/prices".to_owned(),
            checked_at: "2026-11-15".to_owned(),
        })
        .collect(),
    }
}

#[tokio::test]
async fn admission_is_atomic_and_dispatch_is_once() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let identity = Identity {
        principal: Principal::Account(uuid::Uuid::new_v4().to_string()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Web,
    };
    let request = || Admission {
        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
        identity: identity.clone(),
        caller_id: CallerId::new("atomic_call_identifier_01".to_owned()).unwrap(),
        label: "other".to_owned(),
        requested: ModelClass::Small,
        expected_route: ModelRoute {
            provider: Provider::Anthropic,
            model: "claude-haiku-4-5".to_owned(),
            served: ModelClass::Small,
        },
        reservation: Reservation::Text(TextBudget {
            input_tokens: 10,
            max_tokens: 10,
            min_tokens: None,
            cache: false,
        }),
    };
    let (left, right) = tokio::join!(
        ledger.admit(request(), 1_794_700_800_000),
        ledger.admit(request(), 1_794_700_800_000)
    );
    let left = left.unwrap();
    let right = right.unwrap();
    let (first, replay) = match (left, right) {
        (AdmissionOutcome::Admitted(a), AdmissionOutcome::Existing(b))
        | (AdmissionOutcome::Existing(b), AdmissionOutcome::Admitted(a)) => (a, b),
        _ => panic!("exactly one reservation"),
    };
    assert_eq!(first.id, replay.id);
    let (first_dispatch, second_dispatch) = tokio::join!(
        ledger.dispatch(first.id, 1_794_700_800_001),
        ledger.dispatch(first.id, 1_794_700_800_001)
    );
    assert!(matches!(
        (first_dispatch, second_dispatch),
        (Ok(()), Err(LedgerError::Refused(StaticCode::Conflict)))
            | (Err(LedgerError::Refused(StaticCode::Conflict)), Ok(()))
    ));
    let settled = ledger
        .settle(
            first.id,
            Settlement {
                charge: Charge::Usage(TokenUsage {
                    input: 10,
                    output: 5,
                    ..TokenUsage::default()
                }),
                stop: Some(Stop::Completed),
                code: None,
                provider_request_id: Some("request_test_1".to_owned()),
            },
            1_794_700_800_100,
        )
        .await
        .unwrap();
    assert_eq!(settled.charged.usd(), "0.000035");
    let allowance = ledger
        .allowance(&identity, 1_794_700_800_101)
        .await
        .unwrap();
    assert_eq!(
        (
            allowance.used.usd(),
            allowance.reserved.usd(),
            allowance.remaining.usd()
        ),
        ("0.000035".to_owned(), "0".to_owned(), "0.499965".to_owned())
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn concurrent_different_calls_cannot_oversubscribe_and_pins_survive_rollover() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let identity = account("concurrent", Plan::None);
    let now = Period::month(1_794_700_800_000).unwrap().end - 1;
    let (left, right) = tokio::join!(
        ledger.admit(text(&identity, "left", 100, 100), now),
        ledger.admit(text(&identity, "right", 100, 100), now)
    );
    let call = match (left, right) {
        (Ok(call), Err(LedgerError::Refused(StaticCode::ConcurrencyExhausted)))
        | (Err(LedgerError::Refused(StaticCode::ConcurrencyExhausted)), Ok(call)) => admitted(call),
        _ => panic!("one call must be refused"),
    };
    ledger.dispatch(call.id, now).await.unwrap();
    ledger
        .settle(
            call.id,
            settlement(Charge::Usage(TokenUsage {
                input: 100,
                output: 10,
                ..TokenUsage::default()
            })),
            now + 1,
        )
        .await
        .unwrap();
    let previous = ledger.allowance(&identity, now).await.unwrap();
    let next = ledger.allowance(&identity, now + 1).await.unwrap();
    assert_eq!(
        (
            previous.used.nanos(),
            previous.reserved.nanos(),
            next.used.nanos(),
            next.reserved.nanos()
        ),
        (150_000, 0, 0, 0)
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn grants_replay_close_reopen_owner_cap_and_draw_beside_an_owner_grant() {
    let database = Database::new().await;
    let mut table = tiers();
    table.owner_grants_max = 1;
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let (day, now) = (86_400_000, 1_794_700_800_000);
    let month = Period::month(now).unwrap();
    let mut owner = account("owner", Plan::One);
    owner.owner_grant = true;
    assert!(matches!(
        ledger.prepare(&owner, now).await.unwrap().events.as_slice(),
        [LedgerEvent::OwnerGrant { outcome: "ok" }]
    ));
    assert!(ledger.prepare(&owner, now).await.unwrap().events.is_empty());
    let mut other = account("other", Plan::One);
    other.owner_grant = true;
    assert!(matches!(
        ledger.prepare(&other, now).await.unwrap().events.as_slice(),
        [LedgerEvent::OwnerGrant {
            outcome: "owner_grant_cap"
        }]
    ));
    assert_eq!(
        ledger.allowance(&other, now).await.unwrap().tier,
        Tier::Free
    );
    let renewal = || Fund {
        reference: "renewal".to_owned(),
        account_id: "owner".to_owned(),
        plan: Plan::One,
        period: Period::new(now - 5 * day, now + 25 * day).unwrap(),
    };
    let (left, right) = tokio::join!(ledger.fund(renewal(), now), ledger.fund(renewal(), now));
    let mut racers = [left.unwrap(), right.unwrap()];
    racers.sort_by_key(|outcome| outcome.as_str());
    assert_eq!(racers, [GrantOutcome::Ok, GrantOutcome::Replay]);
    let shown = ledger.allowance(&owner, now).await.unwrap();
    assert_eq!(
        (shown.tier, shown.period, shown.limit.usd(), shown.resets_at),
        (
            Tier::One,
            AllowancePeriod::BillingPeriod,
            "14".to_owned(),
            Some(now + 25 * day)
        )
    );
    let call = admitted(
        ledger
            .admit(text(&owner, "beside", 1000, 100), now)
            .await
            .unwrap(),
    );
    assert_eq!(
        [
            ledger
                .fund(
                    Fund {
                        account_id: "other".to_owned(),
                        ..renewal()
                    },
                    now
                )
                .await
                .unwrap(),
            ledger.close("renewal", now + 100).await.unwrap(),
            ledger.close("renewal", now + 10).await.unwrap(),
            ledger.close("renewal", now + 1000).await.unwrap(),
            ledger.reopen("renewal").await.unwrap(),
            ledger.close("renewal", now + 100).await.unwrap(),
            ledger.close("unknown", now).await.unwrap(),
            ledger.reopen("unknown").await.unwrap(),
        ],
        [
            GrantOutcome::Conflict,
            GrantOutcome::Ok,
            GrantOutcome::Ok,
            GrantOutcome::Ok,
            GrantOutcome::Ok,
            GrantOutcome::Ok,
            GrantOutcome::NotFound,
            GrantOutcome::NotFound,
        ]
    );
    let mut free = owner.clone();
    free.plan = Plan::None;
    free.owner_grant = false;
    assert_eq!(ledger.allowance(&free, now).await.unwrap().tier, Tier::Free);
    assert_eq!(
        (call.tier, StoredGrant::of(&ledger, "owner").await),
        (
            Tier::One,
            vec![
                StoredGrant {
                    source: GrantSource::Owner,
                    held: call.reservation,
                    ..StoredGrant::funded(
                        "owner",
                        &format!("5:owner:{}", month.start),
                        (month.start, month.end),
                        None
                    )
                },
                StoredGrant::funded(
                    "owner",
                    "renewal",
                    (now - 5 * day, now + 25 * day),
                    Some(now + 100)
                ),
            ]
        )
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn every_grant_operation_answers_and_stores_what_the_shared_sequences_say() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let vectors: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/api-contract/ai/grants/allocation.json"
    ))
    .unwrap();
    let instant = |value: &serde_json::Value| value.as_i64().unwrap();
    let sequences = vectors["sequences"].as_array().unwrap();
    for (index, sequence) in sequences.iter().enumerate() {
        let named = |value: &serde_json::Value| format!("{index}-{}", value.as_str().unwrap());
        for row in sequence["stored"].as_array().unwrap() {
            let budget: i64 = sqlx::query_scalar("INSERT INTO ai_budgets(budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos) VALUES($1,'grant','account',$2,$3,$4,7000000000) RETURNING id")
                .bind(format!("stored:{}", named(&row["reference"])))
                .bind(named(&row["accountId"]))
                .bind(instant(&row["period"]["start"]))
                .bind(instant(&row["period"]["end"]))
                .fetch_one(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO ai_grants(reference,account_id,source,plan,requested_start,period_start,period_end,closed_at,budget_id) VALUES($1,$2,'subscription','one',$3,$4,$5,$6,$7)")
                .bind(named(&row["reference"]))
                .bind(named(&row["accountId"]))
                .bind(row["requestedStart"].as_i64())
                .bind(instant(&row["period"]["start"]))
                .bind(instant(&row["period"]["end"]))
                .bind(row["closedAt"].as_i64())
                .bind(budget)
                .execute(&pool)
                .await
                .unwrap();
        }
        let operations = sequence["operations"].as_array().unwrap();
        let mut answers = Vec::new();
        for operation in operations {
            let reference = named(&operation["reference"]);
            let answer = match operation["operation"].as_str().unwrap() {
                "fund" => {
                    ledger
                        .fund(
                            Fund {
                                reference,
                                account_id: named(&operation["accountId"]),
                                plan: Plan::One,
                                period: Period::new(
                                    instant(&operation["period"]["start"]),
                                    instant(&operation["period"]["end"]),
                                )
                                .unwrap(),
                            },
                            0,
                        )
                        .await
                }
                "close" => {
                    ledger
                        .close(&reference, instant(&operation["closedAt"]))
                        .await
                }
                _ => ledger.reopen(&reference).await,
            };
            answers.push(answer.unwrap().answer());
        }
        type StoredRow = (String, String, Option<i64>, i64, i64, Option<i64>, i64);
        let mut stored: Vec<StoredRow> = sqlx::query_as("SELECT g.account_id,g.reference,g.requested_start,g.period_start,g.period_end,g.closed_at,b.period_start FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE g.reference LIKE $1")
            .bind(format!("{index}-%"))
            .fetch_all(&pool)
            .await
            .unwrap();
        stored.sort_by(|left, right| {
            (left.0.as_bytes(), left.1.as_bytes()).cmp(&(right.0.as_bytes(), right.1.as_bytes()))
        });
        assert_eq!(
            (answers, stored),
            (
                operations
                    .iter()
                    .map(|operation| operation["answer"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                sequence["grants"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| (
                        named(&row["accountId"]),
                        named(&row["reference"]),
                        row["requestedStart"].as_i64(),
                        instant(&row["period"]["start"]),
                        instant(&row["period"]["end"]),
                        row["closedAt"].as_i64(),
                        instant(&row["period"]["start"]),
                    ))
                    .collect::<Vec<_>>()
            ),
            "{}",
            sequence["name"]
        );
    }
    assert_eq!(sequences.len(), 5);
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn every_draw_and_allowance_the_ledger_makes_is_what_the_shared_allocation_vectors_say() {
    let database = Database::new().await;
    let mut table = tiers();
    for row in &mut table.rows {
        if row.tier == Tier::One {
            row.output_ceiling = i32::MAX as u32;
        }
    }
    let mut book = prices();
    for model in &mut book.models {
        if let Some(rates) = model.tokens.as_mut() {
            *rates = TokenRates {
                input: NanoUsd::ZERO,
                output: NanoUsd::new(1).unwrap(),
                cache_write: NanoUsd::ZERO,
                cache_write_1h: NanoUsd::ZERO,
                cache_read: NanoUsd::ZERO,
            };
        }
    }
    let ledger = Ledger::connect(&database.url, table, book).await.unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let vectors: serde_json::Value = serde_json::from_str(include_str!(
        "../../../packages/api-contract/ai/grants/allocation.json"
    ))
    .unwrap();
    let nanos =
        |value: &serde_json::Value| NanoUsd::from_usd(value.as_str().unwrap()).unwrap().nanos();
    let cases = vectors["cases"].as_array().unwrap();
    for (index, case) in cases.iter().enumerate() {
        let owner = format!("case-{index}");
        let named = |reference: &str| {
            reference
                .strip_prefix(&format!("{owner}-"))
                .unwrap()
                .to_owned()
        };
        for row in case["grants"].as_array().unwrap() {
            let reference = format!("{owner}-{}", row["reference"].as_str().unwrap());
            let (start, end) = (
                row["period"]["start"].as_i64().unwrap(),
                row["period"]["end"].as_i64().unwrap(),
            );
            let budget: i64 = sqlx::query_scalar("INSERT INTO ai_budgets(budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos,spent,held) VALUES($1,'grant','account',$2,$3,$4,$5,$6,$7) RETURNING id")
                .bind(format!("case:{reference}"))
                .bind(&owner)
                .bind(start)
                .bind(end)
                .bind(nanos(&row["amount"]))
                .bind(nanos(&row["spent"]))
                .bind(nanos(&row["held"]))
                .fetch_one(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO ai_grants(reference,account_id,source,plan,requested_start,period_start,period_end,closed_at,budget_id) VALUES($1,$2,$3,'one',$4,$4,$5,$6,$7)")
                .bind(&reference)
                .bind(&owner)
                .bind(row["source"].as_str().unwrap())
                .bind(start)
                .bind(end)
                .bind(row["closedAt"].as_i64())
                .bind(budget)
                .execute(&pool)
                .await
                .unwrap();
        }
        let identity = account(&owner, Plan::One);
        let at = case["at"].as_i64().unwrap();
        let shown = ledger.allowance(&identity, at).await.unwrap();
        let read = (shown.tier == Tier::One).then(|| {
            serde_json::json!({
                "tier": shown.tier.as_str(),
                "period": shown.period.as_str(),
                "limit": shown.limit.usd(),
                "used": shown.used.usd(),
                "reserved": shown.reserved.usd(),
                "remaining": shown.remaining.usd(),
                "resetsAt": shown.resets_at,
                "budgetResetsAt": shown.budget_resets_at,
                "code": shown.code.as_str(),
            })
        });
        let reservation = nanos(&case["reservation"]);
        let admission = ledger
            .admit(
                text(&identity, &owner, 0, u32::try_from(reservation).unwrap()),
                at,
            )
            .await;
        let (admitted, drawn) = match admission {
            Ok(AdmissionOutcome::Admitted(call)) if call.tier == Tier::One => {
                let pins: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
                    .bind(call.id)
                    .fetch_all(&pool)
                    .await
                    .unwrap();
                let ends = pins
                    .iter()
                    .skip(1)
                    .map(|pin| pin.0)
                    .chain([call.reservation.nanos()]);
                let legs: Vec<serde_json::Value> = pins
                    .iter()
                    .zip(ends)
                    .map(|((reserved_before, reference), end)| {
                        serde_json::json!({
                            "reference": named(reference),
                            "amount": NanoUsd::new(end - reserved_before).unwrap().usd(),
                        })
                    })
                    .collect();
                (Ok(call.tier), serde_json::Value::Array(legs))
            }
            Ok(AdmissionOutcome::Admitted(call)) => (Ok(call.tier), serde_json::Value::Null),
            Ok(AdmissionOutcome::Existing(_)) => panic!("new call required"),
            Err(LedgerError::Refused(code)) => (Err(code), serde_json::Value::Null),
            Err(error) => panic!("{}: {error:?}", case["name"]),
        };
        let held: Vec<(String, String)> = StoredGrant::of(&ledger, &owner)
            .await
            .into_iter()
            .map(|grant| (named(&grant.reference), grant.held.usd()))
            .collect();
        let expected_held: Vec<(String, String)> = case["grants"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let reference = row["reference"].as_str().unwrap();
                let leg = case["draws"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|leg| leg["reference"] == reference)
                    .map_or(0, |leg| nanos(&leg["amount"]));
                (
                    reference.to_owned(),
                    NanoUsd::new(nanos(&row["held"]) + leg).unwrap().usd(),
                )
            })
            .collect();
        assert_eq!(
            (shown.tier, read.unwrap_or_default(), admitted, drawn, held),
            (
                if case["allowance"].is_null() {
                    Tier::Free
                } else {
                    Tier::One
                },
                case["allowance"].clone(),
                if case["allowance"].is_null() {
                    Ok(Tier::Free)
                } else if case["draws"].is_null() {
                    Err(StaticCode::SubjectExhausted)
                } else {
                    Ok(Tier::One)
                },
                case["draws"].clone(),
                expected_held
            ),
            "{}",
            case["name"]
        );
    }
    assert_eq!(cases.len(), 32);
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn rows_written_before_0004_are_in_force_from_their_stored_start_until_their_fund_replays() {
    let database = Database::new().await;
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::migrate!("../../migrations")
        .run_to(3, &pool)
        .await
        .unwrap();
    let (hour, november, charged, refunded, december, renewal_end) = (
        3_600_000,
        1_793_491_200_000,
        1_796_068_800_000,
        1_796_076_000_000,
        1_796_083_200_000,
        1_798_660_800_000,
    );
    let stored = async |reference: &str, owner: &str, start: i64, end: i64, held: i64| {
        let budget: i64 = sqlx::query_scalar("INSERT INTO ai_budgets(budget_key,kind,principal_kind,principal_id,period_start,period_end,limit_nanos,held) VALUES($1,'grant','account',$2,$3,$4,7000000000,$5) RETURNING id")
            .bind(format!("main:{reference}"))
            .bind(owner)
            .bind(start)
            .bind(end)
            .bind(held)
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO ai_grants(reference,account_id,source,plan,period_start,period_end,budget_id) VALUES($1,$2,'subscription','one',$3,$4,$5)")
            .bind(reference)
            .bind(owner)
            .bind(start)
            .bind(end)
            .bind(budget)
            .execute(&pool)
            .await
            .unwrap();
        budget
    };
    let trimmed_november = stored(
        "trimmed-november",
        "trimmed",
        november,
        december,
        17_000_000,
    )
    .await;
    stored("trimmed-renewal", "trimmed", december, renewal_end, 0).await;
    stored("gap-november", "gap", november, december, 0).await;
    stored("gap-renewal", "gap", december, renewal_end, 0).await;
    let call: i64 = sqlx::query_scalar("INSERT INTO ai_calls(principal_kind,principal_id,caller_id,capability,tier,requested,provider,model,served,price_version,label,client,state,reservation,held,slices,month_start,instance,created_at,dispatched_at) VALUES('account','trimmed','live_call_identifier_main','transcription','one','small','openai','gpt-live-transcribe','small','test-1','other','web','dispatched',17000000,17000000,1,$1,'main',$2,$2) RETURNING id")
        .bind(november)
        .bind(december - 90_000)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_call_prices(call_id,audio_rate,source,checked_at) VALUES($1,17000000,'https://example.test/prices','2026-11-15')")
        .bind(call)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_call_budgets(call_id,budget_id) VALUES($1,$2)")
        .bind(call)
        .bind(trimmed_november)
        .execute(&pool)
        .await
        .unwrap();

    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let columns = async || {
        sqlx::query_as::<_, (String, Option<i64>, i64, i64)>(
            "SELECT g.reference,g.requested_start,g.period_start,b.period_start FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id ORDER BY g.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(
        columns().await,
        [
            ("trimmed-november", november),
            ("trimmed-renewal", december),
            ("gap-november", november),
            ("gap-renewal", december)
        ]
        .map(|(reference, start)| (reference.to_owned(), None, start, start))
    );
    let crossed = ledger
        .extend_live(
            call,
            LiveProgress {
                slice: 2,
                audio_bytes: 48_002 * 30,
                audio_seconds: 60,
                turns: 30,
            },
            december,
        )
        .await
        .unwrap();
    let settled = ledger
        .settle(
            call,
            settlement(Charge::Audio {
                bytes: 48_002 * 45,
                seconds: 90,
                turns: 45,
            }),
            december + 30_000,
        )
        .await
        .unwrap();
    let gap = account("gap", Plan::One);
    let fund = |reference: &str, owner: &str, start: i64, end: i64| Fund {
        reference: reference.to_owned(),
        account_id: owner.to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
    };
    let closed = ledger.close("gap-november", refunded).await.unwrap();
    let before = ledger.allowance(&gap, refunded + hour).await.unwrap();
    let mut answers = vec![closed];
    for request in [
        fund("gap-renewal", "gap", december + 1, renewal_end),
        fund("gap-renewal", "gap", charged, renewal_end + 1),
        fund("gap-renewal", "other", charged, renewal_end),
        fund("gap-renewal", "gap", charged, renewal_end),
        fund("gap-renewal", "gap", charged, renewal_end),
        fund("gap-renewal", "gap", charged - hour, renewal_end),
        fund("gap-november", "gap", november, december),
        fund("trimmed-renewal", "trimmed", charged, renewal_end),
    ] {
        answers.push(ledger.fund(request, december).await.unwrap());
    }
    let after = ledger.allowance(&gap, refunded + hour).await.unwrap();
    assert_eq!(
        (
            (crossed.slices, settled.legs),
            (before.tier, after.tier, after.resets_at),
            answers,
            StoredGrant::of(&ledger, "trimmed").await,
            StoredGrant::of(&ledger, "gap").await,
            columns().await,
            budgets_out_of_step_with_their_calls(&pool, "trimmed").await,
        ),
        (
            (2, 2),
            (Tier::Free, Tier::One, Some(renewal_end)),
            vec![
                GrantOutcome::Ok,
                GrantOutcome::Conflict,
                GrantOutcome::Conflict,
                GrantOutcome::Conflict,
                GrantOutcome::Recorded,
                GrantOutcome::Replay,
                GrantOutcome::Conflict,
                GrantOutcome::Recorded,
                GrantOutcome::Recorded,
            ],
            vec![
                StoredGrant {
                    spent: NanoUsd::new(17_000_000).unwrap(),
                    ..StoredGrant::funded("trimmed", "trimmed-november", (november, december), None)
                },
                StoredGrant {
                    spent: NanoUsd::new(8_500_000).unwrap(),
                    ..StoredGrant::funded(
                        "trimmed",
                        "trimmed-renewal",
                        (charged, renewal_end),
                        None
                    )
                },
            ],
            vec![
                StoredGrant::funded("gap", "gap-november", (november, december), Some(refunded)),
                StoredGrant::funded("gap", "gap-renewal", (charged, renewal_end), None),
            ],
            vec![
                ("trimmed-november".to_owned(), None, november, november),
                (
                    "trimmed-renewal".to_owned(),
                    Some(charged),
                    charged,
                    charged
                ),
                (
                    "gap-november".to_owned(),
                    Some(november),
                    november,
                    november
                ),
                ("gap-renewal".to_owned(), Some(charged), charged, charged),
            ],
            Vec::<String>::new(),
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_call_fills_the_soonest_expiring_grant_first_and_keeps_what_it_drew_through_a_close() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let day = 86_400_000;
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    let now = november + 19 * day;
    let funded = async |owner: &str, reference: &str, start: i64, end: i64, limit: i64| {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: owner.to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
            .bind(reference)
            .bind(limit)
            .execute(&pool)
            .await
            .unwrap();
    };
    funded("speaker", "later", november_15, december_15, 7_000_000_000).await;
    funded("speaker", "sooner", november, december, 40_000_000).await;
    let speaker = account("speaker", Plan::One);
    let open = async |identity: &Identity, name: &str, at: i64| {
        let call = admitted(
            ledger
                .admit(
                    Admission {
                        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                        identity: identity.clone(),
                        caller_id: CallerId::new(format!("live_call_identifier_{name:0>4}"))
                            .unwrap(),
                        label: "talk".to_owned(),
                        requested: ModelClass::Small,
                        expected_route: ModelRoute {
                            provider: Provider::OpenAi,
                            model: "gpt-live-transcribe".to_owned(),
                            served: ModelClass::Small,
                        },
                        reservation: Reservation::Transcription,
                    },
                    at,
                )
                .await
                .unwrap(),
        );
        ledger.dispatch(call.id, at).await.unwrap();
        call.id
    };
    let heard = |slice: u32, seconds: u64| LiveProgress {
        slice,
        audio_bytes: 48_002 * (seconds / 2),
        audio_seconds: seconds,
        turns: u32::try_from(seconds / 2).unwrap(),
    };
    let spoken = |seconds: u64| {
        settlement(Charge::Audio {
            bytes: 48_002 * (seconds / 2),
            seconds,
            turns: u32::try_from(seconds / 2).unwrap(),
        })
    };
    let money = async || {
        StoredGrant::of(&ledger, "speaker")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let grants = |later: (i64, i64), sooner: (i64, i64)| {
        vec![
            ("later".to_owned(), later.0, later.1),
            ("sooner".to_owned(), sooner.0, sooner.1),
        ]
    };

    let session = open(&speaker, "long", now).await;
    let short = open(&speaker, "short", now).await;
    assert_eq!(money().await, grants((0, 0), (0, 34_000_000)));
    ledger
        .extend_live(session, heard(2, 60), now + 60_000)
        .await
        .unwrap();
    assert_eq!(
        money().await,
        grants((0, 11_000_000), (17_000_000, 23_000_000))
    );
    ledger
        .settle(short, spoken(10), now + 70_000)
        .await
        .unwrap();
    ledger
        .extend_live(session, heard(3, 120), now + 120_000)
        .await
        .unwrap();
    assert_eq!(
        money().await,
        grants((11_000_000, 2_833_334), (25_833_334, 14_166_666))
    );
    let settled = ledger
        .settle(session, spoken(150), now + 150_000)
        .await
        .unwrap();
    assert_eq!(
        (settled.charged.nanos(), settled.legs, money().await),
        (42_500_000, 4, grants((11_000_000, 0), (34_333_334, 0)))
    );

    ledger.close("sooner", now + 200_000).await.unwrap();
    let after_close = open(&speaker, "after_close", now + 201_000).await;
    ledger
        .settle(after_close, spoken(60), now + 261_000)
        .await
        .unwrap();
    let closed = ledger.allowance(&speaker, now + 300_000).await.unwrap();
    ledger.reopen("sooner").await.unwrap();
    let reopened = ledger.allowance(&speaker, now + 300_000).await.unwrap();
    let after_reopen = open(&speaker, "after_reopen", now + 301_000).await;
    assert_eq!(
        (
            (closed.limit.usd(), closed.resets_at),
            (reopened.limit.usd(), reopened.resets_at),
            money().await,
        ),
        (
            ("7".to_owned(), Some(december_15)),
            ("7.04".to_owned(), Some(december)),
            grants((28_000_000, 11_333_334), (34_333_334, 5_666_666)),
        )
    );
    ledger
        .settle(after_reopen, spoken(60), now + 361_000)
        .await
        .unwrap();

    funded("edge", "edge-sooner", november, december, 5_000_000).await;
    funded("edge", "edge-later", november_15, december_15, 10_000_000).await;
    let edge = account("edge", Plan::One);
    let refused = ledger
        .admit(
            Admission {
                attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                identity: edge.clone(),
                caller_id: CallerId::new("live_call_identifier_edge".to_owned()).unwrap(),
                label: "talk".to_owned(),
                requested: ModelClass::Small,
                expected_route: ModelRoute {
                    provider: Provider::OpenAi,
                    model: "gpt-live-transcribe".to_owned(),
                    served: ModelClass::Small,
                },
                reservation: Reservation::Transcription,
            },
            now,
        )
        .await;
    let shown = ledger.allowance(&edge, now).await.unwrap();
    let lapsed = admitted(
        ledger
            .admit(text(&speaker, "lapsed", 1000, 100), december_15)
            .await
            .unwrap(),
    );
    assert_eq!(
        (
            matches!(
                refused,
                Err(LedgerError::Refused(StaticCode::SubjectExhausted))
            ),
            (shown.remaining.usd(), shown.code),
            lapsed.tier,
            budgets_out_of_step_with_their_calls(&pool, "speaker").await,
        ),
        (
            true,
            ("0.015".to_owned(), StaticCode::Ok),
            Tier::Free,
            Vec::<String>::new(),
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_call_neither_grant_holds_alone_draws_across_both_and_settles_in_the_order_it_drew() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    let now = november + 20 * 86_400_000;
    for (reference, start, end, left) in [
        ("sooner", november, december, 300_000_000),
        ("later", november_15, december_15, 400_000_000),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "pair".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
            .bind(reference)
            .bind(left)
            .execute(&pool)
            .await
            .unwrap();
    }
    let pair = account("pair", Plan::One);
    let money = async || {
        StoredGrant::of(&ledger, "pair")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let used = settlement(Charge::Usage(TokenUsage {
        input: 410_000,
        output: 8_000,
        ..TokenUsage::default()
    }));

    let call = admitted(
        ledger
            .admit(text(&pair, "across", 401_898, 16_000), now)
            .await
            .unwrap(),
    );
    let legs: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    let admitted_money = money().await;
    ledger.dispatch(call.id, now).await.unwrap();
    let settled = ledger
        .settle(call.id, used.clone(), now + 1_000)
        .await
        .unwrap();
    let settled_money = money().await;
    let replayed = ledger.settle(call.id, used, now + 2_000).await.unwrap();
    let shown = ledger.allowance(&pair, now + 3_000).await.unwrap();
    let past_the_grants = ledger
        .admit(text(&pair, "past", 300_000, 1), now + 4_000)
        .await;

    assert_eq!(
        (
            (call.tier, call.reservation.usd(), call.max_tokens),
            legs,
            admitted_money,
            (
                settled.state,
                settled.charged.usd(),
                settled.legs,
                settled.replay
            ),
            settled_money.clone(),
            (
                replayed.state,
                replayed.charged.usd(),
                replayed.legs,
                replayed.replay
            ),
            money().await,
            (shown.remaining.usd(), shown.code),
            matches!(
                past_the_grants,
                Err(LedgerError::Refused(StaticCode::SubjectExhausted))
            ),
            database.conservation().await,
            budgets_out_of_step_with_their_calls(&pool, "pair").await,
        ),
        (
            (Tier::One, "0.49".to_owned(), Some(16_000)),
            vec![(0, "sooner".to_owned()), (300_000_000, "later".to_owned())],
            vec![
                ("sooner".to_owned(), 0, 300_000_000),
                ("later".to_owned(), 0, 190_000_000)
            ],
            (CallState::Settled, "0.45".to_owned(), 2, false),
            vec![
                ("sooner".to_owned(), 300_000_000, 0),
                ("later".to_owned(), 150_000_000, 0)
            ],
            (CallState::Settled, "0.45".to_owned(), 2, true),
            settled_money,
            ("0.25".to_owned(), StaticCode::Ok),
            true,
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn an_assumed_call_capped_by_what_two_grants_hold_together_is_corrected_through_both() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    let now = november + 20 * 86_400_000;
    for (reference, start, end, left) in [
        ("sooner", november, december, 300_000_000),
        ("later", november_15, december_15, 400_000_000),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "corrected".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
            .bind(reference)
            .bind(left)
            .execute(&pool)
            .await
            .unwrap();
    }
    let identity = account("corrected", Plan::One);
    let money = async || {
        StoredGrant::of(&ledger, "corrected")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let mut capped = text(&identity, "capped", 650_000, 16_000);
    if let Reservation::Text(budget) = &mut capped.reservation {
        budget.min_tokens = Some(1);
    }

    let call = admitted(ledger.admit(capped, now).await.unwrap());
    let legs: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    ledger.dispatch(call.id, now).await.unwrap();
    let assumed = ledger
        .settle(call.id, settlement(Charge::Assumed), now + 1_000)
        .await
        .unwrap();
    let assumed_money = money().await;
    let lowered = NanoUsd::new(200_000_000).unwrap();
    let corrected = ledger.correct(call.id, lowered, now + 2_000).await.unwrap();
    let corrected_money = money().await;
    let repeated = ledger.correct(call.id, lowered, now + 3_000).await.unwrap();
    let shown = ledger.allowance(&identity, now + 4_000).await.unwrap();

    assert_eq!(
        (
            (call.reservation.nanos(), call.max_tokens),
            legs,
            (assumed.state, assumed.charged.nanos(), assumed.legs),
            assumed_money,
            (
                corrected.state,
                corrected.charged.usd(),
                corrected.replay,
                corrected.legs
            ),
            corrected_money.clone(),
            (
                repeated.state,
                repeated.charged.usd(),
                repeated.replay,
                repeated.legs
            ),
            money().await,
            (shown.remaining.usd(), shown.code),
            database.conservation().await,
            budgets_out_of_step_with_their_calls(&pool, "corrected").await,
        ),
        (
            (699_999_000, Some(7_387)),
            vec![(0, "sooner".to_owned()), (300_000_000, "later".to_owned())],
            (CallState::Assumed, 699_999_000, 2),
            vec![
                ("sooner".to_owned(), 300_000_000, 0),
                ("later".to_owned(), 399_999_000, 0)
            ],
            (CallState::Assumed, "0.2".to_owned(), false, 2),
            vec![
                ("sooner".to_owned(), 200_000_000, 0),
                ("later".to_owned(), 0, 0)
            ],
            (CallState::Assumed, "0.2".to_owned(), true, 2),
            corrected_money,
            ("0.5".to_owned(), StaticCode::Ok),
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_live_slice_the_soonest_grant_holds_only_part_of_spans_it_and_the_next() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    let now = november + 20 * 86_400_000;
    for (reference, start, end, left) in [
        ("sooner", november, december, 25_000_000_i64),
        ("later", november_15, december_15, 7_000_000_000),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "spanning".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
            .bind(reference)
            .bind(left)
            .execute(&pool)
            .await
            .unwrap();
    }
    let money = async || {
        StoredGrant::of(&ledger, "spanning")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let call = admitted(
        ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    identity: account("spanning", Plan::One),
                    caller_id: CallerId::new("live_call_identifier_span".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    reservation: Reservation::Transcription,
                },
                now,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    let opened_money = money().await;
    let spanned = ledger
        .extend_live(
            call.id,
            LiveProgress {
                slice: 2,
                audio_bytes: 48_002 * 30,
                audio_seconds: 60,
                turns: 30,
            },
            now + 60_000,
        )
        .await
        .unwrap();
    let legs: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    let spanned_money = money().await;
    let settled = ledger
        .settle(
            call.id,
            settlement(Charge::Audio {
                bytes: 48_002 * 45,
                seconds: 90,
                turns: 45,
            }),
            now + 90_000,
        )
        .await
        .unwrap();

    assert_eq!(
        (
            opened_money,
            (spanned.slices, spanned.reservation.nanos()),
            legs,
            spanned_money,
            (settled.charged.nanos(), settled.legs),
            money().await,
            database.conservation().await,
            budgets_out_of_step_with_their_calls(&pool, "spanning").await,
        ),
        (
            vec![
                ("sooner".to_owned(), 0, 17_000_000),
                ("later".to_owned(), 0, 0)
            ],
            (2, 34_000_000),
            vec![(0, "sooner".to_owned()), (25_000_000, "later".to_owned())],
            vec![
                ("sooner".to_owned(), 17_000_000, 8_000_000),
                ("later".to_owned(), 0, 9_000_000)
            ],
            (25_500_000, 2),
            vec![
                ("sooner".to_owned(), 25_000_000, 0),
                ("later".to_owned(), 500_000, 0)
            ],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_session_that_returns_to_a_sooner_grant_gives_the_later_grant_two_legs() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    let now = november + 20 * 86_400_000;
    for (reference, start, end, left) in [
        ("sooner", november, december, 30_000_000_i64),
        ("later", november_15, december_15, 7_000_000_000),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "reenter".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
            .bind(reference)
            .bind(left)
            .execute(&pool)
            .await
            .unwrap();
    }
    let identity = account("reenter", Plan::One);
    let money = async || {
        StoredGrant::of(&ledger, "reenter")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let pins = async |call: i64| {
        sqlx::query_as::<_, (i64, String)>("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
            .bind(call)
            .fetch_all(&pool)
            .await
            .unwrap()
    };
    let other = admitted(
        ledger
            .admit(text(&identity, "other", 40_000, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(other.id, now).await.unwrap();
    let session = admitted(
        ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    identity: identity.clone(),
                    caller_id: CallerId::new("live_call_identifier_back".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    reservation: Reservation::Transcription,
                },
                now,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(session.id, now).await.unwrap();
    let opened = (pins(other.id).await, pins(session.id).await, money().await);
    ledger
        .settle(
            other.id,
            settlement(Charge::Usage(TokenUsage {
                input: 20_000,
                output: 0,
                ..TokenUsage::default()
            })),
            now + 1_000,
        )
        .await
        .unwrap();
    let freed = money().await;
    let extended = ledger
        .extend_live(
            session.id,
            LiveProgress {
                slice: 2,
                audio_bytes: 48_002 * 30,
                audio_seconds: 60,
                turns: 30,
            },
            now + 60_000,
        )
        .await
        .unwrap();
    let after_slice = (pins(session.id).await, money().await);
    let settled = ledger
        .settle(
            session.id,
            settlement(Charge::Audio {
                bytes: 48_002 * 45,
                seconds: 90,
                turns: 45,
            }),
            now + 90_000,
        )
        .await
        .unwrap();
    let result = (
        opened,
        freed,
        extended.reservation.nanos(),
        after_slice,
        (settled.charged.nanos(), settled.legs),
        money().await,
        database.conservation().await,
        budgets_out_of_step_with_their_calls(&pool, "reenter").await,
    );
    pool.close().await;
    database.finish(ledger).await;
    assert_eq!(
        result,
        (
            (
                vec![(0, "sooner".to_owned()), (30_000_000, "later".to_owned())],
                vec![(0, "later".to_owned())],
                vec![
                    ("sooner".to_owned(), 0, 30_000_000),
                    ("later".to_owned(), 0, 10_869_000 + 17_000_000),
                ],
            ),
            vec![
                ("sooner".to_owned(), 20_000_000, 0),
                ("later".to_owned(), 0, 17_000_000),
            ],
            34_000_000,
            (
                vec![
                    (0, "later".to_owned()),
                    (17_000_000, "sooner".to_owned()),
                    (27_000_000, "later".to_owned()),
                ],
                vec![
                    ("sooner".to_owned(), 20_000_000, 10_000_000),
                    ("later".to_owned(), 17_000_000, 7_000_000),
                ],
            ),
            (25_500_000, 3),
            vec![
                ("sooner".to_owned(), 28_500_000, 0),
                ("later".to_owned(), 17_000_000, 0),
            ],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
    );
}

#[tokio::test]
async fn a_grant_closed_while_a_call_holds_on_it_keeps_its_share_of_the_settlement() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    let now = november + 20 * 86_400_000;
    for (reference, start, end, left) in [
        ("sooner", november, december, 300_000_000),
        ("later", november_15, december_15, 400_000_000),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "closing".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
            .bind(reference)
            .bind(left)
            .execute(&pool)
            .await
            .unwrap();
    }
    let identity = account("closing", Plan::One);
    let money = async || {
        StoredGrant::of(&ledger, "closing")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let call = admitted(
        ledger
            .admit(text(&identity, "held", 401_898, 16_000), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    let closed = ledger.close("later", now + 1_000).await.unwrap();
    let while_closed = ledger.allowance(&identity, now + 2_000).await.unwrap();
    let settled = ledger
        .settle(
            call.id,
            settlement(Charge::Usage(TokenUsage {
                input: 410_000,
                output: 8_000,
                ..TokenUsage::default()
            })),
            now + 3_000,
        )
        .await
        .unwrap();
    let settled_money = money().await;
    let after_settlement = ledger.allowance(&identity, now + 4_000).await.unwrap();
    ledger.reopen("later").await.unwrap();
    let reopened = ledger.allowance(&identity, now + 5_000).await.unwrap();

    assert_eq!(
        (
            closed,
            (
                while_closed.limit.usd(),
                while_closed.reserved.usd(),
                while_closed.remaining.usd(),
                while_closed.code
            ),
            (settled.charged.usd(), settled.legs),
            settled_money,
            (after_settlement.remaining.usd(), after_settlement.code),
            (reopened.remaining.usd(), reopened.code),
            database.conservation().await,
            budgets_out_of_step_with_their_calls(&pool, "closing").await,
        ),
        (
            GrantOutcome::Ok,
            (
                "0.3".to_owned(),
                "0.3".to_owned(),
                "0".to_owned(),
                StaticCode::SubjectExhausted
            ),
            ("0.45".to_owned(), 2),
            vec![
                ("sooner".to_owned(), 300_000_000, 0),
                ("later".to_owned(), 150_000_000, 0)
            ],
            ("0".to_owned(), StaticCode::SubjectExhausted),
            ("0.25".to_owned(), StaticCode::Ok),
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn random_grant_histories_draw_in_expiry_order_keep_every_paid_instant_in_force_and_the_money_true()
 {
    #[derive(Clone, Copy, Debug)]
    enum Change {
        Fund(usize, i64),
        Close(usize, i64),
        Reopen(usize),
    }
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Grant(Change),
        Speak,
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Held {
        period: (i64, i64),
        closed_at: Option<i64>,
    }
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (hour, day, november) = (3_600_000, 86_400_000, 1_793_491_200_000_i64);
    let slice = 17_000_000;
    let periods = [
        (november, november + 30 * day),
        (november + 30 * day - 4 * hour, november + 60 * day),
        (november + 58 * day, november + 90 * day),
        (november + 10 * day, november + 40 * day),
    ];
    let limits = [20_000_000_i64, 40_000_000, 7_000_000_000];
    let mut seed: u64 = 0x6d6f_6e65_7900_0001;
    let mut random = |bound: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % bound
    };
    let reference = |change: Change| match change {
        Change::Fund(r, _) | Change::Close(r, _) | Change::Reopen(r) => r,
    };
    let apply = async |change: Change, owner: &str, prefix: &str| {
        let named = format!("{prefix}{}", reference(change));
        match change {
            Change::Fund(r, offset) => {
                ledger
                    .fund(
                        Fund {
                            reference: named,
                            account_id: owner.to_owned(),
                            plan: Plan::One,
                            period: Period::new(periods[r].0 + offset, periods[r].1).unwrap(),
                        },
                        0,
                    )
                    .await
            }
            Change::Close(_, at) => ledger.close(&named, at).await,
            Change::Reopen(_) => ledger.reopen(&named).await,
        }
        .unwrap()
    };
    let stored = async |owner: &str, prefix: &str| {
        StoredGrant::of(&ledger, owner)
            .await
            .into_iter()
            .map(|grant| {
                let r: usize = grant
                    .reference
                    .strip_prefix(prefix)
                    .unwrap()
                    .parse()
                    .unwrap();
                (r, grant)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let group_draw = async |owner: &str, prefix: &str, at: i64| {
        let mut held: Vec<(i64, i64, String, i64)> = StoredGrant::of(&ledger, owner)
            .await
            .into_iter()
            .filter_map(|grant| {
                let stop = grant.closed_at.map_or(grant.period.end, |closed_at| {
                    closed_at.min(grant.period.end)
                });
                let room = (grant.amount.nanos() - grant.spent.nanos() - grant.held.nanos()).max(0);
                (grant.period.start <= at && at < stop).then_some((
                    stop,
                    grant.period.start,
                    grant.reference,
                    room,
                ))
            })
            .collect();
        held.sort_by(|left, right| {
            (left.0, left.1, left.2.as_bytes()).cmp(&(right.0, right.1, right.2.as_bytes()))
        });
        if held.is_empty() {
            return Err(StaticCode::FundingRequired);
        }
        let mut left = slice;
        let mut shares = std::collections::BTreeMap::new();
        for (_, _, reference, room) in held {
            let amount = room.min(left);
            if amount > 0 {
                shares.insert(
                    reference
                        .strip_prefix(prefix)
                        .unwrap()
                        .parse::<usize>()
                        .unwrap(),
                    amount,
                );
                left -= amount;
            }
            if left == 0 {
                return Ok(shares);
            }
        }
        Err(StaticCode::SubjectExhausted)
    };
    let taken = async |owner: &str, prefix: &str| {
        stored(owner, prefix)
            .await
            .into_iter()
            .map(|(r, grant)| (r, grant.spent.nanos() + grant.held.nanos()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let moved = |before: &std::collections::BTreeMap<usize, i64>,
                 after: std::collections::BTreeMap<usize, i64>| {
        after
            .into_iter()
            .map(|(r, amount)| (r, amount - before.get(&r).copied().unwrap_or(0)))
            .filter(|(_, amount)| *amount != 0)
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let heard = |slice: u32| LiveProgress {
        slice,
        audio_bytes: 48_002 * 30 * u64::from(slice - 1),
        audio_seconds: 60 * u64::from(slice - 1),
        turns: 30 * (slice - 1),
    };
    let (mut operations, mut sessions, mut slices, mut refusals, mut spans, mut crossings) =
        (0, 0, 0, 0, 0, 0);
    let mut probes = 0;
    for run in 0..200 {
        let owner = format!("payer-{run}");
        let prefix = format!("r{run}-");
        let identity = account(&owner, Plan::One);
        let mut changes = Vec::new();
        for _ in 0..4 + random(7) {
            let r = random(4);
            let (start, end) = periods[r];
            let hours = usize::try_from((end - start + 4 * day) / hour).unwrap();
            changes.push(match random(10) {
                0..=3 => Change::Fund(r, 0),
                4..=6 => Change::Close(r, start - 2 * day + hour * random(hours) as i64),
                7 | 8 => Change::Reopen(r),
                _ => Change::Fund(r, hour),
            });
        }
        let mut marks: Vec<usize> = (0..5).map(|_| random(changes.len() + 1)).collect();
        marks.sort_unstable();
        let mut steps = Vec::new();
        for index in 0..=changes.len() {
            for _ in marks.iter().filter(|mark| **mark == index) {
                steps.push(Step::Speak);
            }
            if let Some(change) = changes.get(index) {
                steps.push(Step::Grant(*change));
            }
        }
        let mut held: [Option<Held>; 4] = [None; 4];
        let mut answers: [Vec<GrantOutcome>; 4] = Default::default();
        let (mut call, mut spoken, mut opened) = (None, 0, 0);
        for (index, step) in steps.iter().enumerate() {
            match *step {
                Step::Grant(change) => {
                    let r = reference(change);
                    let sent = match change {
                        Change::Fund(_, offset) => (periods[r].0 + offset, periods[r].1),
                        _ => periods[r],
                    };
                    let expected = match (change, &mut held[r]) {
                        (Change::Fund(..), None) => {
                            held[r] = Some(Held {
                                period: sent,
                                closed_at: None,
                            });
                            GrantOutcome::Ok
                        }
                        (Change::Fund(..), Some(grant)) if grant.period == sent => {
                            GrantOutcome::Replay
                        }
                        (Change::Fund(..), Some(_)) => GrantOutcome::Conflict,
                        (_, None) => GrantOutcome::NotFound,
                        (Change::Close(_, at), Some(grant)) => {
                            grant.closed_at = Some(grant.closed_at.unwrap_or(at).min(at));
                            GrantOutcome::Ok
                        }
                        (Change::Reopen(_), Some(grant)) => {
                            grant.closed_at = None;
                            GrantOutcome::Ok
                        }
                    };
                    let answer = apply(change, &owner, &prefix).await;
                    assert_eq!(answer, expected, "run {run} step {index} {steps:?}");
                    if answer == GrantOutcome::Ok && matches!(change, Change::Fund(..)) {
                        sqlx::query("UPDATE ai_budgets SET limit_nanos=$2 WHERE id=(SELECT budget_id FROM ai_grants WHERE reference=$1)")
                            .bind(format!("{prefix}{r}"))
                            .bind(limits[random(limits.len())])
                            .execute(&pool)
                            .await
                            .unwrap();
                    }
                    answers[r].push(answer);
                    operations += 1;
                }
                Step::Speak => {
                    if let Some(id) = call {
                        let at = opened + 60_000 * i64::from(spoken);
                        let expected = group_draw(&owner, &prefix, at).await;
                        let before = taken(&owner, &prefix).await;
                        let extended = ledger.extend_live(id, heard(spoken + 1), at).await;
                        match (extended, expected) {
                            (Ok(_), Ok(shares)) => {
                                assert_eq!(
                                    moved(&before, taken(&owner, &prefix).await),
                                    shares,
                                    "run {run} step {index}"
                                );
                                spans += usize::from(shares.len() > 1);
                                spoken += 1;
                                slices += 1;
                            }
                            (Err(LedgerError::Refused(code)), Err(expected)) => {
                                assert_eq!(code, expected, "run {run} step {index}");
                                refusals += 1;
                            }
                            (extended, expected) => panic!(
                                "run {run} step {index}: extend {:?} where the draw is {expected:?}",
                                extended.map(|call| call.slices)
                            ),
                        }
                    } else {
                        let expiries: Vec<i64> = held
                            .iter()
                            .flatten()
                            .map(|grant| {
                                grant.closed_at.map_or(grant.period.1, |closed_at| {
                                    closed_at.min(grant.period.1)
                                })
                            })
                            .collect();
                        let Some(expiry) = expiries.get(random(expiries.len().max(1))) else {
                            continue;
                        };
                        opened = expiry - 150_000 + 30_000 * random(5) as i64;
                        let expected = group_draw(&owner, &prefix, opened).await;
                        let before = taken(&owner, &prefix).await;
                        let admission = Admission {
                            attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                            identity: identity.clone(),
                            caller_id: CallerId::new(format!(
                                "live_call_identifier_{run:0>4}_{index}"
                            ))
                            .unwrap(),
                            label: "talk".to_owned(),
                            requested: ModelClass::Small,
                            expected_route: ModelRoute {
                                provider: Provider::OpenAi,
                                model: "gpt-live-transcribe".to_owned(),
                                served: ModelClass::Small,
                            },
                            reservation: Reservation::Transcription,
                        };
                        match (ledger.admit(admission, opened).await, expected) {
                            (Ok(outcome), Ok(shares)) => {
                                let admitted = admitted(outcome);
                                assert_eq!(
                                    moved(&before, taken(&owner, &prefix).await),
                                    shares,
                                    "run {run} step {index}"
                                );
                                spans += usize::from(shares.len() > 1);
                                ledger.dispatch(admitted.id, opened).await.unwrap();
                                (call, spoken) = (Some(admitted.id), 1);
                                sessions += 1;
                            }
                            (Err(LedgerError::Refused(code)), Err(expected)) => {
                                assert_eq!(code, expected, "run {run} step {index}");
                                refusals += 1;
                            }
                            (admitted, expected) => panic!(
                                "run {run} step {index}: admission {:?} where the draw is {expected:?}",
                                admitted.map(|_| ())
                            ),
                        }
                    }
                }
            }
            let rows = stored(&owner, &prefix).await;
            assert_eq!(
                rows.iter()
                    .map(|(r, grant)| (
                        *r,
                        Held {
                            period: (grant.period.start, grant.period.end),
                            closed_at: grant.closed_at
                        }
                    ))
                    .collect::<Vec<_>>(),
                held.iter()
                    .enumerate()
                    .filter_map(|(r, grant)| grant.map(|grant| (r, grant)))
                    .collect::<Vec<_>>(),
                "run {run} step {index}: a grant is stored apart from the period sent"
            );
            assert_eq!(
                budgets_out_of_step_with_their_calls(&pool, &owner).await,
                Vec::<String>::new(),
                "run {run} step {index}"
            );
        }
        let mut instants: Vec<i64> = held
            .iter()
            .flatten()
            .flat_map(|grant| [Some(grant.period.0), Some(grant.period.1), grant.closed_at])
            .flatten()
            .flat_map(|instant| [instant - 1, instant, instant + 1])
            .collect();
        instants.sort_unstable();
        instants.dedup();
        for at in instants {
            let paid: Vec<i64> = held
                .iter()
                .flatten()
                .filter_map(|grant| {
                    let stop = grant
                        .closed_at
                        .map_or(grant.period.1, |closed_at| closed_at.min(grant.period.1));
                    (grant.period.0 <= at && at < stop).then_some(stop)
                })
                .collect();
            let shown = ledger.allowance(&identity, at).await.unwrap();
            assert_eq!(
                (
                    shown.tier == Tier::One,
                    (shown.tier == Tier::One)
                        .then_some(shown.resets_at)
                        .flatten()
                ),
                (!paid.is_empty(), paid.iter().min().copied()),
                "run {run} at {at}: a paid instant without its grant in force"
            );
            probes += 1;
        }
        if let Some(id) = call {
            let seconds = 60 * u64::from(spoken) - 30;
            let settled = ledger
                .settle(
                    id,
                    settlement(Charge::Audio {
                        bytes: 48_002 * (seconds / 2),
                        seconds,
                        turns: u32::try_from(seconds / 2).unwrap(),
                    }),
                    opened + 60_000 * i64::from(spoken),
                )
                .await
                .unwrap();
            crossings += usize::from(settled.legs > 1);
            assert_eq!(
                budgets_out_of_step_with_their_calls(&pool, &owner).await,
                Vec::<String>::new(),
                "run {run} settled"
            );
        }
        let at_the_end = stored(&owner, &prefix)
            .await
            .into_iter()
            .map(|(r, grant)| (r, (grant.period, grant.closed_at)))
            .collect::<Vec<_>>();
        for order in 0..3 {
            let mut queues: [std::collections::VecDeque<Change>; 4] = Default::default();
            for change in &changes {
                queues[reference(*change)].push_back(*change);
            }
            let (owner, prefix) = (format!("payer-{run}-{order}"), format!("r{run}-{order}-"));
            let mut replayed: [Vec<GrantOutcome>; 4] = Default::default();
            for _ in 0..changes.len() {
                let waiting: Vec<usize> = (0..4).filter(|r| !queues[*r].is_empty()).collect();
                let r = waiting[random(waiting.len())];
                let change = queues[r].pop_front().unwrap();
                replayed[r].push(apply(change, &owner, &prefix).await);
            }
            assert_eq!(
                (
                    replayed,
                    stored(&owner, &prefix)
                        .await
                        .into_iter()
                        .map(|(r, grant)| (r, (grant.period, grant.closed_at)))
                        .collect::<Vec<_>>()
                ),
                (answers.clone(), at_the_end.clone()),
                "run {run} order {order} {changes:?}"
            );
        }
    }
    println!(
        "200 histories: {operations} grant operations, {sessions} sessions admitted, {slices} slices reserved, {spans} admissions or slices spanned grants, {refusals} admissions or slices refused, {crossings} sessions crossed to another grant, {probes} paid-instant probes"
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_grant_operations_of_one_account_store_a_reference_once_and_each_period_as_sent() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let (november, november_10, november_15, charged, december, december_15, renewal_end) = (
        1_793_491_200_000,
        1_794_268_800_000,
        1_794_700_800_000,
        1_796_068_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
        1_798_660_800_000,
    );
    let fund = |owner: &str, reference: &str, start: i64, end: i64| Fund {
        reference: format!("{owner}-{reference}"),
        account_id: owner.to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
    };
    let held = |owner: &str, reference: &str, period: (i64, i64), closed_at: Option<i64>| {
        StoredGrant::funded(owner, &format!("{owner}-{reference}"), period, closed_at)
    };
    let (in_order, renewal_first) = tokio::join!(
        async {
            tokio::join!(
                biased;
                ledger.fund(fund("in-order", "november", november, december), november),
                ledger.fund(fund("in-order", "renewal", charged, renewal_end), charged),
            )
        },
        async {
            tokio::join!(
                biased;
                ledger.fund(fund("renewal-first", "renewal", charged, renewal_end), charged),
                ledger.fund(fund("renewal-first", "november", november, december), november),
            )
        },
    );
    assert_eq!(
        (
            [
                in_order.0.unwrap(),
                in_order.1.unwrap(),
                renewal_first.0.unwrap(),
                renewal_first.1.unwrap()
            ],
            StoredGrant::of(&ledger, "in-order").await,
            StoredGrant::of(&ledger, "renewal-first").await,
        ),
        (
            [GrantOutcome::Ok; 4],
            vec![
                held("in-order", "november", (november, december), None),
                held("in-order", "renewal", (charged, renewal_end), None),
            ],
            vec![
                held("renewal-first", "renewal", (charged, renewal_end), None),
                held("renewal-first", "november", (november, december), None),
            ]
        )
    );
    ledger
        .fund(fund("twice", "november", november, december), november)
        .await
        .unwrap();
    let mut racers = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let ledger = ledger.clone();
        let request = fund("twice", "renewal", charged, renewal_end);
        racers.spawn(async move { ledger.fund(request, charged).await.unwrap() });
    }
    let mut answers = racers.join_all().await;
    answers.sort_by_key(|outcome| outcome.as_str());
    assert_eq!(
        (answers, StoredGrant::of(&ledger, "twice").await),
        (
            [vec![GrantOutcome::Ok], vec![GrantOutcome::Replay; 7]].concat(),
            vec![
                held("twice", "november", (november, december), None),
                held("twice", "renewal", (charged, renewal_end), None),
            ]
        )
    );
    let owners = [
        "fund-then-close",
        "close-then-fund",
        "fund-then-reopen",
        "reopen-then-fund",
    ];
    for owner in owners {
        ledger
            .fund(fund(owner, "november", november, december), november)
            .await
            .unwrap();
        ledger
            .fund(fund(owner, "again", november_15, december_15), november_15)
            .await
            .unwrap();
    }
    for owner in ["fund-then-reopen", "reopen-then-fund"] {
        ledger
            .close(&format!("{owner}-november"), november_10)
            .await
            .unwrap();
    }
    let again = |owner: &str| ledger.fund(fund(owner, "again", november_15, december_15), december);
    let (fund_then_close, close_then_fund, fund_then_reopen, reopen_then_fund) = tokio::join!(
        async {
            tokio::join!(biased; again("fund-then-close"), ledger.close("fund-then-close-november", november_10))
        },
        async {
            tokio::join!(biased; ledger.close("close-then-fund-november", november_10), again("close-then-fund"))
        },
        async {
            tokio::join!(biased; again("fund-then-reopen"), ledger.reopen("fund-then-reopen-november"))
        },
        async {
            tokio::join!(biased; ledger.reopen("reopen-then-fund-november"), again("reopen-then-fund"))
        },
    );
    assert_eq!(
        [
            (fund_then_close.0.unwrap(), fund_then_close.1.unwrap()),
            (close_then_fund.1.unwrap(), close_then_fund.0.unwrap()),
            (fund_then_reopen.0.unwrap(), fund_then_reopen.1.unwrap()),
            (reopen_then_fund.1.unwrap(), reopen_then_fund.0.unwrap()),
        ],
        [(GrantOutcome::Replay, GrantOutcome::Ok); 4]
    );
    for (owner, november_closed) in [
        ("fund-then-close", Some(november_10)),
        ("close-then-fund", Some(november_10)),
        ("fund-then-reopen", None),
        ("reopen-then-fund", None),
    ] {
        assert_eq!(
            StoredGrant::of(&ledger, owner).await,
            [
                held(owner, "november", (november, december), november_closed),
                held(owner, "again", (november_15, december_15), None),
            ],
            "{owner}"
        );
    }
    database.finish(ledger).await;
}

#[tokio::test]
async fn bindings_share_in_flight_and_keep_monthly_contributions_after_retention() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let installation = Identity {
        principal: Principal::Installation("device".to_owned()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Ios,
    };
    let call = admitted(
        ledger
            .admit(text(&installation, "device", 100_000, 10), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    let mut identity = account("account", Plan::None);
    identity.installation = Some("device".to_owned());
    assert!(matches!(
        ledger
            .prepare(&identity, now)
            .await
            .unwrap()
            .events
            .as_slice(),
        [LedgerEvent::InstallationBind { outcome: "ok" }]
    ));
    let allowance = ledger.allowance(&identity, now).await.unwrap();
    assert_eq!(
        (allowance.code, allowance.reserved),
        (StaticCode::ConcurrencyExhausted, call.reservation)
    );
    assert_eq!(
        ledger
            .lookup(&identity.principal, &call.caller_id)
            .await
            .unwrap()
            .unwrap()
            .id,
        call.id
    );
    assert!(matches!(
        ledger
            .admit(text(&installation, "blocked", 0, 1), now)
            .await,
        Err(LedgerError::Refused(StaticCode::DeviceBound))
    ));
    let mut contradicted = account("different", Plan::None);
    contradicted.installation = Some("device".to_owned());
    assert!(matches!(
        ledger
            .prepare(&contradicted, now)
            .await
            .unwrap()
            .events
            .as_slice(),
        [LedgerEvent::InstallationBind {
            outcome: "binding_contradiction"
        }]
    ));
    ledger
        .settle(
            call.id,
            settlement(Charge::Usage(TokenUsage {
                input: 100_000,
                ..TokenUsage::default()
            })),
            now + 1,
        )
        .await
        .unwrap();
    assert_eq!(
        ledger
            .allowance(&identity, now + 1)
            .await
            .unwrap()
            .used
            .nanos(),
        100_000_000
    );
    assert_eq!(
        ledger
            .allowance(&contradicted, now + 1)
            .await
            .unwrap()
            .used
            .nanos(),
        0
    );
    assert_eq!(
        ledger
            .sweep(&[], now + 1 + 90 * 86_400_000)
            .await
            .unwrap()
            .deleted,
        1
    );
    assert!(ledger.call(call.id).await.unwrap().is_none());
    assert_eq!(
        ledger
            .allowance(&identity, now + 1)
            .await
            .unwrap()
            .used
            .nanos(),
        100_000_000
    );
    assert_eq!(
        ledger
            .allowance(&identity, Period::month(now).unwrap().end)
            .await
            .unwrap()
            .used
            .nanos(),
        0
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn live_slices_are_retry_safe_and_final_cost_is_not_charged_twice() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("speaker", Plan::One);
    ledger
        .fund(
            Fund {
                reference: "subscription".to_owned(),
                account_id: "speaker".to_owned(),
                plan: Plan::One,
                period: Period::month(now).unwrap(),
            },
            now,
        )
        .await
        .unwrap();
    let call = admitted(
        ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    identity: identity.clone(),
                    caller_id: CallerId::new("live_call_identifier_001".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    reservation: Reservation::Transcription,
                },
                now,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    let progress = LiveProgress {
        slice: 2,
        audio_bytes: 48_002 * 30,
        audio_seconds: 60,
        turns: 30,
    };
    let (left, right) = tokio::join!(
        ledger.extend_live(call.id, progress.clone(), now + 60_000),
        ledger.extend_live(call.id, progress.clone(), now + 60_000)
    );
    assert_eq!(
        (
            left.unwrap().reservation.nanos(),
            right.unwrap().reservation.nanos()
        ),
        (34_000_000, 34_000_000)
    );
    let allowance = ledger.allowance(&identity, now + 60_000).await.unwrap();
    assert_eq!(
        (allowance.used.nanos(), allowance.reserved.nanos()),
        (17_000_000, 17_000_000)
    );
    assert_eq!(
        ledger
            .fuse(Provider::OpenAi, now + 60_000)
            .await
            .unwrap()
            .spent
            .nanos(),
        17_000_000
    );
    let result = ledger
        .settle(
            call.id,
            settlement(Charge::Audio {
                bytes: 48_002 * 31,
                seconds: 62,
                turns: 31,
            }),
            now + 62_000,
        )
        .await
        .unwrap();
    assert_eq!(result.charged.nanos(), 17_566_667);
    let replay = ledger
        .settle(call.id, settlement(Charge::Assumed), now + 63_000)
        .await
        .unwrap();
    assert_eq!((replay.charged.nanos(), replay.replay), (17_566_667, true));
    let allowance = ledger.allowance(&identity, now + 63_000).await.unwrap();
    assert_eq!(
        (allowance.used.nanos(), allowance.reserved.nanos()),
        (17_566_667, 0)
    );
    assert_eq!(
        ledger
            .fuse(Provider::OpenAi, now + 63_000)
            .await
            .unwrap()
            .spent
            .nanos(),
        17_566_667
    );
    assert_eq!(
        ledger
            .fuse(Provider::OpenAi, now + 3_661_000)
            .await
            .unwrap()
            .spent
            .nanos(),
        17_566_667
    );
    assert_eq!(
        ledger
            .fuse(Provider::OpenAi, now + 3_662_000)
            .await
            .unwrap()
            .spent
            .nanos(),
        0
    );
    let second = admitted(
        ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    identity: identity.clone(),
                    caller_id: CallerId::new("live_call_identifier_002".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    reservation: Reservation::Transcription,
                },
                now + 64_000,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(second.id, now + 64_000).await.unwrap();
    ledger.close("subscription", now + 65_000).await.unwrap();
    assert!(matches!(
        ledger.extend_live(second.id, progress, now + 66_000).await,
        Err(LedgerError::Refused(StaticCode::FundingRequired))
    ));
    ledger
        .settle(
            second.id,
            settlement(Charge::Audio {
                bytes: 48_000,
                seconds: 1,
                turns: 1,
            }),
            now + 66_000,
        )
        .await
        .unwrap();
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_live_session_takes_each_slice_from_the_grant_in_force_when_the_slice_is_reserved() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let (november, december, renewal_end) =
        (1_793_491_200_000, 1_796_083_200_000, 1_798_660_800_000);
    for (reference, start, end) in [
        ("november", november, december),
        ("december", december, renewal_end),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "speaker".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
    }
    let identity = account("speaker", Plan::One);
    let open = async |name: &str, at: i64| {
        let call = admitted(
            ledger
                .admit(
                    Admission {
                        attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                        identity: identity.clone(),
                        caller_id: CallerId::new(format!("live_call_identifier_{name:0>4}"))
                            .unwrap(),
                        label: "talk".to_owned(),
                        requested: ModelClass::Small,
                        expected_route: ModelRoute {
                            provider: Provider::OpenAi,
                            model: "gpt-live-transcribe".to_owned(),
                            served: ModelClass::Small,
                        },
                        reservation: Reservation::Transcription,
                    },
                    at,
                )
                .await
                .unwrap(),
        );
        ledger.dispatch(call.id, at).await.unwrap();
        call.id
    };
    let heard = |slice: u32, seconds: u64| LiveProgress {
        slice,
        audio_bytes: 48_002 * (seconds / 2),
        audio_seconds: seconds,
        turns: u32::try_from(seconds / 2).unwrap(),
    };
    let spoken = |seconds: u64| {
        settlement(Charge::Audio {
            bytes: 48_002 * (seconds / 2),
            seconds,
            turns: u32::try_from(seconds / 2).unwrap(),
        })
    };
    let money = async || {
        StoredGrant::of(&ledger, "speaker")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let grants = |november: (i64, i64), december: (i64, i64)| {
        vec![
            ("november".to_owned(), november.0, november.1),
            ("december".to_owned(), december.0, december.1),
        ]
    };

    let across = open("across", december - 90_000).await;
    let mut slices = Vec::new();
    for (progress, at) in [
        (heard(2, 60), december - 1),
        (heard(3, 120), december),
        (heard(3, 120), december + 1_000),
    ] {
        slices.push(
            ledger
                .extend_live(across, progress, at)
                .await
                .map(|call| (call.slices, call.reservation.nanos())),
        );
    }
    assert_eq!(
        slices,
        [
            Ok((2, 34_000_000)),
            Ok((3, 51_000_000)),
            Ok((3, 51_000_000)),
        ]
    );
    assert_eq!(money().await, grants((34_000_000, 0), (0, 17_000_000)));
    ledger
        .extend_live(across, heard(4, 180), december + 60_000)
        .await
        .unwrap();
    assert_eq!(
        money().await,
        grants((34_000_000, 0), (17_000_000, 17_000_000))
    );
    assert_eq!(
        ledger
            .settle(across, spoken(200), december + 80_000)
            .await
            .unwrap()
            .charged
            .nanos(),
        56_666_667
    );
    assert_eq!(money().await, grants((34_000_000, 0), (22_666_667, 0)));

    let short = open("short", december - 30_000).await;
    ledger
        .extend_live(short, heard(2, 58), december)
        .await
        .unwrap();
    assert_eq!(
        money().await,
        grants((50_433_334, 566_666), (22_666_667, 17_000_000))
    );
    assert_eq!(
        ledger
            .settle(short, spoken(58), december + 20_000)
            .await
            .unwrap()
            .charged
            .nanos(),
        16_433_334
    );
    assert_eq!(money().await, grants((50_433_334, 0), (22_666_667, 0)));

    let last = open("last", renewal_end - 30_000).await;
    assert!(matches!(
        ledger.extend_live(last, heard(2, 60), renewal_end).await,
        Err(LedgerError::Refused(StaticCode::FundingRequired))
    ));
    ledger.settle(last, spoken(60), renewal_end).await.unwrap();
    assert_eq!(money().await, grants((50_433_334, 0), (39_666_667, 0)));
    database.finish(ledger).await;
}

#[tokio::test]
async fn an_owner_grant_beside_a_subscription_shows_the_reset_the_subscription_brings() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (december, december_10, december_20, january, january_10, february) = (
        1_796_083_200_000,
        1_796_860_800_000,
        1_797_724_800_000,
        1_798_761_600_000,
        1_799_539_200_000,
        1_801_440_000_000,
    );
    let mut identity = account("owner-and-subscriber", Plan::One);
    identity.owner_grant = true;
    ledger
        .prepare(&identity, december + 3_600_000)
        .await
        .unwrap();
    ledger
        .fund(
            Fund {
                reference: "subscription".to_owned(),
                account_id: "owner-and-subscriber".to_owned(),
                plan: Plan::One,
                period: Period::new(december_10, january_10).unwrap(),
            },
            december_10,
        )
        .await
        .unwrap();
    sqlx::query("UPDATE ai_budgets SET spent=limit_nanos WHERE id IN (SELECT budget_id FROM ai_grants WHERE account_id='owner-and-subscriber')")
        .execute(&pool)
        .await
        .unwrap();
    let shown = async |at: i64| {
        ledger.prepare(&identity, at).await.unwrap();
        let allowance = ledger.allowance(&identity, at).await.unwrap();
        (
            allowance.period,
            allowance.remaining.usd(),
            allowance.code,
            allowance.resets_at,
            allowance.budget_resets_at,
        )
    };

    assert_eq!(
        [
            shown(december_20).await,
            shown(january + 3_600_000).await,
            shown(january_10 + 3_600_000).await
        ],
        [
            (
                AllowancePeriod::BillingPeriod,
                "0".to_owned(),
                StaticCode::SubjectExhausted,
                Some(january_10),
                Some(january_10)
            ),
            (
                AllowancePeriod::BillingPeriod,
                "0".to_owned(),
                StaticCode::SubjectExhausted,
                Some(january_10),
                Some(january_10)
            ),
            (
                AllowancePeriod::CalendarMonthUtc,
                "7".to_owned(),
                StaticCode::Ok,
                Some(february),
                None
            ),
        ]
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_swept_session_that_crossed_grants_releases_each_legs_hold_and_reports_its_end_once() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, december, renewal_end) =
        (1_793_491_200_000, 1_796_083_200_000, 1_798_660_800_000);
    for (reference, start, end) in [
        ("november", november, december),
        ("december", december, renewal_end),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "crossing".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
    }
    let call = admitted(
        ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    identity: account("crossing", Plan::One),
                    caller_id: CallerId::new("live_call_identifier_swept".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    reservation: Reservation::Transcription,
                },
                december - 90_000,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, december - 90_000).await.unwrap();
    for (slice, seconds, at) in [(2, 60, december - 1), (3, 120, december)] {
        ledger
            .extend_live(
                call.id,
                LiveProgress {
                    slice,
                    audio_bytes: 48_002 * (seconds / 2),
                    audio_seconds: seconds,
                    turns: u32::try_from(seconds / 2).unwrap(),
                },
                at,
            )
            .await
            .unwrap();
    }
    let money = async || {
        StoredGrant::of(&ledger, "crossing")
            .await
            .into_iter()
            .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
            .collect::<Vec<_>>()
    };
    let grants = |november: (i64, i64), december: (i64, i64)| {
        vec![
            ("november".to_owned(), november.0, november.1),
            ("december".to_owned(), december.0, december.1),
        ]
    };
    let before = money().await;

    let swept = ledger.sweep(&[], december + 1_000).await.unwrap();
    let swept_money = money().await;
    let reported = ledger.drain_events().await.unwrap();
    let reported_again = ledger.drain_events().await.unwrap();
    let corrected = ledger
        .correct(call.id, NanoUsd::new(40_000_000).unwrap(), december + 2_000)
        .await
        .unwrap();
    let corrected_money = money().await;

    assert_eq!(before, grants((34_000_000, 0), (0, 17_000_000)));
    assert!(swept.failures.is_empty());
    assert_eq!(swept_money, grants((34_000_000, 0), (17_000_000, 0)));
    assert!(matches!(
        reported.as_slice(),
        [LedgerEvent::SweepEnd { call_id, state: CallState::Assumed }] if *call_id == call.id
    ));
    assert!(reported_again.is_empty());
    assert_eq!(
        (
            corrected.state,
            corrected.charged.nanos(),
            corrected.replay,
            corrected.legs
        ),
        (CallState::Assumed, 40_000_000, false, 2)
    );
    assert_eq!(corrected_money, grants((34_000_000, 0), (6_000_000, 0)));
    assert_eq!(
        budgets_out_of_step_with_their_calls(&pool, "crossing").await,
        Vec::<String>::new()
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_slice_abandoned_as_it_crosses_grants_writes_no_leg_and_the_next_writes_one() {
    let database = Database::new().await;
    let answers = HeldAnswers::new(&database.url).await;
    let ledger = Ledger::connect(&answers.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, december, renewal_end) =
        (1_793_491_200_000, 1_796_083_200_000, 1_798_660_800_000);
    for (reference, start, end) in [
        ("november", november, december),
        ("december", december, renewal_end),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "abandoning".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
    }
    let call = admitted(
        ledger
            .admit(
                Admission {
                    attempt: Attempt::new(uuid::Uuid::new_v4().simple().to_string()),
                    identity: account("abandoning", Plan::One),
                    caller_id: CallerId::new("live_call_identifier_abandon".to_owned()).unwrap(),
                    label: "talk".to_owned(),
                    requested: ModelClass::Small,
                    expected_route: ModelRoute {
                        provider: Provider::OpenAi,
                        model: "gpt-live-transcribe".to_owned(),
                        served: ModelClass::Small,
                    },
                    reservation: Reservation::Transcription,
                },
                december - 90_000,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, december - 90_000).await.unwrap();
    let heard = |slice: u32, seconds: u64| LiveProgress {
        slice,
        audio_bytes: 48_002 * (seconds / 2),
        audio_seconds: seconds,
        turns: u32::try_from(seconds / 2).unwrap(),
    };
    ledger
        .extend_live(call.id, heard(2, 60), december - 1)
        .await
        .unwrap();
    let abandoned_in = answers
        .abandon(&pool, ledger.extend_live(call.id, heard(3, 120), december))
        .await;
    let legs_after_abandoning: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    let crossed = ledger
        .extend_live(call.id, heard(3, 120), december)
        .await
        .map(|call| (call.slices, call.reservation.nanos()));
    let legs: Vec<(i64, String)> = sqlx::query_as("SELECT p.reserved_before,g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1 ORDER BY p.reserved_before")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    let writer: String = sqlx::query_scalar(HeldAnswers::WRITER)
        .fetch_one(&pool)
        .await
        .unwrap();
    let money: Vec<(String, i64, i64)> = StoredGrant::of(&ledger, "abandoning")
        .await
        .into_iter()
        .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
        .collect();

    assert_eq!(abandoned_in, "idle in transaction");
    assert_eq!(legs_after_abandoning, vec![(0, "november".to_owned())]);
    assert_eq!(crossed, Ok((3, 51_000_000)));
    assert_eq!(
        legs,
        vec![
            (0, "november".to_owned()),
            (34_000_000, "december".to_owned())
        ]
    );
    assert_eq!(writer, "idle");
    assert_eq!(
        money,
        vec![
            ("november".to_owned(), 34_000_000, 0),
            ("december".to_owned(), 0, 17_000_000)
        ]
    );
    assert_eq!(
        budgets_out_of_step_with_their_calls(&pool, "abandoning").await,
        Vec::<String>::new()
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_withdrawn_admission_gives_back_the_hold_of_the_grant_it_drew_on_and_no_other() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    let (november, november_15, december, december_15) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
    );
    for (reference, start, end) in [
        ("sooner", november, december),
        ("later", november_15, december_15),
    ] {
        ledger
            .fund(
                Fund {
                    reference: reference.to_owned(),
                    account_id: "withdrawing".to_owned(),
                    plan: Plan::One,
                    period: Period::new(start, end).unwrap(),
                },
                start,
            )
            .await
            .unwrap();
    }
    sqlx::query("UPDATE ai_budgets SET spent=limit_nanos WHERE id=(SELECT budget_id FROM ai_grants WHERE reference='sooner')")
        .execute(&pool)
        .await
        .unwrap();
    let now = november + 20 * 86_400_000;
    let identity = account("withdrawing", Plan::One);
    let admission = text(&identity, "withdrawn", 0, 1);
    let call = admitted(ledger.admit(admission.clone(), now).await.unwrap());
    let drawn: Vec<String> = sqlx::query_scalar("SELECT g.reference FROM ai_call_budgets p JOIN ai_grants g ON g.budget_id=p.budget_id WHERE p.call_id=$1")
        .bind(call.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    let held_while_admitted: Vec<(String, i64)> = StoredGrant::of(&ledger, "withdrawing")
        .await
        .into_iter()
        .map(|grant| (grant.reference, grant.held.nanos()))
        .collect();
    let withdrawn = ledger.withdraw(&admission, now + 1).await.unwrap();
    let left: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM ai_calls WHERE id=$1), (SELECT count(*) FROM ai_call_budgets WHERE call_id=$1)")
        .bind(call.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let money: Vec<(String, i64, i64)> = StoredGrant::of(&ledger, "withdrawing")
        .await
        .into_iter()
        .map(|grant| (grant.reference, grant.spent.nanos(), grant.held.nanos()))
        .collect();

    assert_eq!(drawn, vec!["later".to_owned()]);
    assert_eq!(
        held_while_admitted,
        vec![
            ("sooner".to_owned(), 0),
            ("later".to_owned(), call.reservation.nanos())
        ]
    );
    assert_eq!(withdrawn, Some(call.id));
    assert_eq!(left, (0, 0));
    assert_eq!(
        money,
        vec![
            ("sooner".to_owned(), 7_000_000_000, 0),
            ("later".to_owned(), 0, 0)
        ]
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn thresholds_cross_once_and_excess_is_fully_spent() {
    let database = Database::new().await;
    let mut table = tiers();
    for row in &mut table.rows {
        if let Some(pool) = row.month_pool.as_mut() {
            pool.limit = NanoUsd::new(100_000).unwrap();
        }
        if let Some(pool) = row.day_pool.as_mut() {
            pool.limit = NanoUsd::new(100_000).unwrap();
        }
    }
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("thresholds", Plan::None);
    let call = admitted(
        ledger
            .admit(text(&identity, "one", 0, 1), now)
            .await
            .unwrap(),
    );
    let mut events = ledger
        .drain_events()
        .await
        .unwrap()
        .into_iter()
        .map(|event| match event {
            LedgerEvent::Threshold { percent, .. } => percent,
            _ => panic!("threshold only"),
        })
        .collect::<Vec<_>>();
    events.sort();
    assert_eq!(events, vec![50, 50]);
    ledger
        .settle(call.id, settlement(Charge::Unconsumed), now + 1)
        .await
        .unwrap();
    let call = admitted(
        ledger
            .admit(text(&identity, "two", 0, 1), now + 2)
            .await
            .unwrap(),
    );
    assert!(ledger.drain_events().await.unwrap().is_empty());
    ledger.dispatch(call.id, now + 2).await.unwrap();
    let result = ledger
        .settle(
            call.id,
            settlement(Charge::Usage(TokenUsage {
                output: 40,
                ..TokenUsage::default()
            })),
            now + 3,
        )
        .await
        .unwrap();
    assert_eq!(
        (result.charged.nanos(), result.excess.nanos()),
        (200_000, 131_000)
    );
    let mut events = ledger
        .drain_events()
        .await
        .unwrap()
        .into_iter()
        .map(|event| match event {
            LedgerEvent::Threshold { percent, .. } => percent,
            _ => panic!("threshold only"),
        })
        .collect::<Vec<_>>();
    events.sort();
    assert_eq!(events, vec![80, 80, 95, 95]);
    assert_eq!(
        ledger.allowance(&identity, now + 3).await.unwrap().code,
        StaticCode::FreeMonthExhausted
    );
    ledger
        .settle(call.id, settlement(Charge::Assumed), now + 4)
        .await
        .unwrap();
    assert!(ledger.drain_events().await.unwrap().is_empty());
    database.finish(ledger).await;
}

#[tokio::test]
async fn corrections_keep_original_charge_and_cannot_clear_a_new_hour_fuse() {
    let database = Database::new().await;
    let mut table = tiers();
    table.hourly_fuse = NanoUsd::new(50_000).unwrap();
    table.background_hour = NanoUsd::new(10_000).unwrap();
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("correction", Plan::None);
    let old = admitted(
        ledger
            .admit(text(&identity, "old", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(old.id, now).await.unwrap();
    ledger
        .settle(old.id, settlement(Charge::Assumed), now + 1)
        .await
        .unwrap();
    assert!(
        ledger
            .fuse(Provider::Anthropic, now + 2)
            .await
            .unwrap()
            .paused
    );
    assert!(matches!(
        ledger.admit(text(&identity, "paused", 0, 1), now + 2).await,
        Err(LedgerError::Refused(StaticCode::Paused))
    ));
    let later = now + 3_660_000;
    let current = admitted(
        ledger
            .admit(text(&identity, "current", 0, 1), later)
            .await
            .unwrap(),
    );
    ledger.dispatch(current.id, later).await.unwrap();
    ledger
        .settle(current.id, settlement(Charge::Assumed), later + 1)
        .await
        .unwrap();
    let result = ledger
        .correct(old.id, NanoUsd::ZERO, later + 2)
        .await
        .unwrap();
    assert!(!result.replay);
    assert!(
        ledger
            .correct(old.id, NanoUsd::ZERO, later + 3)
            .await
            .unwrap()
            .replay
    );
    let call = ledger.call(old.id).await.unwrap().unwrap();
    assert_eq!(
        (
            call.charged.unwrap().nanos(),
            call.original_charge.unwrap().nanos()
        ),
        (0, 69_000)
    );
    let fuse = ledger.fuse(Provider::Anthropic, later + 3).await.unwrap();
    assert_eq!((fuse.spent.nanos(), fuse.paused), (69_000, true));
    assert_eq!(
        ledger
            .allowance(&identity, later + 3)
            .await
            .unwrap()
            .used
            .nanos(),
        69_000
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn background_work_draws_only_on_windmills_budgets_with_a_slot_of_its_own() {
    let database = Database::new().await;
    let mut table = tiers();
    table.background_hour = NanoUsd::new(150_000).unwrap();
    let row = table
        .rows
        .iter_mut()
        .find(|row| row.tier == Tier::Background)
        .unwrap();
    row.amount = NanoUsd::new(100_000).unwrap();
    row.day_pool.as_mut().unwrap().limit = NanoUsd::new(210_000).unwrap();
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let work = |name: &str| Identity {
        client: Client::Server,
        ..account(name, Plan::None)
    };
    let person = account("first", Plan::None);
    let first = Identity {
        plan: Plan::One,
        owner_grant: true,
        installation: Some("first-device".to_owned()),
        ..work("first")
    };
    assert!(ledger.prepare(&first, now).await.unwrap().events.is_empty());
    let persons_call = admitted(
        ledger
            .admit(text(&person, "person", 0, 1), now)
            .await
            .unwrap(),
    );
    let first_call = admitted(
        ledger
            .admit(text(&first, "first", 0, 1), now)
            .await
            .unwrap(),
    );
    assert_eq!(
        (
            first_call.tier,
            first_call.client,
            first_call.reservation.nanos()
        ),
        (Tier::Background, Client::Server, 69_000)
    );
    assert!(matches!(
        ledger.admit(text(&first, "again", 0, 1), now).await,
        Err(LedgerError::Refused(StaticCode::ConcurrencyExhausted))
    ));
    assert!(matches!(
        ledger.admit(text(&person, "again", 0, 1), now).await,
        Err(LedgerError::Refused(StaticCode::ConcurrencyExhausted))
    ));
    let second_call = admitted(
        ledger
            .admit(text(&work("second"), "second", 0, 1), now)
            .await
            .unwrap(),
    );
    assert!(matches!(
        ledger.admit(text(&work("third"), "third", 0, 1), now).await,
        Err(LedgerError::Refused(StaticCode::BackgroundHour))
    ));
    assert!(matches!(
        ledger.drain_events().await.unwrap().as_slice(),
        [LedgerEvent::Threshold {
            kind: BudgetKind::BackgroundDay,
            percent: 50,
            ..
        }]
    ));
    ledger
        .settle(persons_call.id, settlement(Charge::Unconsumed), now + 1)
        .await
        .unwrap();
    let persons_next = admitted(
        ledger
            .admit(text(&person, "next", 0, 1), now + 1)
            .await
            .unwrap(),
    );
    ledger
        .settle(persons_next.id, settlement(Charge::Unconsumed), now + 1)
        .await
        .unwrap();
    for call in [&first_call, &second_call] {
        ledger.dispatch(call.id, now).await.unwrap();
        ledger
            .settle(call.id, settlement(Charge::Assumed), now + 1)
            .await
            .unwrap();
    }
    assert!(matches!(
        ledger.admit(text(&first, "spent", 0, 1), now + 2).await,
        Err(LedgerError::Refused(StaticCode::SubjectExhausted))
    ));
    let persons = ledger.allowance(&person, now + 2).await.unwrap();
    let firsts = ledger.allowance(&first, now + 2).await.unwrap();
    assert_eq!(
        (
            (persons.tier, persons.code, persons.limit.nanos()),
            (persons.used.nanos(), persons.reserved.nanos()),
            (firsts.tier, firsts.code, firsts.limit.nanos()),
            (firsts.used.nanos(), firsts.reserved.nanos()),
        ),
        (
            (Tier::Free, StaticCode::Ok, 500_000_000),
            (0, 0),
            (Tier::Background, StaticCode::Ok, 100_000),
            (69_000, 0),
        )
    );
    assert_eq!(
        ledger
            .fuse(Provider::Anthropic, now + 2)
            .await
            .unwrap()
            .spent
            .nanos(),
        138_000
    );
    let later = now + 3_600_002;
    let third_call = admitted(
        ledger
            .admit(text(&work("third"), "third", 0, 1), later)
            .await
            .unwrap(),
    );
    ledger.dispatch(third_call.id, later).await.unwrap();
    ledger
        .settle(third_call.id, settlement(Charge::Assumed), later + 1)
        .await
        .unwrap();
    let mut crossings = ledger
        .drain_events()
        .await
        .unwrap()
        .into_iter()
        .map(|event| match event {
            LedgerEvent::Threshold { kind, percent, .. } => (kind, percent),
            _ => panic!("threshold only"),
        })
        .collect::<Vec<_>>();
    crossings.sort_by_key(|(_, percent)| *percent);
    assert_eq!(
        crossings,
        vec![
            (BudgetKind::BackgroundDay, 80),
            (BudgetKind::BackgroundDay, 95)
        ]
    );
    assert!(matches!(
        ledger
            .admit(text(&work("fourth"), "fourth", 0, 1), later + 2)
            .await,
        Err(LedgerError::Refused(StaticCode::BackgroundExhausted))
    ));
    let tomorrow = Period::day(now).unwrap().end;
    admitted(
        ledger
            .admit(text(&work("fourth"), "fourth", 0, 1), tomorrow)
            .await
            .unwrap(),
    );
    let firsts = ledger
        .principal(&first.principal, tomorrow, None)
        .await
        .unwrap();
    assert_eq!(
        (
            firsts
                .budgets
                .iter()
                .map(|budget| (budget.kind, budget.spent.nanos()))
                .collect::<Vec<_>>(),
            firsts.grants.len(),
            firsts.installations.len(),
        ),
        (
            vec![
                (BudgetKind::AccountMonth, 0),
                (BudgetKind::BackgroundAccountMonth, 69_000)
            ],
            0,
            0,
        )
    );
    assert_eq!(
        ledger
            .shared(tomorrow)
            .await
            .unwrap()
            .budgets
            .iter()
            .map(|budget| (budget.kind, budget.spent.nanos(), budget.held.nanos()))
            .collect::<Vec<_>>(),
        vec![
            (BudgetKind::FreeMonth, 0, 0),
            (BudgetKind::FreeDay, 0, 0),
            (BudgetKind::BackgroundMonth, 207_000, 69_000),
            (BudgetKind::BackgroundDay, 207_000, 0),
            (BudgetKind::BackgroundDay, 0, 69_000),
        ]
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_changed_limit_decides_and_shows_at_once_and_never_reaches_a_grant() {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let now = 1_794_700_800_000;
    let work = |name: &str| Identity {
        client: Client::Server,
        ..account(name, Plan::None)
    };
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    ledger
        .fund(
            Fund {
                reference: "kept".to_owned(),
                account_id: "paid".to_owned(),
                plan: Plan::One,
                period: Period::month(now).unwrap(),
            },
            now,
        )
        .await
        .unwrap();
    for identity in [work("first"), account("person", Plan::None)] {
        let call = admitted(
            ledger
                .admit(text(&identity, "spent", 0, 1), now)
                .await
                .unwrap(),
        );
        ledger.dispatch(call.id, now).await.unwrap();
        ledger
            .settle(call.id, settlement(Charge::Assumed), now + 1)
            .await
            .unwrap();
    }
    let mut lowered = tiers();
    for row in &mut lowered.rows {
        match row.tier {
            Tier::Background => {
                row.amount = NanoUsd::new(69_000).unwrap();
                row.month_pool.as_mut().unwrap().limit = NanoUsd::new(100_000).unwrap();
            }
            Tier::Anonymous | Tier::Free => {
                row.month_pool.as_mut().unwrap().limit = NanoUsd::new(100_000).unwrap();
            }
            Tier::One => row.amount = NanoUsd::new(1_000_000_000).unwrap(),
        }
    }
    let mut day = tiers();
    day.rows
        .iter_mut()
        .find(|row| row.tier == Tier::Background)
        .unwrap()
        .day_pool
        .as_mut()
        .unwrap()
        .limit = NanoUsd::new(100_000).unwrap();
    let mut ledger = ledger;
    let shown = |background_month: i64, background_day: i64, free_month: i64| {
        vec![
            (BudgetKind::BackgroundMonth, background_month),
            (BudgetKind::BackgroundDay, background_day),
            (BudgetKind::FreeMonth, free_month),
            (BudgetKind::FreeDay, 5_000_000_000),
        ]
    };
    for (table, refusals, own, pools) in [
        (
            lowered,
            vec![
                ("first", StaticCode::SubjectExhausted),
                ("second", StaticCode::BackgroundExhausted),
                ("other", StaticCode::FreeMonthExhausted),
            ],
            vec![(69_000, 0), (69_000, 69_000), (500_000_000, 500_000_000)],
            shown(100_000, 3_000_000_000, 100_000),
        ),
        (
            day,
            vec![("second", StaticCode::BackgroundExhausted)],
            vec![
                (2_000_000_000, 1_999_931_000),
                (2_000_000_000, 2_000_000_000),
                (500_000_000, 500_000_000),
            ],
            shown(30_000_000_000, 100_000, 100_000_000_000),
        ),
    ] {
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
        drop(ledger);
        ledger = Ledger::connect(&database.url, table, prices())
            .await
            .unwrap();
        assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
        let identity = |name: &str| {
            if name == "other" {
                return account(name, Plan::None);
            }
            work(name)
        };
        for (name, refusal) in refusals {
            assert_eq!(
                ledger
                    .admit(text(&identity(name), "again", 0, 1), now + 2)
                    .await
                    .err(),
                Some(LedgerError::Refused(refusal)),
                "{name}"
            );
        }
        let mut standing = vec![];
        for name in ["first", "second", "other"] {
            let allowance = ledger.allowance(&identity(name), now + 2).await.unwrap();
            standing.push((allowance.limit.nanos(), allowance.remaining.nanos()));
        }
        assert_eq!(standing, own);
        assert_eq!(
            ledger
                .shared(now + 2)
                .await
                .unwrap()
                .budgets
                .iter()
                .map(|budget| (budget.kind, budget.limit.nanos()))
                .collect::<Vec<_>>(),
            pools
        );
        let paid = ledger.allowance(&account("paid", Plan::One), now + 2).await;
        assert_eq!(
            paid.map(|value| (value.tier, value.limit.nanos())),
            Ok((Tier::One, 7_000_000_000))
        );
    }
    let mut raised = tiers();
    for row in &mut raised.rows {
        if matches!(row.tier, Tier::Anonymous | Tier::Free) {
            row.month_pool.as_mut().unwrap().limit = NanoUsd::new(200_000_000_000).unwrap();
        }
    }
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    drop(ledger);
    let ledger = Ledger::connect(&database.url, raised, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let pools = async || {
        ledger
            .shared(now + 2)
            .await
            .unwrap()
            .budgets
            .iter()
            .map(|budget| (budget.kind, budget.limit.nanos()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pools().await,
        shown(30_000_000_000, 3_000_000_000, 200_000_000_000)
    );
    admitted(
        ledger
            .admit(text(&account("other", Plan::None), "raised", 0, 1), now + 2)
            .await
            .unwrap(),
    );
    assert_eq!(
        pools().await,
        shown(30_000_000_000, 3_000_000_000, 200_000_000_000)
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_limit_lowered_below_what_a_budget_spent_refuses_shows_and_judges_at_once_and_lets_admitted_calls_settle()
 {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let now = 1_794_700_800_000;
    let device = Identity {
        principal: Principal::Installation("spent-device".to_owned()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Ios,
    };
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let spent = admitted(
        ledger
            .admit(text(&device, "spent", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(spent.id, now).await.unwrap();
    ledger
        .settle(spent.id, settlement(Charge::Assumed), now + 1)
        .await
        .unwrap();
    let open = admitted(
        ledger
            .admit(
                text(&account("open-account", Plan::None), "open", 0, 1),
                now,
            )
            .await
            .unwrap(),
    );
    ledger.dispatch(open.id, now).await.unwrap();
    let mut lowered = tiers();
    for row in &mut lowered.rows {
        if row.tier == Tier::Anonymous {
            row.amount = NanoUsd::new(50_000).unwrap();
        }
        if let Some(pool) = row.day_pool.as_mut().filter(|pool| pool.name == "free") {
            pool.limit = NanoUsd::new(50_000).unwrap();
        }
    }
    let mut ledger = ledger;
    for (table, refused) in [(lowered, true), (tiers(), false)] {
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
        drop(ledger);
        ledger = Ledger::connect(&database.url, table, prices())
            .await
            .unwrap();
        assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
        let device_again = ledger
            .admit(text(&device, "again", 0, 1), now + 2)
            .await
            .map(|_| ());
        let fresh = ledger
            .admit(
                text(&account("fresh-account", Plan::None), "fresh", 0, 1),
                now + 2,
            )
            .await
            .map(|_| ());
        if !refused {
            assert_eq!((device_again, fresh), (Ok(()), Ok(())));
            break;
        }
        assert_eq!(
            (device_again, fresh),
            (
                Err(LedgerError::Refused(StaticCode::SubjectExhausted)),
                Err(LedgerError::Refused(StaticCode::FreeDayExhausted))
            )
        );
        let settled = ledger
            .settle(open.id, settlement(Charge::Assumed), now + 3)
            .await
            .unwrap();
        let mut standing = vec![];
        for identity in [
            device.clone(),
            account("open-account", Plan::None),
            account("fresh-account", Plan::None),
        ] {
            let allowance = ledger.allowance(&identity, now + 3).await.unwrap();
            standing.push((
                allowance.limit.nanos(),
                allowance.used.nanos(),
                allowance.reserved.nanos(),
                allowance.remaining.nanos(),
                allowance.code,
            ));
        }
        let day = ledger
            .shared(now + 3)
            .await
            .unwrap()
            .budgets
            .into_iter()
            .find(|budget| budget.kind == BudgetKind::FreeDay)
            .map(|budget| {
                (
                    budget.limit.nanos(),
                    budget.spent.nanos(),
                    budget.held.nanos(),
                )
            });
        let own = ledger
            .principal(&device.principal, now + 3, None)
            .await
            .unwrap()
            .budgets
            .into_iter()
            .map(|budget| {
                (
                    budget.kind,
                    budget.limit.nanos(),
                    budget.spent.nanos(),
                    budget.held.nanos(),
                )
            })
            .collect::<Vec<_>>();
        let mut crossings = ledger
            .drain_events()
            .await
            .unwrap()
            .into_iter()
            .map(|event| match event {
                LedgerEvent::Threshold { kind, percent, .. } => (kind, percent),
                _ => panic!("threshold only"),
            })
            .collect::<Vec<_>>();
        crossings.sort_by_key(|(_, percent)| *percent);
        assert_eq!(
            (own, crossings),
            (
                vec![(BudgetKind::Installation, 50_000, 69_000, 0)],
                vec![
                    (BudgetKind::FreeDay, 50),
                    (BudgetKind::FreeDay, 80),
                    (BudgetKind::FreeDay, 95)
                ]
            )
        );
        assert_eq!(
            ((settled.state, settled.charged.nanos()), standing, day),
            (
                (CallState::Assumed, 69_000),
                vec![
                    (50_000, 69_000, 0, 0, StaticCode::SubjectExhausted),
                    (
                        500_000_000,
                        69_000,
                        0,
                        499_931_000,
                        StaticCode::FreeDayExhausted
                    ),
                    (500_000_000, 0, 0, 500_000_000, StaticCode::FreeDayExhausted),
                ],
                Some((50_000, 138_000, 0))
            )
        );
    }
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_closed_periods_budget_shows_the_limit_it_last_admitted_under_and_an_open_one_the_tables()
{
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let now = 1_794_700_800_000;
    let month = Period::month(now).unwrap();
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let person = account("closed", Plan::None);
    let call = admitted(
        ledger
            .admit(text(&person, "closed", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    ledger
        .settle(call.id, settlement(Charge::Assumed), now + 1)
        .await
        .unwrap();
    let mut changed = tiers();
    for row in &mut changed.rows {
        if row.tier == Tier::Free {
            row.amount = NanoUsd::new(60_000).unwrap();
        }
        if let Some(pool) = row.day_pool.as_mut().filter(|pool| pool.name == "free") {
            pool.limit = NanoUsd::new(100_000).unwrap();
        }
    }
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    drop(ledger);
    let ledger = Ledger::connect(&database.url, changed, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let mut shown = vec![];
    for at in [now + 2, month.end + 1] {
        let day = ledger
            .shared(at)
            .await
            .unwrap()
            .budgets
            .into_iter()
            .filter(|budget| budget.kind == BudgetKind::FreeDay);
        let own = ledger
            .principal(&person.principal, at, None)
            .await
            .unwrap()
            .budgets
            .into_iter();
        shown.push(
            day.chain(own)
                .map(|budget| {
                    (
                        budget.kind,
                        budget.period.unwrap().start,
                        budget.limit.nanos(),
                        budget.spent.nanos(),
                    )
                })
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(
        shown,
        vec![
            vec![
                (BudgetKind::FreeDay, now, 100_000, 69_000),
                (BudgetKind::AccountMonth, month.start, 60_000, 69_000)
            ],
            vec![
                (BudgetKind::FreeDay, now, 5_000_000_000, 69_000),
                (BudgetKind::AccountMonth, month.start, 500_000_000, 69_000)
            ]
        ]
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_call_settling_after_its_day_judges_its_closed_pool_under_the_limit_it_ran_under() {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let now = 1_794_700_800_000;
    let tomorrow = Period::day(now).unwrap().end + 1;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let spent = admitted(
        ledger
            .admit(text(&account("spent", Plan::None), "spent", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(spent.id, now).await.unwrap();
    ledger
        .settle(spent.id, settlement(Charge::Assumed), now + 1)
        .await
        .unwrap();
    let late = admitted(
        ledger
            .admit(text(&account("late", Plan::None), "late", 0, 1), now + 2)
            .await
            .unwrap(),
    );
    ledger.dispatch(late.id, now + 2).await.unwrap();
    let crossings = |events: Vec<LedgerEvent>| {
        let mut crossed = events
            .into_iter()
            .map(|event| match event {
                LedgerEvent::Threshold { kind, percent, .. } => (kind, percent),
                other => panic!("a crossing only: {other:?}"),
            })
            .collect::<Vec<_>>();
        crossed.sort_by_key(|(_, percent)| *percent);
        crossed
    };
    let on_the_day = crossings(ledger.drain_events().await.unwrap());
    let mut lowered = tiers();
    for row in &mut lowered.rows {
        if let Some(pool) = row.day_pool.as_mut().filter(|pool| pool.name == "free") {
            pool.limit = NanoUsd::new(140_000).unwrap();
        }
    }
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    drop(ledger);
    let ledger = Ledger::connect(&database.url, lowered, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let settled = ledger
        .settle(late.id, settlement(Charge::Assumed), tomorrow)
        .await
        .unwrap();
    let next_day = crossings(ledger.drain_events().await.unwrap());
    let shown = ledger
        .shared(tomorrow)
        .await
        .unwrap()
        .budgets
        .into_iter()
        .filter(|budget| budget.kind == BudgetKind::FreeDay)
        .map(|budget| {
            (
                budget.period.unwrap().start,
                budget.limit.nanos(),
                budget.spent.nanos(),
                budget.held.nanos(),
            )
        })
        .collect::<Vec<_>>();
    let today = ledger
        .allowance(&account("fresh", Plan::None), tomorrow)
        .await
        .unwrap();
    assert_eq!(
        (
            on_the_day,
            settled.charged.nanos(),
            next_day,
            shown,
            today.code
        ),
        (
            vec![],
            69_000,
            vec![],
            vec![(now, 5_000_000_000, 138_000, 0)],
            StaticCode::Ok
        )
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_raised_limit_warns_again_at_each_crossing_before_the_pool_runs_out() {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let now = 1_794_700_800_000;
    let day_limit = |limit: i64| {
        let mut table = tiers();
        for row in &mut table.rows {
            if let Some(pool) = row.day_pool.as_mut().filter(|pool| pool.name == "free") {
                pool.limit = NanoUsd::new(limit).unwrap();
            }
        }
        table
    };
    let spend = async |ledger: &Ledger, name: &str, at: i64| -> Result<(), LedgerError> {
        let call = admitted(
            ledger
                .admit(text(&account(name, Plan::None), name, 0, 1), at)
                .await?,
        );
        ledger.dispatch(call.id, at).await.unwrap();
        ledger
            .settle(call.id, settlement(Charge::Assumed), at + 1)
            .await
            .unwrap();
        Ok(())
    };
    let crossings = |events: Vec<LedgerEvent>| {
        let mut crossed = events
            .into_iter()
            .map(|event| match event {
                LedgerEvent::Threshold {
                    kind,
                    limit,
                    percent,
                    ..
                } => (kind, limit.nanos(), percent),
                other => panic!("a crossing only: {other:?}"),
            })
            .collect::<Vec<_>>();
        crossed.sort_by_key(|(_, _, percent)| *percent);
        crossed
    };
    let ledger = Ledger::connect(&database.url, day_limit(140_000), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    spend(&ledger, "one", now).await.unwrap();
    spend(&ledger, "two", now + 2).await.unwrap();
    let before = crossings(ledger.drain_events().await.unwrap());
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    drop(ledger);
    let ledger = Ledger::connect(&database.url, day_limit(280_000), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    spend(&ledger, "three", now + 4).await.unwrap();
    let raised = crossings(ledger.drain_events().await.unwrap());
    spend(&ledger, "four", now + 6).await.unwrap();
    let nearly = crossings(ledger.drain_events().await.unwrap());
    let refused = spend(&ledger, "five", now + 8).await.err();
    let recorded: Vec<(i64, i16)> = sqlx::query_as(
        "SELECT limit_nanos,percent FROM ai_thresholds ORDER BY limit_nanos,percent",
    )
    .fetch_all(&control)
    .await
    .unwrap();
    let crossed = |limit: i64, percents: &[u8]| {
        percents
            .iter()
            .map(|percent| (BudgetKind::FreeDay, limit, *percent))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (before, raised, nearly, refused, recorded),
        (
            crossed(140_000, &[50, 80, 95]),
            crossed(280_000, &[50]),
            crossed(280_000, &[80, 95]),
            Some(LedgerError::Refused(StaticCode::FreeDayExhausted)),
            vec![
                (140_000, 50),
                (140_000, 80),
                (140_000, 95),
                (280_000, 50),
                (280_000, 80),
                (280_000, 95)
            ]
        )
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn crossings_recorded_before_0005_keep_the_limit_they_were_reached_under() {
    let database = Database::new().await;
    let pool = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::migrate!("../../migrations")
        .run_to(4, &pool)
        .await
        .unwrap();
    let now = 1_794_700_800_000;
    let day = Period::day(now).unwrap();
    let budget: i64 = sqlx::query_scalar("INSERT INTO ai_budgets(budget_key,kind,period_start,period_end,limit_nanos,spent) VALUES($1,'free_day',$2,$3,280000,207000) RETURNING id")
        .bind(format!("free_day:4:free:{}", day.start))
        .bind(day.start)
        .bind(day.end)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_thresholds(budget_id,percent) VALUES($1,50)")
        .bind(budget)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ai_threshold_outbox(budget_id,percent) VALUES($1,50)")
        .bind(budget)
        .execute(&pool)
        .await
        .unwrap();
    let mut table = tiers();
    for row in &mut table.rows {
        if let Some(pool) = row.day_pool.as_mut().filter(|pool| pool.name == "free") {
            pool.limit = NanoUsd::new(280_000).unwrap();
        }
    }
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let migrated: Vec<(i64, i16)> =
        sqlx::query_as("SELECT limit_nanos,percent FROM ai_threshold_outbox")
            .fetch_all(&pool)
            .await
            .unwrap();
    let pending = ledger.drain_events().await.unwrap();
    admitted(
        ledger
            .admit(text(&account("after", Plan::None), "after", 0, 1), now)
            .await
            .unwrap(),
    );
    let mut after = ledger.drain_events().await.unwrap();
    after.sort_by_key(|event| match event {
        LedgerEvent::Threshold { percent, .. } => *percent,
        _ => 0,
    });
    let threshold = |percent: u8| LedgerEvent::Threshold {
        budget_id: budget,
        kind: BudgetKind::FreeDay,
        limit: NanoUsd::new(280_000).unwrap(),
        percent,
    };
    assert_eq!(
        (migrated, pending, after),
        (
            vec![(280_000, 50)],
            vec![threshold(50)],
            vec![threshold(80), threshold(95)]
        )
    );
    pool.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_shared_budget_key_that_does_not_parse_keeps_its_stored_limit() {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    sqlx::query("INSERT INTO ai_budgets(budget_key,kind,period_start,period_end,limit_nanos) VALUES('shared','free_month',1793491200000,1796083200000,1)")
        .execute(&control)
        .await
        .unwrap();
    let shown = ledger.shared(1_794_700_800_000).await.map(|ledger| {
        ledger
            .budgets
            .into_iter()
            .map(|budget| (budget.kind, budget.pool, budget.limit.nanos()))
            .collect::<Vec<_>>()
    });
    assert_eq!(shown, Ok(vec![(BudgetKind::FreeMonth, None, 1)]));
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn an_allowance_read_writes_nothing_and_counts_a_budget_not_yet_stored_as_unused() {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let now = 1_794_700_800_000;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let installation = Identity {
        principal: Principal::Installation("unstored-installation".to_owned()),
        ..account("unused", Plan::None)
    };
    let work = Identity {
        client: Client::Server,
        ..account("unstored-work", Plan::None)
    };
    let mut standing = vec![];
    for identity in [&installation, &account("unstored", Plan::None), &work] {
        let allowance = ledger.allowance(identity, now).await.unwrap();
        standing.push((
            allowance.tier,
            allowance.limit.nanos(),
            allowance.used.nanos(),
            allowance.reserved.nanos(),
            allowance.remaining.nanos(),
            allowance.code,
        ));
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_budgets")
        .fetch_one(&control)
        .await
        .unwrap();
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    assert!(!ledger.lock_alive().await);
    let without_writer = ledger
        .allowance(&account("unstored", Plan::None), now)
        .await
        .map(|allowance| allowance.remaining.nanos());
    assert_eq!(
        (standing, stored, without_writer),
        (
            vec![
                (
                    Tier::Anonymous,
                    250_000_000,
                    0,
                    0,
                    250_000_000,
                    StaticCode::Ok
                ),
                (Tier::Free, 500_000_000, 0, 0, 500_000_000, StaticCode::Ok),
                (
                    Tier::Background,
                    2_000_000_000,
                    0,
                    0,
                    2_000_000_000,
                    StaticCode::Ok
                ),
            ],
            0,
            Ok(500_000_000)
        )
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn an_unreadable_crossing_reports_without_losing_the_others() {
    let database = Database::new().await;
    let mut table = tiers();
    for row in &mut table.rows {
        if row.tier == Tier::Anonymous || row.tier == Tier::Free {
            row.month_pool.as_mut().unwrap().limit = NanoUsd::new(100_000).unwrap();
            row.day_pool.as_mut().unwrap().limit = NanoUsd::new(100_000).unwrap();
        }
    }
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    admitted(
        ledger
            .admit(
                text(&account("reader", Plan::None), "crossing", 0, 1),
                1_794_700_800_000,
            )
            .await
            .unwrap(),
    );
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("INSERT INTO ai_threshold_outbox(budget_id,limit_nanos,percent) SELECT id,limit_nanos,300 FROM ai_budgets WHERE kind='free_month'").execute(&control).await.unwrap();
    let mut events = ledger
        .drain_events()
        .await
        .unwrap()
        .into_iter()
        .map(|event| match event {
            LedgerEvent::Threshold { kind, percent, .. } => (Some(kind), percent),
            LedgerEvent::ThresholdUnreadable => (None, 0),
            _ => panic!("threshold only"),
        })
        .collect::<Vec<_>>();
    events.sort_by_key(|(kind, _)| kind.map(BudgetKind::as_str));
    assert_eq!(
        events,
        vec![
            (None, 0),
            (Some(BudgetKind::FreeDay), 50),
            (Some(BudgetKind::FreeMonth), 50)
        ]
    );
    assert!(ledger.drain_events().await.unwrap().is_empty());
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn session_lock_loss_fails_closed_and_restart_sweeps_only_orphans() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let second = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(
        second.acquire_lock().await.unwrap(),
        LockClaim::HeldElsewhere
    );
    let now = 1_794_700_800_000;
    let first_identity = account("first", Plan::None);
    let second_identity = account("second", Plan::None);
    let reserved = admitted(
        ledger
            .admit(text(&first_identity, "reserved", 0, 1), now)
            .await
            .unwrap(),
    );
    let dispatched = admitted(
        ledger
            .admit(text(&second_identity, "dispatched", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(dispatched.id, now).await.unwrap();
    assert!(
        ledger
            .sweep(&[reserved.id, dispatched.id], now + 1)
            .await
            .unwrap()
            .failures
            .is_empty()
    );
    assert!(ledger.drain_events().await.unwrap().is_empty());
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    assert!(!ledger.lock_alive().await);
    assert!(matches!(
        ledger
            .admit(text(&first_identity, "failclosed", 0, 1), now + 2)
            .await,
        Err(LedgerError::Unavailable(Cause::LockNotHeld))
    ));
    assert_eq!(second.acquire_lock().await.unwrap(), LockClaim::Taken);
    let sweep = second
        .sweep(&[reserved.id, dispatched.id], now + 2)
        .await
        .unwrap();
    assert!(sweep.failures.is_empty());
    assert_eq!(
        second.drain_events().await.unwrap().as_slice(),
        [
            LedgerEvent::SweepEnd {
                call_id: reserved.id,
                state: CallState::Unconsumed
            },
            LedgerEvent::SweepEnd {
                call_id: dispatched.id,
                state: CallState::Assumed
            }
        ]
    );
    assert_eq!(
        second.call(reserved.id).await.unwrap().unwrap().state,
        CallState::Unconsumed
    );
    assert_eq!(
        second.call(dispatched.id).await.unwrap().unwrap().state,
        CallState::Assumed
    );
    assert_eq!(
        second
            .allowance(&second_identity, now + 2)
            .await
            .unwrap()
            .reserved,
        NanoUsd::ZERO
    );
    assert_eq!(
        ledger.acquire_lock().await.unwrap(),
        LockClaim::HeldElsewhere
    );
    control.close().await;
    drop(ledger);
    database.finish(second).await;
}

#[tokio::test]
async fn the_sweep_ends_every_ownerless_call_it_can_read_and_reports_the_one_it_cannot() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let mut calls = vec![];
    for name in ["reserved", "unreadable", "dispatched"] {
        calls.push(admitted(
            ledger
                .admit(text(&account(name, Plan::None), name, 0, 1), now)
                .await
                .unwrap(),
        ));
    }
    for call in &calls[1..] {
        ledger.dispatch(call.id, now).await.unwrap();
    }
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("UPDATE ai_calls SET provider='azure' WHERE id=$1")
        .bind(calls[1].id)
        .execute(&control)
        .await
        .unwrap();
    let mut events = ledger.sweep(&[], now + 1).await.unwrap().failures;
    events.extend(ledger.drain_events().await.unwrap());
    events.sort_by_key(|event| match event {
        LedgerEvent::SweepEnd { call_id, .. } | LedgerEvent::SweepFailed { call_id, .. } => {
            *call_id
        }
        _ => 0,
    });
    let events = events
        .into_iter()
        .map(|event| match event {
            LedgerEvent::SweepEnd { call_id, state } => (call_id, state.as_str(), None),
            LedgerEvent::SweepFailed {
                call_id,
                code,
                cause,
            } => (call_id, code.as_str(), cause),
            _ => panic!("sweep events only"),
        })
        .collect::<Vec<_>>();
    let mut standing = vec![];
    for name in ["reserved", "unreadable", "dispatched"] {
        let allowance = ledger
            .allowance(&account(name, Plan::None), now + 1)
            .await
            .unwrap();
        standing.push((allowance.used.nanos(), allowance.reserved.nanos()));
    }
    let states: Vec<String> = sqlx::query_scalar("SELECT state FROM ai_calls ORDER BY id")
        .fetch_all(&control)
        .await
        .unwrap();
    assert_eq!(
        (events, standing, states),
        (
            vec![
                (calls[0].id, "unconsumed", None),
                (
                    calls[1].id,
                    "accounting_unavailable",
                    Some("decode".to_owned())
                ),
                (calls[2].id, "assumed", None),
            ],
            vec![(0, 0), (0, 69_000), (69_000, 0)],
            vec![
                "unconsumed".to_owned(),
                "dispatched".to_owned(),
                "assumed".to_owned()
            ]
        )
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_sweep_cut_by_its_deadline_reports_every_end_it_committed_exactly_once() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let mut orphans = vec![];
    for index in 0..6 {
        let name = format!("cut{index}");
        let call = admitted(
            ledger
                .admit(text(&account(&name, Plan::None), &name, 0, 1), now)
                .await
                .unwrap(),
        );
        ledger.dispatch(call.id, now).await.unwrap();
        orphans.push(call.id);
    }
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::raw_sql("CREATE FUNCTION slow_end() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(0.4); RETURN NEW; END $$; CREATE TRIGGER slow_end BEFORE UPDATE ON ai_calls FOR EACH ROW WHEN (NEW.state='assumed') EXECUTE FUNCTION slow_end();")
        .execute(&control)
        .await
        .unwrap();
    let cut = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        ledger.sweep(&[], now + 1),
    )
    .await;
    let mut reported = ledger.drain_events().await.unwrap();
    let committed_by_the_cut: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ai_calls WHERE state='assumed'")
            .fetch_one(&control)
            .await
            .unwrap();
    sqlx::raw_sql("DROP TRIGGER slow_end ON ai_calls;")
        .execute(&control)
        .await
        .unwrap();
    let next = ledger.sweep(&[], now + 2).await.unwrap();
    assert!(next.failures.is_empty());
    reported.extend(ledger.drain_events().await.unwrap());
    let mut ended = reported
        .into_iter()
        .map(|event| match event {
            LedgerEvent::SweepEnd { call_id, state } => (call_id, state),
            _ => panic!("sweep ends only"),
        })
        .collect::<Vec<_>>();
    ended.sort_by_key(|(id, _)| *id);
    assert!(cut.is_err());
    assert!(committed_by_the_cut >= 1);
    assert_eq!(
        ended,
        orphans
            .iter()
            .map(|id| (*id, CallState::Assumed))
            .collect::<Vec<_>>()
    );
    assert_eq!(database.conservation().await, Vec::<String>::new());
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_sweep_whose_session_dies_stops_at_once_and_answers_the_cause() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let mut orphans = vec![];
    for index in 0..6 {
        let name = format!("session{index}");
        orphans.push(
            admitted(
                ledger
                    .admit(text(&account(&name, Plan::None), &name, 0, 1), now)
                    .await
                    .unwrap(),
            )
            .id,
        );
    }
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::raw_sql("CREATE FUNCTION slow_end() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(0.5); RETURN NEW; END $$; CREATE TRIGGER slow_end BEFORE UPDATE ON ai_calls FOR EACH ROW EXECUTE FUNCTION slow_end();")
        .execute(&control)
        .await
        .unwrap();
    let killer = control.clone();
    let kill = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&killer).await.unwrap();
    });
    let outcome = ledger.sweep(&[], now + 1).await;
    kill.await.unwrap();
    sqlx::raw_sql("DROP TRIGGER slow_end ON ai_calls;")
        .execute(&control)
        .await
        .unwrap();
    let second = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(second.acquire_lock().await.unwrap(), LockClaim::Taken);
    let before_the_death = second.drain_events().await.unwrap().len();
    let next = second.sweep(&[], now + 2).await.unwrap();
    let mut ended = second.drain_events().await.unwrap();
    ended.extend(next.failures);
    assert!(
        matches!(
            outcome.as_ref().map(|outcome| outcome.failures.len()),
            Err(LedgerError::Unavailable(
                Cause::Restarting | Cause::Connection
            ))
        ),
        "{outcome:?}"
    );
    assert!((1..6).contains(&before_the_death));
    assert_eq!(ended.len(), 6 - before_the_death);
    assert!(ended.iter().all(|event| matches!(
        event,
        LedgerEvent::SweepEnd {
            state: CallState::Unconsumed,
            ..
        }
    )));
    assert_eq!(database.conservation().await, Vec::<String>::new());
    control.close().await;
    drop(ledger);
    database.finish(second).await;
}

#[tokio::test]
async fn a_withdrawal_ends_only_the_call_its_own_attempt_admitted() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("attempts", Plan::None);
    let owned = admitted(
        ledger
            .admit(text(&identity, "owned", 0, 1), now)
            .await
            .unwrap(),
    );
    let retry = ledger
        .withdraw(&text(&identity, "owned", 0, 1), now + 1)
        .await;
    let dispatch = ledger.dispatch(owned.id, now + 2).await;
    let own_attempt = text(&account("own-attempt", Plan::None), "withdrawn", 0, 1);
    let withdrawn = admitted(ledger.admit(own_attempt.clone(), now + 3).await.unwrap());
    let own = ledger.withdraw(&own_attempt, now + 4).await;
    let states: Vec<(i64, String)> = sqlx::query_as("SELECT id, state FROM ai_calls ORDER BY id")
        .fetch_all(&sqlx::PgPool::connect(&database.url).await.unwrap())
        .await
        .unwrap();
    assert_eq!(
        (retry, dispatch, own, states),
        (
            Ok(None),
            Ok(()),
            Ok(Some(withdrawn.id)),
            vec![(owned.id, "dispatched".to_owned())]
        )
    );
    assert_eq!(database.conservation().await, Vec::<String>::new());
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_sweep_row_that_fails_leaves_the_writer_idle_and_the_row_unlocked() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let stuck = admitted(
        ledger
            .admit(text(&account("locked", Plan::None), "locked", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(stuck.id, now).await.unwrap();
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("UPDATE ai_calls SET provider='azure' WHERE id=$1")
        .bind(stuck.id)
        .execute(&control)
        .await
        .unwrap();
    let failures = ledger.sweep(&[], now + 1).await.unwrap().failures;
    let writer: String = sqlx::query_scalar("SELECT state FROM pg_stat_activity WHERE pid=(SELECT pid FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database()))")
        .fetch_one(&control)
        .await
        .unwrap();
    let row: Result<i64, Option<String>> =
        sqlx::query_scalar("SELECT id FROM ai_calls WHERE id=$1 FOR UPDATE NOWAIT")
            .bind(stuck.id)
            .fetch_one(&control)
            .await
            .map_err(|error| {
                error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .map(|code| code.into_owned())
            });
    assert_eq!(
        (failures.len(), writer, row),
        (1, "idle".to_owned(), Ok(stuck.id))
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_write_abandoned_while_its_transaction_opened_leaves_none_open_for_the_next() {
    let database = Database::new().await;
    let answers = HeldAnswers::new(&database.url).await;
    let ledger = Ledger::connect(&answers.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let call = admitted(
        ledger
            .admit(text(&account("opened", Plan::None), "opened", 0, 1), now)
            .await
            .unwrap(),
    );
    let active = [call.id];
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let abandoned_in = answers
        .abandon(&control, ledger.sweep(&active, now + 1))
        .await;
    ledger.dispatch(call.id, now + 2).await.unwrap();
    let state: String = sqlx::query_scalar("SELECT state FROM ai_calls WHERE id=$1")
        .bind(call.id)
        .fetch_one(&control)
        .await
        .unwrap();
    let writer: String = sqlx::query_scalar(HeldAnswers::WRITER)
        .fetch_one(&control)
        .await
        .unwrap();
    assert_eq!(
        (abandoned_in.as_str(), state.as_str(), writer.as_str()),
        ("idle in transaction", "dispatched", "idle")
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_settled_call_whose_price_row_is_gone_still_replays_and_a_reserved_one_still_conflicts() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let identity = account(&uuid::Uuid::new_v4().to_string(), Plan::None);
    let now = 1_794_700_800_000;
    let usage = Charge::Usage(TokenUsage {
        input: 900,
        output: 200,
        ..TokenUsage::default()
    });
    let settled = admitted(
        ledger
            .admit(text(&identity, "settled", 900, 200), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(settled.id, now + 1).await.unwrap();
    let first = ledger
        .settle(settled.id, settlement(usage), now + 2)
        .await
        .unwrap();
    let reserved = admitted(
        ledger
            .admit(text(&identity, "reserved", 10, 10), now + 3)
            .await
            .unwrap(),
    );
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("DELETE FROM ai_call_prices WHERE call_id = ANY($1)")
        .bind(vec![settled.id, reserved.id])
        .execute(&control)
        .await
        .unwrap();
    control.close().await;
    let replay = ledger
        .settle(settled.id, settlement(usage), now + 4)
        .await
        .map(|outcome| {
            (
                outcome.state,
                outcome.charged.nanos(),
                outcome.excess.nanos(),
                outcome.replay,
                outcome.legs,
            )
        });
    let conflict = ledger
        .settle(reserved.id, settlement(usage), now + 5)
        .await
        .map(|outcome| outcome.state);
    assert_eq!(
        ((first.charged.nanos(), first.replay), replay, conflict),
        (
            (1_900_000, false),
            Ok((CallState::Settled, 1_900_000, 0, true, 1)),
            Err(LedgerError::Refused(StaticCode::Conflict))
        )
    );
    assert_eq!(database.conservation().await, Vec::<String>::new());
    database.finish(ledger).await;
}

#[tokio::test]
async fn settlement_transaction_failure_rolls_back_money_and_retries_once() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("failure", Plan::None);
    let call = admitted(
        ledger
            .admit(text(&identity, "failure", 0, 1), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("CREATE FUNCTION reject_settlement() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RAISE EXCEPTION ''test failure''; END'").execute(&control).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_settlement BEFORE UPDATE ON ai_calls FOR EACH ROW WHEN (NEW.state = 'settled') EXECUTE FUNCTION reject_settlement()").execute(&control).await.unwrap();
    assert_eq!(
        ledger
            .settle(
                call.id,
                settlement(Charge::Usage(TokenUsage {
                    output: 1,
                    ..TokenUsage::default()
                })),
                now + 1
            )
            .await
            .err()
            .map(|error| match error {
                LedgerError::Unavailable(cause) => cause.as_str().to_owned(),
                LedgerError::Refused(code) => code.as_str().to_owned(),
            }),
        Some("P0001".to_owned())
    );
    let allowance = ledger.allowance(&identity, now + 1).await.unwrap();
    assert_eq!(
        (allowance.used.nanos(), allowance.reserved.nanos()),
        (0, 69_000)
    );
    assert_eq!(
        ledger.call(call.id).await.unwrap().unwrap().state,
        CallState::Dispatched
    );
    assert_eq!(
        ledger
            .fuse(Provider::Anthropic, now + 1)
            .await
            .unwrap()
            .spent
            .nanos(),
        0
    );
    sqlx::query("DROP TRIGGER reject_settlement ON ai_calls")
        .execute(&control)
        .await
        .unwrap();
    sqlx::query("DROP FUNCTION reject_settlement()")
        .execute(&control)
        .await
        .unwrap();
    ledger
        .settle(
            call.id,
            settlement(Charge::Usage(TokenUsage {
                output: 1,
                ..TokenUsage::default()
            })),
            now + 2,
        )
        .await
        .unwrap();
    let allowance = ledger.allowance(&identity, now + 2).await.unwrap();
    assert_eq!(
        (allowance.used.nanos(), allowance.reserved.nanos()),
        (5_000, 0)
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn settlement_uses_immutable_rates_when_a_new_process_loads_another_book() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("price_pin", Plan::None);
    let call = admitted(
        ledger
            .admit(text(&identity, "pricepin", 10, 10), now)
            .await
            .unwrap(),
    );
    ledger.dispatch(call.id, now).await.unwrap();
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
    assert!(!ledger.lock_alive().await);
    let mut changed = prices();
    changed.version = "test-2".to_owned();
    for model in &mut changed.models {
        if let Some(tokens) = model.tokens.as_mut() {
            tokens.input = NanoUsd::new(1_000_000).unwrap();
            tokens.output = NanoUsd::new(1_000_000).unwrap();
        }
    }
    let next = Ledger::connect(&database.url, tiers(), changed)
        .await
        .unwrap();
    assert_eq!(next.acquire_lock().await.unwrap(), LockClaim::Taken);
    let result = next
        .settle(
            call.id,
            settlement(Charge::Usage(TokenUsage {
                input: 10,
                output: 5,
                ..TokenUsage::default()
            })),
            now + 1,
        )
        .await
        .unwrap();
    assert_eq!(result.charged.nanos(), 35_000);
    assert_eq!(
        next.call(call.id).await.unwrap().unwrap().price_version,
        "test-1"
    );
    control.close().await;
    drop(ledger);
    database.finish(next).await;
}

#[tokio::test]
async fn a_tier_transition_cannot_dispatch_a_different_model_than_the_counted_request() {
    let database = Database::new().await;
    let mut table = tiers();
    table
        .rows
        .iter_mut()
        .find(|row| row.tier == Tier::One)
        .unwrap()
        .text[2] = ModelClass::Medium;
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let now = 1_794_700_800_000;
    let identity = account("transition", Plan::One);
    assert_eq!(
        ledger.allowance(&identity, now).await.unwrap().tier,
        Tier::Free
    );
    let request = text(&identity, "stale", 10, 10);
    let caller = request.caller_id.clone();
    ledger
        .fund(
            Fund {
                reference: "new-grant".to_owned(),
                account_id: "transition".to_owned(),
                plan: Plan::One,
                period: Period::month(now).unwrap(),
            },
            now,
        )
        .await
        .unwrap();
    assert!(matches!(
        ledger.admit(request, now).await,
        Err(LedgerError::Unavailable(Cause::StaleRoute))
    ));
    assert!(
        ledger
            .lookup(&identity.principal, &caller)
            .await
            .unwrap()
            .is_none()
    );
    let mut rebuilt = text(&identity, "stale", 10, 10);
    rebuilt.expected_route = ModelRoute {
        provider: Provider::Anthropic,
        model: "claude-sonnet-5".to_owned(),
        served: ModelClass::Medium,
    };
    let call = admitted(ledger.admit(rebuilt, now).await.unwrap());
    assert_eq!(call.route.model, "claude-sonnet-5");
    ledger
        .settle(call.id, settlement(Charge::Unconsumed), now)
        .await
        .unwrap();
    database.finish(ledger).await;
}

#[tokio::test]
async fn an_outage_sqlstate_names_its_cause_and_any_other_keeps_its_code() {
    let source = std::env::var("AI_TEST_DATABASE_URL")
        .expect("AI_TEST_DATABASE_URL is required for ledger PostgreSQL tests");
    let pool = sqlx::PgPool::connect(&source).await.unwrap();
    let mut causes = vec![];
    for code in [
        "08006", "57P01", "57P02", "57P03", "53300", "55P03", "57014", "40001", "40P01", "25006",
        "42P01", "23505",
    ] {
        let error = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DO $$ BEGIN RAISE EXCEPTION USING ERRCODE = '{code}'; END $$"
        )))
        .execute(&pool)
        .await
        .unwrap_err();
        causes.push(match LedgerError::from(error) {
            LedgerError::Unavailable(cause) => cause.as_str().to_owned(),
            LedgerError::Refused(code) => code.as_str().to_owned(),
        });
    }
    pool.close().await;
    assert_eq!(
        causes,
        [
            "connection",
            "restarting",
            "restarting",
            "restarting",
            "saturated",
            "lock_timeout",
            "statement_timeout",
            "serialization",
            "deadlock",
            "read_only",
            "42P01",
            "23505"
        ]
    );
}

use ai_domain::*;
use ai_storage::{Cause, Ledger, LedgerError};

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
        let budgets: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as("SELECT b.budget_key, b.spent, b.held, COALESCE(s.applied,0)::bigint, COALESCE(s.held,0)::bigint FROM ai_budgets b LEFT JOIN (SELECT p.budget_id, sum(c.applied) applied, sum(c.held) held FROM ai_call_budgets p JOIN ai_calls c ON c.id=p.call_id GROUP BY p.budget_id) s ON s.budget_id=b.id WHERE b.spent<>COALESCE(s.applied,0) OR b.held<>COALESCE(s.held,0)").fetch_all(&control).await.unwrap();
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
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname=$1 AND backend_type='client backend'")
            .bind(&self.name)
            .execute(&self.admin)
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP DATABASE {}", self.name)))
            .execute(&self.admin)
            .await
            .unwrap();
        self.admin.close().await;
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

    async fn id(ledger: &Ledger, account: &str, reference: &str) -> i64 {
        ledger
            .principal(&Principal::Account(account.to_owned()), 0, None)
            .await
            .unwrap()
            .grants
            .into_iter()
            .find(|grant| grant.reference == reference)
            .unwrap()
            .id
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

fn funds(start: i64, end: i64, stretch: Stretch) -> FundDecision {
    FundDecision::Fund(Period::new(start, end).unwrap(), stretch)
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
            audio_billing_verified: false,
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
async fn grants_replay_overlap_close_reopen_owner_cap_and_source_precedence() {
    let database = Database::new().await;
    let mut table = tiers();
    table.owner_grants_max = 1;
    let ledger = Ledger::connect(&database.url, table, prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
    let now = 1_794_700_800_000;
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
    let request = || Fund {
        reference: format!("5:owner:{}", month.start),
        account_id: "owner".to_owned(),
        plan: Plan::One,
        period: month,
    };
    let (left, right) = tokio::join!(ledger.fund(request(), now), ledger.fund(request(), now));
    assert!(matches!(
        (left.unwrap(), right.unwrap()),
        (FundDecision::Fund(period, Stretch::Whole), FundDecision::Keep)
            | (FundDecision::Keep, FundDecision::Fund(period, Stretch::Whole)) if period == month
    ));
    assert_eq!(
        ledger.allowance(&owner, now).await.unwrap().period,
        AllowancePeriod::BillingPeriod
    );
    let reference = request().reference;
    assert_eq!(
        ledger
            .fund(
                Fund {
                    account_id: "other".to_owned(),
                    ..request()
                },
                now
            )
            .await
            .unwrap(),
        FundDecision::Conflict(FundConflict::Reference)
    );
    assert_eq!(
        ledger.close(&reference, now + 10).await.unwrap(),
        GrantOutcome::Ok
    );
    assert_eq!(
        ledger.close(&reference, now + 100).await.unwrap(),
        GrantOutcome::Ok
    );
    assert_eq!(
        ledger
            .fund(
                Fund {
                    reference: "next".to_owned(),
                    account_id: "owner".to_owned(),
                    plan: Plan::One,
                    period: Period::new(now + 10, month.end).unwrap()
                },
                now
            )
            .await
            .unwrap(),
        FundDecision::Fund(Period::new(now + 10, month.end).unwrap(), Stretch::Whole)
    );
    assert_eq!(
        ledger.reopen(&reference).await.unwrap(),
        GrantOutcome::Conflict
    );
    assert_eq!(
        ledger.close("unknown", now).await.unwrap(),
        GrantOutcome::NotFound
    );
    assert_eq!(
        ledger.reopen("unknown").await.unwrap(),
        GrantOutcome::NotFound
    );
    let mut free = owner.clone();
    free.plan = Plan::None;
    free.owner_grant = false;
    assert_eq!(ledger.allowance(&free, now).await.unwrap().tier, Tier::Free);
    assert_eq!(
        ledger
            .principal(&owner.principal, now, None)
            .await
            .unwrap()
            .grants
            .len(),
        3
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_renewal_dated_inside_the_period_it_renews_is_funded_for_the_rest() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
    let (november, charged, refunded, december, renewal_end) = (
        1_793_491_200_000,
        1_796_068_800_000,
        1_796_076_000_000,
        1_796_083_200_000,
        1_798_660_800_000,
    );
    let fund = |reference: &str, start: i64, end: i64| Fund {
        reference: reference.to_owned(),
        account_id: "subscriber".to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
    };
    let subscriber = account("subscriber", Plan::One);
    let standing = async |now: i64| {
        let allowance = ledger.allowance(&subscriber, now).await.unwrap();
        let in_force = ledger
            .principal(&subscriber.principal, now, None)
            .await
            .unwrap()
            .grants
            .into_iter()
            .filter(|grant| grant.in_force(now))
            .map(|grant| grant.reference)
            .collect::<Vec<_>>();
        (
            allowance.tier,
            allowance.period,
            allowance.limit.usd(),
            allowance.resets_at,
            in_force,
        )
    };
    let paid = |resets_at: i64, reference: &str| {
        (
            Tier::One,
            AllowancePeriod::BillingPeriod,
            "7".to_owned(),
            Some(resets_at),
            vec![reference.to_owned()],
        )
    };
    let free = |resets_at: i64| {
        (
            Tier::Free,
            AllowancePeriod::CalendarMonthUtc,
            "0.5".to_owned(),
            Some(resets_at),
            Vec::new(),
        )
    };
    assert_eq!(
        (
            ledger
                .fund(fund("november", november, december), november)
                .await
                .unwrap(),
            ledger
                .fund(fund("renewal", charged, renewal_end), charged)
                .await
                .unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december, renewal_end, Stretch::Rest(Trim::UnderADay))
        )
    );
    let funded = || {
        vec![
            StoredGrant::funded("subscriber", "november", (november, december), None),
            StoredGrant::funded("subscriber", "renewal", (december, renewal_end), None),
        ]
    };
    assert_eq!(StoredGrant::of(&ledger, "subscriber").await, funded());
    let mut seam = Vec::new();
    for now in [
        november - 1,
        november,
        charged,
        december - 1,
        december,
        renewal_end - 1,
        renewal_end,
    ] {
        seam.push(standing(now).await);
    }
    assert_eq!(
        seam,
        vec![
            free(november),
            paid(december, "november"),
            paid(december, "november"),
            paid(december, "november"),
            paid(renewal_end, "renewal"),
            paid(renewal_end, "renewal"),
            free(1_798_761_600_000),
        ]
    );
    let mut answers = Vec::new();
    for request in [
        fund("renewal", charged, renewal_end),
        fund("renewal", december, renewal_end),
        fund("renewal", december + 1, renewal_end),
        fund("renewal", charged, renewal_end + 3_600_000),
        Fund {
            account_id: "other".to_owned(),
            ..fund("renewal", charged, renewal_end)
        },
    ] {
        answers.push(ledger.fund(request, charged).await.unwrap());
    }
    assert_eq!(
        answers,
        [
            FundDecision::Keep,
            FundDecision::Keep,
            FundDecision::Conflict(FundConflict::Reference),
            FundDecision::Conflict(FundConflict::Reference),
            FundDecision::Conflict(FundConflict::Reference),
        ]
    );
    assert_eq!(StoredGrant::of(&ledger, "subscriber").await, funded());
    assert!(StoredGrant::of(&ledger, "other").await.is_empty());
    assert_eq!(
        ledger.close("renewal", refunded).await.unwrap(),
        GrantOutcome::Ok
    );
    assert_eq!(
        StoredGrant::of(&ledger, "subscriber").await,
        [
            StoredGrant::funded("subscriber", "november", (november, december), None),
            StoredGrant::funded(
                "subscriber",
                "renewal",
                (december, renewal_end),
                Some(refunded)
            ),
        ]
    );
    let mut closed = Vec::new();
    for now in [refunded, december, 1_797_292_800_000, renewal_end - 1] {
        closed.push(standing(now).await);
    }
    assert_eq!(
        closed,
        vec![
            paid(december, "november"),
            free(1_798_761_600_000),
            free(1_798_761_600_000),
            free(1_798_761_600_000),
        ]
    );
    assert_eq!(ledger.reopen("renewal").await.unwrap(), GrantOutcome::Ok);
    assert_eq!(StoredGrant::of(&ledger, "subscriber").await, funded());
    assert_eq!(standing(december).await, paid(renewal_end, "renewal"));
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_close_moves_where_the_rest_starts_and_no_rest_or_an_overlap_funds_nothing() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
    let (october_15, november, november_5, november_15, november_20, november_25) = (
        1_792_022_400_000,
        1_793_491_200_000,
        1_793_836_800_000,
        1_794_700_800_000,
        1_795_132_800_000,
        1_795_564_800_000,
    );
    let (charged, december, december_15, renewal_end, january_15) = (
        1_796_068_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
        1_798_660_800_000,
        1_799_971_200_000,
    );
    let fund = |account: &str, reference: &str, start: i64, end: i64| Fund {
        reference: reference.to_owned(),
        account_id: account.to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
    };
    for (account, start, rest, stretch) in [
        (
            "before",
            november_15,
            november_20,
            Stretch::Rest(Trim::ADayOrMore),
        ),
        ("at", november_20, november_20, Stretch::Whole),
        ("after", november_25, november_25, Stretch::Whole),
    ] {
        let earlier = format!("{account}-november");
        let later = format!("{account}-renewal");
        let end = start + 30 * 86_400_000;
        assert_eq!(
            (
                ledger
                    .fund(fund(account, &earlier, november, december), november)
                    .await
                    .unwrap(),
                ledger.close(&earlier, november_20).await.unwrap(),
                ledger
                    .fund(fund(account, &later, start, end), start)
                    .await
                    .unwrap(),
                ledger.reopen(&earlier).await.unwrap(),
            ),
            (
                funds(november, december, Stretch::Whole),
                GrantOutcome::Ok,
                funds(rest, end, stretch),
                GrantOutcome::Conflict
            ),
            "{account}"
        );
        assert_eq!(
            StoredGrant::of(&ledger, account).await,
            [
                StoredGrant::funded(account, &earlier, (november, december), Some(november_20)),
                StoredGrant::funded(account, &later, (rest, end), None),
            ],
            "{account}"
        );
    }
    assert_eq!(
        (
            ledger
                .fund(fund("held", "november", november, december), november)
                .await
                .unwrap(),
            ledger
                .fund(fund("held", "december", december_15, january_15), november)
                .await
                .unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december_15, january_15, Stretch::Whole)
        )
    );
    assert_eq!(
        (
            ledger
                .fund(fund("seam", "seam-november", november, december), november)
                .await
                .unwrap(),
            ledger
                .fund(
                    fund("seam", "seam-december", december, renewal_end),
                    december
                )
                .await
                .unwrap(),
            ledger
                .fund(fund("seam", "seam-january", december, january_15), december)
                .await
                .unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december, renewal_end, Stretch::Whole),
            funds(renewal_end, january_15, Stretch::Rest(Trim::ADayOrMore))
        )
    );
    assert_eq!(
        StoredGrant::of(&ledger, "seam").await,
        [
            StoredGrant::funded("seam", "seam-november", (november, december), None),
            StoredGrant::funded("seam", "seam-december", (december, renewal_end), None),
            StoredGrant::funded("seam", "seam-january", (renewal_end, january_15), None),
        ]
    );
    let mut answers = Vec::new();
    for (start, end) in [
        (november_5, november_25),
        (november_5, december),
        (november, december),
        (charged, renewal_end),
        (october_15, november_15),
        (october_15, december_15),
    ] {
        answers.push(
            ledger
                .fund(
                    fund("held", &format!("refused-{start}-{end}"), start, end),
                    start,
                )
                .await
                .unwrap(),
        );
    }
    assert_eq!(
        answers,
        [
            FundDecision::Conflict(FundConflict::Empty),
            FundDecision::Conflict(FundConflict::Empty),
            FundDecision::Conflict(FundConflict::Empty),
            FundDecision::Conflict(FundConflict::Overlap),
            FundDecision::Conflict(FundConflict::Overlap),
            FundDecision::Conflict(FundConflict::Overlap),
        ]
    );
    assert_eq!(
        StoredGrant::of(&ledger, "held").await,
        [
            StoredGrant::funded("held", "november", (november, december), None),
            StoredGrant::funded("held", "december", (december_15, january_15), None),
        ]
    );
    assert_eq!(
        (
            ledger
                .fund(
                    fund("own-start", "own-start-december", december, renewal_end),
                    december
                )
                .await
                .unwrap(),
            ledger.close("own-start-december", december).await.unwrap(),
            ledger
                .fund(
                    fund("own-start", "own-start-around", november_25, january_15),
                    november_25
                )
                .await
                .unwrap(),
            ledger.reopen("own-start-december").await.unwrap(),
        ),
        (
            funds(december, renewal_end, Stretch::Whole),
            GrantOutcome::Ok,
            funds(november_25, january_15, Stretch::Whole),
            GrantOutcome::Conflict
        )
    );
    assert_eq!(
        StoredGrant::of(&ledger, "own-start").await,
        [
            StoredGrant::funded(
                "own-start",
                "own-start-december",
                (december, renewal_end),
                Some(december)
            ),
            StoredGrant::funded(
                "own-start",
                "own-start-around",
                (november_25, january_15),
                None
            ),
        ]
    );
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_fund_of_a_reference_it_holds_moves_its_start_back_once_the_grant_it_started_in_is_closed()
 {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
    let day = 86_400_000;
    let (november, november_10, november_15, november_16, november_20) = (
        1_793_491_200_000,
        1_794_268_800_000,
        1_794_700_800_000,
        1_794_787_200_000,
        1_795_132_800_000,
    );
    let (charged, refunded, december, december_5, december_15, renewal_end) = (
        1_796_068_800_000,
        1_796_076_000_000,
        1_796_083_200_000,
        1_796_428_800_000,
        1_797_292_800_000,
        1_798_660_800_000,
    );
    let fund = |account: &str, reference: &str, start: i64, end: i64| Fund {
        reference: format!("{account}-{reference}"),
        account_id: account.to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
    };
    let moved = async |account: &str, reference: &str, start: i64, end: i64| FundDecision::Move {
        grant: StoredGrant::id(&ledger, account, &format!("{account}-{reference}")).await,
        period: Period::new(start, end).unwrap(),
    };
    let grant = |account: &str, reference: &str, period: (i64, i64), closed_at: Option<i64>| {
        StoredGrant::funded(
            account,
            &format!("{account}-{reference}"),
            period,
            closed_at,
        )
    };

    let (start, end) = (1_796_292_000_000, 1_798_970_400_000);
    for (account, earlier, later, closed_at) in [
        (
            "late",
            (november, december),
            (november_15, december_15),
            november_10,
        ),
        (
            "overtaken",
            (start, end),
            (start + 3 * day, start + 33 * day),
            start + 2 * day,
        ),
        (
            "refunded-before",
            (november, december),
            (charged, renewal_end),
            charged - 2 * 3_600_000,
        ),
    ] {
        assert_eq!(
            (
                ledger
                    .fund(fund(account, "a", earlier.0, earlier.1), earlier.0)
                    .await
                    .unwrap(),
                ledger
                    .fund(fund(account, "c", later.0, later.1), later.0)
                    .await
                    .unwrap(),
                ledger
                    .close(&format!("{account}-a"), closed_at)
                    .await
                    .unwrap(),
            ),
            (
                funds(earlier.0, earlier.1, Stretch::Whole),
                funds(
                    earlier.1,
                    later.1,
                    if earlier.1 - later.0 < day {
                        Stretch::Rest(Trim::UnderADay)
                    } else {
                        Stretch::Rest(Trim::ADayOrMore)
                    }
                ),
                GrantOutcome::Ok
            ),
            "{account}"
        );
        assert_eq!(
            (
                ledger
                    .fund(fund(account, "c", later.0, later.1), later.0 + day)
                    .await
                    .unwrap(),
                ledger.reopen(&format!("{account}-c")).await.unwrap(),
            ),
            (
                moved(account, "c", later.0, later.1).await,
                GrantOutcome::Ok
            ),
            "{account}"
        );
        assert_eq!(
            StoredGrant::of(&ledger, account).await,
            [
                grant(account, "a", earlier, Some(closed_at)),
                grant(account, "c", later, None),
            ],
            "{account}"
        );
    }

    let renewal = |account: &str| fund(account, "renewal", charged, renewal_end);
    assert_eq!(
        (
            ledger
                .fund(fund("in-between", "november", november, december), november)
                .await
                .unwrap(),
            ledger.fund(renewal("in-between"), charged).await.unwrap(),
            ledger.close("in-between-november", refunded).await.unwrap(),
            ledger.fund(renewal("in-between"), charged).await.unwrap(),
            ledger.reopen("in-between-november").await.unwrap(),
            ledger.fund(renewal("in-between"), charged).await.unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december, renewal_end, Stretch::Rest(Trim::UnderADay)),
            GrantOutcome::Ok,
            moved("in-between", "renewal", refunded, renewal_end).await,
            GrantOutcome::Conflict,
            FundDecision::Keep
        )
    );
    assert_eq!(
        StoredGrant::of(&ledger, "in-between").await,
        [
            grant(
                "in-between",
                "november",
                (november, december),
                Some(refunded)
            ),
            grant("in-between", "renewal", (refunded, renewal_end), None),
        ]
    );

    assert_eq!(
        (
            ledger
                .fund(fund("third", "a", november, december), november)
                .await
                .unwrap(),
            ledger
                .fund(fund("third", "c", november_15, december_15), november_15)
                .await
                .unwrap(),
            ledger.close("third-a", november_10).await.unwrap(),
            ledger
                .fund(fund("third", "t", november_16, november_20), november_16)
                .await
                .unwrap(),
            ledger
                .fund(fund("third", "c", november_15, december_15), november_20)
                .await
                .unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december, december_15, Stretch::Rest(Trim::ADayOrMore)),
            GrantOutcome::Ok,
            funds(november_16, november_20, Stretch::Whole),
            FundDecision::Keep
        )
    );
    assert_eq!(
        StoredGrant::of(&ledger, "third").await,
        [
            grant("third", "a", (november, december), Some(november_10)),
            grant("third", "c", (december, december_15), None),
            grant("third", "t", (november_16, november_20), None),
        ]
    );

    assert_eq!(
        (
            ledger
                .fund(fund("later-start", "a", november, december), november)
                .await
                .unwrap(),
            ledger
                .fund(
                    fund("later-start", "c", november_15, december_15),
                    november_15
                )
                .await
                .unwrap(),
            ledger.close("later-start-a", november_10).await.unwrap(),
            ledger
                .fund(
                    fund("later-start", "c", december + 1, december_15),
                    december
                )
                .await
                .unwrap(),
            ledger
                .fund(fund("later-start", "c", november_20, december_15), december)
                .await
                .unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december, december_15, Stretch::Rest(Trim::ADayOrMore)),
            GrantOutcome::Ok,
            FundDecision::Conflict(FundConflict::Reference),
            moved("later-start", "c", november_20, december_15).await
        )
    );
    assert_eq!(
        StoredGrant::of(&ledger, "later-start").await,
        [
            grant("later-start", "a", (november, december), Some(november_10)),
            grant("later-start", "c", (november_20, december_15), None),
        ]
    );

    let spender = account("spender", Plan::One);
    let spend = async |name: &str, at: i64| {
        let call = admitted(
            ledger
                .admit(text(&spender, name, 1000, 100), at)
                .await
                .unwrap(),
        );
        ledger.dispatch(call.id, at).await.unwrap();
        ledger
            .settle(
                call.id,
                settlement(Charge::Usage(TokenUsage {
                    input: 1000,
                    output: 100,
                    ..TokenUsage::default()
                })),
                at,
            )
            .await
            .unwrap()
            .charged
    };
    assert_eq!(
        (
            ledger
                .fund(fund("spender", "a", november, december), november)
                .await
                .unwrap(),
            ledger
                .fund(fund("spender", "c", november_15, december_15), november_15)
                .await
                .unwrap(),
        ),
        (
            funds(november, december, Stretch::Whole),
            funds(december, december_15, Stretch::Rest(Trim::ADayOrMore))
        )
    );
    let before_the_move = spend("before_the_move", december + day).await;
    assert_eq!(
        (
            ledger.close("spender-c", december_5).await.unwrap(),
            ledger.close("spender-a", november_10).await.unwrap(),
            ledger
                .fund(fund("spender", "c", november_15, december_15), december_5)
                .await
                .unwrap(),
        ),
        (
            GrantOutcome::Ok,
            GrantOutcome::Ok,
            moved("spender", "c", november_15, december_15).await
        )
    );
    let mut either_side = Vec::new();
    for now in [november_15 - 1, november_15] {
        let allowance = ledger.allowance(&spender, now).await.unwrap();
        either_side.push((
            allowance.tier,
            allowance.limit.usd(),
            allowance.used,
            allowance.resets_at,
        ));
    }
    assert_eq!(
        either_side,
        [
            (Tier::Free, "0.5".to_owned(), NanoUsd::ZERO, Some(december)),
            (
                Tier::One,
                "7".to_owned(),
                before_the_move,
                Some(december_15)
            ),
        ]
    );
    let inside_the_move = spend("inside_the_move", november_16).await;
    assert_eq!(
        StoredGrant::of(&ledger, "spender").await,
        [
            grant("spender", "a", (november, december), Some(november_10)),
            StoredGrant {
                spent: before_the_move.checked_add(inside_the_move).unwrap(),
                ..grant("spender", "c", (november_15, december_15), Some(december_5))
            },
        ]
    );
    assert!(before_the_move > NanoUsd::ZERO && inside_the_move > NanoUsd::ZERO);
    let spender_ledger = ledger
        .principal(&spender.principal, november_16, None)
        .await
        .unwrap();
    assert_eq!(
        spender_ledger
            .budgets
            .iter()
            .filter(|budget| budget.kind == BudgetKind::Grant)
            .map(|budget| (budget.period, budget.limit, budget.spent, budget.held))
            .collect::<Vec<_>>(),
        spender_ledger
            .grants
            .iter()
            .map(|grant| (Some(grant.period), grant.amount, grant.spent, grant.held))
            .collect::<Vec<_>>()
    );
    database.finish(ledger).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_funds_of_one_account_never_store_overlapping_grants_or_a_reference_twice() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
    let (november, charged, december, renewal_end) = (
        1_793_491_200_000,
        1_796_068_800_000,
        1_796_083_200_000,
        1_798_660_800_000,
    );
    let fund = |account: &str, reference: &str, start: i64, end: i64| Fund {
        reference: format!("{account}-{reference}"),
        account_id: account.to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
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
            (in_order.0.unwrap(), in_order.1.unwrap()),
            StoredGrant::of(&ledger, "in-order").await
        ),
        (
            (
                funds(november, december, Stretch::Whole),
                funds(december, renewal_end, Stretch::Rest(Trim::UnderADay))
            ),
            vec![
                StoredGrant::funded("in-order", "in-order-november", (november, december), None),
                StoredGrant::funded(
                    "in-order",
                    "in-order-renewal",
                    (december, renewal_end),
                    None
                ),
            ]
        )
    );
    assert_eq!(
        (
            (renewal_first.0.unwrap(), renewal_first.1.unwrap()),
            StoredGrant::of(&ledger, "renewal-first").await
        ),
        (
            (
                funds(charged, renewal_end, Stretch::Whole),
                FundDecision::Conflict(FundConflict::Overlap)
            ),
            vec![StoredGrant::funded(
                "renewal-first",
                "renewal-first-renewal",
                (charged, renewal_end),
                None
            )]
        )
    );
    assert_eq!(
        ledger
            .fund(fund("twice", "november", november, december), november)
            .await
            .unwrap(),
        funds(november, december, Stretch::Whole)
    );
    let mut racers = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let ledger = ledger.clone();
        let request = fund("twice", "renewal", charged, renewal_end);
        racers.spawn(async move { ledger.fund(request, charged).await.unwrap() });
    }
    let mut answers = racers.join_all().await;
    answers.sort_by_key(|decision| decision.outcome().as_str());
    assert_eq!(
        answers,
        [
            vec![funds(december, renewal_end, Stretch::Rest(Trim::UnderADay))],
            vec![FundDecision::Keep; 7]
        ]
        .concat()
    );
    assert_eq!(
        StoredGrant::of(&ledger, "twice").await,
        [
            StoredGrant::funded("twice", "twice-november", (november, december), None),
            StoredGrant::funded("twice", "twice-renewal", (december, renewal_end), None),
        ]
    );
    let (november_10, november_15, december_15) =
        (1_794_268_800_000, 1_794_700_800_000, 1_797_292_800_000);
    for account in [
        "fund-then-close",
        "close-then-fund",
        "fund-then-reopen",
        "reopen-then-fund",
    ] {
        assert_eq!(
            (
                ledger
                    .fund(fund(account, "november", november, december), november)
                    .await
                    .unwrap(),
                ledger
                    .fund(
                        fund(account, "again", november_15, december_15),
                        november_15
                    )
                    .await
                    .unwrap(),
            ),
            (
                funds(november, december, Stretch::Whole),
                funds(december, december_15, Stretch::Rest(Trim::ADayOrMore))
            ),
            "{account}"
        );
    }
    for account in ["fund-then-reopen", "reopen-then-fund"] {
        assert_eq!(
            ledger
                .close(&format!("{account}-november"), november_10)
                .await
                .unwrap(),
            GrantOutcome::Ok
        );
    }
    let again =
        |account: &str| ledger.fund(fund(account, "again", november_15, december_15), december);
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
    let moved = async |account: &str| FundDecision::Move {
        grant: StoredGrant::id(&ledger, account, &format!("{account}-again")).await,
        period: Period::new(november_15, december_15).unwrap(),
    };
    assert_eq!(
        [
            (fund_then_close.0.unwrap(), fund_then_close.1.unwrap()),
            (close_then_fund.1.unwrap(), close_then_fund.0.unwrap()),
            (fund_then_reopen.0.unwrap(), fund_then_reopen.1.unwrap()),
            (reopen_then_fund.1.unwrap(), reopen_then_fund.0.unwrap()),
        ],
        [
            (FundDecision::Keep, GrantOutcome::Ok),
            (moved("close-then-fund").await, GrantOutcome::Ok),
            (moved("fund-then-reopen").await, GrantOutcome::Conflict),
            (FundDecision::Keep, GrantOutcome::Ok),
        ]
    );
    for (account, november_closed, again_start) in [
        ("fund-then-close", Some(november_10), december),
        ("close-then-fund", Some(november_10), november_15),
        ("fund-then-reopen", Some(november_10), november_15),
        ("reopen-then-fund", None, december),
    ] {
        assert_eq!(
            StoredGrant::of(&ledger, account).await,
            [
                StoredGrant::funded(
                    account,
                    &format!("{account}-november"),
                    (november, december),
                    november_closed
                ),
                StoredGrant::funded(
                    account,
                    &format!("{account}-again"),
                    (again_start, december_15),
                    None
                ),
            ],
            "{account}"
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
async fn a_changed_limit_decides_at_once_reaches_the_stored_budget_at_its_next_call_and_never_a_grant()
 {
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    let stored = |free_month: i64| {
        vec![
            (BudgetKind::BackgroundMonth, 30_000_000_000),
            (BudgetKind::BackgroundDay, 3_000_000_000),
            (BudgetKind::FreeMonth, free_month),
            (BudgetKind::FreeDay, 5_000_000_000),
        ]
    };
    for (table, refusals, own) in [
        (
            lowered,
            vec![
                ("first", StaticCode::SubjectExhausted),
                ("second", StaticCode::BackgroundExhausted),
                ("other", StaticCode::FreeMonthExhausted),
            ],
            vec![(69_000, 0), (69_000, 69_000), (500_000_000, 500_000_000)],
        ),
        (
            day,
            vec![("second", StaticCode::BackgroundExhausted)],
            vec![
                (2_000_000_000, 1_999_931_000),
                (2_000_000_000, 2_000_000_000),
                (500_000_000, 500_000_000),
            ],
        ),
    ] {
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())").execute(&control).await.unwrap();
        drop(ledger);
        ledger = Ledger::connect(&database.url, table, prices())
            .await
            .unwrap();
        assert!(ledger.acquire_lock().await.unwrap());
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
            stored(100_000_000_000)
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
    assert!(ledger.acquire_lock().await.unwrap());
    admitted(
        ledger
            .admit(text(&account("other", Plan::None), "raised", 0, 1), now + 2)
            .await
            .unwrap(),
    );
    assert_eq!(
        ledger
            .shared(now + 2)
            .await
            .unwrap()
            .budgets
            .iter()
            .map(|budget| (budget.kind, budget.limit.nanos()))
            .collect::<Vec<_>>(),
        stored(200_000_000_000)
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn a_limit_lowered_below_what_a_budget_spent_refuses_at_once_reads_zero_left_and_lets_admitted_calls_settle()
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
    assert!(ledger.acquire_lock().await.unwrap());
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
        assert!(ledger.acquire_lock().await.unwrap());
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
            .map(|budget| (budget.spent.nanos(), budget.held.nanos()));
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
                Some((138_000, 0))
            )
        );
    }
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    sqlx::query("INSERT INTO ai_threshold_outbox(budget_id,percent) SELECT id,300 FROM ai_budgets WHERE kind='free_month'").execute(&control).await.unwrap();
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
    assert!(ledger.acquire_lock().await.unwrap());
    let second = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(!second.acquire_lock().await.unwrap());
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
    assert!(second.acquire_lock().await.unwrap());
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
    assert!(!ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(second.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    use std::future::Future;
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
    let now = 1_794_700_800_000;
    let call = admitted(
        ledger
            .admit(text(&account("opened", Plan::None), "opened", 0, 1), now)
            .await
            .unwrap(),
    );
    let active = [call.id];
    let abandoned = {
        let mut sweep = std::pin::pin!(ledger.sweep(&active, now + 1));
        sweep
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            .is_pending()
    };
    ledger.dispatch(call.id, now + 2).await.unwrap();
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let state: String = sqlx::query_scalar("SELECT state FROM ai_calls WHERE id=$1")
        .bind(call.id)
        .fetch_one(&control)
        .await
        .unwrap();
    let writer: String = sqlx::query_scalar("SELECT state FROM pg_stat_activity WHERE pid=(SELECT pid FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database()))")
        .fetch_one(&control)
        .await
        .unwrap();
    assert_eq!(
        (abandoned, state, writer),
        (true, "dispatched".to_owned(), "idle".to_owned())
    );
    control.close().await;
    database.finish(ledger).await;
}

#[tokio::test]
async fn settlement_transaction_failure_rolls_back_money_and_retries_once() {
    let database = Database::new().await;
    let ledger = Ledger::connect(&database.url, tiers(), prices())
        .await
        .unwrap();
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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
    assert!(next.acquire_lock().await.unwrap());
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
    assert!(ledger.acquire_lock().await.unwrap());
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

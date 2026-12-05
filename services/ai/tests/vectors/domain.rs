use ai_domain::*;

fn price() -> ModelPrice {
    ModelPrice {
        provider: Provider::Anthropic,
        model: "test".to_owned(),
        tokens: Some(TokenRates {
            input: NanoUsd::new(2000).unwrap(),
            output: NanoUsd::new(10000).unwrap(),
            cache_write: NanoUsd::new(2500).unwrap(),
            cache_write_1h: NanoUsd::new(4000).unwrap(),
            cache_read: NanoUsd::new(200).unwrap(),
        }),
        long_prompt: Some((
            200_000,
            TokenRates {
                input: NanoUsd::new(4000).unwrap(),
                output: NanoUsd::new(15000).unwrap(),
                cache_write: NanoUsd::new(5000).unwrap(),
                cache_write_1h: NanoUsd::new(8000).unwrap(),
                cache_read: NanoUsd::new(400).unwrap(),
            },
        )),
        audio_per_minute: Some(NanoUsd::new(17_000_000).unwrap()),
        audio_billing_verified: false,
        source: "test".to_owned(),
        checked_at: "2026-11-15".to_owned(),
    }
}

fn grant(id: i64, start: i64, end: i64, source: GrantSource) -> Grant {
    Grant {
        id,
        reference: format!("reference_{id}"),
        account_id: "account".to_owned(),
        source,
        requested_start: Some(start),
        period: Period::new(start, end).unwrap(),
        closed_at: None,
        budget_id: 100 + id,
        amount: NanoUsd::new(7_000_000_000).unwrap(),
        spent: NanoUsd::ZERO,
        held: NanoUsd::ZERO,
    }
}

fn with_room(rooms: &[i64]) -> GrantsInForce {
    GrantsInForce::new(
        (1..)
            .zip(rooms)
            .map(|(id, room)| Grant {
                amount: NanoUsd::new(*room).unwrap(),
                ..grant(id, 0, 1_000 + id, GrantSource::Subscription)
            })
            .collect(),
        0,
    )
}

fn draw(spent: i64, held: i64) -> Draw {
    Draw {
        spent: NanoUsd::new(spent).unwrap(),
        held: NanoUsd::new(held).unwrap(),
    }
}

fn call(capability: Capability) -> Call {
    Call {
        id: 1,
        principal: Principal::Account("account".to_owned()),
        caller_id: CallerId::new("test_call_identifier_0001".to_owned()).unwrap(),
        capability,
        tier: Tier::One,
        requested: ModelClass::Medium,
        route: ModelRoute {
            provider: Provider::Anthropic,
            model: "test".to_owned(),
            served: ModelClass::Medium,
        },
        price_version: "test".to_owned(),
        label: "other".to_owned(),
        client: Client::Web,
        state: CallState::Dispatched,
        reservation: NanoUsd::new(17_000_000).unwrap(),
        charged: None,
        original_charge: None,
        max_tokens: Some(100),
        usage: None,
        audio_bytes: 0,
        audio_seconds: 0,
        turns: 0,
        slices: 1,
        provider_request_id: None,
        stop: None,
        code: None,
        created_at: 0,
        ended_at: None,
    }
}

#[test]
fn exact_money_and_checked_boundaries() {
    for (source, nanos, decimal) in [
        ("0", 0, "0"),
        ("0.000000001", 1, "0.000000001"),
        ("7.000000000", 7_000_000_000, "7"),
        ("9223372036.854775807", i64::MAX, "9223372036.854775807"),
    ] {
        let money = NanoUsd::from_usd(source).unwrap();
        assert_eq!((money.nanos(), money.usd()), (nanos, decimal.to_owned()));
        assert_eq!(NanoUsd::from_usd(&money.usd()), Ok(money));
    }
    for invalid in [
        "",
        "-1",
        "+1",
        "1e3",
        ".1",
        "1.",
        "0.0000000001",
        "9223372036.854775808",
        "NaN",
        " 1",
    ] {
        assert_eq!(NanoUsd::from_usd(invalid), Err(StaticCode::InvalidRequest));
    }
    assert_eq!(
        NanoUsd::new(i64::MAX)
            .unwrap()
            .checked_add(NanoUsd::new(1).unwrap()),
        Err(StaticCode::InvalidRequest)
    );
    assert_eq!(
        NanoUsd::new(17_000_000)
            .unwrap()
            .ratio_ceil(1, 60)
            .unwrap()
            .usd(),
        "0.000283334"
    );
    assert_eq!(
        NanoUsd::new(i64::MAX)
            .unwrap()
            .remaining(NanoUsd::new(i64::MAX).unwrap(), NanoUsd::new(1).unwrap()),
        Ok(NanoUsd::ZERO)
    );
}

#[test]
fn calendar_boundaries_are_utc_and_leap_safe() {
    assert_eq!(
        Period::month(0).unwrap(),
        Period {
            start: 0,
            end: 2_678_400_000
        }
    );
    assert_eq!(
        Period::month(1_709_251_200_000).unwrap(),
        Period {
            start: 1_709_251_200_000,
            end: 1_711_929_600_000
        }
    );
    let february = Period::month(1_706_745_600_000).unwrap();
    assert_eq!(february.end - february.start, 29 * 86_400_000);
    assert_eq!(
        Period::day(86_400_000).unwrap(),
        Period {
            start: 86_400_000,
            end: 172_800_000
        }
    );
    assert_eq!(Period::month(i64::MAX), Err(StaticCode::InvalidRequest));
}

#[test]
fn admission_chooses_largest_cap_and_preserves_refusal_order() {
    let request = TextBudget {
        input_tokens: 100,
        max_tokens: 1000,
        min_tokens: Some(100),
        cache: true,
    };
    let budgets = [
        (
            NanoUsd::new(3_000_000).unwrap(),
            StaticCode::SubjectExhausted,
        ),
        (
            NanoUsd::new(2_000_000).unwrap(),
            StaticCode::FreeMonthExhausted,
        ),
        (
            NanoUsd::new(1_500_000).unwrap(),
            StaticCode::FreeDayExhausted,
        ),
    ];
    let reserve = |request: TextBudget, ceiling: u32, budgets: &[(NanoUsd, StaticCode)]| {
        price()
            .reserve_text(request, ceiling)
            .and_then(|text| text.fit(budgets))
    };
    let (cap, reserved) = reserve(request, 16000, &budgets).unwrap();
    assert_eq!((cap, reserved.usd()), (108, "0.001495".to_owned()));
    assert_eq!(
        [
            TextBudget {
                min_tokens: Some(100),
                ..request
            },
            TextBudget {
                min_tokens: None,
                ..request
            },
        ]
        .map(|request| price()
            .reserve_text(request, 16000)
            .and_then(TextReservation::least)
            .map(NanoUsd::usd)),
        [Ok("0.001415".to_owned()), Ok("0.010415".to_owned())]
    );
    assert_eq!(
        reserve(
            TextBudget {
                min_tokens: Some(109),
                ..request
            },
            16000,
            &budgets
        ),
        Err(StaticCode::FreeDayExhausted)
    );
    assert_eq!(
        reserve(
            request,
            16000,
            &[
                (NanoUsd::ZERO, StaticCode::SubjectExhausted),
                (NanoUsd::ZERO, StaticCode::FreeMonthExhausted)
            ]
        ),
        Err(StaticCode::SubjectExhausted)
    );
    assert_eq!(
        reserve(
            TextBudget {
                input_tokens: u64::MAX,
                ..request
            },
            16000,
            &budgets
        ),
        Err(StaticCode::InvalidRequest)
    );
    assert_eq!(
        reserve(
            TextBudget {
                max_tokens: 2001,
                min_tokens: Some(2001),
                ..request
            },
            2000,
            &budgets
        ),
        Err(StaticCode::InvalidRequest)
    );
}

#[test]
fn prices_every_usage_category_and_long_prompt_independently() {
    assert_eq!(
        price()
            .text_cost(TokenUsage {
                input: 10,
                output: 20,
                cache_write: 30,
                cache_write_1h: 40,
                cache_read: 50
            })
            .unwrap()
            .usd(),
        "0.000465"
    );
    assert_eq!(
        price()
            .text_cost(TokenUsage {
                input: 200_001,
                output: 1,
                ..TokenUsage::default()
            })
            .unwrap()
            .usd(),
        "0.800019"
    );
}

fn fund(reference: &str, start: i64, end: i64) -> Fund {
    Fund {
        reference: reference.to_owned(),
        account_id: "account".to_owned(),
        plan: Plan::One,
        period: Period::new(start, end).unwrap(),
    }
}

#[test]
fn a_reference_replays_only_the_account_and_period_it_was_first_funded_for() {
    let held = grant(1, 100, 200, GrantSource::Subscription);
    let legacy = Grant {
        requested_start: None,
        ..held.clone()
    };
    let decide = |grant: Option<&Grant>, start: i64, end: i64, account: &str| {
        Fund {
            account_id: account.to_owned(),
            ..fund("reference_1", start, end)
        }
        .decide(grant)
    };
    assert_eq!(
        [
            decide(None, 100, 200, "account"),
            decide(Some(&held), 100, 200, "account"),
            decide(Some(&held), 99, 200, "account"),
            decide(Some(&held), 101, 200, "account"),
            decide(Some(&held), 100, 201, "account"),
            decide(Some(&held), 100, 200, "other"),
            decide(Some(&legacy), 100, 200, "account"),
            decide(Some(&legacy), 40, 200, "account"),
            decide(Some(&legacy), 101, 200, "account"),
            decide(Some(&legacy), 40, 199, "account"),
            decide(Some(&legacy), 40, 200, "other"),
            Fund {
                period: Period {
                    start: 200,
                    end: 200
                },
                ..fund("reference_1", 100, 200)
            }
            .decide(None),
            Fund {
                plan: Plan::None,
                ..fund("reference_1", 100, 200)
            }
            .decide(None),
        ],
        [
            Ok(FundDecision::Fund),
            Ok(FundDecision::Replay),
            Ok(FundDecision::Conflict),
            Ok(FundDecision::Conflict),
            Ok(FundDecision::Conflict),
            Ok(FundDecision::Conflict),
            Ok(FundDecision::Record {
                grant: 1,
                period: Period::new(100, 200).unwrap()
            }),
            Ok(FundDecision::Record {
                grant: 1,
                period: Period::new(40, 200).unwrap()
            }),
            Ok(FundDecision::Conflict),
            Ok(FundDecision::Conflict),
            Ok(FundDecision::Conflict),
            Err(StaticCode::InvalidRequest),
            Err(StaticCode::InvalidRequest),
        ]
    );
    assert_eq!(
        [
            FundDecision::Fund,
            FundDecision::Replay,
            FundDecision::Record {
                grant: 1,
                period: Period::new(40, 200).unwrap()
            },
            FundDecision::Conflict
        ]
        .map(FundDecision::outcome),
        [
            GrantOutcome::Ok,
            GrantOutcome::Replay,
            GrantOutcome::Recorded,
            GrantOutcome::Conflict
        ]
    );
    let closed = Grant {
        closed_at: Some(held.close_at(150).unwrap()),
        ..held.clone()
    };
    assert_eq!(
        [
            closed.close_at(180),
            closed.close_at(120),
            held.close_at(500),
            held.close_at(-1)
        ],
        [Ok(150), Ok(120), Ok(500), Err(StaticCode::InvalidRequest)]
    );
    let pools = Some(PoolRule {
        name: "shared".to_owned(),
        limit: NanoUsd::new(1_000_000).unwrap(),
    });
    let rule = |tier, pool: &Option<PoolRule>| TierRule {
        tier,
        amount: NanoUsd::new(1_000_000).unwrap(),
        month_pool: pool.clone(),
        day_pool: pool.clone(),
        in_flight: 1,
        calls_per_minute: 30,
        output_ceiling: 2000,
        text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
        transcription: tier == Tier::One,
    };
    let accounting = Accounting::new(
        TierTable {
            rows: vec![
                rule(Tier::Anonymous, &pools),
                rule(Tier::Free, &pools),
                rule(Tier::One, &None),
                rule(Tier::Background, &pools),
            ],
            models: [ModelClass::Large, ModelClass::Medium, ModelClass::Small]
                .into_iter()
                .map(|class| TextModel {
                    class,
                    provider: Provider::Anthropic,
                    model: "test".to_owned(),
                })
                .collect(),
            transcription: LiveModel {
                provider: Provider::Anthropic,
                model: "test".to_owned(),
                delay: "low".to_owned(),
            },
            labels: vec!["other".to_owned()],
            owner_grants_max: 25,
            hourly_fuse: NanoUsd::new(1_000_000).unwrap(),
            background_hour: NanoUsd::new(500_000).unwrap(),
        },
        PriceBook {
            version: "test".to_owned(),
            models: vec![price()],
        },
    )
    .unwrap();
    assert_eq!(
        (
            accounting.owner_grant(false, false, 24),
            accounting.owner_grant(false, false, 25),
            accounting.owner_grant(true, false, 25)
        ),
        (
            OwnerGrantDecision::Fund,
            OwnerGrantDecision::Cap,
            OwnerGrantDecision::Existing
        )
    );
}

#[test]
fn every_grant_draw_and_total_is_what_the_shared_allocation_vectors_say() {
    let vectors: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../packages/api-contract/ai/grants/allocation.json"
    ))
    .unwrap();
    let money = |value: &serde_json::Value| NanoUsd::from_usd(value.as_str().unwrap()).unwrap();
    for case in vectors["cases"].as_array().unwrap() {
        let grants = (1..)
            .zip(case["grants"].as_array().unwrap())
            .map(|(id, row)| Grant {
                id,
                reference: row["reference"].as_str().unwrap().to_owned(),
                account_id: "account".to_owned(),
                source: GrantSource::parse(row["source"].as_str().unwrap()).unwrap(),
                requested_start: row["period"]["start"].as_i64(),
                period: Period::new(
                    row["period"]["start"].as_i64().unwrap(),
                    row["period"]["end"].as_i64().unwrap(),
                )
                .unwrap(),
                closed_at: row["closedAt"].as_i64(),
                budget_id: 100 + id,
                amount: money(&row["amount"]),
                spent: money(&row["spent"]),
                held: money(&row["held"]),
            })
            .collect();
        let held = GrantsInForce::new(grants, case["at"].as_i64().unwrap());
        let shown = &case["allowance"];
        let balance = held.balance().unwrap();
        assert_eq!(
            (
                held.draw(money(&case["reservation"]))
                    .unwrap()
                    .map(|shares| shares
                        .iter()
                        .map(|share| (share.grant.reference.clone(), share.amount.usd()))
                        .collect::<Vec<_>>()),
                held.resetting().map(|grant| grant.source.as_str()),
                balance.as_ref().map(|balance| (
                    balance.limit.usd(),
                    balance.spent.usd(),
                    balance.held.usd(),
                    balance.remaining.usd(),
                    balance.resets_at,
                )),
            ),
            (
                case["draws"].as_array().map(|legs| legs
                    .iter()
                    .map(|leg| (
                        leg["reference"].as_str().unwrap().to_owned(),
                        leg["amount"].as_str().unwrap().to_owned()
                    ))
                    .collect::<Vec<_>>()),
                shown["period"].as_str().map(|period| match period {
                    "billing_period" => "subscription",
                    _ => "owner",
                }),
                shown.as_object().map(|_| (
                    shown["limit"].as_str().unwrap().to_owned(),
                    shown["used"].as_str().unwrap().to_owned(),
                    shown["reserved"].as_str().unwrap().to_owned(),
                    shown["remaining"].as_str().unwrap().to_owned(),
                    shown["resetsAt"].as_i64(),
                )),
            ),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn grants_worth_more_together_than_a_nano_count_holds_still_admit_and_read_a_saturated_allowance() {
    let pools = Some(PoolRule {
        name: "shared".to_owned(),
        limit: NanoUsd::new(1_000_000).unwrap(),
    });
    let rule = |tier, pool: &Option<PoolRule>| TierRule {
        tier,
        amount: NanoUsd::new(1_000_000).unwrap(),
        month_pool: pool.clone(),
        day_pool: pool.clone(),
        in_flight: 1,
        calls_per_minute: 30,
        output_ceiling: 2000,
        text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
        transcription: tier == Tier::One,
    };
    let accounting = Accounting::new(
        TierTable {
            rows: vec![
                rule(Tier::Anonymous, &pools),
                rule(Tier::Free, &pools),
                rule(Tier::One, &None),
                rule(Tier::Background, &pools),
            ],
            models: [ModelClass::Large, ModelClass::Medium, ModelClass::Small]
                .into_iter()
                .map(|class| TextModel {
                    class,
                    provider: Provider::Anthropic,
                    model: "test".to_owned(),
                })
                .collect(),
            transcription: LiveModel {
                provider: Provider::Anthropic,
                model: "test".to_owned(),
                delay: "low".to_owned(),
            },
            labels: vec!["other".to_owned()],
            owner_grants_max: 25,
            hourly_fuse: NanoUsd::new(1_000_000).unwrap(),
            background_hour: NanoUsd::new(500_000).unwrap(),
        },
        PriceBook {
            version: "test".to_owned(),
            models: vec![price()],
        },
    )
    .unwrap();
    let half_and_a_nano = NanoUsd::new(i64::MAX / 2 + 1).unwrap();
    let grants = GrantsInForce::new(
        vec![
            Grant {
                amount: half_and_a_nano,
                ..grant(1, 0, 1_000, GrantSource::Subscription)
            },
            Grant {
                amount: half_and_a_nano,
                ..grant(2, 0, 2_000, GrantSource::Subscription)
            },
        ],
        500,
    );
    let scope = accounting.granted(grants, 0).unwrap().unwrap();
    let request = Admission {
        attempt: Attempt::new("attempt".to_owned()),
        identity: Identity {
            principal: Principal::Account("account".to_owned()),
            plan: Plan::One,
            owner_grant: false,
            installation: None,
            client: Client::Web,
        },
        caller_id: CallerId::new("test_call_identifier_0001".to_owned()).unwrap(),
        label: "other".to_owned(),
        requested: ModelClass::Medium,
        expected_route: ModelRoute {
            provider: Provider::Anthropic,
            model: "test".to_owned(),
            served: ModelClass::Medium,
        },
        reservation: Reservation::Text(TextBudget {
            input_tokens: 10,
            max_tokens: 10,
            min_tokens: None,
            cache: false,
        }),
    };
    let admitted = accounting
        .route(&scope, &request)
        .and_then(|route| {
            accounting.admission(
                &scope,
                &request,
                route,
                &accounting.fuse(Provider::Anthropic, NanoUsd::ZERO),
                500,
            )
        })
        .map(|plan| (plan.reservation.nanos(), plan.pins));
    let allowance = scope.allowance().map(|allowance| {
        (
            allowance.limit.nanos(),
            allowance.used.nanos(),
            allowance.reserved.nanos(),
            allowance.remaining.nanos(),
            allowance.code,
        )
    });
    assert_eq!(
        (admitted, allowance),
        (
            Ok((
                250_000,
                vec![Pin {
                    budget_id: 101,
                    reserved_before: NanoUsd::ZERO,
                }]
            )),
            Ok((i64::MAX, 0, 0, i64::MAX, StaticCode::Ok)),
        )
    );
}

#[test]
fn settlement_releases_hold_and_records_whole_excess() {
    let mut call = call(Capability::Text);
    call.reservation = NanoUsd::new(100).unwrap();
    let change = call
        .settlement(
            Charge::Usage(TokenUsage {
                input: 1,
                ..TokenUsage::default()
            }),
            &price(),
            NanoUsd::ZERO,
            call.reservation,
        )
        .unwrap();
    assert_eq!(
        (
            change.state,
            change.cost.nanos(),
            change.from,
            change.to,
            change.excess.nanos()
        ),
        (CallState::Settled, 2000, draw(0, 100), draw(2000, 0), 1900)
    );
    let change = call
        .settlement(Charge::Assumed, &price(), NanoUsd::ZERO, call.reservation)
        .unwrap();
    assert_eq!(
        (change.state, change.cost.nanos(), change.from, change.to),
        (CallState::Assumed, 100, draw(0, 100), draw(100, 0))
    );
    call.state = CallState::Reserved;
    assert!(matches!(
        call.settlement(Charge::Assumed, &price(), NanoUsd::ZERO, call.reservation),
        Err(StaticCode::Conflict)
    ));
    assert_eq!(
        call.settlement(
            Charge::Unconsumed,
            &price(),
            NanoUsd::ZERO,
            call.reservation
        )
        .unwrap()
        .cost,
        NanoUsd::ZERO
    );
}

#[test]
fn usage_that_cannot_be_priced_is_its_own_refusal_and_a_charge_of_the_wrong_kind_is_not() {
    let text = call(Capability::Text);
    let transcription = call(Capability::Transcription);
    let usage = |input| {
        Charge::Usage(TokenUsage {
            input,
            ..TokenUsage::default()
        })
    };
    let unrated = ModelPrice {
        tokens: None,
        long_prompt: None,
        ..price()
    };
    assert_eq!(
        [
            text.settlement(usage(u64::MAX), &price(), NanoUsd::ZERO, text.reservation),
            text.settlement(
                usage(i64::MAX as u64 / 4000 + 1),
                &price(),
                NanoUsd::ZERO,
                text.reservation
            ),
            text.settlement(usage(1), &unrated, NanoUsd::ZERO, text.reservation),
            transcription.settlement(usage(1), &price(), NanoUsd::ZERO, transcription.reservation),
        ]
        .map(|change| change.map(|change| change.cost)),
        [
            Err(StaticCode::UnpricedUsage),
            Err(StaticCode::UnpricedUsage),
            Err(StaticCode::UnpricedUsage),
            Err(StaticCode::InvalidRequest),
        ]
    );
}

#[test]
fn live_slices_price_rounded_turns_and_move_only_incremental_cost() {
    assert_eq!(rounded_audio_seconds(&[48_002, 48_002, 0]), Ok(4));
    let mut call = call(Capability::Transcription);
    let progress = LiveProgress {
        slice: 2,
        audio_bytes: 48_002 * 30,
        audio_seconds: 60,
        turns: 30,
    };
    let slice = progress
        .reserve(
            &call,
            &price(),
            LiveCapacity {
                applied: NanoUsd::ZERO,
                held: call.reservation,
                last_leg: 101,
                grants: with_room(&[1_000_000_000]),
                fuse_open: false,
            },
        )
        .unwrap();
    assert_eq!(
        (slice.reservation.nanos(), slice.from, slice.to),
        (
            34_000_000,
            draw(0, 17_000_000),
            draw(17_000_000, 17_000_000)
        )
    );
    call.slices = 2;
    call.reservation = slice.reservation;
    call.audio_bytes = progress.audio_bytes;
    call.audio_seconds = 60;
    call.turns = 30;
    assert_eq!(progress.replays(&call), Ok(true));
    let change = call
        .settlement(
            Charge::Audio {
                bytes: 48_002 * 31,
                seconds: 62,
                turns: 31,
            },
            &price(),
            slice.to.spent,
            slice.to.held,
        )
        .unwrap();
    assert_eq!(
        (change.cost.nanos(), change.from, change.to),
        (
            17_566_667,
            draw(17_000_000, 17_000_000),
            draw(17_566_667, 0)
        )
    );
    assert!(matches!(
        LiveProgress {
            slice: 3,
            ..progress
        }
        .reserve(
            &call,
            &price(),
            LiveCapacity {
                applied: slice.to.spent,
                held: slice.to.held,
                last_leg: 101,
                grants: GrantsInForce::default(),
                fuse_open: false,
            }
        ),
        Err(StaticCode::FundingRequired)
    ));
    assert_eq!(
        validate_audio(48_002, 3, 1),
        Err(StaticCode::InvalidRequest)
    );
    call.slices = 55;
    call.reservation = NanoUsd::new(935_000_000).unwrap();
    call.audio_bytes = 48_002 * 1620;
    call.audio_seconds = 3240;
    call.turns = 1620;
    let progress = LiveProgress {
        slice: 56,
        audio_bytes: 48_002 * 1650,
        audio_seconds: 3300,
        turns: 1650,
    };
    assert_eq!(
        progress
            .reserve(
                &call,
                &price(),
                LiveCapacity {
                    applied: NanoUsd::new(918_000_000).unwrap(),
                    held: NanoUsd::new(17_000_000).unwrap(),
                    last_leg: 101,
                    grants: with_room(&[1_000_000_000]),
                    fuse_open: false,
                }
            )
            .unwrap()
            .reservation
            .nanos(),
        952_000_000
    );
}

#[test]
fn a_live_sessions_money_fills_the_grants_its_slices_were_reserved_from_in_order() {
    let money = |nanos: i64| NanoUsd::new(nanos).unwrap();
    let leg = |reserved_before: i64, spent: i64, held: i64| LegMove {
        reserved_before: money(reserved_before),
        spent,
        held,
    };
    let one = Legs::new(vec![NanoUsd::ZERO]).unwrap();
    let across = Legs::new(vec![NanoUsd::ZERO, money(34_000_000)]).unwrap();
    let early = Legs::new(vec![NanoUsd::ZERO, money(17_000_000)]).unwrap();
    assert_eq!(
        [
            one.moves(draw(0, 100), draw(2000, 0)),
            across.moves(draw(17_000_000, 17_000_000), draw(34_000_000, 17_000_000)),
            across.moves(draw(51_000_000, 17_000_000), draw(56_666_667, 0)),
            across.moves(draw(51_000_000, 17_000_000), draw(68_000_000, 0)),
            across.moves(draw(68_000_000, 0), draw(80_000_000, 0)),
            across.moves(draw(68_000_000, 0), draw(20_000_000, 0)),
            early.moves(draw(16_433_334, 17_566_666), draw(16_433_334, 0)),
        ],
        [
            Ok(vec![leg(0, 2000, -100)]),
            Ok(vec![
                leg(0, 17_000_000, -17_000_000),
                leg(34_000_000, 0, 17_000_000)
            ]),
            Ok(vec![leg(0, 0, 0), leg(34_000_000, 5_666_667, -17_000_000)]),
            Ok(vec![leg(0, 0, 0), leg(34_000_000, 17_000_000, -17_000_000)]),
            Ok(vec![leg(0, 0, 0), leg(34_000_000, 12_000_000, 0)]),
            Ok(vec![
                leg(0, -14_000_000, 0),
                leg(34_000_000, -34_000_000, 0)
            ]),
            Ok(vec![leg(0, 0, -566_666), leg(17_000_000, 0, -17_000_000)]),
        ]
    );
    assert_eq!(
        [
            vec![],
            vec![money(17_000_000)],
            vec![NanoUsd::ZERO, NanoUsd::ZERO],
            vec![NanoUsd::ZERO, money(34_000_000), money(17_000_000)],
        ]
        .map(Legs::new),
        [const { Err(StaticCode::InvalidRequest) }; 4]
    );
    let call = call(Capability::Transcription);
    let progress = LiveProgress {
        slice: 2,
        audio_bytes: 48_002 * 30,
        audio_seconds: 60,
        turns: 30,
    };
    let pin = |budget_id: i64, reserved_before: i64| Pin {
        budget_id,
        reserved_before: money(reserved_before),
    };
    assert_eq!(
        [
            (&[17_000_000][..], 101, false),
            (&[16_999_999, 17_000_000, 17_000_000], 101, false),
            (&[0, 17_000_000], 101, false),
            (&[10_000_000, 17_000_000], 102, false),
            (&[5_000_000, 5_000_000, 7_000_000], 103, false),
            (&[16_999_999], 101, false),
            (&[10_000_000, 6_999_999], 101, false),
            (&[17_000_000], 101, true),
            (&[], 101, false),
        ]
        .map(|(rooms, last_leg, fuse_open)| progress
            .reserve(
                &call,
                &price(),
                LiveCapacity {
                    applied: NanoUsd::ZERO,
                    held: call.reservation,
                    last_leg,
                    grants: with_room(rooms),
                    fuse_open,
                },
            )
            .map(|slice| (slice.reservation.nanos(), slice.pins))),
        [
            Ok((34_000_000, vec![])),
            Ok((34_000_000, vec![pin(102, 33_999_999)])),
            Ok((34_000_000, vec![pin(102, 17_000_000)])),
            Ok((34_000_000, vec![pin(101, 17_000_000), pin(102, 27_000_000)])),
            Ok((
                34_000_000,
                vec![
                    pin(101, 17_000_000),
                    pin(102, 22_000_000),
                    pin(103, 27_000_000)
                ]
            )),
            Err(StaticCode::SubjectExhausted),
            Err(StaticCode::SubjectExhausted),
            Err(StaticCode::Paused),
            Err(StaticCode::FundingRequired),
        ]
    );
}

#[test]
fn ten_thousand_reservations_are_maximal_and_never_exceed_any_budget() {
    let mut seed = 0x6174_6f6d_6963_u64;
    for _ in 0..10_000 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let input = seed % 10_000;
        let maximum = (seed.rotate_left(13) % 16_000 + 1) as u32;
        let minimum = (seed.rotate_left(29) % u64::from(maximum) + 1) as u32;
        let money = NanoUsd::new((seed.rotate_left(7) % 200_000_000) as i64).unwrap();
        let request = TextBudget {
            input_tokens: input,
            max_tokens: maximum,
            min_tokens: Some(minimum),
            cache: seed & 1 == 0,
        };
        let text = price().reserve_text(request, 16_000).unwrap();
        match text.fit(&[(money, StaticCode::SubjectExhausted)]) {
            Ok((cap, reservation)) => {
                assert!((minimum..=maximum).contains(&cap));
                assert!(text.least().unwrap() <= reservation && reservation <= money);
                if cap < maximum {
                    assert_eq!(
                        price()
                            .reserve_text(
                                TextBudget {
                                    min_tokens: Some(cap + 1),
                                    ..request
                                },
                                16_000,
                            )
                            .and_then(|text| text.fit(&[(money, StaticCode::SubjectExhausted)])),
                        Err(StaticCode::SubjectExhausted)
                    );
                }
            }
            Err(code) => {
                assert_eq!(code, StaticCode::SubjectExhausted);
                assert!(text.least().unwrap() > money);
            }
        }
    }
}

#[test]
fn a_persons_pool_name_has_one_limit_and_background_work_stays_below_the_fuse() {
    let row = TierRule {
        tier: Tier::Anonymous,
        amount: NanoUsd::new(1_000_000).unwrap(),
        month_pool: Some(PoolRule {
            name: "shared".to_owned(),
            limit: NanoUsd::new(2_000_000).unwrap(),
        }),
        day_pool: Some(PoolRule {
            name: "shared".to_owned(),
            limit: NanoUsd::new(1_000_000).unwrap(),
        }),
        in_flight: 1,
        calls_per_minute: 30,
        output_ceiling: 2000,
        text: [ModelClass::Large, ModelClass::Medium, ModelClass::Small],
        transcription: false,
    };
    let mut table = TierTable {
        rows: vec![
            row.clone(),
            TierRule {
                tier: Tier::Free,
                ..row.clone()
            },
            TierRule {
                tier: Tier::One,
                month_pool: None,
                day_pool: None,
                transcription: true,
                ..row.clone()
            },
            TierRule {
                tier: Tier::Background,
                month_pool: Some(PoolRule {
                    name: "shared".to_owned(),
                    limit: NanoUsd::new(5_000_000).unwrap(),
                }),
                text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
                ..row
            },
        ],
        models: [ModelClass::Large, ModelClass::Medium, ModelClass::Small]
            .into_iter()
            .map(|class| TextModel {
                class,
                provider: Provider::Anthropic,
                model: "test".to_owned(),
            })
            .collect(),
        transcription: LiveModel {
            provider: Provider::Anthropic,
            model: "test".to_owned(),
            delay: "low".to_owned(),
        },
        labels: vec!["other".to_owned()],
        owner_grants_max: 25,
        hourly_fuse: NanoUsd::new(1_000_000).unwrap(),
        background_hour: NanoUsd::new(500_000).unwrap(),
    };
    let book = PriceBook {
        version: "test".to_owned(),
        models: vec![price()],
    };
    assert_eq!(table.validate(&book), Ok(()));
    table.rows[1].month_pool.as_mut().unwrap().limit = NanoUsd::new(3_000_000).unwrap();
    assert_eq!(table.validate(&book), Err(PolicyRule("shared_pool")));
    table.rows[1].month_pool.as_mut().unwrap().name = "independent".to_owned();
    assert_eq!(table.validate(&book), Ok(()));
    table.background_hour = table.hourly_fuse;
    assert_eq!(table.validate(&book), Err(PolicyRule("background_hour")));
    table.background_hour = NanoUsd::ZERO;
    assert_eq!(table.validate(&book), Err(PolicyRule("background_hour")));
    table.background_hour = NanoUsd::new(500_000).unwrap();
    table.transcription.model = "unpriced".to_owned();
    assert_eq!(
        table.validate(&book),
        Err(PolicyRule("transcription_price"))
    );
    table.transcription.model = "test".to_owned();
    table.rows.pop();
    assert_eq!(table.validate(&book), Err(PolicyRule("tier_rows")));
}

#[test]
fn a_budget_takes_the_limit_its_tier_row_or_pool_sets_while_its_period_is_open_and_a_grant_keeps_its_funded_amount()
 {
    let usd = |nanos: i64| NanoUsd::new(nanos).unwrap();
    let pool = |name: &str, limit: i64| {
        Some(PoolRule {
            name: name.to_owned(),
            limit: usd(limit),
        })
    };
    let row = |tier: Tier, amount: i64, month: Option<PoolRule>, day: Option<PoolRule>| TierRule {
        tier,
        amount: usd(amount),
        month_pool: month,
        day_pool: day,
        in_flight: 1,
        calls_per_minute: 30,
        output_ceiling: 2000,
        text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
        transcription: tier == Tier::One,
    };
    let table = TierTable {
        rows: vec![
            row(
                Tier::Anonymous,
                10,
                pool("device", 1_000),
                pool("free", 100),
            ),
            row(Tier::Free, 20, pool("free", 2_000), pool("free", 100)),
            row(Tier::One, 7_000, None, None),
            row(Tier::Background, 30, pool("free", 3_000), pool("free", 300)),
        ],
        models: vec![],
        transcription: LiveModel {
            provider: Provider::OpenAi,
            model: "test".to_owned(),
            delay: "low".to_owned(),
        },
        labels: vec!["other".to_owned()],
        owner_grants_max: 25,
        hourly_fuse: usd(1_000_000),
        background_hour: usd(500_000),
    };
    let stored = |kind: BudgetKind, pool: Option<&str>| Budget {
        id: Some(1),
        kind,
        pool: pool.map(str::to_owned),
        period: None,
        limit: usd(5),
        spent: usd(4),
        held: usd(0),
    };
    let now = 1_794_700_800_000;
    let limits = [
        stored(BudgetKind::Installation, None),
        stored(BudgetKind::AccountMonth, None),
        stored(BudgetKind::BackgroundAccountMonth, None),
        stored(BudgetKind::Grant, None),
        stored(BudgetKind::FreeMonth, Some("device")),
        stored(BudgetKind::FreeMonth, Some("free")),
        stored(BudgetKind::FreeDay, Some("free")),
        stored(BudgetKind::BackgroundMonth, Some("free")),
        stored(BudgetKind::BackgroundDay, Some("free")),
        stored(BudgetKind::FreeMonth, Some("retired")),
    ]
    .map(|budget| table.limit_in_force(&budget, now).nanos());
    assert_eq!(limits, [10, 20, 30, 5, 1_000, 2_000, 100, 3_000, 300, 5]);
    let dated = |kind: BudgetKind, pool: Option<&str>, period: Period| Budget {
        period: Some(period),
        ..stored(kind, pool)
    };
    let today = Period::day(now).unwrap();
    let month = Period::month(now).unwrap();
    let by_period = [
        dated(BudgetKind::FreeDay, Some("free"), today),
        dated(
            BudgetKind::FreeDay,
            Some("free"),
            Period::day(today.start - 1).unwrap(),
        ),
        dated(BudgetKind::AccountMonth, None, month),
        dated(
            BudgetKind::AccountMonth,
            None,
            Period::month(month.start - 1).unwrap(),
        ),
        dated(
            BudgetKind::BackgroundDay,
            Some("free"),
            Period::day(today.end).unwrap(),
        ),
    ]
    .map(|budget| table.limit_in_force(&budget, now).nanos());
    assert_eq!(by_period, [100, 5, 20, 5, 5]);
    let reached =
        [(49, 0), (50, 0), (40, 39), (40, 40), (95, 0), (95, 900)].map(|(spent, held)| {
            Budget {
                limit: usd(100),
                spent: usd(spent),
                held: usd(held),
                ..stored(BudgetKind::FreeDay, Some("free"))
            }
            .thresholds_reached()
        });
    assert_eq!(
        reached,
        [
            vec![],
            vec![50],
            vec![50],
            vec![50, 80],
            vec![50, 80, 95],
            vec![50, 80, 95]
        ]
    );
}

#[test]
fn a_closed_call_replays_its_recorded_end_and_a_repeated_correction_moves_nothing() {
    let mut call = call(Capability::Text);
    call.state = CallState::Settled;
    call.charged = Some(NanoUsd::new(2000).unwrap());
    let end = call
        .settlement(
            Charge::Assumed,
            &price(),
            NanoUsd::new(2000).unwrap(),
            NanoUsd::ZERO,
        )
        .unwrap();
    assert_eq!(
        (
            end.replay,
            end.state,
            end.cost.nanos(),
            end.from,
            end.to,
            end.excess
        ),
        (
            true,
            CallState::Settled,
            2000,
            draw(2000, 0),
            draw(2000, 0),
            NanoUsd::ZERO
        )
    );
    call.state = CallState::Assumed;
    call.ended_at = Some(5);
    assert_eq!(
        call.correction(NanoUsd::new(17_000_100).unwrap()),
        Ok(Correction::Change {
            from: draw(2000, 0),
            to: draw(17_000_100, 0),
            at: 5,
            excess: NanoUsd::new(100).unwrap(),
        })
    );
    call.original_charge = Some(NanoUsd::new(1000).unwrap());
    assert_eq!(
        call.correction(NanoUsd::new(2000).unwrap()),
        Ok(Correction::Replay(NanoUsd::new(2000).unwrap()))
    );
}

#[test]
fn for_a_call_that_fits_the_allowance_and_admission_name_the_same_spent_budget_or_full_slot() {
    let row = TierRule {
        tier: Tier::Anonymous,
        amount: NanoUsd::new(1_000_000).unwrap(),
        month_pool: Some(PoolRule {
            name: "shared".to_owned(),
            limit: NanoUsd::new(2_000_000).unwrap(),
        }),
        day_pool: Some(PoolRule {
            name: "shared".to_owned(),
            limit: NanoUsd::new(1_000_000).unwrap(),
        }),
        in_flight: 1,
        calls_per_minute: 30,
        output_ceiling: 2000,
        text: [ModelClass::Large, ModelClass::Medium, ModelClass::Small],
        transcription: false,
    };
    let accounting = Accounting::new(
        TierTable {
            rows: vec![
                row.clone(),
                TierRule {
                    tier: Tier::Free,
                    ..row.clone()
                },
                TierRule {
                    tier: Tier::One,
                    month_pool: None,
                    day_pool: None,
                    transcription: true,
                    ..row.clone()
                },
                TierRule {
                    tier: Tier::Background,
                    month_pool: Some(PoolRule {
                        name: "shared".to_owned(),
                        limit: NanoUsd::new(5_000_000).unwrap(),
                    }),
                    text: [ModelClass::Medium, ModelClass::Medium, ModelClass::Small],
                    ..row
                },
            ],
            models: [ModelClass::Large, ModelClass::Medium, ModelClass::Small]
                .into_iter()
                .map(|class| TextModel {
                    class,
                    provider: Provider::Anthropic,
                    model: "test".to_owned(),
                })
                .collect(),
            transcription: LiveModel {
                provider: Provider::Anthropic,
                model: "test".to_owned(),
                delay: "low".to_owned(),
            },
            labels: vec!["other".to_owned()],
            owner_grants_max: 25,
            hourly_fuse: NanoUsd::new(1_000_000).unwrap(),
            background_hour: NanoUsd::new(500_000).unwrap(),
        },
        PriceBook {
            version: "test".to_owned(),
            models: vec![price()],
        },
    )
    .unwrap();
    let now = 1_794_700_800_000;
    let identity = Identity {
        principal: Principal::Account("account".to_owned()),
        plan: Plan::None,
        owner_grant: false,
        installation: None,
        client: Client::Web,
    };
    let request = Admission {
        attempt: Attempt::new("attempt".to_owned()),
        identity: identity.clone(),
        caller_id: CallerId::new("test_call_identifier_0001".to_owned()).unwrap(),
        label: "other".to_owned(),
        requested: ModelClass::Medium,
        expected_route: ModelRoute {
            provider: Provider::Anthropic,
            model: "test".to_owned(),
            served: ModelClass::Medium,
        },
        reservation: Reservation::Text(TextBudget {
            input_tokens: 10,
            max_tokens: 10,
            min_tokens: Some(1),
            cache: false,
        }),
    };
    let fuse = accounting.fuse(Provider::Anthropic, NanoUsd::ZERO);
    let decide = |own_spent: i64, day_spent: i64, in_flight: u64| {
        let needs = accounting.needs(&identity, now).unwrap();
        let stored = |budget: Option<Budget>, id: i64, spent: i64| {
            budget.map(|budget| Budget {
                id: Some(id),
                spent: NanoUsd::new(spent).unwrap(),
                ..budget
            })
        };
        let rows = ScopeRows {
            own: stored(Some(needs.own.clone()), 1, own_spent).unwrap(),
            installations: Draw::default(),
            month: stored(needs.month.clone(), 2, 0),
            day: stored(needs.day.clone(), 3, day_spent),
            bound: false,
            hour: None,
            in_flight,
        };
        let scope = needs.scope(rows).unwrap();
        let admitted = accounting
            .route(&scope, &request)
            .and_then(|route| accounting.admission(&scope, &request, route, &fuse, now))
            .map(|plan| plan.reservation.nanos());
        (scope.allowance().unwrap().code, admitted)
    };
    assert_eq!(
        [
            decide(1_000_000, 0, 0),
            decide(0, 1_000_000, 0),
            decide(0, 0, 1),
        ],
        [
            (
                StaticCode::SubjectExhausted,
                Err(StaticCode::SubjectExhausted)
            ),
            (
                StaticCode::FreeDayExhausted,
                Err(StaticCode::FreeDayExhausted)
            ),
            (
                StaticCode::ConcurrencyExhausted,
                Err(StaticCode::ConcurrencyExhausted)
            ),
        ]
    );
    assert_eq!(decide(0, 0, 0), (StaticCode::Ok, Ok(250_000)));
}

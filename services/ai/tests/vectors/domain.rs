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
        period: Period::new(start, end).unwrap(),
        closed_at: None,
        amount: NanoUsd::new(7_000_000_000).unwrap(),
        spent: NanoUsd::ZERO,
        held: NanoUsd::ZERO,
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
    let (cap, reserve) = price().reserve_text(request, 16000, &budgets).unwrap();
    assert_eq!((cap, reserve.usd()), (108, "0.001495".to_owned()));
    assert_eq!(
        price().reserve_text(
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
        price().reserve_text(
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
        price().reserve_text(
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
        price().reserve_text(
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

fn funded(start: i64, end: i64, stretch: Stretch) -> Result<FundDecision, StaticCode> {
    Ok(FundDecision::Fund(
        Period::new(start, end).unwrap(),
        stretch,
    ))
}

#[test]
fn grants_are_idempotent_and_only_same_source_overlaps_conflict() {
    let existing = grant(1, 100, 200, GrantSource::Subscription);
    let request = fund(&existing.reference, 100, 200);
    assert_eq!(request.decide(Some(&existing), &[]), Ok(FundDecision::Keep));
    assert_eq!(
        Fund {
            account_id: "other".to_owned(),
            ..request
        }
        .decide(Some(&existing), &[]),
        Ok(FundDecision::Conflict(FundConflict::Reference))
    );
    let request = fund("second", 50, 150);
    assert_eq!(
        request.decide(None, std::slice::from_ref(&existing)),
        Ok(FundDecision::Conflict(FundConflict::Overlap))
    );
    assert_eq!(
        request.decide(None, &[grant(2, 100, 300, GrantSource::Owner)]),
        funded(50, 150, Stretch::Whole)
    );
    let mut closed = existing.clone();
    closed.closed_at = Some(existing.close_at(150).unwrap());
    assert_eq!(closed.close_at(180), Ok(150));
    assert_eq!(
        fund("second", 150, 250).decide(None, &[closed.clone()]),
        funded(150, 250, Stretch::Whole)
    );
    assert_eq!(
        closed.reopen_outcome(&[grant(3, 150, 250, GrantSource::Subscription)]),
        GrantOutcome::Conflict
    );
    assert_eq!(
        closed.reopen_outcome(&[grant(3, 150, 250, GrantSource::Owner)]),
        GrantOutcome::Ok
    );
    assert_eq!(
        (
            owner_grant(false, false, 24, 25),
            owner_grant(false, false, 25, 25),
            owner_grant(true, false, 25, 25)
        ),
        (
            OwnerGrantDecision::Fund,
            OwnerGrantDecision::Cap,
            OwnerGrantDecision::Existing
        )
    );
}

#[test]
fn a_period_starting_inside_a_held_grant_is_funded_for_the_rest_of_it() {
    let (october_15, november, november_5, november_15, november_20, november_25) = (
        1_792_022_400_000,
        1_793_491_200_000,
        1_793_836_800_000,
        1_794_700_800_000,
        1_795_132_800_000,
        1_795_564_800_000,
    );
    let (charged, december, december_15, december_20, december_25, renewal_end, january_15) = (
        1_796_068_800_000,
        1_796_083_200_000,
        1_797_292_800_000,
        1_797_724_800_000,
        1_798_156_800_000,
        1_798_660_800_000,
        1_799_971_200_000,
    );
    let day = 86_400_000;
    let held = grant(1, november, december, GrantSource::Subscription);
    let refunded = Grant {
        closed_at: Some(november_20),
        ..held.clone()
    };
    let later = grant(3, december_15, january_15, GrantSource::Subscription);
    let renewed = grant(4, december, renewal_end, GrantSource::Subscription);
    let elsewhere = [
        Grant {
            account_id: "other".to_owned(),
            ..held.clone()
        },
        grant(2, november, december, GrantSource::Owner),
    ];
    for (grants, start, end, decision) in [
        (
            vec![held.clone()],
            charged,
            renewal_end,
            funded(december, renewal_end, Stretch::Rest(Trim::UnderADay)),
        ),
        (
            vec![held.clone()],
            december - day + 1,
            renewal_end,
            funded(december, renewal_end, Stretch::Rest(Trim::UnderADay)),
        ),
        (
            vec![held.clone()],
            december - day,
            renewal_end,
            funded(december, renewal_end, Stretch::Rest(Trim::ADayOrMore)),
        ),
        (
            elsewhere.to_vec(),
            charged,
            renewal_end,
            funded(charged, renewal_end, Stretch::Whole),
        ),
        (
            vec![refunded.clone()],
            november_15,
            december_15,
            funded(november_20, december_15, Stretch::Rest(Trim::ADayOrMore)),
        ),
        (
            vec![refunded.clone()],
            november_20,
            december_20,
            funded(november_20, december_20, Stretch::Whole),
        ),
        (
            vec![refunded.clone()],
            november_25,
            december_25,
            funded(november_25, december_25, Stretch::Whole),
        ),
        (
            vec![held.clone(), renewed.clone()],
            december,
            january_15,
            funded(renewal_end, january_15, Stretch::Rest(Trim::ADayOrMore)),
        ),
        (
            vec![held.clone()],
            november_5,
            november_25,
            Ok(FundDecision::Conflict(FundConflict::Empty)),
        ),
        (
            vec![held.clone()],
            november_5,
            december,
            Ok(FundDecision::Conflict(FundConflict::Empty)),
        ),
        (
            vec![held.clone()],
            november,
            december,
            Ok(FundDecision::Conflict(FundConflict::Empty)),
        ),
        (
            vec![held.clone(), later.clone()],
            charged,
            renewal_end,
            Ok(FundDecision::Conflict(FundConflict::Overlap)),
        ),
        (
            vec![held.clone()],
            october_15,
            november_15,
            Ok(FundDecision::Conflict(FundConflict::Overlap)),
        ),
        (
            vec![refunded.clone()],
            october_15,
            november_15,
            Ok(FundDecision::Conflict(FundConflict::Overlap)),
        ),
        (
            vec![held.clone()],
            october_15,
            december_15,
            Ok(FundDecision::Conflict(FundConflict::Overlap)),
        ),
    ] {
        assert_eq!(
            fund("renewal", start, end).decide(None, &grants),
            decision,
            "{start}..{end}"
        );
    }
    let closed_at_its_start = Grant {
        closed_at: Some(december),
        ..renewed.clone()
    };
    let around = Grant {
        reference: "around".to_owned(),
        ..grant(5, november_25, january_15, GrantSource::Subscription)
    };
    assert_eq!(
        fund("around", november_25, january_15)
            .decide(None, std::slice::from_ref(&closed_at_its_start)),
        funded(november_25, january_15, Stretch::Whole)
    );
    assert_eq!(
        closed_at_its_start.reopen_outcome(&[closed_at_its_start.clone(), around]),
        GrantOutcome::Conflict
    );
}

#[test]
fn a_grant_funded_for_the_rest_replays_closes_reopens_and_meets_the_one_before_at_one_seam() {
    let (november, november_15, november_20, charged, refunded, december) = (
        1_793_491_200_000,
        1_794_700_800_000,
        1_795_132_800_000,
        1_796_068_800_000,
        1_796_076_000_000,
        1_796_083_200_000,
    );
    let (december_15, renewal_end) = (1_797_292_800_000, 1_798_660_800_000);
    let earlier = grant(1, november, december, GrantSource::Subscription);
    let renewal = Grant {
        reference: "renewal".to_owned(),
        ..grant(2, december, renewal_end, GrantSource::Subscription)
    };
    let held = [earlier.clone(), renewal.clone()];
    for (request, decision) in [
        (fund("renewal", charged, renewal_end), FundDecision::Keep),
        (fund("renewal", december, renewal_end), FundDecision::Keep),
        (
            fund("renewal", december + 1, renewal_end),
            FundDecision::Conflict(FundConflict::Reference),
        ),
        (
            fund("renewal", charged, renewal_end + 3_600_000),
            FundDecision::Conflict(FundConflict::Reference),
        ),
        (
            fund("renewal", charged, renewal_end - 3_600_000),
            FundDecision::Conflict(FundConflict::Reference),
        ),
        (
            Fund {
                account_id: "other".to_owned(),
                ..fund("renewal", charged, renewal_end)
            },
            FundDecision::Conflict(FundConflict::Reference),
        ),
    ] {
        assert_eq!(
            request.decide(Some(&renewal), &held),
            Ok(decision),
            "{}..{}",
            request.period.start,
            request.period.end
        );
    }
    let in_force = |grants: &[Grant], now: i64| {
        grants
            .iter()
            .filter(|grant| grant.in_force(now))
            .map(|grant| grant.reference.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        [
            november - 1,
            november,
            charged,
            december - 1,
            december,
            renewal_end - 1,
            renewal_end,
        ]
        .map(|now| in_force(&held, now)),
        [
            vec![],
            vec![earlier.reference.clone()],
            vec![earlier.reference.clone()],
            vec![earlier.reference.clone()],
            vec!["renewal".to_owned()],
            vec!["renewal".to_owned()],
            vec![],
        ]
    );
    let closed = Grant {
        closed_at: Some(renewal.close_at(refunded).unwrap()),
        ..renewal.clone()
    };
    assert_eq!(
        (closed.closed_at, closed.effective_period()),
        (Some(refunded), None)
    );
    let held = [earlier.clone(), closed.clone()];
    assert_eq!(
        [refunded, december, december_15, renewal_end - 1].map(|now| in_force(&held, now)),
        [vec![earlier.reference.clone()], vec![], vec![], vec![]]
    );
    assert_eq!(closed.reopen_outcome(&held), GrantOutcome::Ok);
    assert_eq!(
        in_force(&[earlier.clone(), renewal.clone()], december),
        vec!["renewal".to_owned()]
    );
    let refunded_earlier = Grant {
        closed_at: Some(november_20),
        ..earlier.clone()
    };
    let rest = Grant {
        reference: "rest".to_owned(),
        ..grant(4, november_20, december_15, GrantSource::Subscription)
    };
    assert_eq!(
        fund("rest", november_15, december_15)
            .decide(None, std::slice::from_ref(&refunded_earlier)),
        funded(november_20, december_15, Stretch::Rest(Trim::ADayOrMore))
    );
    assert_eq!(
        refunded_earlier.reopen_outcome(&[refunded_earlier.clone(), rest]),
        GrantOutcome::Conflict
    );
}

#[test]
fn a_fund_of_a_reference_it_holds_moves_its_start_back_to_where_it_would_be_funded_from_today() {
    let (november, november_10, november_14, november_15, november_16, november_20) = (
        1_793_491_200_000,
        1_794_268_800_000,
        1_794_614_400_000,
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
    let earlier = grant(1, november, december, GrantSource::Subscription);
    let refunded_early = Grant {
        closed_at: Some(november_10),
        ..earlier.clone()
    };
    let resubscribed = Grant {
        reference: "resubscribed".to_owned(),
        ..grant(2, december, december_15, GrantSource::Subscription)
    };
    let between = |start, end| Grant {
        reference: "between".to_owned(),
        ..grant(3, start, end, GrantSource::Subscription)
    };
    for (grants, request, decision) in [
        (
            vec![refunded_early.clone(), resubscribed.clone()],
            fund("resubscribed", november_15, december_15),
            FundDecision::Move {
                grant: 2,
                period: Period::new(november_15, december_15).unwrap(),
            },
        ),
        (
            vec![earlier.clone(), resubscribed.clone()],
            fund("resubscribed", november_15, december_15),
            FundDecision::Keep,
        ),
        (
            vec![
                refunded_early.clone(),
                between(november_16, november_20),
                resubscribed.clone(),
            ],
            fund("resubscribed", november_15, december_15),
            FundDecision::Keep,
        ),
        (
            vec![
                refunded_early.clone(),
                between(november_14, november_16),
                resubscribed.clone(),
            ],
            fund("resubscribed", november_15, december_15),
            FundDecision::Move {
                grant: 2,
                period: Period::new(november_16, december_15).unwrap(),
            },
        ),
        (
            vec![refunded_early.clone(), resubscribed.clone()],
            fund("resubscribed", november_20, december_15),
            FundDecision::Move {
                grant: 2,
                period: Period::new(november_20, december_15).unwrap(),
            },
        ),
        (
            vec![refunded_early.clone(), resubscribed.clone()],
            fund("resubscribed", december + 1, december_15),
            FundDecision::Conflict(FundConflict::Reference),
        ),
        (
            vec![
                refunded_early.clone(),
                Grant {
                    closed_at: Some(december_5),
                    ..resubscribed.clone()
                },
            ],
            fund("resubscribed", november_15, december_15),
            FundDecision::Move {
                grant: 2,
                period: Period::new(november_15, december_15).unwrap(),
            },
        ),
    ] {
        let stored = grants.last().unwrap().clone();
        assert_eq!(
            request.decide(Some(&stored), &grants),
            Ok(decision),
            "{}..{} against {}",
            request.period.start,
            request.period.end,
            grants.len()
        );
    }
    let renewal = Grant {
        reference: "renewal".to_owned(),
        ..grant(2, december, renewal_end, GrantSource::Subscription)
    };
    let refunded_late = Grant {
        closed_at: Some(refunded),
        ..earlier.clone()
    };
    let renew = fund("renewal", charged, renewal_end);
    assert_eq!(
        renew.decide(Some(&renewal), &[refunded_late.clone(), renewal.clone()]),
        Ok(FundDecision::Move {
            grant: 2,
            period: Period::new(refunded, renewal_end).unwrap(),
        })
    );
    let moved = Grant {
        period: Period::new(refunded, renewal_end).unwrap(),
        ..renewal.clone()
    };
    assert_eq!(
        refunded_late.reopen_outcome(&[refunded_late.clone(), moved.clone()]),
        GrantOutcome::Conflict
    );
    for others in [refunded_late.clone(), earlier.clone()] {
        assert_eq!(
            renew.decide(Some(&moved), &[others, moved.clone()]),
            Ok(FundDecision::Keep)
        );
    }
}

#[test]
fn a_fund_decision_names_what_it_funded_in_fixed_words() {
    let period = Period::new(100, 200).unwrap();
    let words = |decision: FundDecision| {
        let labels = decision.labels();
        (
            decision.outcome(),
            labels.funded,
            labels.trimmed,
            labels.reason,
        )
    };
    assert_eq!(
        [
            FundDecision::Fund(period, Stretch::Whole),
            FundDecision::Fund(period, Stretch::Rest(Trim::UnderADay)),
            FundDecision::Fund(period, Stretch::Rest(Trim::ADayOrMore)),
            FundDecision::Move { grant: 1, period },
            FundDecision::Keep,
            FundDecision::Conflict(FundConflict::Reference),
            FundDecision::Conflict(FundConflict::Empty),
            FundDecision::Conflict(FundConflict::Overlap),
        ]
        .map(words),
        [
            (GrantOutcome::Ok, Some("whole"), None, None),
            (GrantOutcome::Ok, Some("rest"), Some("under_a_day"), None),
            (GrantOutcome::Ok, Some("rest"), Some("a_day_or_more"), None),
            (GrantOutcome::Replay, Some("moved"), None, None),
            (GrantOutcome::Replay, Some("kept"), None, None),
            (GrantOutcome::Conflict, None, None, Some("reference")),
            (GrantOutcome::Conflict, None, None, Some("empty")),
            (GrantOutcome::Conflict, None, None, Some("overlap")),
        ]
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
            change.spent_delta,
            change.held_delta,
            change.excess.nanos()
        ),
        (CallState::Settled, 2000, 2000, -100, 1900)
    );
    let change = call
        .settlement(Charge::Assumed, &price(), NanoUsd::ZERO, call.reservation)
        .unwrap();
    assert_eq!(
        (
            change.state,
            change.cost.nanos(),
            change.spent_delta,
            change.held_delta
        ),
        (CallState::Assumed, 100, 100, -100)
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
                grant_active: true,
                fuse_open: false,
                budgets: &[NanoUsd::new(1_000_000_000).unwrap()],
            },
        )
        .unwrap();
    assert_eq!(
        (
            slice.reservation.nanos(),
            slice.cost.nanos(),
            slice.spent_delta,
            slice.held_delta
        ),
        (34_000_000, 17_000_000, 17_000_000, 0)
    );
    call.slices = 2;
    call.reservation = slice.reservation;
    call.audio_bytes = progress.audio_bytes;
    call.audio_seconds = 60;
    call.turns = 30;
    assert!(progress.is_replay(&call));
    let change = call
        .settlement(
            Charge::Audio {
                bytes: 48_002 * 31,
                seconds: 62,
                turns: 31,
            },
            &price(),
            slice.cost,
            slice.held,
        )
        .unwrap();
    assert_eq!(
        (change.cost.nanos(), change.spent_delta, change.held_delta),
        (17_566_667, 566_667, -17_000_000)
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
                applied: slice.cost,
                held: slice.held,
                grant_active: false,
                fuse_open: false,
                budgets: &[NanoUsd::new(1_000_000_000).unwrap()]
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
                    grant_active: true,
                    fuse_open: false,
                    budgets: &[NanoUsd::new(1_000_000_000).unwrap()]
                }
            )
            .unwrap()
            .reservation
            .nanos(),
        952_000_000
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
        match price().reserve_text(request, 16_000, &[(money, StaticCode::SubjectExhausted)]) {
            Ok((cap, reservation)) => {
                assert!((minimum..=maximum).contains(&cap));
                assert!(reservation <= money);
                if cap < maximum {
                    assert_eq!(
                        price().reserve_text(
                            TextBudget {
                                min_tokens: Some(cap + 1),
                                ..request
                            },
                            16_000,
                            &[(money, StaticCode::SubjectExhausted)]
                        ),
                        Err(StaticCode::SubjectExhausted)
                    );
                }
            }
            Err(code) => assert_eq!(code, StaticCode::SubjectExhausted),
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

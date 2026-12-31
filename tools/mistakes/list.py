# Google Play's half of the subscription service, from the trial 52808951978.
from mistakes import Cargo, Mistake

SERVICE = "services/subscriptions"

PURCHASE = Cargo("-p play_store --test purchase", SERVICE)
PUSH = Cargo("-p play_store --test push", SERVICE)
ANSWERS = Cargo("-p play_store --test developer_api", SERVICE)
KEPT = Cargo("-p storage --test play_store", SERVICE)
PLANS = Cargo("-p storage --test subscriptions", SERVICE)
DOOR = Cargo("-p server --test play_store", SERVICE)
SWEEP = Cargo("-p server --test sweep", SERVICE)
CONFIG = Cargo("-p server --test config --test startup", SERVICE)
WHOLE = Cargo("-p play_store -p storage -p server", SERVICE, minutes=1.5)

MISTAKES = []

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), PUSH, (WHOLE,))
    for name, file, now, then in [
        ('a token of another algorithm passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if header.alg != "RS256"', 'if header.alg == "none"'),
        ('any issuer passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if !ISSUERS.contains(&claims.iss.as_str())', 'if claims.iss.is_empty()'),
        ('any audience passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if claims.aud != self.identity.audience', 'if claims.aud.is_empty()'),
        ('any service account passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if claims.email != self.identity.service_account || !claims.email_verified', 'if !claims.email_verified'),
        ('an address nobody verified passes', 'services/subscriptions/crates/play_store/src/push.rs', ' || !claims.email_verified {', ' {'),
        ('a token that has run out passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if claims.exp <= seconds', 'if claims.exp == 0 && seconds == 0'),
        ('another subscription passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if subscription != self.identity.subscription', 'if subscription.is_empty()'),
        ('another app passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if notification.package_name != WINDMILL_PACKAGE', 'if notification.package_name.is_empty()'),
        ('a signature is not looked at', 'services/subscriptions/crates/play_store/src/google_keys.rs', '.map_err(|_| KeyFailure::Signature)', '.or(Ok(()))'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), PURCHASE, (WHOLE,))
    for name, file, now, then in [
        ('a cancelled plan past its end still runs', 'services/subscriptions/crates/play_store/src/purchase.rs', '"SUBSCRIPTION_STATE_CANCELED" if observed_at < expiry', '"SUBSCRIPTION_STATE_CANCELED" if observed_at.epoch_millis() > 0'),
        ('any refund ends the plan', 'services/subscriptions/crates/play_store/src/purchase.rs', 'order.gives_money_back() && expiry < period.span.end', 'order.gives_money_back()'),
        ('a plan cut short is refunded', 'services/subscriptions/crates/play_store/src/purchase.rs', 'order.gives_money_back() && expiry < period.span.end', 'expiry < period.span.end'),
        ('a bank that takes the money back is a refund', 'services/subscriptions/crates/play_store/src/purchase.rs', 'Some("CHARGEBACK") => EndReason::Chargeback', 'Some("CHARGEBACK") => EndReason::Refunded'),
        ('a part given back is the whole', 'services/subscriptions/crates/play_store/src/purchase.rs', '"REFUNDED" => Some(stated_instant(', '"REFUNDED" | "PARTIALLY_REFUNDED" => Some(stated_instant('),
        ('grace ends with the paid month', 'services/subscriptions/crates/play_store/src/purchase.rs', 'grace_ends_at: expiry', 'grace_ends_at: payment_failed_at'),
        ('a cancelled plan renews', 'services/subscriptions/crates/play_store/src/purchase.rs', '            && purchase.subscription_state != "SUBSCRIPTION_STATE_CANCELED";', '            ;'),
        ('a test purchase is a real one', 'services/subscriptions/crates/play_store/src/purchase.rs', 'Some(_) => Environment::Sandbox', 'Some(_) => Environment::Production'),
        ('an ended plan waits for an acknowledgement', 'services/subscriptions/crates/play_store/src/purchase.rs', 'unacknowledged: !status.state.has_ended()\n                && purchase', 'unacknowledged: purchase'),
        ('an acknowledged purchase waits again', 'services/subscriptions/crates/play_store/src/purchase.rs', '!= Some("ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED")', '!= Some("ACKNOWLEDGED")'),
        ('a purchase that awaits its payment is a plan', 'services/subscriptions/crates/play_store/src/purchase.rs', '"SUBSCRIPTION_STATE_PENDING" => Payment::Awaited', '"SUBSCRIPTION_STATE_PENDING" => Payment::Made'),
        ('a purchase that was given up awaits its payment', 'services/subscriptions/crates/play_store/src/purchase.rs', '=> Payment::GivenUp,', '=> Payment::Awaited,'),
        ('the ended purchase names nobody', 'services/subscriptions/crates/play_store/src/purchase.rs', '            bought_again.and_then(|context| context.expired_external_account_identifiers.as_ref()),\n', '            None,\n'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), ANSWERS, (WHOLE,))
    for name, file, now, then in [
        ('a 403 is about the purchase', 'services/subscriptions/crates/play_store/src/developer_api.rs', '            | ApiFailure::Forbidden\n            | ApiFailure::RateLimited\n            | ApiFailure::ServerError => true,', '            | ApiFailure::RateLimited\n            | ApiFailure::ServerError => true,\n            ApiFailure::Forbidden => false,'),
        ('an access that is no longer taken is kept', 'services/subscriptions/crates/play_store/src/developer_api.rs', 'if answered == Err(ApiFailure::Unauthorized)', 'if answered == Err(ApiFailure::Gone)'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), DOOR, (WHOLE,))
    for name, file, now, then in [
        ('the account is named at every acknowledgement', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'owed.bought_again.then_some(&owed.account_id)', 'Some(&owed.account_id)'),
        ('nobody is named at an acknowledgement', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'owed.bought_again.then_some(&owed.account_id)', 'Some(&owed.account_id).filter(|_| false)'),
        ('a purchase is acknowledged by the sweep alone', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'if !bound || !purchase.unacknowledged {', 'if !bound || purchase.token.as_str() != "" {'),
        ('a message is read as it names', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '.and_then(|held| PurchaseToken::new(held.newest.as_str()))', '.and_then(|_| None::<PurchaseToken>)'),
        ('a reading is as old as its answer', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '            let read_at = self.now();\n            let purchase = self.purchase(&token).await?;', '            let purchase = self.purchase(&token).await?;\n            let read_at = self.now();'),
        ('the order that was given back is not read', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'beside.push(self.order(given_back.as_str()).await?.period()?);', 'let _ = self.order(given_back.as_str()).await?;'),
        ('the months of those before are lost', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '            beside.extend(behind.periods);\n', '            drop(behind.periods);\n'),
        ('whoever has the ended plan is not looked for', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'hint: holder.or(named)', 'hint: named.or(holder.filter(|_| false))'),
        ('whom Google names goes before whoever has it', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'hint: holder.or(named)', 'hint: named.or(holder)'),
        ('a plan is not followed back', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'let mut linked = statement.linked.clone();', 'let mut linked = statement.linked.clone().filter(|_| false);'),
        ('a plan begins with its last purchase', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '                    behind.start.started_at = earlier.started_at;\n', ''),
        ('a replaced purchase ends the plan at once', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'if reading.awaits_successor {', 'if false {'),
        ('a replaced purchase waits for ever', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '                Ok(true) => return KeptOutcome::AwaitsSuccessor,\n                Ok(false) => {}', '                Ok(_) => return KeptOutcome::AwaitsSuccessor,'),
        ('a message waits for ever', 'services/subscriptions/crates/storage/src/inbox.rs', ' and received_at > now_millis() - $4', ' and $4 >= 0'),
        ('a message Google could not answer is settled', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '                return self.leave_unread(kept, failure.code()).await;', '                return self.settle(kept, failure.code(), KeptOutcome::Settled).await;'),
        ('an order that is not there yet is settled', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '_ => Unread::Unreadable("play_order_untold")', '_ => Unread::NoPurchase("play_order_untold")'),
        ('a claim that awaits its payment is no purchase', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'answer: "purchase_pending"', 'answer: "invalid_transaction"'),
        ('the test message is unsupported', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '"play_test", KeptOutcome::Settled', '"play_test", KeptOutcome::Unsupported'),
        ('an unproven message is refused', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', 'Err(_) => (StatusCode::SERVICE_UNAVAILABLE, Some("unavailable"))', 'Err(_) => (StatusCode::BAD_REQUEST, Some("refused"))'),
        ('a scheme that is not a bearer s passes', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '.filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))', '.filter(|(scheme, _)| !scheme.is_empty())'),
        ('an overdue acknowledgement is no Issue of its own', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '(_, Some(_)) if overdue => report("play_acknowledgement_overdue")', '(_, Some(code)) if overdue => report(code)'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), KEPT, (WHOLE,))
    for name, file, now, then in [
        ('an owed acknowledgement of nobody is sent', 'services/subscriptions/crates/storage/src/play_store.rs', ' and s.account_id is not null \\\n', ' \\\n'),
        ('one that Google refused is sent each minute', 'services/subscriptions/crates/storage/src/play_store.rs', '     and (p.next_attempt_at is null or p.next_attempt_at <= now_millis()) \\\n', ''),
        ('a new reading starts the wait again', 'services/subscriptions/crates/storage/src/play_store.rs', 'then coalesce(play_store_purchases.unacknowledged_since, excluded.unacknowledged_since) end', 'then excluded.unacknowledged_since end'),
        ('a later reading forgets the ended purchase', 'services/subscriptions/crates/storage/src/play_store.rs', 'bought_again_after = coalesce(play_store_purchases.bought_again_after, excluded.bought_again_after)', 'bought_again_after = excluded.bought_again_after'),
        ('the ones between are forgotten', 'services/subscriptions/crates/storage/src/play_store.rs', '    for earlier in &purchase.earlier {', '    for earlier in purchase.earlier.iter().take(1) {'),
        ('a replaced purchase comes back into force', 'services/subscriptions/crates/storage/src/play_store.rs', ' \\\n     and not exists (select from play_store_purchases read where read.token = $2 and read.replaced)', ''),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), SWEEP, (WHOLE,))
    for name, file, now, then in [
        ('Google is asked again in the same pass', 'services/subscriptions/crates/server/src/sweep.rs', '                    play_store_unavailable = Some(code);', '                    let _ = code;'),
        ('the hourly pass goes on asking a Google that is down', 'services/subscriptions/crates/server/src/sweep.rs', '                PullScope::Store => {\n                    down.mark_all_down();', '                PullScope::Store => {'),
        ('no hourly pass for Google Play alone', 'services/subscriptions/crates/server/src/sweep.rs', 'let pulls_nothing = !self.app_store.has_store_api() && self.play_store.is_none();', 'let pulls_nothing = !self.app_store.has_store_api();'),
        ('the hourly pass passes Google Play over', 'services/subscriptions/crates/server/src/sweep.rs', '        let play_store_due = self.pass_play_store_due(stop).await;', '        let play_store_due = DuePass::default();'),
        ('drift passes Google Play over', 'services/subscriptions/crates/server/src/sweep.rs', '        let play_store_drift = self.pass_play_store_drift(stop).await;', '        let play_store_drift = DriftPass::default();'),
        ('a failure in Google Play s part is well', 'services/subscriptions/crates/server/src/sweep.rs', '            && self.play_store_due.ok()\n', ''),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), PLANS, (WHOLE,))
    for name, file, now, then in [
        ('a plan whose pause is over is not read', 'services/subscriptions/crates/storage/src/subscriptions.rs', "         or (state = 'paused' and resumes_at <= $2)) \\\n", '         ) \\\n'),
        ('Apple s plans are pulled from Google', 'services/subscriptions/crates/storage/src/subscriptions.rs', 'and (verified_at is null or verified_at < $3) and store = $4', 'and (verified_at is null or verified_at < $3) and $4::text is not null'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), CONFIG, (WHOLE,))
    for name, file, now, then in [
        ('a key that is cut off stops the start', 'services/subscriptions/crates/server/src/config.rs', 'variables\n                .play_store()\n                .unwrap_or_else(PlayStoreSettings::Refused)', 'variables.play_store()?'),
    ]
]

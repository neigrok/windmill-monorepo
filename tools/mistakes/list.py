# Google Play's half of the subscription service, the nine that lived or hung in the trial 52883308284.
from mistakes import Cargo, Mistake

SERVICE = "services/subscriptions"

PUSH = Cargo("-p play_store --test push", SERVICE)
PLANS = Cargo("-p storage --test subscriptions", SERVICE)
DOOR = Cargo("-p server --test play_store", SERVICE)
WHOLE = Cargo("-p play_store -p storage -p server", SERVICE, minutes=1.5)

MISTAKES = []

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), PUSH, (WHOLE,))
    for name, file, now, then in [
        ('a token of another algorithm passes', 'services/subscriptions/crates/play_store/src/push.rs', 'if header.alg != "RS256"', 'if header.alg == "none"'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), DOOR, (WHOLE,))
    for name, file, now, then in [
        ('a message is read as it names', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '.and_then(|held| PurchaseToken::new(held.newest.as_str()))', '.and_then(|_| None::<PurchaseToken>)'),
        ('a reading is as old as its answer', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '            let read_at = self.now();\n            let purchase = self.purchase(&token).await?;', '            let purchase = self.purchase(&token).await?;\n            let read_at = self.now();'),
        ('a plan begins with its last purchase', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '                    behind.start.started_at = earlier.started_at;\n', ''),
        ('a replaced purchase waits for ever', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '                Ok(true) => return KeptOutcome::AwaitsSuccessor,\n                Ok(false) => {}', '                Ok(_) => return KeptOutcome::AwaitsSuccessor,'),
        ('a scheme that is not a bearer s passes', 'services/subscriptions/crates/server/src/store_doors/play_store.rs', '.filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))', '.filter(|(scheme, _)| !scheme.is_empty())'),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), DOOR, (WHOLE,))
    for name, file, now, then in [
        ('a failure in Google Play s part is well', 'services/subscriptions/crates/server/src/sweep.rs', '            && self.play_store_due.ok()\n', ''),
    ]
]

MISTAKES += [
    Mistake(f"play-store: {name}", ((file, now, then),), PLANS, (WHOLE,))
    for name, file, now, then in [
        ('Apple s plans are pulled from Google', 'services/subscriptions/crates/storage/src/subscriptions.rs', 'and (verified_at is null or verified_at < $3) and store = $4', 'and (verified_at is null or verified_at < $3) and $4::text is not null'),
        ('Apple s plans are looked over at Google', 'services/subscriptions/crates/storage/src/subscriptions.rs', 'and (verified_at is null or verified_at < $1) and store = $2', 'and (verified_at is null or verified_at < $1) and $2::text is not null'),
    ]
]


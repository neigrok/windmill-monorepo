mod support;

use ai_domain::{
    Admission, AdmissionOutcome, Attempt, CallerId, Client, Identity, ModelClass, ModelRoute, Plan,
    Principal, Provider, Reservation,
};
use ai_server::{Service, admission::ActiveCall, maintenance::Maintenance};
use ai_storage::LockClaim;
use std::{sync::Arc, time::Duration};
use support::{Database, NOW, policy};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::watch,
    time::timeout,
};

async fn admitted(service: &Service, account: &str, caller_id: &str) -> i64 {
    let identity = Identity {
        principal: Principal::Account(account.to_owned()),
        plan: Plan::One,
        owner_grant: true,
        installation: None,
        client: Client::Web,
    };
    let admission = Admission {
        attempt: Attempt::new(format!("attempt of {caller_id}")),
        identity: identity.clone(),
        caller_id: CallerId::new(caller_id.to_owned()).unwrap(),
        label: "talk".to_owned(),
        requested: ModelClass::Small,
        expected_route: ModelRoute {
            provider: Provider::OpenAi,
            model: "gpt-live-transcribe".to_owned(),
            served: ModelClass::Small,
        },
        reservation: Reservation::Transcription,
    };

    service.ledger.prepare(&identity, NOW).await.unwrap();
    match service.ledger.admit(admission, NOW).await.unwrap() {
        AdmissionOutcome::Admitted(call) | AdmissionOutcome::Existing(call) => call.id,
    }
}

async fn call_states(control: &sqlx::PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT caller_id||' '||state FROM ai_calls ORDER BY id")
        .fetch_all(control)
        .await
        .unwrap()
}

async fn end_lock_session(control: &sqlx::PgPool) {
    sqlx::query("SELECT pg_terminate_backend(pid, 5000) FROM pg_locks WHERE locktype='advisory' AND database=(SELECT oid FROM pg_database WHERE datname=current_database())")
        .execute(control)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_lost_lock_is_taken_back_once_free_and_that_pass_ends_only_the_abandoned_call() {
    let database = Database::new().await;
    let service = Arc::new(database.service(policy(), None, None).await);
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();

    let running_id = admitted(&service, "John Doe", "a_running_call_00000001").await;
    admitted(&service, "Jane Doe", "an_abandoned_call_00001").await;
    service.ledger.dispatch(running_id, NOW).await.unwrap();
    let permit = service.calls.clone().try_acquire_owned().unwrap();
    let running_call = ActiveCall::new(service.clone(), running_id, permit);
    let before = [
        "a_running_call_00000001 dispatched",
        "an_abandoned_call_00001 reserved",
    ];

    let mut maintenance = Maintenance::new(service.clone());
    maintenance.run().await;
    assert_eq!(call_states(&control).await, before);

    end_lock_session(&control).await;
    let other_process = database.ledger(&policy()).await;
    maintenance.run().await;
    assert!(!service.ledger.lock_alive().await);
    assert_eq!(call_states(&control).await, before);

    end_lock_session(&control).await;
    maintenance.run().await;
    assert!(service.ledger.lock_alive().await);
    assert!(!other_process.lock_alive().await);
    assert_eq!(
        call_states(&control).await,
        [
            "a_running_call_00000001 dispatched",
            "an_abandoned_call_00001 unconsumed",
        ]
    );

    drop((running_call, maintenance, service, other_process));
    control.close().await;
    database.finish().await;
}

#[tokio::test]
async fn a_silent_lock_session_is_given_up_however_briefly_each_caller_waits_and_a_healthy_one_is_kept()
 {
    let database = Database::new().await;
    let control = sqlx::PgPool::connect(&database.url).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut through_proxy = url::Url::parse(&database.url).unwrap();
    let upstream = format!(
        "{}:{}",
        through_proxy.host_str().unwrap(),
        through_proxy.port().unwrap_or(5432)
    );
    through_proxy
        .set_port(Some(listener.local_addr().unwrap().port()))
        .unwrap();
    through_proxy.set_host(Some("127.0.0.1")).unwrap();

    let (silence, silenced) = watch::channel(());
    let proxy = tokio::spawn(async move {
        loop {
            let (mut inbound, _) = listener.accept().await.unwrap();
            let mut outbound = TcpStream::connect(&upstream).await.unwrap();
            let mut silenced = silenced.clone();
            silenced.mark_unchanged();
            tokio::spawn(async move {
                tokio::select! {
                    _ = copy_bidirectional(&mut inbound, &mut outbound) => {}
                    _ = silenced.changed() => std::future::pending::<()>().await,
                }
            });
        }
    });

    let policy = policy();
    let ledger = ai_storage::Ledger::connect(through_proxy.as_str(), policy.tiers, policy.prices)
        .await
        .unwrap();
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Taken);
    let cut_off = tokio::select! {
        biased;
        alive = ledger.lock_alive() => Some(alive),
        () = std::future::ready(()) => None,
    };
    assert_eq!(cut_off, None);
    assert_eq!(ledger.acquire_lock().await.unwrap(), LockClaim::Kept);

    silence.send(()).unwrap();
    end_lock_session(&control).await;
    let given_up = async {
        while timeout(Duration::from_millis(500), ledger.lock_alive())
            .await
            .is_err()
        {}
    };
    timeout(Duration::from_secs(20), given_up).await.unwrap();
    assert!(!ledger.lock_alive().await);

    // The pool also held a silent connection, which costs the first try its wait.
    let first = ledger.acquire_lock().await;
    let claim = match first {
        Ok(claim) => claim,
        Err(_) => ledger.acquire_lock().await.unwrap(),
    };
    assert_eq!(claim, LockClaim::Taken);

    proxy.abort();
    drop(ledger);
    control.close().await;
    database.finish().await;
}

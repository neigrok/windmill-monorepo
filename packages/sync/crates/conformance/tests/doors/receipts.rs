use std::iter;
use std::ops::Range;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_server::ports::principal::{Session, SessionId};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use crate::{Answered, Sent, Served, probe_in_memory};

// One captured intent that scores every day of these years, whose receipt says of each what it wrote.
fn capture(n: usize, years: Range<usize>) -> String {
    let stamp = format!("1000:{n}:r_aaaaaaaaaaaa");
    let months = years.flat_map(|year| (1..=12).map(move |month| format!("{year}-{month:02}")));
    let days = months.flat_map(|month| (1..=28).map(move |day| format!("{month}-{day:02}")));
    let deltas = days.map(|day| {
        format!(
            r#"{{"t":"day","id":"{day}","life":["alive","{stamp}"],"f":{{"score":[5,"{stamp}"]}}}}"#
        )
    });

    let deltas = deltas.collect::<Vec<String>>().join(",");
    format!(
        r#"{{"replica":"rp_00000000000000000000000000000001","account":"A","ackThrough":0,
            "intents":[{{"n":{n},"scope":"self/probe","gestureId":"gesture-{n}",
                "cmd":{{"name":"probe.capture","args":{{}}}},"d":[{deltas}]}}]}}"#
    )
}

// A pull of the same scope so many times.
fn pages(count: usize) -> String {
    let scopes = iter::repeat_n(r#"{"scope":"self/probe","cursor":null}"#, count);
    format!(
        r#"{{"scopes":[{}]}}"#,
        scopes.collect::<Vec<&str>>().join(",")
    )
}

// The seq of the first page of a pull's answer.
fn seq(answered: &Answered) -> String {
    let page = &answered.body.get("pages").unwrap().as_array().unwrap()[0];
    Canonical::new(page.get("seq").unwrap()).as_str().to_owned()
}

#[tokio::test]
async fn a_push_refused_for_room_after_its_commit_is_answered_by_its_stored_result() {
    let john = AccountId::new("A").unwrap();
    let session = Session::new(
        SessionId::new("phone"),
        john,
        EpochMs::new(2_000_000).unwrap(),
    );
    let credentials = MemoryCredentials::new(Arc::new(MemoryClock::new(EpochMs::ZERO)));
    let credentials = credentials.with_session("John-Doe", session);
    let served = Served::http1(probe_in_memory(credentials), "Epoch one").await;

    let lines: Vec<(&str, &[u8])> =
        vec![("Authorization", b"Bearer John-Doe"), ("Sync-Schema", b"6")];
    let filling = capture(1, 1000..1040);
    let filled = Sent::post("/v1/sync/push", lines.clone(), filling.as_bytes());
    assert_eq!(served.ask_http1(&filled).await.status, 200);

    let every_page = pages(64);
    let large = Sent::post("/v1/sync/pull", lines.clone(), every_page.as_bytes());
    let mut unread = TcpStream::connect(served.address).await.unwrap();
    unread.write_all(&large.http1()).await.unwrap();
    unread.readable().await.unwrap();

    let captured = capture(2, 2000..2046);
    let push = Sent::post("/v1/sync/push", lines.clone(), captured.as_bytes());
    let refused = served.ask_http1(&push).await;
    assert_eq!(
        (refused.status, refused.body.get("error").unwrap().as_str()),
        (503, Some("unavailable"))
    );

    drop(unread);
    let one_page = pages(1);
    let pull = Sent::post("/v1/sync/pull", lines, one_page.as_bytes());
    let committed = seq(&served.ask_http1(&pull).await);
    let answered = served.ask_http1(&push).await;
    let after = seq(&served.ask_http1(&pull).await);

    let result = &answered.body.get("results").unwrap().as_array().unwrap()[0];
    let kit = result.get("detail").unwrap().get("windmillKit").unwrap();
    let written = &kit.get("effects").unwrap().as_array().unwrap()[0];
    assert_eq!([answered.served(), committed, after], ["200 A", "2", "2"]);
    assert_eq!(
        written.get("rows").unwrap().as_array().unwrap().len(),
        46 * 12 * 28
    );
}

use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};
use service_shell::line::Line;
use sqlx::{Connection, PgConnection};
use tokio::time::{advance, pause, resume, sleep, timeout};

use crate::support::{Served, with_gym};

// The first reader is held inside its read by a lock on the table of links.
#[tokio::test]
async fn a_reader_waits_until_the_read_before_it_ends_or_its_patience_does_while_the_phone_is_served()
 {
    with_gym("shared_reads", async |gym| {
        let link = json!({"id": "log-link-1", "mode": "live", "scope": "all"});
        let (_, link) = gym.ask(Method::POST, "/log-shares", "john-session", link).await;
        let path = format!("/shared-logs/{}", link["token"].as_str().unwrap());
        let read = || {
            let asked = gym.request(Method::GET, &path);
            tokio::spawn(async move { asked.send().await.unwrap().status().as_u16() })
        };
        let served_beside = async || {
            let hello = gym.request(Method::GET, "/sync/hello").header("sync-schema", "17");
            let hello = hello.bearer_auth("john-session").send().await.unwrap();
            let health = gym.ask_internal(Method::GET, "/health").await;
            [hello.status().as_u16(), health.0]
        };
        let mut database = PgConnection::connect(gym.database_url()).await.unwrap();

        let mut held = database.begin().await.unwrap();
        sqlx::query("lock table gym.log_shares in access exclusive mode")
            .execute(&mut *held)
            .await
            .unwrap();
        let first = read();
        assert!(until_held(&mut held, "log_shares", 1, Duration::from_secs(30)).await);

        let second = read();
        let beside_the_second = served_beside().await;
        let second_began = until_held(&mut held, "log_shares", 2, Duration::from_millis(500)).await;

        // The wait alone is skipped: everything else here is answered by real sockets and a real database.
        pause();
        advance(Line::PATIENCE).await;
        resume();
        let second = second.await.unwrap();

        // The first hangs up, but its read is not over, so the third still waits for it.
        first.abort();
        first.await.unwrap_err();
        let third = read();
        let beside_the_third = served_beside().await;
        let third_began = until_held(&mut held, "log_shares", 2, Duration::from_millis(500)).await;
        held.rollback().await.unwrap();

        assert_eq!((beside_the_second, second_began), ([200, 200], false));
        assert_eq!(second, 503);
        assert_eq!((beside_the_third, third_began), ([200, 200], false));
        assert_eq!(third.await.unwrap(), 200);
    })
    .await;
}

// The link's reader is held inside its read of the log by a lock on the table of sets.
#[tokio::test]
async fn an_agent_waits_with_nothing_begun_until_a_link_has_read_the_log_and_is_told_to_ask_again()
{
    with_gym("one_log", async |gym| {
        let link = json!({"id": "log-link-1", "mode": "live", "scope": "all"});
        let (_, link) = gym.ask(Method::POST, "/log-shares", "john-session", link).await;
        let path = format!("/shared-logs/{}", link["token"].as_str().unwrap());
        let mut database = PgConnection::connect(gym.database_url()).await.unwrap();

        let mut held = database.begin().await.unwrap();
        sqlx::query("lock table gym.sets in access exclusive mode")
            .execute(&mut *held)
            .await
            .unwrap();
        let link_read = tokio::spawn(gym.request(Method::GET, &path).send());
        assert!(until_held(&mut held, "sets", 1, Duration::from_secs(30)).await);

        let beside_it = async {
            let notes = gym.call_tool("gym_list_notes", json!({})).await;
            let has_begun = until_held(&mut held, "sets", 2, Duration::from_millis(500)).await;

            // The wait alone is skipped: everything else here is answered by real sockets and a real database.
            pause();
            advance(Line::PATIENCE).await;
            resume();
            (notes, has_begun)
        };
        let statistics = gym.call_tool("gym_get_stats", json!({}));
        let (told, (notes, has_begun)) = tokio::join!(statistics, beside_it);
        held.rollback().await.unwrap();
        let link_read = link_read.await.unwrap().unwrap().status().as_u16();
        let once_read = gym.call_tool("gym_get_stats", json!({})).await;

        assert_eq!((notes, has_begun), (json!({"notes": []}), false));
        assert_eq!(
            told["result"],
            json!({"isError": true, "content": [{"type": "text", "text":
                "gym_get_stats: the log could not answer just now. Send the same call again with the same ids: \
                 what it has already written is not written twice."}]})
        );
        assert_eq!((link_read, &once_read["weeks"]), (200, &json!([])));
    })
    .await;
}

// One frozen workout with a name so long that two answers with it fill the room.
#[tokio::test]
async fn an_answer_nobody_reads_fills_its_address_s_part_of_the_room_and_leaves_the_rest() {
    with_gym("unread_answers", async |gym| {
        gym.set_clock(30);
        let import = json!({"id": "workout-1", "startedAt": Served::at(0), "finishedAt": Served::at(10), "sets": [
            {"id": "set-0001", "exerciseId": "back-squat", "weightKg": 100, "reps": 5,
                "completedAt": Served::at(5)}]});
        gym.call_tool("gym_import_session", import).await;
        let link = json!({"id": "log-link-1", "mode": "snapshot", "scope": "all"});
        let (_, link) = gym.ask(Method::POST, "/log-shares", "john-session", link).await;
        let mut database = PgConnection::connect(gym.database_url()).await.unwrap();
        sqlx::query(
            "update gym.log_share_sessions
             set workout = jsonb_set(workout, '{name}', to_jsonb(repeat('x', 8000000)))",
        )
        .execute(&mut database)
        .await
        .unwrap();

        // The answer is made once its head is here, and its body waits in the service until it is read.
        let path = format!("/shared-logs/{}", link["token"].as_str().unwrap());
        let ask = async |address: &str| {
            let asked = gym.request(Method::GET, &path).header("cf-connecting-ip", address);
            asked.send().await.unwrap()
        };
        let unread = ask("192.0.2.10").await;
        let its_address = ask("192.0.2.10").await;
        let another = ask("192.0.2.20").await;
        let past_the_room = ask("192.0.2.30").await;
        let list = gym.ask(Method::GET, "/log-shares", "john-session", Value::Null).await;

        let statuses =
            [&unread, &its_address, &another, &past_the_room].map(|answer| answer.status().as_u16());
        let refused: Value = its_address.json().await.unwrap();
        let read = unread.bytes().await.unwrap().len();
        let once_read = ask("192.0.2.10").await.status().as_u16();

        assert_eq!(statuses, [200, 503, 200, 503]);
        assert_eq!(
            refused,
            json!({"code": "busy", "error": "the gym service is busy for now: send the request again shortly"})
        );
        assert_eq!(list.0, 200);
        assert!(read > 8_000_000, "{read}");
        assert_eq!(once_read, 200);
    })
    .await;
}

// Whether as many reads come to wait for a table of gym's in that time.
async fn until_held(
    database: &mut PgConnection,
    table: &str,
    reads: i64,
    patience: Duration,
) -> bool {
    let waiting = "select count(*) from pg_locks join pg_class on pg_class.oid = relation
        where relnamespace = 'gym'::regnamespace and relname = $1 and not granted";
    let polling = async {
        loop {
            let waiting = sqlx::query_scalar(waiting).bind(table).fetch_one(&mut *database).await;
            let waiting: i64 = waiting.unwrap();
            if waiting >= reads {
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };

    timeout(patience, polling).await.is_ok()
}

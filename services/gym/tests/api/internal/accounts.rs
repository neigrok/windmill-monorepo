use reqwest::Method;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, PgConnection};

use crate::support::{Served, with_gym};

#[tokio::test]
async fn an_account_erased_leaves_no_row_in_any_table_of_gym() {
    with_gym("erased", async |gym| {
        gym.set_clock(30);
        let import = json!({"id": "workout-1", "startedAt": Served::at(0), "finishedAt": Served::at(10), "sets": [
            {"id": "set-0001", "exerciseId": "back-squat", "weightKg": 100, "reps": 5,
                "completedAt": Served::at(5)}]});
        gym.call_tool("gym_import_session", import).await;
        gym.ask(Method::POST, "/sessions/workout-1/share", "john-session", Value::Null).await;
        let link = json!({"id": "log-link-1", "mode": "snapshot", "scope": "all"});
        gym.ask(Method::POST, "/log-shares", "john-session", link).await;
        let mut database = PgConnection::connect(gym.database_url()).await.unwrap();

        let health = gym.ask_internal(Method::GET, "/health").await;
        let before = counted(&mut database).await;
        let erased = gym.ask_internal(Method::DELETE, "/internal/accounts/john-doe").await;
        let after = counted(&mut database).await;

        assert_eq!(health, (200, json!({"status": "ready"})));
        assert_eq!(erased, (204, Value::Null));
        assert_eq!(
            before,
            "log_share_sessions 1, log_shares 1, receipts 2, session_shares 1, sessions 1, sets 1"
        );
        assert_eq!(
            after,
            "log_share_sessions 0, log_shares 0, receipts 0, session_shares 0, sessions 0, sets 0"
        );
    })
    .await;
}

// Every table that holds an account's rows, with how many.
async fn counted(database: &mut PgConnection) -> String {
    let tables: Vec<String> = sqlx::query_scalar(
        "select table_name::text from information_schema.tables
         where table_schema = 'gym' and table_name <> 'migrations' order by 1",
    )
    .fetch_all(&mut *database)
    .await
    .unwrap();

    let mut counted = Vec::new();
    for table in tables {
        let count = AssertSqlSafe(format!("select count(*) from gym.{table}"));
        let count: i64 = sqlx::query_scalar(count).fetch_one(&mut *database).await.unwrap();
        counted.push(format!("{table} {count}"));
    }
    counted.join(", ")
}

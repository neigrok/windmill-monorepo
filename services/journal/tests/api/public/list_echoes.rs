use reqwest::Method;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use sync_core::clock::EpochMs;
use tokio::task::JoinSet;

use crate::played_services::PlayedServices;
use crate::support::{Served, answered, clock, with_database};

// The tables whose rows hold the text, as it is written or as its bytes.
async fn tables_holding(database_url: &str, text: &str) -> Vec<String> {
    let mut connection = PgConnection::connect(database_url).await.unwrap();
    let tables: Vec<String> = sqlx::query_scalar(
        "select format('%I.%I', nspname, relname) from pg_class
         join pg_namespace on pg_namespace.oid = relnamespace
         where relkind in ('r', 'p') and nspname not in ('pg_catalog', 'information_schema')
         order by 1",
    )
    .fetch_all(&mut connection)
    .await
    .unwrap();

    let mut holding = Vec::new();
    for table in tables {
        let is_held: bool = sqlx::query_scalar(AssertSqlSafe(format!(
            "select exists (select from {table} as held
               where held::text like '%' || $1 || '%'
                 or held::text like '%' || encode(convert_to($1, 'UTF8'), 'hex') || '%')"
        )))
        .bind(text)
        .fetch_one(&mut connection)
        .await
        .unwrap();

        if is_held {
            holding.push(table);
        }
    }
    connection.close().await.unwrap();
    holding
}

#[tokio::test]
async fn a_pushed_page_gets_its_echoes_until_the_page_they_quote_is_deleted_or_they_are_waved_away()
{
    with_database("list_echoes", async |database_url| {
        let (services, played) = PlayedServices::serve().await;
        let clock = clock();
        let served = Served::new(database_url, &played, &clock).await;
        served.answer_echoes("John", true, 1).await;
        let listed = || answered(served.signed_in("John", Method::GET, "/journal/v1/echoes"));
        let signal = |path: &str| answered(served.signed_in("John", Method::POST, path));

        let january = "marta played the piano. a quokka ran past.";
        let march = "otto baked rye bread. it rained.";
        served.save("John", 1, "2026-01-01", "", january).await;
        served.save("John", 2, "2026-03-01", "", march).await;
        clock.set(EpochMs::new(1_790_812_808_000).unwrap());
        served.explained("2026-01-01", "derived").await;

        let october = "marta sold her piano. otto burned the rye bread.";
        served.save("John", 3, "2026-10-01", "", october).await;
        clock.set(EpochMs::new(1_790_812_816_000).unwrap());
        served.explained("2026-10-01", "derived").await;
        assert_eq!(services.asked(), ["cut 2", "cut 2", "cut 2", "judge 2026-10-01 2"]);

        let piano = json!({"day": "2026-01-01", "text": "marta played the piano.", "source": "typed",
            "isSelf": true, "useful": false, "occurrenceHint": 0});
        let bread = |is_useful: bool| -> Value {
            json!({"day": "2026-03-01", "text": "otto baked rye bread.", "source": "typed",
                "isSelf": true, "useful": is_useful, "occurrenceHint": 0})
        };
        let echoes = |matches: &[Value], written: u32| -> (u16, Value) {
            let pages = match matches {
                [] => json!([]),
                _ => json!([{"day": "2026-10-01", "matches": matches}]),
            };
            (
                200,
                json!({"pages": pages, "pagesWritten": written, "floorWaived": true}),
            )
        };
        assert_eq!(listed().await, echoes(&[bread(false), piano.clone()], 3));

        let signals = [
            signal("/journal/v1/echoes/2026-10-01/2026-03-01/opened").await,
            signal("/journal/v1/echoes/2026-10-01/2026-03-01/useful").await,
        ];
        assert_eq!(signals, [(204, Value::Null), (204, Value::Null)]);
        assert_eq!(listed().await, echoes(&[bread(true), piano], 3));

        served.save("John", 4, "2026-01-01", january, "").await;
        assert_eq!(listed().await, echoes(&[bread(true)], 2));
        assert_eq!(tables_holding(database_url, "played the piano").await, [""; 0]);
        assert_eq!(tables_holding(database_url, "quokka").await, [""; 0]);

        let dismissed = signal("/journal/v1/echoes/2026-10-01/2026-03-01/dismiss").await;
        assert_eq!(dismissed, (204, Value::Null));
        assert_eq!(listed().await, echoes(&[], 2));

        served.stop().await;
    })
    .await;
}

#[tokio::test]
async fn each_account_is_listed_its_own_echoes_between_the_days_it_asks_for() {
    with_database("listed_days", async |database_url| {
        let (_services, played) = PlayedServices::serve().await;
        let clock = clock();
        let served = Served::new(database_url, &played, &clock).await;
        served.answer_echoes("John", true, 1).await;

        served.save("John", 1, "2026-01-01", "", "marta played the piano.").await;
        clock.set(EpochMs::new(1_790_812_808_000).unwrap());
        served.explained("2026-01-01", "derived").await;
        served.save("John", 2, "2026-10-01", "", "marta sold her piano.").await;
        clock.set(EpochMs::new(1_790_812_816_000).unwrap());
        served.explained("2026-10-01", "derived").await;

        let days = |account: &'static str, asked: &'static str| {
            let path = format!("/journal/v1/echoes{asked}");
            let asked = served.signed_in(account, Method::GET, &path);
            async move {
                let (status, body) = answered(asked).await;
                let pages = body["pages"].as_array().unwrap().iter();
                let days: Vec<Value> = pages.map(|page| page["day"].clone()).collect();
                json!([status, days, body["pagesWritten"], body["floorWaived"]])
            }
        };
        assert_eq!(
            days("John", "?from=2026-10-01&to=2026-10-01").await,
            json!([200, ["2026-10-01"], 2, true])
        );
        assert_eq!(
            days("John", "?to=2026-09-30").await,
            json!([200, [], 2, true])
        );
        assert_eq!(days("Jane", "").await, json!([200, [], 0, false]));

        let refused = [
            answered(served.public(Method::GET, "/journal/v1/echoes")).await,
            answered(served.signed_in("John", Method::GET, "/journal/v1/echoes?from=yesterday"))
                .await,
            answered(served.signed_in(
                "John",
                Method::POST,
                "/journal/v1/echoes/2026-10-01/soon/dismiss",
            ))
            .await,
            answered(served.signed_in("John", Method::POST, "/journal/v1/echoes/%ff/dismiss"))
                .await,
            answered(served.public(Method::POST, "/journal/v1/echoes/2026-10-01/dismiss")).await,
        ];
        assert_eq!(
            refused,
            [
                (
                    401,
                    json!({"code": "unauthenticated", "error": "sign in to read your echoes"})
                ),
                (400, json!({"code": "invalid", "error": "bad date"})),
                (400, json!({"code": "invalid", "error": "bad date"})),
                (400, json!({"code": "invalid", "error": "bad date"})),
                (
                    401,
                    json!({"code": "unauthenticated", "error": "sign in to dismiss an echo"})
                ),
            ]
        );

        served.stop().await;
    })
    .await;
}

// A list is held inside its read by a lock on the table of echoes, and the next ones wait behind it.
#[tokio::test]
async fn one_list_is_read_at_a_time_and_whoever_asks_for_no_list_is_served_beside_them() {
    with_database("lists_in_line", async |database_url| {
        let (_services, played) = PlayedServices::serve().await;
        let served = Served::new(database_url, &played, &clock()).await;
        served.answer_echoes("John", true, 1).await;
        let mut database = PgConnection::connect(database_url).await.unwrap();
        let mut held = database.begin().await.unwrap();
        sqlx::query("lock table journal.echoes in access exclusive mode")
            .execute(&mut *held)
            .await
            .unwrap();

        let mut lists = JoinSet::new();
        for account in ["John", "John", "John", "John", "John", "Jane"] {
            lists.spawn(answered(served.signed_in(account, Method::GET, "/journal/v1/echoes")));
        }
        let past_an_accounts_part = lists.join_next().await.unwrap().unwrap();

        let hello = served.signed_in("Jane", Method::GET, "/journal/v1/sync/hello");
        let hello = answered(hello.header("sync-schema", "17")).await.0;
        served.answer_echoes("Jane", false, 1).await;
        let health = answered(served.internal(Method::GET, "/health")).await.0;
        let reading: i64 = sqlx::query_scalar(
            "select count(*) from pg_locks join pg_class on pg_class.oid = relation
             where relname = 'echoes' and not granted",
        )
        .fetch_one(&mut *held)
        .await
        .unwrap();
        held.rollback().await.unwrap();

        let answers = lists.join_all().await;
        let statuses: Vec<u16> = answers.into_iter().map(|(status, _)| status).collect();
        assert_eq!(
            past_an_accounts_part,
            (
                503,
                json!({"code": "busy", "error": "the journal service is busy for now: send the request again shortly"})
            )
        );
        assert_eq!((hello, health, reading), (200, 200, 1));
        assert_eq!(statuses, [200; 5]);

        served.stop().await;
    })
    .await;
}

use std::sync::Arc;

use binding::binding::JournalBinding;
use binding::declarations::JournalType;
use binding::page_codec::PageCodec;
use copy::import::JournalImport;
use copy::pulls::PulledScopes;
use copy::report::CopyReport;
use copy::verification::VerifyCopy;
use sqlx::Executor;
use sync_core::json::Json;
use sync_server::ports::product::TypeTable;

use crate::support::with_databases;

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs JOURNAL_TEST_DATABASE_URL")]
async fn the_service_holds_what_the_cpp_server_answered() {
    with_databases("fixture", async |databases| {
        let mut report = CopyReport::new();

        databases.copy().run(databases.pulls().as_bytes(), &mut report).await.unwrap();

        let expected = r#"{
            "outcome": "committed", "step": "commit", "echoAnswers": 3,
            "scopes": {
                "acct:00000000-0000-4000-8000-00000000000a/journal": {
                    "seq": 8,
                    "pulledDigest": "19f233c8b033ebf706a9759c3dff899e89c311855b689b1bbad54d486364a591",
                    "digest": "893c988b00b124b229a6fb962e5eb81a1ff789f12c103c70e1f9e08ff6c89a62",
                    "records": 5, "pages": 4, "pagesOwedToEchoes": 3, "bodyBytes": 198
                },
                "acct:00000000-0000-4000-8000-00000000000b/journal": {
                    "seq": 1,
                    "pulledDigest": "2cf4653a80a395f96e42d3ac4c866ab197047c973b215bebbed4ac22fd199712",
                    "digest": "5b7769ac4df95367fa1f34550b744be196e3e5ed62fae55ac7d2861ec109647f",
                    "records": 1, "pages": 1, "pagesOwedToEchoes": 1, "bodyBytes": 16
                },
                "acct:00000000-0000-4000-8000-00000000000c/journal": {
                    "seq": 1,
                    "pulledDigest": "795bc7bbc431757a6ac2df8fa9eab22e830d0c4a657f7c8388e6151531607d05",
                    "digest": "ec16f700ecfda28cf70efa74719b7df01da67b9370dbf7a253e6e0f31723221b",
                    "records": 1, "pages": 1, "pagesOwedToEchoes": 1, "bodyBytes": 29
                }
            }
        }"#;
        assert_eq!(
            report.to_json(),
            Json::parse(expected.as_bytes()).unwrap()
        );
        assert_eq!(
            databases.held().await,
            "3 accounts, 3 scopes, 7 rows, 3 answers, 6 echo pages"
        );
        assert_eq!(
            databases.target_lines("select id || ' ' || name from sync.accounts order by id").await,
            [
                "00000000-0000-4000-8000-00000000000a John Doe",
                "00000000-0000-4000-8000-00000000000b Jane Doe",
                "00000000-0000-4000-8000-00000000000c ",
            ]
        );
        assert_eq!(
            databases
                .target_lines(
                    "select concat_ws(' ', right(account, 1), is_on) from journal.echo_accounts order by account"
                )
                .await,
            ["a t", "b f", "d t"]
        );
        assert_eq!(
            databases
                .target_lines(
                    "select concat_ws(' ', right(account, 1), day, source, state, cause, opened_bytes, ready_at - saved_at)
                     from journal.echo_pages order by account, day desc"
                )
                .await,
            [
                "a 2026-01-07 typed derived",
                "a 2026-01-06 spoken due saved 43 8000",
                "a 2026-01-05 typed due saved 68 8000",
                "a 2024-02-29 typed due saved 87 8000",
                "b 2026-01-05 typed due saved 16 8000",
                "c 2026-01-05 typed due saved 29 8000",
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs JOURNAL_TEST_DATABASE_URL")]
async fn a_target_a_copy_filled_is_refused() {
    with_databases("used", async |databases| {
        let pulls = databases.pulls().as_bytes();
        databases.copy().run(pulls, &mut CopyReport::new()).await.unwrap();

        let mut report = CopyReport::new();
        let refused = databases.copy().run(pulls, &mut report).await.unwrap_err();
        report.stop(&refused);

        let expected = r#"{
            "outcome": "stopped", "step": "open", "scopes": {}, "echoAnswers": 0,
            "error": {
                "code": "target-used",
                "text": "the target was opened as the service's before; a copy fills a new database"
            }
        }"#;
        assert_eq!(report.to_json(), Json::parse(expected.as_bytes()).unwrap());
        assert_eq!(
            databases.held().await,
            "3 accounts, 3 scopes, 7 rows, 3 answers, 6 echo pages"
        );
    })
    .await;
}

// Each source is spoiled one way and refused with the target still empty. A pull shows none of the four hidden values.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs JOURNAL_TEST_DATABASE_URL")]
async fn whatever_the_pull_and_the_source_do_not_agree_on_stops_the_copy() {
    with_databases("spoiled", async |databases| {
        let pulls = databases.pulls();

        let edited = pulls.replacen("Slept well.", "Slept badly.", 1);
        assert_eq!(
            databases.refusal(&edited).await,
            "acct:00000000-0000-4000-8000-00000000000a/journal's rows as pulled come to digest \
             600be491cc6d226365c8c2bee87b59c176bee8ce68dab925c3d304b254b67faa, not the \
             19f233c8b033ebf706a9759c3dff899e89c311855b689b1bbad54d486364a591 the C++ server told with \
             them"
        );

        let unnamed: String = pulls.lines().take(2).map(|answer| format!("{answer}\n")).collect();
        assert_eq!(
            databases.refusal(&unnamed).await,
            "the source holds acct:00000000-0000-4000-8000-00000000000c/journal, which was not \
             pulled"
        );

        let cut = pulls.replacen(r#""more":false"#, r#""more":true"#, 1);
        assert_eq!(
            databases.refusal(&cut).await,
            "the pull of acct:00000000-0000-4000-8000-00000000000a/journal ends before its last \
             page"
        );

        let john = "acct:00000000-0000-4000-8000-00000000000a/journal";
        let jane = "acct:00000000-0000-4000-8000-00000000000b/journal";
        let nameless = "acct:00000000-0000-4000-8000-00000000000c/journal";
        databases
            .change_source(
                "insert into journal_page (user_id, day, body)
                 values ('00000000-0000-4000-8000-00000000000a', '2025-01-01', 'Never synced.');
                 update journal_page set body = 'Lunch with Jack.'
                 where user_id = '00000000-0000-4000-8000-00000000000b';
                 update journal_page set mood = 5
                 where user_id = '00000000-0000-4000-8000-00000000000c';
                 insert into sync_spent (scope_key, type, id, born, life_stamp, seq)
                 values ('acct:00000000-0000-4000-8000-00000000000a/journal', 'page', '2025-01-02', null, '1000:0:srv', 3)",
            )
            .await;
        assert_eq!(
            databases.refusal(pulls).await.lines().collect::<Vec<_>>(),
            [
                "the pulls differ from the C++ server's tables in 4 records",
                &format!(r#"{jane} page "2026-01-05": its C++ table holds other values than were pulled"#),
                &format!(r#"{nameless} page "2026-01-05": its C++ table holds other values than were pulled"#),
                &format!(r#"{john} page "2025-01-01": its C++ table holds it, and it was not pulled"#),
                &format!(r#"{john} page "2025-01-02": sync_spent holds it, and no type of journal's has a life"#),
            ]
        );

        databases
            .change_source(
                "update sync_scopes set seq = seq + 1
                 where key = 'acct:00000000-0000-4000-8000-00000000000b/journal'",
            )
            .await;
        assert_eq!(
            databases.refusal(pulls).await,
            "acct:00000000-0000-4000-8000-00000000000b/journal was pulled at seq 1 with digest \
             2cf4653a80a395f96e42d3ac4c866ab197047c973b215bebbed4ac22fd199712, and the source holds it \
             at seq 2 with digest 2cf4653a80a395f96e42d3ac4c866ab197047c973b215bebbed4ac22fd199712"
        );
    })
    .await;
}

// What the copy wrote is changed under it before it is read back, so each check is seen to find what it is for.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs JOURNAL_TEST_DATABASE_URL")]
async fn what_was_written_otherwise_is_named_before_it_commits() {
    with_databases("tampered", async |databases| {
        let binding = JournalBinding::new().unwrap();
        let registry = binding.registry();
        let table = TypeTable::<JournalType>::new("journal", Arc::clone(registry)).unwrap();
        let codec = PageCodec::new(Arc::new(table));

        let pulled = PulledScopes::read(databases.pulls().as_bytes()).unwrap();
        let kept = pulled.without_register("page", "documentStamp");
        let source = databases.source().read().await.unwrap();

        // Every mood lost on the way. The digests are worked out without them, so the library's own audit finds nothing.
        let unrated = kept.without_register("page", "mood");
        let import = JournalImport::new(registry, &codec, &source, &unrated).unwrap();
        let copy = databases.copy();
        copy.open().await.unwrap();
        let mut write = copy.write(&import).await.unwrap();

        let verify = VerifyCopy::new(registry, &source, &kept);
        assert_eq!(verify.audit_digests(&mut write).await.unwrap(), []);

        let changes = [
            "update sync.accounts set name = 'Jack Doe' where name = 'Jane Doe'",
            "delete from sync.rows where id = '\"journalState\"'::bytea",
            "update journal.echo_accounts set is_on = true where not is_on",
            "delete from journal.echo_pages where day = '2024-02-29'",
        ];
        for change in changes {
            write.connection().execute(change).await.unwrap();
        }

        let found = verify.run(&mut write).await.unwrap_err();

        let john = "acct:00000000-0000-4000-8000-00000000000a/journal";
        let jane = "acct:00000000-0000-4000-8000-00000000000b/journal";
        let nameless = "acct:00000000-0000-4000-8000-00000000000c/journal";
        assert_eq!(
            found.to_string().lines().collect::<Vec<_>>(),
            [
                "what was written differs from what was pulled in 14 places",
                &format!("{john}: head-digest"),
                &format!("{john}: its head is not written as it was pulled"),
                &format!("{jane}: its head is not written as it was pulled"),
                &format!("{nameless}: its head is not written as it was pulled"),
                &format!(r#"{john} journalState "journalState": is not written as it was pulled"#),
                &format!(r#"{john} page "2024-02-29": is not written as it was pulled"#),
                &format!(r#"{john} page "2026-01-05": is not written as it was pulled"#),
                &format!(r#"{john} page "2026-01-06": is not written as it was pulled"#),
                &format!(r#"{john} page "2026-01-07": is not written as it was pulled"#),
                &format!(r#"{jane} page "2026-01-05": is not written as it was pulled"#),
                &format!(r#"{nameless} page "2026-01-05": is not written as it was pulled"#),
                "account 00000000-0000-4000-8000-00000000000b: is not written as the source holds it",
                "account 00000000-0000-4000-8000-00000000000b: its answer about Echoes is not written as it was given",
                &format!(r#"{john} page "2024-02-29": Echoes does not know it as it was pulled"#),
            ]
        );
    })
    .await;
}

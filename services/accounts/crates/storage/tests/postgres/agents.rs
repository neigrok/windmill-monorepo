use domain::account::Close;
use domain::agent_client::{AgentClient, ClientId, ClientName};
use domain::agent_key::{AgentKey, AgentKeyId, KeyName};
use domain::batch::Batch;
use domain::caller::SignedIn;
use domain::clock::EpochMillis;
use domain::connection::{Connection, ConnectionId, IssuedTokens, TokenPair};
use domain::consent::{Challenge, Consent, ConsentTerms};
use domain::secrets::{Digest, Token};
use domain::tool_scope::{McpResource, ToolScope};
use uuid::Uuid;

use crate::support::{arrival, moved, signed_in, with_accounts};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn an_agent_is_let_in_renewed_and_ended_once_whatever_comes_at_the_same_moment() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let mcp = McpResource::new("https://windmill.example/mcp".to_owned());
        let (account, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();
        let session = database.sessions().find_by_account(account.id()).await.unwrap().remove(0);
        let account = database.accounts().find(account.id()).await.unwrap().unwrap();
        let john = SignedIn::new(session, account, now).unwrap();

        let redirects = [
            "https://app.example/cb".to_owned(),
            "http://[::1]/a,\"b\"".to_owned(),
        ];
        let id = ClientId::parse("claude").unwrap();
        let client = AgentClient::new(id.clone(), &redirects, ClientName::new("Claude")).unwrap();
        let mut registering = Batch::new();
        registering.save_client(client.clone());
        database.commit(&registering, now).await.unwrap();
        assert_eq!(
            database.agent_clients().find(&id).await.unwrap(),
            Some(client.clone())
        );
        assert_eq!(
            database
                .agent_clients()
                .count_unapproved(now.before(AgentClient::UNAPPROVED_WINDOW))
                .await,
            Ok(1)
        );

        // One yes, brought twice at once.
        let terms = ConsentTerms {
            client: id.clone(),
            redirect: client.redirects()[0].clone(),
            challenge: Challenge::new("a verifier"),
            scope: ToolScope::stored("gym:read"),
        };
        let consent = Consent::new(Digest::new("code"), terms, &john, &mcp, now);
        let mut deciding = Batch::new();
        deciding.save_consent(consent.clone());
        database.commit(&deciding, now).await.unwrap();
        assert_eq!(
            database.consents().find(&Digest::new("code")).await,
            Ok(Some(consent.clone()))
        );

        let exchange = |id: u128, access: &str, refresh: &str| {
            let agent =
                Connection::new(ConnectionId::new(Uuid::from_u128(id)), &consent, None, now);
            let issued = IssuedTokens {
                access: Token::new(access.to_owned()),
                refresh: Token::new(refresh.to_owned()),
                scope: consent.scope().clone(),
            };
            let mut batch = Batch::new();
            batch.spend_consent(consent.clone());
            batch.save_tokens(TokenPair::new(&issued, &agent, mcp.uri(), now));
            batch.begin_connection(agent);
            batch
        };
        database.commit(&exchange(1, "access 1", "refresh 1"), now).await.unwrap();
        assert_eq!(
            database.commit(&exchange(2, "access 2", "refresh 2"), now).await,
            moved("oauth_codes")
        );

        // One refresh token, brought twice at once.
        let agent = database.connections().find(john.account().id(), &id).await.unwrap().unwrap();
        let pair = database.token_pairs().find_by_refresh(&Digest::new("refresh 1")).await;
        let pair = pair.unwrap().unwrap();
        let renew = |access: &str, refresh: &str| {
            let issued = IssuedTokens {
                access: Token::new(access.to_owned()),
                refresh: Token::new(refresh.to_owned()),
                scope: consent.scope().clone(),
            };
            let mut batch = Batch::new();
            batch.save_connection(agent.clone());
            batch.save_tokens(pair.clone().spent(now));
            batch.save_tokens(TokenPair::new(&issued, &agent, mcp.uri(), now));
            batch
        };
        database.commit(&renew("access 3", "refresh 3"), now).await.unwrap();
        assert_eq!(
            database.commit(&renew("access 4", "refresh 4"), now).await,
            moved("oauth_grants")
        );

        // An end takes every token, and one read before the last renewal is judged again.
        let mut ending = Batch::new();
        ending.end_connection(agent);
        assert_eq!(database.commit(&ending, now).await, moved("oauth_grants"));
        let agent = database.connections().find(john.account().id(), &id).await.unwrap().unwrap();
        let mut ending = Batch::new();
        ending.end_connection(agent);
        database.commit(&ending, now).await.unwrap();
        let ended = database.connections().find(john.account().id(), &id).await.unwrap().unwrap();
        let tokens: i64 = sqlx::query_scalar("select count(*) from oauth_tokens")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!((ended.is_ended(), tokens), (true, 0));
        assert_eq!(
            database.connections().find_by_account(john.account().id()).await,
            Ok(vec![])
        );

        // Let in again, it is a new connection in the ended one's row.
        let again = ConnectionId::new(Uuid::from_u128(3));
        let mut returning = Batch::new();
        returning.begin_connection(Connection::new(again, &consent, Some(&ended), now));
        database.commit(&returning, now).await.unwrap();
        let standing = database.connections().find_by_account(john.account().id()).await.unwrap();
        assert_eq!(
            standing.iter().map(Connection::id).collect::<Vec<_>>(),
            [again]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ACCOUNTS_TEST_DATABASE_URL")]
async fn a_key_is_read_back_whole_and_ended_once_and_none_is_made_for_an_account_that_closes() {
    with_accounts(async |database, mut connection| {
        let now = EpochMillis::new(1_800_000_000_000);
        let (account, batch) = signed_in(arrival("john-phone", None), None, now);
        database.commit(&batch, now).await.unwrap();
        let account = database.accounts().find(account.id()).await.unwrap().unwrap();

        let key = |id: u128, secret: &str| {
            let id = AgentKeyId::new(Uuid::from_u128(id));
            AgentKey::new(id, Digest::new(secret), account.id(), KeyName::new("Laptop"), now)
        };
        let mut minting = Batch::new();
        minting.save_key(key(1, "first key"));
        database.commit(&minting, now).await.unwrap();
        let stored = database.agent_keys().find(key(1, "first key").id()).await.unwrap().unwrap();
        assert_eq!(
            (stored.digest(), stored.name().as_str(), stored.scope(), stored.created_at(), stored.last_used_at()),
            (&Digest::new("first key"), "Laptop", &ToolScope::every(), now, None)
        );

        let mut ending = Batch::new();
        ending.end_key(stored);
        database.commit(&ending, now).await.unwrap();
        assert_eq!(database.commit(&ending, now).await, moved("mcp_keys"));
        assert_eq!(database.agent_keys().find_by_account(account.id()).await, Ok(vec![]));

        let mut closing = Batch::new();
        closing.save_account(account.clone().closed(Close::new(now)));
        let mut crossing = Batch::new();
        crossing.save_account(account.clone());
        crossing.save_key(key(2, "second key"));
        database.commit(&closing, now).await.unwrap();
        assert_eq!(database.commit(&crossing, now).await, moved("users"));

        let counts: (i64, i64) = sqlx::query_as(
            "select (select count(*) from mcp_keys),
                    (select count(*) from owed_service_calls where kind = 'revoke-credential' and target = $1)",
        )
        .bind(Uuid::from_u128(1).to_string())
        .fetch_one(&mut connection)
        .await
        .unwrap();
        assert_eq!(counts, (1, 3));
    })
    .await;
}

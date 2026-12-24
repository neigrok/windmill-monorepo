use std::sync::Arc;

use axum::Router;
use reqwest::Method;
use service_shell::clock::WallClock;
use service_shell::host::Host;
use service_shell::product::Product;
use service_shell::settings::Settings;
use sync_probe::binding::ProbeBinding;
use sync_probe::postgres::MIGRATOR;

use crate::support::{Served, answered, deployment, serve_platform, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SERVICE_TEST_DATABASE_URL")]
async fn a_product_with_no_mcp_answers_none_on_either_listener() {
    with_database("orchard", async |database_url| {
        let orchard = Product::new("orchard", 9100, 9101);
        let platform_url = serve_platform().await;
        let settings =
            Settings::new(orchard, &deployment(orchard, database_url, &platform_url)).unwrap();
        let binding = ProbeBinding::new().unwrap().into_binding();

        let host = Host::start(&settings, Arc::new(WallClock), binding, &MIGRATOR).await.unwrap();
        let agents = host.agent_turns().map(|_| ()).map_err(|refused| refused.to_string());
        let served = Served::new(host.listen(Router::new(), Router::new()).await.unwrap());

        let hello = served.public(Method::GET, "/orchard/v1/sync/hello").header("sync-schema", "6");
        let answers = [
            answered(hello).await.0,
            answered(served.public(Method::POST, "/orchard/mcp")).await.0,
            answered(served.internal(Method::POST, "/mcp").bearer_auth("johns-key")).await.0,
        ];

        served.stop().await.unwrap();
        assert_eq!(answers, [200, 404, 404]);
        assert_eq!(
            agents,
            Err(
                "the orchard service keeps no room for agents: a product that serves them says so by `with_agents`"
                    .to_owned()
            )
        );
    })
    .await;
}

// Nothing listens on port 1, and time that stands still passes the wait for a connection at once.
#[tokio::test(start_paused = true)]
async fn a_start_with_no_database_says_so_and_names_no_migration() {
    let orchard = Product::new("orchard", 9100, 9101);
    let variables = deployment(
        orchard,
        "postgresql://127.0.0.1:1/orchard",
        "http://127.0.0.1:1",
    );
    let settings = Settings::new(orchard, &variables).unwrap();
    let binding = ProbeBinding::new().unwrap().into_binding();

    let started = Host::start(&settings, Arc::new(WallClock), binding, &MIGRATOR).await;

    assert_eq!(
        started.err().map(|error| error.to_string()).as_deref(),
        Some(
            "the database gave no connection to start with: postgres: pool timed out while waiting for an open \
             connection"
        )
    );
}

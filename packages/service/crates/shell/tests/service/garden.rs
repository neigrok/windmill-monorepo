use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::future::BoxFuture;
use reqwest::Method;
use serde_json::{Value, json};
use service_mcp::arguments::Arguments;
use service_mcp::tools::{
    Caller, Catalogue, CatalogueError, DeclaredTool, Effect, ServerCard, ToolAnswer, ToolRefusal,
    Tools,
};
use service_shell::clock::WallClock;
use service_shell::failure::Failure;
use service_shell::host::{Host, HostCredentials};
use service_shell::internal::doors::InternalDoor;
use service_shell::product::Product;
use service_shell::public::app_admission::AppAdmission;
use service_shell::public::rest::RestRoute;
use service_shell::running::{Running, Worker};
use service_shell::settings::{McpConfig, Settings, Variables};
use sync_probe::binding::ProbeBinding;
use sync_probe::postgres::MIGRATOR;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::support::{Served, answered, deployment, serve_platform, with_database};

fn garden() -> Product {
    Product::new("garden", 9000, 9001).with_agents()
}

// The garden's tools, one to read by and one to write by.
#[derive(Clone, Copy)]
enum GardenTool {
    ListBeds,
    PlantBed,
}

struct GardenTools;

impl Tools for GardenTools {
    type Tool = GardenTool;

    fn catalogue(&self) -> Result<Catalogue<GardenTool>, CatalogueError> {
        let card = ServerCard::new("windmill-garden", "1.0.0", "List the beds, then plant one.");
        let declared = |tool, name, grant, public_name: &str| {
            let entry = json!({"name": public_name, "inputSchema": {"type": "object"}});
            DeclaredTool::new(tool, name, grant, entry)
        };
        let tools = vec![
            declared(
                GardenTool::ListBeds,
                "list_beds",
                "garden:read",
                "garden_list_beds",
            ),
            declared(
                GardenTool::PlantBed,
                "plant_bed",
                "garden:write",
                "garden_plant_bed",
            ),
        ];

        Catalogue::new(card, vec!["garden:read", "garden:write"], tools, vec![])
    }

    async fn call(
        &self,
        tool: GardenTool,
        _arguments: &Arguments<'_>,
        caller: &Caller,
    ) -> Result<ToolAnswer, ToolRefusal> {
        let gardener = caller.account().as_str();
        let agent = caller.agent().as_str();
        let (answer, effect, name) = match tool {
            GardenTool::ListBeds => (
                json!({"beds": ["Roses"], "of": gardener, "through": agent}),
                Effect::Read,
                "garden_list_beds",
            ),
            GardenTool::PlantBed => (
                json!({"planted": true, "of": gardener, "through": agent}),
                Effect::Change {
                    shown_by: "list_beds",
                },
                "garden_plant_bed",
            ),
        };

        ToolAnswer::new(answer, effect).map_err(|refusal| refusal.named(name))
    }
}

// Tells whoever watches how many times it has watered; once it is stopped it tells no one any more.
struct WateringWorker {
    watered: watch::Sender<usize>,
}

impl Worker for WateringWorker {
    fn name(&self) -> &'static str {
        "watering"
    }

    fn rest(&self) -> Duration {
        Duration::from_secs(2)
    }

    fn pass<'a>(&'a mut self, _: &'a CancellationToken) -> BoxFuture<'a, Duration> {
        Box::pin(async {
            self.watered.send_modify(|times| *times += 1);
            Duration::from_millis(10)
        })
    }
}

// `GET /garden/v1/beds`: whose beds they are, by the app's own admission.
async fn beds(
    State(admission): State<Arc<AppAdmission<HostCredentials>>>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let admitted = admission.admit(&headers).await.map_err(Failure::from);
    let told = admitted.map(|admitted| match admitted {
        Some(admitted) => admitted.account().as_str().to_owned().into_response(),
        None => "anyone".into_response(),
    });

    RestRoute::new(garden(), "beds").answer(began, told)
}

async fn started(variables: &Variables, watered: watch::Sender<usize>) -> Running {
    let settings = Settings::new(garden(), variables).unwrap();
    let mcp = McpConfig::new(variables).unwrap();
    let binding = ProbeBinding::new().unwrap().into_binding();

    let host = Host::start(&settings, Arc::new(WallClock), binding, &MIGRATOR).await.unwrap();
    let public = Router::new()
        .route("/garden/v1/beds", get(beds))
        .with_state(Arc::new(host.app_admission()));
    let planted = async || {
        let door = InternalDoor::new(garden(), "plant_seedlings");
        door.answer(
            Instant::now(),
            Ok::<_, Failure>(StatusCode::CREATED.into_response()),
        )
    };
    let internal = Router::new().route("/internal/seedlings", post(planted));

    host.with_mcp(&mcp, GardenTools)
        .unwrap()
        .with_worker(WateringWorker { watered })
        .listen(public, internal)
        .await
        .unwrap()
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SERVICE_TEST_DATABASE_URL")]
async fn a_second_product_is_served_whole_under_its_own_name() {
    with_database("garden", async |database_url| {
        let platform_url = serve_platform().await;
        let (watered, mut watering) = watch::channel(0);
        let variables = deployment(garden(), database_url, &platform_url);
        let served = Served::new(started(&variables, watered).await);

        let hello = |token: Option<&str>| {
            let asked =
                served.public(Method::GET, "/garden/v1/sync/hello").header("sync-schema", "6");
            match token {
                Some(token) => asked.bearer_auth(token),
                None => asked,
            }
        };
        let (signed_in_status, signed_in) = answered(hello(Some("johns-session"))).await;
        let (anonymous_status, anonymous) = answered(hello(None)).await;
        assert_eq!(
            [
                (signed_in_status, &signed_in["as"]),
                (anonymous_status, &anonymous["as"])
            ],
            [(200, &json!("john-doe")), (200, &Value::Null)]
        );

        let own_route = served.public(Method::GET, "/garden/v1/beds").bearer_auth("johns-session");
        let own_route = own_route.send().await.unwrap().text().await.unwrap();
        assert_eq!(own_route, "john-doe");

        let metadata = "/.well-known/oauth-protected-resource/garden/mcp";
        assert_eq!(
            answered(served.public(Method::GET, metadata)).await,
            (
                200,
                json!({
                    "resource": "https://api.windmill.works/garden/mcp",
                    "authorization_servers": ["https://api.windmill.works"],
                    "bearer_methods_supported": ["header"],
                    "scopes_supported": ["garden:read", "garden:write"],
                })
            )
        );

        let secret = "Big internal secret";
        let named = json!({"name": "John Doe", "order": 1});
        let internal = [
            answered(served.internal(Method::GET, "/health")).await.0,
            answered(served.internal(Method::POST, "/internal/seedlings")).await.0,
            answered(served.internal(Method::POST, "/internal/seedlings").bearer_auth(secret))
                .await
                .0,
            answered(
                served
                    .internal(Method::PUT, "/internal/accounts/john-doe")
                    .bearer_auth(secret)
                    .json(&named),
            )
            .await
            .0,
            answered(
                served.internal(Method::DELETE, "/internal/accounts/john-doe").bearer_auth(secret),
            )
            .await
            .0,
            answered(
                served
                    .internal(Method::POST, "/internal/credentials/s-john/revoke")
                    .bearer_auth(secret),
            )
            .await
            .0,
        ];
        assert_eq!(internal, [200, 401, 201, 204, 204, 204]);

        let too_long = served
            .internal(Method::PUT, "/internal/accounts/john-doe")
            .bearer_auth(secret)
            .body(" ".repeat(2 * 1024 * 1024 + 1));
        assert_eq!(
            answered(too_long).await,
            (
                413,
                json!({"code": "bad-body", "error": "the body is longer than 2097152 bytes"})
            )
        );

        watering.wait_for(|times| *times >= 3).await.unwrap();
        served.stop().await.unwrap();
        assert!(watering.has_changed().is_err(), "the worker is still held");
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs SERVICE_TEST_DATABASE_URL")]
async fn a_second_products_agent_calls_the_tools_its_grants_open() {
    with_database("garden_mcp", async |database_url| {
        let platform_url = serve_platform().await;
        let (watered, _watering) = watch::channel(0);
        let variables = deployment(garden(), database_url, &platform_url);
        let served = Served::new(started(&variables, watered).await);

        let unnamed = served.public(Method::POST, "/garden/mcp").body("{}").send().await.unwrap();
        assert_eq!(
            (unnamed.status().as_u16(), unnamed.headers()["www-authenticate"].to_str().unwrap()),
            (
                401,
                "Bearer resource_metadata=\"https://api.windmill.works/.well-known/oauth-protected-resource/garden/mcp\""
            )
        );

        let post = |message: Value| {
            served.public(Method::POST, "/garden/mcp").bearer_auth("johns-key").json(&message)
        };
        let initialize = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}});
        let opened = post(initialize).send().await.unwrap();
        let session = opened.headers()["mcp-session-id"].to_str().unwrap().to_owned();

        let call = |tool: &str| {
            let message = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": {}}});
            post(message).header("mcp-session-id", &session)
        };
        let listed = answered(call("garden_list_beds")).await;
        let planted = answered(call("garden_plant_bed")).await;

        let texts = [listed, planted].map(|(status, body)| {
            let result = &body["result"];
            let text = result["content"][0]["text"].as_str().unwrap().to_owned();
            (status, result["isError"].as_bool().unwrap_or_default(), text)
        });
        served.stop().await.unwrap();
        assert_eq!(
            texts,
            [
                (200, false, r#"{"beds":["Roses"],"of":"john-doe","through":"Big laptop"}"#.to_owned()),
                (200, true, "garden_plant_bed: this connection was not granted garden:write, so it cannot run this tool. Reconnect and approve that level.".to_owned()),
            ]
        );
    })
    .await;
}

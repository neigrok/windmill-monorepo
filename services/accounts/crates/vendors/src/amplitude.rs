use std::time::Duration;

use domain::account::AccountId;
use domain::telemetry::{Analytics, Hearing, Platform, ToldEvent};
use reqwest::Client;
use reqwest::redirect::Policy;
use serde::Serialize;
use serde_json::{Map, Value};
use url::Url;
use uuid::Uuid;

pub struct AmplitudeAccess {
    pub base_url: Url,
    pub api_key: String,
}

// Amplitude's HTTP V2 API. An event is dropped there as a duplicate by its `insert_id`.
pub struct Amplitude {
    client: Client,
    access: AmplitudeAccess,
}

impl Amplitude {
    const DEADLINE: Duration = Duration::from_secs(10);

    pub fn new(access: AmplitudeAccess) -> Result<Self, reqwest::Error> {
        let client = Client::builder().timeout(Self::DEADLINE).redirect(Policy::none()).build()?;
        Ok(Self { client, access })
    }
}

impl Analytics for Amplitude {
    async fn tell(&self, events: &[ToldEvent]) -> Hearing {
        let mut url = self.access.base_url.clone();
        url.set_path("/2/httpapi");
        let told = ToldOut {
            api_key: &self.access.api_key,
            options: OptionsOut { min_id_length: 1 },
            events: events.iter().map(EventOut::from).collect(),
        };

        let answer = match self.client.post(url).json(&told).send().await {
            Ok(answer) => answer,
            Err(error) if error.is_connect() => return Hearing::Unanswered("unreachable"),
            Err(error) if error.is_timeout() => return Hearing::Unanswered("timeout"),
            Err(_) => return Hearing::Unanswered("network"),
        };
        match answer.status().as_u16() {
            200..=299 => Hearing::Heard,
            429 => Hearing::Unanswered("rate limited"),
            status @ 400..=499 => Hearing::Refused(status),
            _ => Hearing::Unanswered("failed"),
        }
    }
}

#[derive(Serialize)]
struct ToldOut<'e> {
    api_key: &'e str,
    options: OptionsOut,
    events: Vec<EventOut<'e>>,
}

#[derive(Serialize)]
struct OptionsOut {
    // Without it an id of fewer than five letters is refused.
    min_id_length: u8,
}

#[derive(Serialize)]
struct EventOut<'e> {
    #[serde(skip_serializing_if = "Option::is_none")]
    device_id: Option<&'e str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_id: Option<Uuid>,
    event_type: &'e str,
    time: i64,
    event_properties: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    platform: Option<&'static str>,
    insert_id: &'e str,
}

impl<'e> From<&'e ToldEvent> for EventOut<'e> {
    fn from(event: &'e ToldEvent) -> Self {
        let properties: Map<String, Value> =
            serde_json::from_str(&event.properties).unwrap_or_default();
        let platform = properties.get("platform").and_then(Value::as_str);
        let platform = platform.and_then(Platform::parse).map(|platform| match platform {
            Platform::Android => "Android",
            Platform::Ios => "iOS",
            Platform::Web => "Web",
        });

        Self {
            device_id: event.device.as_deref(),
            user_id: event.account.map(AccountId::uuid),
            event_type: &event.name,
            time: event.happened_at.get(),
            event_properties: properties,
            platform,
            insert_id: &event.id,
        }
    }
}

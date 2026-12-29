use std::time::Duration;

use domain::account::Email;
use domain::mail::{Letter, Postman, Undelivered};
use reqwest::Client;
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use url::Url;

// Whom Resend knows the service as, and the address its mail comes from.
pub struct ResendConfig {
    pub base_url: Url,
    pub key: Option<String>,
    pub from: String,
    // The web app, where a mailed link leads.
    pub app_origin: String,
}

// Mail through Resend, where the words of each kind are kept as a template.
pub struct Resend {
    client: Client,
    config: ResendConfig,
}

impl Resend {
    pub const DEADLINE: Duration = Duration::from_secs(10);

    pub fn new(config: ResendConfig) -> Result<Self, reqwest::Error> {
        let client = Client::builder().timeout(Self::DEADLINE).redirect(Policy::none()).build()?;
        Ok(Self { client, config })
    }

    pub fn template(&self, letter: &Letter) -> Value {
        match letter {
            Letter::Link(link) => {
                let address = format!("{}/#/auth?token={}", self.config.app_origin, link.as_str());
                json!({"id": "magic-link", "variables": {"magic_link": address}})
            }
            Letter::Code(code) => {
                json!({"id": "magic-code", "variables": {"sign_in_code": code.as_str()}})
            }
        }
    }
}

impl Postman for Resend {
    async fn deliver(&self, to: &Email, letter: &Letter) -> Result<(), Undelivered> {
        let Some(key) = &self.config.key else {
            return Err(Undelivered::NoKey);
        };

        let mut address = self.config.base_url.clone();
        address.set_path("/emails");
        let mail = json!({
            "from": self.config.from,
            "to": to.as_str(),
            "template": self.template(letter),
        });
        let sent = self.client.post(address).bearer_auth(key).json(&mail).send().await;

        let Ok(answer) = sent else {
            return Err(Undelivered::Unanswered);
        };
        if !answer.status().is_success() {
            return Err(Undelivered::Refused {
                status: answer.status().as_u16(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::Router;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;
    use domain::secrets::{SignInCode, Token};
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_mail_is_the_template_of_its_letter_and_a_refusal_is_told_by_its_status() {
        let received = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&received);
        let mail_service = Router::new().route(
            "/emails",
            post(async move |headers: HeaderMap, Json(mail): Json<Value>| {
                let key = headers["authorization"].to_str().unwrap().to_owned();
                let mut kept = kept.lock().unwrap();
                kept.push(json!([key, mail]));
                match kept.len() {
                    1 | 2 => StatusCode::OK,
                    _ => StatusCode::UNPROCESSABLE_ENTITY,
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move { axum::serve(listener, mail_service).await });

        let config = |key: Option<&str>| ResendConfig {
            base_url: base_url.clone(),
            key: key.map(str::to_owned),
            from: "Windmill <login@windmill.example>".to_owned(),
            app_origin: "https://windmill.example".to_owned(),
        };
        let resend = Resend::new(config(Some("mail-key"))).unwrap();
        let keyless = Resend::new(config(None)).unwrap();
        let john = Email::parse("john.doe@example.com").unwrap();
        let link = Letter::Link(Token::new("john-link".to_owned()));
        let code = Letter::Code(SignInCode::parse("111111").unwrap());

        let delivered = [
            resend.deliver(&john, &link).await,
            resend.deliver(&john, &code).await,
            resend.deliver(&john, &code).await,
            keyless.deliver(&john, &code).await,
        ];

        assert_eq!(
            delivered,
            [
                Ok(()),
                Ok(()),
                Err(Undelivered::Refused { status: 422 }),
                Err(Undelivered::NoKey)
            ]
        );
        let mail = |template: Value| {
            json!(["Bearer mail-key", {
                "from": "Windmill <login@windmill.example>",
                "to": "john.doe@example.com",
                "template": template,
            }])
        };
        let link = mail(json!({"id": "magic-link", "variables": {
            "magic_link": "https://windmill.example/#/auth?token=john-link"}}));
        let code = mail(json!({"id": "magic-code", "variables": {"sign_in_code": "111111"}}));
        assert_eq!(*received.lock().unwrap(), [link, code.clone(), code]);
    }
}

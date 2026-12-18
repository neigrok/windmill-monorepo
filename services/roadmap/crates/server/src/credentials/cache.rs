use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sha2::{Digest, Sha256};
use sync_core::clock::EpochMs;
use sync_server::errors::CredentialsFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Credentials, Session, SessionToken};

use crate::credentials::credential::{Audience, Credential, CredentialId, CredentialSource};

// Answers by audience and token SHA-256, kept `KEEP`, never past their expiry; credentials and unknowns bounded apart.
pub struct CredentialCache<S> {
    source: S,
    clock: Arc<dyn Clock>,
    answers: Mutex<CachedAnswers>,
}

impl<S: CredentialSource> CredentialCache<S> {
    pub const KEEP: Duration = Duration::from_secs(30);
    pub const MAX_CREDENTIALS: usize = 16_384;
    pub const MAX_UNKNOWNS: usize = 16_384;

    pub fn new(source: S, clock: Arc<dyn Clock>) -> Self {
        let answers = CachedAnswers::new(Self::KEEP, Self::MAX_CREDENTIALS, Self::MAX_UNKNOWNS);

        Self {
            source,
            clock,
            answers: Mutex::new(answers),
        }
    }

    // Drops every kept answer naming the credential; an answer in flight is served to its asker but never kept.
    pub fn revoke(&self, credential: &CredentialId) {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.revoke(credential);
    }
}

impl<S: CredentialSource> CredentialSource for CredentialCache<S> {
    async fn resolve(
        &self,
        token: &SessionToken,
        audience: Audience,
    ) -> Result<Option<Credential>, CredentialsFault> {
        let key = AnswerKey::new(token, audience);
        let asked_at = self.clock.now();

        let revocations = {
            let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(answer) = answers.find(&key, asked_at) {
                return Ok(answer.credential().cloned());
            }
            answers.revocations()
        };

        let resolved = self.source.resolve(token, audience).await?;
        let answered_at = self.clock.now();
        let live = resolved.filter(|credential| credential.is_live(answered_at));

        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.keep(key, live.clone(), answered_at, revocations);
        Ok(live)
    }
}

// The sync doors serve sessions alone: an MCP credential never opens one (engine.md §9.1).
impl<S: CredentialSource> Credentials for CredentialCache<S> {
    async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
        let credential = CredentialSource::resolve(self, token, Audience::App).await?;

        match credential {
            Some(Credential::Session(session)) => Ok(Some(session)),
            Some(Credential::Mcp(_)) | None => Ok(None),
        }
    }
}

// An answer is kept for the audience that asked, under the token's SHA-256 and never the token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct AnswerKey {
    audience: Audience,
    digest: [u8; 32],
}

impl AnswerKey {
    fn new(token: &SessionToken, audience: Audience) -> Self {
        Self {
            audience,
            digest: Sha256::digest(token.as_str().as_bytes()).into(),
        }
    }
}

// Served while the clock stands between when it was kept and when it goes stale, so a clock stepped back finds none.
struct CachedAnswer {
    credential: Option<Credential>,
    number: u64,
    kept_at: EpochMs,
    stale_at: EpochMs,
}

impl CachedAnswer {
    fn new(credential: Option<Credential>, number: u64, now: EpochMs, keep: Duration) -> Self {
        let kept_until = now.after(keep);
        let stale_at = match credential.as_ref().and_then(Credential::expires_at) {
            Some(expires_at) => expires_at.min(kept_until),
            None => kept_until,
        };

        Self {
            credential,
            number,
            kept_at: now,
            stale_at,
        }
    }

    fn credential(&self) -> Option<&Credential> {
        self.credential.as_ref()
    }

    fn number(&self) -> u64 {
        self.number
    }

    fn is_fresh(&self, now: EpochMs) -> bool {
        self.kept_at <= now && now < self.stale_at
    }
}

// Keys in the order their answers were kept, at most `max`; past it the oldest, the first to go stale, goes unsearched.
struct KeptOrder {
    keys: VecDeque<(u64, AnswerKey)>,
    max: usize,
}

impl KeptOrder {
    fn new(max: usize) -> Self {
        Self {
            keys: VecDeque::new(),
            max,
        }
    }

    fn push(&mut self, number: u64, key: AnswerKey) -> Option<(u64, AnswerKey)> {
        self.keys.push_back((number, key));
        if self.keys.len() <= self.max {
            return None;
        }

        self.keys.pop_front()
    }
}

// An answer asked for before a revocation and given after it is served to its asker but not kept.
struct CachedAnswers {
    by_key: HashMap<AnswerKey, CachedAnswer>,
    credentials: KeptOrder,
    unknowns: KeptOrder,
    keep: Duration,
    kept: u64,
    revocations: u64,
}

impl CachedAnswers {
    fn new(keep: Duration, max_credentials: usize, max_unknowns: usize) -> Self {
        Self {
            by_key: HashMap::new(),
            credentials: KeptOrder::new(max_credentials),
            unknowns: KeptOrder::new(max_unknowns),
            keep,
            kept: 0,
            revocations: 0,
        }
    }

    fn find(&self, key: &AnswerKey, now: EpochMs) -> Option<&CachedAnswer> {
        self.by_key.get(key).filter(|answer| answer.is_fresh(now))
    }

    fn revocations(&self) -> u64 {
        self.revocations
    }

    // A key kept again leaves its older place in the order behind; that place pushes out nothing when it goes.
    fn keep(
        &mut self,
        key: AnswerKey,
        credential: Option<Credential>,
        now: EpochMs,
        revocations: u64,
    ) {
        if revocations != self.revocations {
            return;
        }

        self.kept += 1;
        let order = match &credential {
            Some(_) => &mut self.credentials,
            None => &mut self.unknowns,
        };
        let pushed_out = order.push(self.kept, key);

        let answer = CachedAnswer::new(credential, self.kept, now, self.keep);
        self.by_key.insert(key, answer);

        let Some((number, oldest)) = pushed_out else {
            return;
        };
        if self.by_key.get(&oldest).is_some_and(|kept| kept.number() == number) {
            self.by_key.remove(&oldest);
        }
    }

    fn revoke(&mut self, credential: &CredentialId) {
        self.revocations += 1;
        self.by_key
            .retain(|_, answer| !answer.credential().is_some_and(|kept| kept.has_id(credential)));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Json;
    use axum::routing::post;
    use serde_json::{Value, json};
    use sync_core::id::AccountId;
    use sync_memory::clock::MemoryClock;
    use sync_server::envelope::SentCredentials;
    use sync_server::errors::AdapterReport;
    use sync_server::ports::principal::SessionId;
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    use super::*;
    use crate::config::{PlatformConfig, Variables};
    use crate::credentials::credential::{Grant, McpCredential, McpKind};
    use crate::credentials::platform::PlatformCredentials;

    // An MCP credential only to `/roadmap/mcp`; `outage` cannot be asked about, `slow` waits until it is let go.
    struct FakePlatform {
        credentials: BTreeMap<&'static str, Credential>,
        asked: AtomicUsize,
        let_go: Notify,
        slow_asked: Notify,
    }

    impl FakePlatform {
        fn new(credentials: &[(&'static str, Credential)]) -> Self {
            Self {
                credentials: credentials.iter().cloned().collect(),
                asked: AtomicUsize::new(0),
                let_go: Notify::new(),
                slow_asked: Notify::new(),
            }
        }

        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }
    }

    impl CredentialSource for FakePlatform {
        async fn resolve(
            &self,
            token: &SessionToken,
            audience: Audience,
        ) -> Result<Option<Credential>, CredentialsFault> {
            self.asked.fetch_add(1, Ordering::SeqCst);

            if token.as_str() == "outage" {
                let report = AdapterReport::new("platform", "John Doe's platform restarts");
                return Err(CredentialsFault::Transient(report));
            }

            if token.as_str() == "slow" {
                self.slow_asked.notify_one();
                self.let_go.notified().await;
            }

            let credential = self.credentials.get(token.as_str()).cloned();
            match (credential, audience) {
                (Some(Credential::Mcp(_)), Audience::App) => Ok(None),
                (credential, Audience::App | Audience::Mcp) => Ok(credential),
            }
        }
    }

    fn session(id: &str, account: &str, expires_at: u64) -> Credential {
        let account = AccountId::new(account).unwrap();
        let expires_at = EpochMs::new(expires_at).unwrap();

        Credential::Session(Session::new(SessionId::new(id), account, expires_at))
    }

    fn mcp_key(id: &str, account: &str) -> Credential {
        let account = AccountId::new(account).unwrap();
        let key = McpCredential::new(
            McpKind::Key,
            CredentialId::new(id),
            account,
            None,
            vec![Grant::Read],
        );

        Credential::Mcp(key)
    }

    fn ids(resolved: &[Option<Credential>]) -> Vec<Option<&str>> {
        resolved
            .iter()
            .map(|credential| match credential {
                Some(Credential::Session(session)) => Some(session.id().as_str()),
                Some(Credential::Mcp(credential)) => Some(credential.id().as_str()),
                None => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn an_answer_is_kept_for_its_audience_thirty_seconds_and_never_past_its_expiry() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform = FakePlatform::new(&[
            ("john-web", session("s-john-web", "John Doe", 200_000)),
            ("jane-web", session("s-jane-web", "Jane Doe", 110_000)),
            ("john-key", mcp_key("k-john", "John Doe")),
        ]);
        let cache = CredentialCache::new(platform, clock.clone());
        let resolve = async |token: &str, audience: Audience| {
            CredentialSource::resolve(&cache, &SessionToken::new(token), audience).await.unwrap()
        };
        let asked_by_both = async || {
            [
                resolve("john-web", Audience::App).await,
                resolve("jane-web", Audience::App).await,
                resolve("john-key", Audience::App).await,
                resolve("nobody", Audience::App).await,
                resolve("john-web", Audience::Mcp).await,
                resolve("john-key", Audience::Mcp).await,
            ]
        };

        let first = asked_by_both().await;
        clock.set(EpochMs::new(109_999).unwrap());
        let kept = asked_by_both().await;
        let asked_while_kept = cache.source.asked();

        clock.set(EpochMs::new(110_000).unwrap());
        let jane_expired = resolve("jane-web", Audience::App).await;
        clock.set(EpochMs::new(130_000).unwrap());
        let stale = [
            resolve("john-web", Audience::App).await,
            resolve("john-key", Audience::Mcp).await,
        ];

        let answered = [
            Some("s-john-web"),
            Some("s-jane-web"),
            None,
            None,
            Some("s-john-web"),
            Some("k-john"),
        ];
        assert_eq!(ids(&first), answered);
        assert_eq!(ids(&kept), answered);
        assert_eq!(asked_while_kept, 6);
        assert_eq!(jane_expired, None);
        assert_eq!(ids(&stale), [Some("s-john-web"), Some("k-john")]);
        assert_eq!(cache.source.asked(), 9);
    }

    #[tokio::test]
    async fn the_sync_doors_are_served_sessions_alone() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform = FakePlatform::new(&[
            ("john-web", session("s-john-web", "John Doe", 200_000)),
            ("john-key", mcp_key("k-john", "John Doe")),
        ]);
        let cache = CredentialCache::new(platform, clock);

        CredentialSource::resolve(&cache, &SessionToken::new("john-key"), Audience::Mcp)
            .await
            .unwrap();
        let served = [
            Credentials::resolve(&cache, &SessionToken::new("john-web")).await.unwrap(),
            Credentials::resolve(&cache, &SessionToken::new("john-key")).await.unwrap(),
        ];

        let served = served.map(|session| session.map(|session| session.id().as_str().to_string()));
        assert_eq!(served, [Some("s-john-web".to_string()), None]);
        assert_eq!(cache.source.asked(), 3);
    }

    #[tokio::test]
    async fn a_fault_is_never_kept_and_a_clock_stepped_back_finds_nothing_kept() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform =
            FakePlatform::new(&[("john-web", session("s-john-web", "John Doe", 200_000))]);
        let cache = CredentialCache::new(platform, clock.clone());
        let resolve = async |token: &str| {
            CredentialSource::resolve(&cache, &SessionToken::new(token), Audience::App).await
        };

        let outages = [resolve("outage").await, resolve("outage").await];
        resolve("john-web").await.unwrap();
        clock.set(EpochMs::new(90_000).unwrap());
        let stepped_back = resolve("john-web").await.unwrap();

        let outages = outages.map(|outage| outage.err().unwrap().to_string());
        assert_eq!(
            outages,
            ["transient: the sessions did not resolve a token (platform: John Doe's platform restarts)";
                2]
        );
        assert_eq!(ids(&[stepped_back]), [Some("s-john-web")]);
        assert_eq!(cache.source.asked(), 4);
    }

    #[tokio::test]
    async fn a_revocation_drops_its_credentials_answers_and_keeps_none_asked_across_it() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform = FakePlatform::new(&[
            ("john-web", session("s-john-web", "John Doe", 200_000)),
            ("jane-web", session("s-jane-web", "Jane Doe", 200_000)),
            ("john-key", mcp_key("k-john", "John Doe")),
            ("slow", session("s-slow", "John Doe", 200_000)),
        ]);
        let cache = CredentialCache::new(platform, clock);
        let resolve = async |token: &str, audience: Audience| {
            CredentialSource::resolve(&cache, &SessionToken::new(token), audience).await.unwrap()
        };
        let asked_by_both = async || {
            resolve("john-web", Audience::App).await;
            resolve("john-web", Audience::Mcp).await;
            resolve("john-key", Audience::Mcp).await;
            resolve("jane-web", Audience::App).await;
        };

        asked_by_both().await;
        cache.revoke(&CredentialId::new("s-john-web"));
        cache.revoke(&CredentialId::new("k-john"));
        asked_by_both().await;
        let asked_after_revocations = cache.source.asked();

        let across = resolve("slow", Audience::App);
        let revoked = async {
            cache.source.slow_asked.notified().await;
            cache.revoke(&CredentialId::new("s-slow"));
            cache.source.let_go.notify_one();
        };
        let (served_across, ()) = tokio::join!(across, revoked);
        cache.source.let_go.notify_one();
        resolve("slow", Audience::App).await;

        assert_eq!(asked_after_revocations, 7);
        assert_eq!(ids(&[served_across]), [Some("s-slow")]);
        assert_eq!(cache.source.asked(), 9);
    }

    #[tokio::test]
    async fn a_credential_kept_before_a_flood_of_unknown_tokens_outlives_it() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform =
            FakePlatform::new(&[("john-web", session("s-john-web", "John Doe", 200_000))]);
        let cache = CredentialCache::new(platform, clock);
        let resolve = async |token: &str| {
            CredentialSource::resolve(&cache, &SessionToken::new(token), Audience::App)
                .await
                .unwrap()
        };

        resolve("john-web").await;
        let asked_after_john = cache.source.asked();

        let flood = 2 * CredentialCache::<FakePlatform>::MAX_UNKNOWNS;
        for number in 0..flood {
            resolve(&format!("unknown-{number}")).await;
        }
        let asked_after_the_flood = cache.source.asked();

        for _ in 0..100 {
            resolve("john-web").await;
        }
        let asked_after_john_again = cache.source.asked();

        resolve(&format!("unknown-{}", flood - 1)).await;
        resolve("unknown-0").await;
        let asked_after_the_newest_and_the_oldest_unknown = cache.source.asked();

        assert_eq!(asked_after_john, 1);
        assert_eq!(asked_after_the_flood, 32_769);
        assert_eq!(asked_after_john_again, 32_769);
        assert_eq!(asked_after_the_newest_and_the_oldest_unknown, 32_770);
    }

    #[test]
    fn an_answer_kept_again_outlives_its_older_place_in_the_order() {
        let at = |ms: u64| EpochMs::new(ms).unwrap();
        let key = |token: &str| AnswerKey::new(&SessionToken::new(token), Audience::App);
        let mut answers = CachedAnswers::new(Duration::from_secs(30), 2, 2);

        answers.keep(key("first"), None, at(100_000), 0);
        answers.keep(key("second"), None, at(100_000), 0);
        answers.keep(key("first"), None, at(130_000), 0);
        answers.keep(key("third"), None, at(130_000), 0);

        let kept = ["first", "second", "third"]
            .map(|token| answers.find(&key(token), at(130_000)).is_some());
        assert_eq!(kept, [true, false, true]);
    }

    #[tokio::test]
    async fn every_credentials_vector_resolves_through_the_cache_over_the_platforms_door() {
        let corpus = include_str!(
            "../../../../../../packages/api-contract/sync/corpus/envelope/credentials.json"
        );
        let vectors: Vec<Value> = serde_json::from_str(corpus).unwrap();

        let mut resolved = Vec::new();
        let mut expected = Vec::new();
        for vector in &vectors {
            let sessions: BTreeMap<String, String> =
                serde_json::from_value(vector["input"]["sessions"].clone()).unwrap();
            let door = axum::Router::new().route(
                PlatformCredentials::PATH,
                post(async move |Json(body): Json<Value>| {
                    let token = body["token"].as_str().unwrap_or_default();
                    match sessions.get(token) {
                        Some(account) => Json(json!({
                            "kind": "session",
                            "id": format!("s-{token}"),
                            "account": account,
                            "expiresAt": 4_102_444_800_000_u64,
                        })),
                        None => Json(json!({"kind": "unknown"})),
                    }
                }),
            );
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, door).await });

            let variables = BTreeMap::from([
                (
                    "ROADMAP_PLATFORM_URL".into(),
                    format!("http://{address}").into(),
                ),
                ("ROADMAP_PLATFORM_SECRET".into(), "Big secret".into()),
            ]);
            let config = PlatformConfig::new(&Variables::new(variables)).unwrap();
            let platform = PlatformCredentials::new(&config).unwrap();
            let clock = Arc::new(MemoryClock::new(EpochMs::new(1_000_000).unwrap()));
            let cache = CredentialCache::new(platform, clock);

            let headers: Vec<(String, String)> =
                serde_json::from_value(vector["input"]["headers"].clone()).unwrap();
            let lines: Vec<(&str, &[u8])> =
                headers.iter().map(|(name, value)| (name.as_str(), value.as_bytes())).collect();
            let principal = SentCredentials::new(&lines).resolve(&cache).await.unwrap();

            let name = vector["name"].as_str().unwrap();
            let principal = match principal {
                Some(principal) => json!({"account": principal.account().map(AccountId::as_str)}),
                None => json!({"account": null, "credential": "unresolved"}),
            };
            resolved.push((name, principal));
            expected.push((name, vector["expect"]["principal"].clone()));
        }

        assert_eq!(resolved.len(), 36);
        assert_eq!(resolved, expected);
    }
}

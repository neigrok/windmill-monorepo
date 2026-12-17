use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sha2::{Digest, Sha256};
use sync_core::clock::EpochMs;
use sync_server::errors::CredentialsFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Credentials, Session, SessionId, SessionToken};

// The platform's answers by the token's SHA-256, kept `KEEP` and never past their session's expiry; no fault is kept.
pub struct CredentialCache<P> {
    platform: P,
    clock: Arc<dyn Clock>,
    answers: Mutex<CachedAnswers>,
}

impl<P: Credentials> CredentialCache<P> {
    pub const KEEP: Duration = Duration::from_secs(30);

    // A flood of tokens no one holds is kept no further than this many answers.
    pub const MAX_ANSWERS: usize = 16_384;

    pub fn new(platform: P, clock: Arc<dyn Clock>) -> Self {
        Self {
            platform,
            clock,
            answers: Mutex::new(CachedAnswers::new()),
        }
    }

    // From its return on no resolution answers with the session, and none the platform gave while it ran is kept.
    pub fn revoke(&self, session: &SessionId) {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.revoke(session);
    }
}

impl<P: Credentials> Credentials for CredentialCache<P> {
    async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
        let digest = TokenDigest::new(token);
        let asked_at = self.clock.now();

        let revocations = {
            let answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(answer) = answers.find(&digest, asked_at) {
                return Ok(answer.session().cloned());
            }
            answers.revocations()
        };

        let resolved = self.platform.resolve(token).await?;
        let answered_at = self.clock.now();
        let live = resolved.filter(|session| session.expires_at() > answered_at);

        let answer = CachedAnswer::new(live.clone(), answered_at, Self::KEEP);
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.keep(digest, answer, revocations, Self::MAX_ANSWERS);
        Ok(live)
    }
}

// A token's SHA-256, by which its answer is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TokenDigest([u8; 32]);

impl TokenDigest {
    fn new(token: &SessionToken) -> Self {
        Self(Sha256::digest(token.as_str().as_bytes()).into())
    }
}

// Served while the clock stands between when it was kept and when it goes stale, so a clock stepped back finds none.
struct CachedAnswer {
    session: Option<Session>,
    kept_at: EpochMs,
    stale_at: EpochMs,
}

impl CachedAnswer {
    fn new(session: Option<Session>, now: EpochMs, keep: Duration) -> Self {
        let kept_until = now.after(keep);
        let stale_at =
            session.as_ref().map_or(kept_until, |session| session.expires_at().min(kept_until));

        Self {
            session,
            kept_at: now,
            stale_at,
        }
    }

    fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    fn kept_at(&self) -> EpochMs {
        self.kept_at
    }

    fn is_fresh(&self, now: EpochMs) -> bool {
        self.kept_at <= now && now < self.stale_at
    }
}

// An answer asked for before a revocation and given after it is served to its asker but not kept.
struct CachedAnswers {
    by_token: HashMap<TokenDigest, CachedAnswer>,
    revocations: u64,
}

impl CachedAnswers {
    fn new() -> Self {
        Self {
            by_token: HashMap::new(),
            revocations: 0,
        }
    }

    fn find(&self, digest: &TokenDigest, now: EpochMs) -> Option<&CachedAnswer> {
        self.by_token.get(digest).filter(|answer| answer.is_fresh(now))
    }

    fn revocations(&self) -> u64 {
        self.revocations
    }

    // Past `max` answers the stale go first, and while none is stale the new one is not kept.
    fn keep(&mut self, digest: TokenDigest, answer: CachedAnswer, revocations: u64, max: usize) {
        if revocations != self.revocations {
            return;
        }

        if self.by_token.len() >= max && !self.by_token.contains_key(&digest) {
            let now = answer.kept_at();
            self.by_token.retain(|_, kept| kept.is_fresh(now));
            if self.by_token.len() >= max {
                return;
            }
        }
        self.by_token.insert(digest, answer);
    }

    fn revoke(&mut self, session: &SessionId) {
        self.revocations += 1;
        self.by_token.retain(|_, answer| answer.session().map(Session::id) != Some(session));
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
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    use super::*;
    use crate::config::{PlatformConfig, Variables};
    use crate::credentials::platform::PlatformSessions;

    // `outage` is a token the platform cannot be asked about, and `slow` one whose answer waits until it is let go.
    struct FakePlatform {
        sessions: BTreeMap<&'static str, Session>,
        asked: AtomicUsize,
        let_go: Notify,
        slow_asked: Notify,
    }

    impl FakePlatform {
        fn new(sessions: &[(&'static str, &str, u64)]) -> Self {
            let sessions = sessions.iter().map(|&(token, account, expires_at)| {
                let account = AccountId::new(account).unwrap();
                let session = Session::new(
                    SessionId::new(token),
                    account,
                    EpochMs::new(expires_at).unwrap(),
                );
                (token, session)
            });
            Self {
                sessions: sessions.collect(),
                asked: AtomicUsize::new(0),
                let_go: Notify::new(),
                slow_asked: Notify::new(),
            }
        }
    }

    impl Credentials for FakePlatform {
        async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
            self.asked.fetch_add(1, Ordering::SeqCst);

            if token.as_str() == "outage" {
                let report = AdapterReport::new("platform", "John Doe's platform restarts");
                return Err(CredentialsFault::Transient(report));
            }

            if token.as_str() == "slow" {
                self.slow_asked.notify_one();
                self.let_go.notified().await;
            }
            Ok(self.sessions.get(token.as_str()).cloned())
        }
    }

    fn accounts(resolved: &[Option<Session>]) -> Vec<Option<&str>> {
        resolved
            .iter()
            .map(|session| session.as_ref().map(|session| session.account().as_str()))
            .collect()
    }

    #[tokio::test]
    async fn an_answer_is_kept_thirty_seconds_and_never_past_its_sessions_expiry() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform = FakePlatform::new(&[
            ("john-web", "John Doe", 200_000),
            ("jane-web", "Jane Doe", 110_000),
        ]);
        let cache = CredentialCache::new(platform, clock.clone());
        let resolve = async |token: &str| cache.resolve(&SessionToken::new(token)).await.unwrap();

        let first = [
            resolve("john-web").await,
            resolve("jane-web").await,
            resolve("nobody").await,
        ];
        clock.set(EpochMs::new(109_999).unwrap());
        let kept = [
            resolve("john-web").await,
            resolve("jane-web").await,
            resolve("nobody").await,
        ];
        let asked_while_kept = cache.platform.asked.load(Ordering::SeqCst);

        clock.set(EpochMs::new(110_000).unwrap());
        let jane_expired = resolve("jane-web").await;
        clock.set(EpochMs::new(130_000).unwrap());
        let stale = [resolve("john-web").await, resolve("nobody").await];
        let asked = cache.platform.asked.load(Ordering::SeqCst);

        assert_eq!(accounts(&first), [Some("John Doe"), Some("Jane Doe"), None]);
        assert_eq!(accounts(&kept), [Some("John Doe"), Some("Jane Doe"), None]);
        assert_eq!(asked_while_kept, 3);
        assert_eq!(jane_expired, None);
        assert_eq!(accounts(&stale), [Some("John Doe"), None]);
        assert_eq!(asked, 6);
    }

    #[tokio::test]
    async fn a_fault_is_never_kept_and_a_clock_stepped_back_finds_nothing_kept() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform = FakePlatform::new(&[("john-web", "John Doe", 200_000)]);
        let cache = CredentialCache::new(platform, clock.clone());

        let outages = [
            cache.resolve(&SessionToken::new("outage")).await,
            cache.resolve(&SessionToken::new("outage")).await,
        ];
        cache.resolve(&SessionToken::new("john-web")).await.unwrap();
        clock.set(EpochMs::new(90_000).unwrap());
        let stepped_back = cache.resolve(&SessionToken::new("john-web")).await.unwrap();

        let outages = outages.map(|outage| outage.err().unwrap().to_string());
        assert_eq!(
            outages,
            ["transient: the sessions did not resolve a token (platform: John Doe's platform restarts)";
                2]
        );
        assert_eq!(accounts(&[stepped_back]), [Some("John Doe")]);
        assert_eq!(cache.platform.asked.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn a_revocation_drops_its_sessions_answers_and_keeps_none_asked_across_it() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(100_000).unwrap()));
        let platform = FakePlatform::new(&[
            ("john-web", "John Doe", 200_000),
            ("jane-web", "Jane Doe", 200_000),
            ("slow", "John Doe", 200_000),
        ]);
        let cache = CredentialCache::new(platform, clock);
        let resolve = async |token: &str| cache.resolve(&SessionToken::new(token)).await.unwrap();

        resolve("john-web").await;
        resolve("jane-web").await;
        cache.revoke(&SessionId::new("john-web"));
        resolve("john-web").await;
        resolve("jane-web").await;
        let asked_after_revocation = cache.platform.asked.load(Ordering::SeqCst);

        let across = resolve("slow");
        let revoked = async {
            cache.platform.slow_asked.notified().await;
            cache.revoke(&SessionId::new("slow"));
            cache.platform.let_go.notify_one();
        };
        let (served_across, ()) = tokio::join!(across, revoked);
        cache.platform.let_go.notify_one();
        resolve("slow").await;
        let asked = cache.platform.asked.load(Ordering::SeqCst);

        assert_eq!(asked_after_revocation, 3);
        assert_eq!(accounts(&[served_across]), [Some("John Doe")]);
        assert_eq!(asked, 5);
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
                PlatformSessions::PATH,
                post(async move |Json(body): Json<Value>| {
                    let token = body["token"].as_str().unwrap_or_default();
                    match sessions.get(token) {
                        Some(account) => Json(json!({
                            "resolution": "session",
                            "session": format!("s-{token}"),
                            "account": account,
                            "expiresAt": 4_102_444_800_000_u64,
                        })),
                        None => Json(json!({"resolution": "unknown"})),
                    }
                }),
            );
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, door).await });

            let variables = BTreeMap::from([
                (
                    "ROADMAP_PLATFORM_URL".to_string(),
                    format!("http://{address}"),
                ),
                (
                    "ROADMAP_PLATFORM_SECRET".to_string(),
                    "Big secret".to_string(),
                ),
            ]);
            let platform =
                PlatformSessions::new(&PlatformConfig::new(&Variables::new(variables)).unwrap())
                    .unwrap();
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

    #[test]
    fn answers_past_the_bound_are_kept_only_once_stale_ones_go() {
        let at = |ms: u64| EpochMs::new(ms).unwrap();
        let digest = |token: &str| TokenDigest::new(&SessionToken::new(token));
        let mut answers = CachedAnswers::new();

        answers.keep(
            digest("first"),
            CachedAnswer::new(None, at(1_000), Duration::from_secs(30)),
            0,
            2,
        );
        answers.keep(
            digest("second"),
            CachedAnswer::new(None, at(20_000), Duration::from_secs(30)),
            0,
            2,
        );
        answers.keep(
            digest("refused"),
            CachedAnswer::new(None, at(30_000), Duration::from_secs(30)),
            0,
            2,
        );
        let held_while_full = ["first", "second", "refused"]
            .map(|token| answers.find(&digest(token), at(30_000)).is_some());
        answers.keep(
            digest("third"),
            CachedAnswer::new(None, at(31_000), Duration::from_secs(30)),
            0,
            2,
        );
        let held = ["first", "second", "third"]
            .map(|token| answers.find(&digest(token), at(31_000)).is_some());

        assert_eq!(held_while_full, [true, true, false]);
        assert_eq!(held, [false, true, true]);
    }
}

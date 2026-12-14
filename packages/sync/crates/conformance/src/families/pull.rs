use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, CommandId, ScopeRef};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::state::ServerState;
use sync_memory::store::finished;
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::envelope::{Answer, Received};
use sync_server::errors::ActionFault;
use sync_server::ports::before_pull::BeforePull;
use sync_server::ports::principal::{Session, SessionId};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::state::StateProduct;
use crate::names::EntryName;

// `pull/serve.json`: the vector's request, as `jcs(request)`, pulled over its seeded store.
pub fn serves(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let served = ServedVector::new(file, vector)?;
        let (answer, _runs) = served.pull(file, vector)?;
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// `pull/hello.json`: the vector's hello over its seeded store, under the probe at its `version` or
// the composition it names.
pub fn hellos(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let served = ServedVector::new(file, vector)?;
        answers.push((vector.name().clone(), served.hello(file, vector)?));
    }

    Ok(answers)
}

// One served vector: its state, who sends it, the time it is served at, and the registry's product
// and version.
struct ServedVector<'v> {
    state: &'v Json,
    account: Option<&'v str>,
    unresolved: bool,
    server_now: EpochMs,
    product: StateProduct,
    version: Option<&'v Json>,
}

impl<'v> ServedVector<'v> {
    const BEARER: &'static [u8] = b"Bearer corpus-session";
    const TOKEN: &'static str = "corpus-session";
    const UNHELD_BEARER: &'static [u8] = b"Bearer corpus-unheld";

    fn new(file: &CorpusFile, vector: &'v Vector) -> Result<Self, CorpusError> {
        let input = vector.input();
        let Some(state) = input.get("state") else {
            return Err(file.malformed(vector, "input has no state"));
        };
        let account = match input.get("account") {
            Some(Json::String(account)) => Some(&**account),
            Some(Json::Null) | None => None,
            Some(Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_)) => {
                return Err(file.malformed(vector, "account is neither a string nor null"));
            }
        };
        let unresolved = match input.get("credential").map(Json::as_str) {
            None => false,
            Some(Some("unresolved")) => true,
            Some(_) => return Err(file.malformed(vector, "credential is not 'unresolved'")),
        };
        let time = input.get("serverNow").or_else(|| input.get("serverTime"));
        let Some(server_now) = time.and_then(EpochMs::parse) else {
            return Err(file.malformed(vector, "the vector's time is not a safe count"));
        };
        let product = StateProduct::Probe.read_by(input);
        let product = product.map_err(|reason| file.malformed(vector, reason))?;

        Ok(Self {
            state,
            account,
            unresolved,
            server_now,
            product,
            version: input.get("version"),
        })
    }

    // `{response}` of the pull, or `refused: …` when the state does not seed, and each beforePull run
    // it asked for.
    fn pull(&self, file: &CorpusFile, vector: &Vector) -> Result<(Json, Vec<String>), CorpusError> {
        let Some(request) = vector.input().get("request") else {
            return Err(file.malformed(vector, "input has no request"));
        };
        let body = Canonical::new(request);
        let limits = self.limits(file, vector)?;
        let registry = self.registry(file, vector)?;

        let seeded = ServerState::<MemoryProbeTables>::seeded(self.state, Arc::clone(&registry));
        let seeded = match seeded {
            Ok(seeded) => seeded,
            Err(error) => {
                return Ok((Json::String(format!("refused: {error}").into()), Vec::new()));
            }
        };
        let credentials = self.credentials(file, vector)?;
        let version = registry.version().to_string();
        let headers = self.headers();
        let received = Received::new(Some(&version), &headers, body.as_str().as_bytes());

        let before_pull = RecordedBeforePull::new(Arc::clone(&registry));
        let pull = Pull::new(
            seeded.store(),
            &registry,
            &credentials,
            &before_pull,
            limits,
        );
        let answer = finished(pull.run(&received, self.server_now));
        Ok((Self::response(file, vector, answer)?, before_pull.runs()))
    }

    // `{response}` of the hello, or `refused: …` when the state does not seed.
    fn hello(&self, file: &CorpusFile, vector: &Vector) -> Result<Json, CorpusError> {
        let registry = self.registry(file, vector)?;

        let seeded = ServerState::<MemoryProbeTables>::seeded(self.state, Arc::clone(&registry));
        let seeded = match seeded {
            Ok(seeded) => seeded,
            Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
        };
        let credentials = self.credentials(file, vector)?;
        let version = registry.version().to_string();
        let headers = self.headers();
        let received = Received::new(Some(&version), &headers, &[]);

        let hello = Hello::new(seeded.store(), &registry, &credentials);
        let answer = finished(hello.run(&received, self.server_now));
        Self::response(file, vector, answer)
    }

    // The composition the vector names, the probe, or the probe at `version` with `minVersion` raised
    // to it from HELLO_COMPOSITION_SCHEMA.
    fn registry(&self, file: &CorpusFile, vector: &Vector) -> Result<Arc<Registry>, CorpusError> {
        match self.product {
            StateProduct::Composed => return self.product.registry(),
            StateProduct::Probe | StateProduct::Kept(_) => {}
        }
        let Some(version) = self.version else {
            let binding = ProbeBinding::new()
                .map_err(|_| file.malformed(vector, "the probe does not bind"))?;
            return Ok(Arc::clone(binding.registry()));
        };
        let Some(version_number) = version.as_number().and_then(Number::safe_count) else {
            return Err(file.malformed(vector, "version is not a safe count"));
        };

        let probe = Json::parse(ProbeBinding::REGISTRY)
            .map_err(|_| file.malformed(vector, "the probe is not JSON"))?;
        let Some(members) = probe.as_object() else {
            return Err(file.malformed(vector, "the probe is not an object"));
        };
        let mut members: BTreeMap<Box<str>, Json> = members.members().iter().cloned().collect();
        members.insert("version".into(), version.clone());
        if version_number >= Registry::HELLO_COMPOSITION_SCHEMA {
            members.insert("minVersion".into(), version.clone());
        }

        let document = Json::Object(Object::new(members));
        let registry = Registry::load(&document)
            .map_err(|_| file.malformed(vector, "the probe at version does not load"))?;
        Ok(Arc::new(registry))
    }

    // `PULL_PAGE_BYTES` and `PULL_MAX_BYTES` as the vector shrinks them.
    fn limits(&self, file: &CorpusFile, vector: &Vector) -> Result<PullLimits, CorpusError> {
        let limits = vector.input().get("limits");
        let limit = |name: &str| -> Result<Option<ByteCount>, CorpusError> {
            let Some(value) = limits.and_then(|limits| limits.get(name)) else {
                return Ok(None);
            };
            let bytes = value.as_number().and_then(Number::safe_count);
            let Some(bytes) = bytes.and_then(|bytes| usize::try_from(bytes).ok()) else {
                return Err(file.malformed(vector, "a limit is not a safe count"));
            };
            Ok(Some(ByteCount::new(bytes)))
        };

        let mut pull_limits = PullLimits::new();
        if let Some(page_bytes) = limit("PULL_PAGE_BYTES")? {
            pull_limits = pull_limits.with_page_bytes(page_bytes);
        }
        if let Some(max_bytes) = limit("PULL_MAX_BYTES")? {
            pull_limits = pull_limits.with_max_bytes(max_bytes);
        }
        Ok(pull_limits)
    }

    // A served account is a live session's. An account id outside the account form is no session's: the
    // account service issues none, so its credential, like an unresolved one, resolves to no one.
    fn credentials(
        &self,
        file: &CorpusFile,
        vector: &Vector,
    ) -> Result<MemoryCredentials, CorpusError> {
        let clock = Arc::new(MemoryClock::new(self.server_now));
        let credentials = MemoryCredentials::new(clock);
        let Some(account) = self.account.and_then(|account| AccountId::new(account).ok()) else {
            return Ok(credentials);
        };

        let Some(expires_at) = EpochMs::new(self.server_now.get() + 1) else {
            return Err(file.malformed(vector, "serverNow leaves no session alive past it"));
        };
        let session = Session::new(SessionId::new("s_corpus"), account, expires_at);
        Ok(credentials.with_session(Self::TOKEN, session))
    }

    // The account's bearer token, nothing for anonymous, and for an unresolved credential, whoever
    // the vector names, a token no session holds.
    fn headers(&self) -> Vec<(&'static str, &'static [u8])> {
        match (self.account, self.unresolved) {
            (None, false) => vec![],
            (Some(_), false) => vec![("Authorization", Self::BEARER)],
            (Some(_) | None, true) => vec![("Authorization", Self::UNHELD_BEARER)],
        }
    }

    // `{response: {body, status}}`, or the fault a store or the sessions gave.
    fn response(
        file: &CorpusFile,
        vector: &Vector,
        answer: Result<Answer, ActionFault>,
    ) -> Result<Json, CorpusError> {
        let answer = match answer {
            Ok(answer) => answer,
            Err(fault) => return Ok(Json::String(format!("fault: {fault}").into())),
        };

        let mut answered = ObjectWriter::new();
        let mut response = answered.object("response");
        response.canonical("body", answer.body());
        response.count("status", u64::from(answer.status().get()));
        let answered = answered.finish();

        Json::parse(answered.as_str().as_bytes())
            .map_err(|_| file.malformed(vector, "the answer is not JSON"))
    }
}

// The beforePull seam of a corpus run: commands run once push binds them, so it records each run
// asked of it, as `<command> for <owner> in <scope>`, and answers `internal`.
struct RecordedBeforePull {
    registry: Arc<Registry>,
    runs: Mutex<Vec<String>>,
}

impl RecordedBeforePull {
    fn new(registry: Arc<Registry>) -> Self {
        Self {
            registry,
            runs: Mutex::new(Vec::new()),
        }
    }

    fn runs(&self) -> Vec<String> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl BeforePull for RecordedBeforePull {
    fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
        _server_now: EpochMs,
    ) -> impl Future<Output = Result<(), Refusal>> + Send {
        let name = self.registry.command(command).name();
        let run = format!("{name} for {} in {scope}", owner.as_str());
        self.runs.lock().unwrap_or_else(PoisonError::into_inner).push(run);

        ready(Err(Refusal::new(RefusalCode::Internal)))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::corpus::{Corpus, GOLDEN_CORPUS};
    use crate::names::CorpusPath;

    #[test]
    fn a_served_pull_runs_before_pull_for_each_readable_scope_and_none_for_a_credential_that_serves_no_one()
     {
        let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
        let file = corpus.read(&CorpusPath::new("pull/serve.json")).unwrap();

        let ran: BTreeMap<&str, Vec<String>> = file
            .vectors()
            .unwrap()
            .iter()
            .map(|vector| {
                let served = ServedVector::new(&file, vector).unwrap();
                let (_, runs) = served.pull(&file, vector).unwrap();
                (vector.name().as_str(), runs)
            })
            .collect();

        let picked = [
            "beforePull: probe.tick ends a run started TICK_AFTER_MS ago before the page, and leaves a fresh one open",
            "one request pulls several scopes, each from its own cursor",
            "an absent product scope is an empty live page at seq 0 with digest 0",
            "a request with no credential is served as anonymous, as null: it reads a public tree and nothing of its own",
            "a pull body over PULL_MAX_BYTES is 413, before its shape is read",
            "a credential that no longer resolves, a session of A revoked, answers 401: it is never served as A",
            "a sent credential that resolves to no account answers 401, never the anonymous answer: no page, and no beforePull runs",
        ]
        .map(|name| ran[name].clone());

        let tick = vec!["probe.tick for A in self/probe".to_string()];
        assert_eq!(
            picked,
            [tick.clone(), tick, vec![], vec![], vec![], vec![], vec![],]
        );
    }
}

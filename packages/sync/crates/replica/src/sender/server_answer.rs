use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductName, RecordId};
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::stamp::Stamp;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Refusal, Stopped};
use crate::instance::sender::RegistryStop;
use crate::model::references::RecordName;

// One answer of the server to a request of this replica's: its status, its body where that is JSON at all, how long the body was, and the device's clocks read as the request left and as the answer came.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerAnswer {
    status: u16,
    body: Json,
    body_bytes: usize,
    send: ClockReading,
    recv: ClockReading,
}

// A body that is no answer of the law's: whoever reads it is told as if none had come, and nothing changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnreadAnswer;

impl From<UnreadAnswer> for Stopped {
    fn from(_: UnreadAnswer) -> Self {
        Self::Refused(Refusal::UnreadAnswer)
    }
}

impl ServerAnswer {
    pub fn new(status: u16, body: &[u8], send: ClockReading, recv: ClockReading) -> Self {
        let read = Json::parse(body).unwrap_or(Json::Null);
        Self::read(status, read, body.len(), send, recv)
    }

    // The same of a body that was read already, null where it is no JSON.
    pub fn read(
        status: u16,
        body: Json,
        body_bytes: usize,
        send: ClockReading,
        recv: ClockReading,
    ) -> Self {
        Self {
            status,
            body,
            body_bytes,
            send,
            recv,
        }
    }

    // An answer as its host hands it over: under `answer` the status and the two readings, and the body's bytes apart, with the version of the app that asked and whether a live channel is open. A call that takes more beside them names it.
    pub fn decode(
        args: &Json,
        beside: &[&str],
        body: &[u8],
    ) -> Result<(Box<str>, Self, bool), FrameFault> {
        let members = ["appVersion", "live", "recv", "send", "status"];
        let members = [&members[..], beside].concat();
        let args = args.as_object().filter(|args| args.holds_only(&members));
        let args = args.ok_or(FrameFault::shape("args", "an answer of the server"))?;

        let app_version = args.get("appVersion").and_then(Json::as_str);
        let app_version = app_version.ok_or(FrameFault::shape("args.appVersion", "a version"))?;
        let live = match args.get("live") {
            Some(Json::Bool(live)) => *live,
            Some(_) | None => return Err(FrameFault::shape("args.live", "true or false")),
        };
        let status = args.get("status").and_then(Json::as_number).and_then(Number::safe_count);
        let status = status.and_then(|status| u16::try_from(status).ok());
        let status = status.ok_or(FrameFault::shape("args.status", "an HTTP status"))?;
        let send = args.get("send").and_then(ClockReading::parse);
        let send = send.ok_or(FrameFault::shape("args.send", "the clocks' reading"))?;
        let recv = args.get("recv").and_then(ClockReading::parse);
        let recv = recv.ok_or(FrameFault::shape("args.recv", "the clocks' reading"))?;

        Ok((
            app_version.into(),
            Self::new(status, body, send, recv),
            live,
        ))
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    // An answer whose body says how it is to be taken holds one: what stands between a device and its server, as a network that asks for a sign-in does, answers 200 with a page of its own, which is no word of the server's.
    pub fn check_body(&self) -> Result<(), UnreadAnswer> {
        match (self.status, self.body.as_object()) {
            (200 | 409, None) => Err(UnreadAnswer),
            (_, _) => Ok(()),
        }
    }

    pub fn body_bytes(&self) -> usize {
        self.body_bytes
    }

    pub fn send(&self) -> &ClockReading {
        &self.send
    }

    pub fn recv(&self) -> &ClockReading {
        &self.recv
    }

    fn count(&self, member: &str) -> Option<u64> {
        self.body.get(member)?.as_number()?.safe_count()
    }

    // The server's time as it wrote the answer, which every answer may tell.
    pub fn server_time(&self) -> Option<u64> {
        self.count("serverTime")
    }

    // Whether the server took the replica's account for signed out, or answered as anyone else: nothing else the answer says is the replica's.
    pub fn is_unauthenticated(&self, account: Option<&AccountId>) -> bool {
        let mismatched = self.body.get("error").and_then(Json::as_str) == Some("account-mismatch");
        match self.status {
            401 => true,
            409 if mismatched => true,
            200 | 409 => account.is_some_and(|account| {
                self.body.get("as").and_then(Json::as_str) != Some(account.as_str())
            }),
            _ => false,
        }
    }

    // Whether the server refuses the build that asked, whatever it asked.
    pub fn refuses_build(&self) -> bool {
        self.status == 426
            && self.body.get("error").and_then(Json::as_str) == Some("upgrade-required")
    }

    // Why a hello stops the store: it is a server's of another registry, or of none it names. None of any other status, and none where the registry is this store's.
    pub fn registry_stop(&self, registry: &Registry) -> Option<RegistryStop> {
        if self.status != 200 {
            return None;
        }

        let served = self.body.get("registry").and_then(Json::as_str);
        let same = served == Some(registry.name());
        (!same).then(|| RegistryStop::new(registry.name(), served))
    }

    // Whether a hello of this store's registry asks for a newer version of it than the build has.
    pub fn outgrows(&self, registry: &Registry) -> bool {
        let min_schema = self.count("minSchema").filter(|_| self.status == 200);
        min_schema.is_some_and(|min_schema| min_schema > registry.version())
    }

    // The products in which the account that asked holds records, as a hello says them; none where it says nothing of that.
    pub fn holds_records(&self) -> Option<BTreeSet<ProductName>> {
        let products = self.body.get("holdsRecords").filter(|_| self.status == 200)?;

        let holds = products.as_object()?.members().iter().map(|(product, holds)| {
            let product = ProductName::new(product).ok()?;
            Some((product, holds.as_bool()?))
        });
        let holds = holds.collect::<Option<BTreeMap<ProductName, bool>>>()?;
        Some(holds.into_iter().filter(|(_, holds)| *holds).map(|(product, _)| product).collect())
    }

    // The tally of each product whose records a hello counts for the account that asked; none of one it says nothing readable of.
    pub fn holdings(&self) -> BTreeMap<ProductName, Tally> {
        let holdings = self.body.get("holdings").filter(|_| self.status == 200);
        let Some(holdings) = holdings.and_then(Json::as_object) else {
            return BTreeMap::new();
        };

        let read = holdings.members().iter().filter_map(|(product, holding)| {
            let count = |member: &str| holding.get(member)?.as_number()?.safe_count();
            let tally = Tally::new(count("count")?, count("lastWrittenAt"));
            Some((ProductName::new(product).ok()?, tally))
        });
        read.collect()
    }

    // How long the server asked for no push, where it did: of a push it could not take now, or of the rest of one.
    pub fn retry_after_ms(&self) -> Option<u64> {
        let asked = match self.status {
            503 => self.count("retryAfterMs"),
            200 => self.body.get("retry")?.get("retryAfterMs")?.as_number()?.safe_count(),
            _ => None,
        };
        asked.filter(|asked| *asked > 0)
    }

    // The epoch the server answered in, of an answer whose reading turns on it.
    pub fn epoch(&self) -> Result<&str, UnreadAnswer> {
        let epoch = self.body.get("epoch").and_then(Json::as_str);
        let epoch = epoch.filter(|epoch| !epoch.is_empty() && self.server_time().is_some());
        epoch.ok_or(UnreadAnswer)
    }

    // The epoch of a conflict the law knows: a gap in the numbers, a forked replica, or one of another account.
    pub fn conflict(&self) -> Result<&str, UnreadAnswer> {
        match self.body.get("error").and_then(Json::as_str) {
            Some("gap" | "replica-forked" | "replica-foreign") => self.epoch(),
            Some(_) | None => Err(UnreadAnswer),
        }
    }

    // The results of a push in the order of their numbers, with the number the server holds the last result of.
    pub fn results(&self) -> Result<PushResults, UnreadAnswer> {
        self.epoch()?;
        let last_n = self.count("lastN").ok_or(UnreadAnswer)?;
        let results = self.body.get("results").and_then(Json::as_array).ok_or(UnreadAnswer)?;

        let read = results.iter().map(|result| PushResult::parse(result).ok_or(UnreadAnswer));
        let mut results = read.collect::<Result<Vec<PushResult>, UnreadAnswer>>()?;
        results.sort_by_key(PushResult::n);
        let repeated = results.windows(2).any(|pair| pair[0].n == pair[1].n);
        if repeated {
            return Err(UnreadAnswer);
        }

        if let Some(retry) = self.body.get("retry") {
            let count = |member: &str| retry.get(member)?.as_number()?.safe_count();
            let n = count("n").filter(|n| (1..=last_n.saturating_add(1)).contains(n));
            let (Some(n), Some(_)) = (n, count("retryAfterMs")) else {
                return Err(UnreadAnswer);
            };
            if results.last().is_some_and(|last| last.n >= n) {
                return Err(UnreadAnswer);
            }
        }

        Ok(PushResults { last_n, results })
    }
}

// How many records an account holds of a product's headline type, and when the server took the last change to one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tally {
    count: u64,
    last_written_at: Option<u64>,
}

impl Tally {
    pub fn new(count: u64, last_written_at: Option<u64>) -> Self {
        Self {
            count,
            last_written_at,
        }
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn last_written_at(&self) -> Option<u64> {
        self.last_written_at
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PushResults {
    last_n: u64,
    results: Vec<PushResult>,
}

impl PushResults {
    // Those of an answer that is a conflict, which carries none.
    pub fn none() -> Self {
        Self {
            last_n: 0,
            results: Vec::new(),
        }
    }

    // The last number the server holds a result of, which may lie past those the answer carries.
    pub fn last_n(&self) -> u64 {
        self.last_n
    }

    pub fn results(&self) -> &[PushResult] {
        &self.results
    }

    // The number of the last result the answer carries, up to which the device holds them all once it is taken in.
    pub fn acked_through(&self) -> Option<u64> {
        self.results.last().map(PushResult::n)
    }

    pub fn skewed(&self) -> bool {
        self.results.iter().any(|result| match &result.verdict {
            Verdict::Refused(refused) => refused.code() == "clock-skew",
            Verdict::Ok(_) => false,
        })
    }
}

// What the server says of one entry, by the number it was sent under.
#[derive(Clone, Debug, PartialEq)]
pub struct PushResult {
    n: u64,
    verdict: Verdict,
    // The result as the server said it, which a product hears.
    said: Json,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Ok(Accepted),
    Refused(Refused),
}

impl PushResult {
    fn parse(result: &Json) -> Option<Self> {
        let n = result.get("n")?.as_number()?.safe_count().filter(|n| *n > 0)?;
        let verdict = match result.get("s")?.as_str()? {
            "ok" => {
                let write = match result.get("write") {
                    Some(write) => {
                        let write = write.as_array()?.iter().map(MappedRecord::parse);
                        Some(write.collect::<Option<Vec<MappedRecord>>>()?)
                    }
                    None => None,
                };
                Verdict::Ok(Accepted {
                    seq: result.get("seq")?.as_number()?.safe_count()?,
                    write,
                    detail: result.get("detail").cloned(),
                })
            }
            "refused" => {
                let refused = Refused::new(result.get("code")?.as_str()?);
                Verdict::Refused(refused.with_detail(result.get("detail").cloned()))
            }
            _ => return None,
        };

        let said = result.clone();
        Some(Self { n, verdict, said })
    }

    pub fn n(&self) -> u64 {
        self.n
    }

    pub fn verdict(&self) -> &Verdict {
        &self.verdict
    }

    pub fn said(&self) -> &Json {
        &self.said
    }

    // Whether taking it may move a device row or a notice, which a product that hears of the next result must see: a refusal is told in a notice, and a record the server resolved may rename rows.
    pub fn may_move_rows(&self) -> bool {
        match &self.verdict {
            Verdict::Ok(accepted) => accepted.write().is_some_and(|write| !write.is_empty()),
            Verdict::Refused(_) => true,
        }
    }
}

// An entry the server holds: the seq its scope had then, the ids and stamps its command resolved to, and what else was said of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Accepted {
    seq: u64,
    write: Option<Vec<MappedRecord>>,
    detail: Option<Json>,
}

impl Accepted {
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn write(&self) -> Option<&[MappedRecord]> {
        self.write.as_deref()
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
    }
}

// An entry the server refused, or a push of one: the law's code, and what was said beside it, which its notice keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    code: Box<str>,
    detail: Option<Json>,
}

impl Refused {
    pub fn new(code: &str) -> Self {
        Self {
            code: code.into(),
            detail: None,
        }
    }

    pub fn with_detail(self, detail: Option<Json>) -> Self {
        Self { detail, ..self }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
    }
}

// One record a command wrote, as the server resolved it: the id it has, the one the command was called with where that is another, the birth it has and the stamps its fields took.
#[derive(Clone, Debug, PartialEq)]
pub struct MappedRecord {
    name: RecordName,
    from: Option<RecordId>,
    born: Option<Stamp>,
    fields: BTreeMap<Box<str>, Stamp>,
}

impl MappedRecord {
    fn parse(mapped: &Json) -> Option<Self> {
        let from = match mapped.get("from") {
            Some(from) => Some(RecordId::new(from).ok()?),
            None => None,
        };
        let born = match mapped.get("born") {
            Some(born) => Some(Stamp::decode(born).ok()?),
            None => None,
        };
        let fields = match mapped.get("f") {
            Some(fields) => fields.as_object().map(Object::members)?,
            None => &[],
        };
        let fields =
            fields.iter().map(|(name, stamp)| Some((name.clone(), Stamp::decode(stamp).ok()?)));

        let id = RecordId::new(mapped.get("id")?).ok()?;
        Some(Self {
            name: RecordName::new(mapped.get("t")?.as_str()?, id),
            from,
            born,
            fields: fields.collect::<Option<BTreeMap<Box<str>, Stamp>>>()?,
        })
    }

    // The record as the server holds it.
    pub fn name(&self) -> &RecordName {
        &self.name
    }

    pub fn id(&self) -> &RecordId {
        self.name.id()
    }

    // Whether the server joined the record the command named to another.
    pub fn is_joined(&self) -> bool {
        self.from.is_some()
    }

    // The record as the command was called with it.
    pub fn source(&self) -> RecordName {
        let id = self.from.as_ref().unwrap_or(self.name.id());
        RecordName::new(self.name.type_name(), id.clone())
    }

    pub fn born(&self) -> Option<Stamp> {
        self.born
    }

    pub fn fields(&self) -> &BTreeMap<Box<str>, Stamp> {
        &self.fields
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hello_that_does_not_say_plainly_what_an_account_holds_says_nothing_of_it() {
        let held = |status: u16, body: &str| {
            let moment = ClockReading::new(5000, 1000, "first boot");
            let answer = ServerAnswer::new(status, body.as_bytes(), moment.clone(), moment);
            answer.holds_records().map(|products| {
                products.iter().map(|product| product.as_str().to_owned()).collect::<Vec<_>>()
            })
        };
        let said = r#"{"holdsRecords":{"big":true,"small":false}}"#;

        assert_eq!(held(200, said), Some(vec!["big".to_owned()]));
        assert_eq!(held(200, r#"{"holdsRecords":{}}"#), Some(vec![]));

        assert_eq!(held(503, said), None);
        assert_eq!(held(200, r#"{"as":"John Doe"}"#), None);
        assert_eq!(held(200, r#"{"holdsRecords":["big"]}"#), None);
        assert_eq!(
            held(200, r#"{"holdsRecords":{"big":true,"small":1}}"#),
            None
        );
    }
}

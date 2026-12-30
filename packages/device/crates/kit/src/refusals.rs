use sync_core::id::ScopeRef;
use sync_core::json::Json;
use sync_replica::model::intent::{Cmd, RecordDelta};
use sync_replica::model::notice::{Notice, NoticeContent, ReadNotice};
use sync_replica::model::references::{RecordName, Reference};
use sync_replica::queries::notices::NoticesQuery;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::LentStore;

// One record of a refused change, with the scope it was written in.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedRecord {
    scope: ScopeRef,
    written: RecordDelta,
}

impl RefusedRecord {
    // Each record that a refused change wrote, and then each of what hung on it, in the order it came to.
    fn all_of(content: &NoticeContent, scope: &ScopeRef) -> Vec<RefusedRecord> {
        let scope = content.scope().unwrap_or(scope);
        let own = content.deltas().iter().map(|written| RefusedRecord {
            scope: scope.clone(),
            written: written.clone(),
        });
        let dependents = content.dependents().iter();
        let hanging = dependents.flat_map(|dependent| RefusedRecord::all_of(dependent, scope));

        own.chain(hanging).collect()
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn written(&self) -> &RecordDelta {
        &self.written
    }
}

// What a refused change asked the account to do by a rule of its own, and with what.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedCall {
    name: Box<str>,
    args: Json,
}

impl RefusedCall {
    fn new(command: &Cmd) -> RefusedCall {
        RefusedCall {
            name: command.name().into(),
            args: command.to_json().get("args").cloned().unwrap_or(Json::Null),
        }
    }

    // The one the change made, and then those of what hung on it, in the order they came to.
    fn all_of(content: &NoticeContent) -> Vec<RefusedCall> {
        let own = content.cmd().map(RefusedCall::new);
        let hanging = content.dependents().iter().flat_map(RefusedCall::all_of);

        own.into_iter().chain(hanging).collect()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn args(&self) -> &Json {
        &self.args
    }
}

// A change the account did not take. It stands in no record any more, and nowhere but here.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    read: ReadNotice,
    scope: ScopeRef,
    code: Box<str>,
    detail: Option<Json>,
    subject: Option<RecordName>,
    records: Vec<RefusedRecord>,
    calls: Vec<RefusedCall>,
}

impl Refusal {
    // None of a notice that tells a person nothing. Of one that came back after it was let go of, only what is new in it.
    fn new(notice: &Notice) -> Option<Refusal> {
        let scope = notice.shown_in()?;
        let contents = notice.undismissed_content();
        let content = *contents.first()?;
        let written = content.deltas().first().map(RecordDelta::name);
        let called = content.cmd().and_then(|cmd| cmd.touched().first()).map(Reference::name);
        let records = contents.iter().flat_map(|content| RefusedRecord::all_of(content, scope));
        let calls = contents.iter().flat_map(|content| RefusedCall::all_of(content));

        Some(Refusal {
            read: notice.as_read(),
            scope: scope.clone(),
            code: notice.code()?.into(),
            detail: notice.detail().cloned(),
            subject: written.or(called).cloned(),
            records: records.collect(),
            calls: calls.collect(),
        })
    }

    // What it is let go of by: all that is told here, and nothing that comes to it later.
    pub fn as_read(&self) -> &ReadNotice {
        &self.read
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    // The service's own word for why. What a person is told of it is the product's.
    pub fn code(&self) -> &str {
        &self.code
    }

    // What the service said beside its word, as the most of a type that there may be.
    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
    }

    // The record it is about: the first that it wrote, or else the first that its command names.
    pub fn subject(&self) -> Option<&RecordName> {
        self.subject.as_ref()
    }

    pub fn records(&self) -> &[RefusedRecord] {
        &self.records
    }

    pub fn calls(&self) -> &[RefusedCall] {
        &self.calls
    }
}

// What a product's account did not take and nobody has let go of, the oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refusals(Vec<Refusal>);

impl Refusals {
    // As the store holds them in the turn of whoever reads them.
    pub fn read(store: &mut LentStore<'_, '_>, product: &str) -> Result<Refusals, TurnError> {
        let query = NoticesQuery::new(store.registry(), product)?;
        let notices = store.read(&query)?;

        Ok(Refusals::new(notices.shown()))
    }

    pub fn new(notices: &[Notice]) -> Refusals {
        Refusals(notices.iter().filter_map(Refusal::new).collect())
    }

    pub fn all(&self) -> &[Refusal] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ReplicaId;
    use sync_replica::store::key::Handle;

    use super::*;

    // Each record of a refusal: its scope and its name for the person.
    fn labels(refusal: &Refusal) -> Vec<(String, String)> {
        let labels = refusal.records().iter().map(|record| {
            let written = record.written().to_json();
            let label = &written.get("f").unwrap().get("label").unwrap().as_array().unwrap()[0];
            (
                record.scope().to_string(),
                label.as_str().unwrap().to_owned(),
            )
        });
        labels.collect()
    }

    // A step is refused, and with it what hung on it in another roadmap and what hung on that. Let go of, it tells nobody anything, and when more comes to it, only that is told.
    #[test]
    fn a_refusal_holds_all_that_hung_on_it_and_after_it_was_let_go_of_only_what_is_new() {
        let registry = include_str!("../../../../api-contract/roadmap/sync/roadmap.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let content = |label: &str, more: &str| {
            format!(
                r#"{{"d":[{{"t":"node","id":"big-task","born":"5000:0:r_aaaaaaaaaaaa",
                            "f":{{"label":["{label}","5000:0:r_aaaaaaaaaaaa"]}}}}]{more}}}"#
            )
        };
        let first = "tree/t_0000000000000001";
        let other = "tree/t_0000000000000002";
        let last = content("Last task", "");
        let next = content(
            "Next task",
            &format!(r#","scope":"{other}","dependents":[{last}]"#),
        );
        let whole = content("Big task", &format!(r#","dependents":[{next}]"#));
        let law = format!(
            r#"{{"id":"notice:g1/0","scope":"{first}","code":"cap","at":1000,"content":{whole}}}"#
        );
        let law = Json::parse(law.as_bytes()).unwrap();
        let notice = Notice::new(handle, 0, &registry, &law).unwrap();

        let told = Refusal::new(&notice).unwrap();
        assert_eq!(told.as_read(), &ReadNotice::new("notice:g1/0", 1));
        assert_eq!(
            (told.scope().to_string().as_str(), told.code()),
            (first, "cap")
        );
        let label = |scope: &str, label: &str| (scope.to_owned(), label.to_owned());
        assert_eq!(
            labels(&told),
            [
                label(first, "Big task"),
                label(other, "Next task"),
                label(other, "Last task"),
            ]
        );

        let let_go = notice.clone().dismissed_as_read(told.as_read());
        assert_eq!(Refusal::new(&let_go), None);

        // More came to it after it was let go of, or between the telling and the letting go.
        let newer = Json::parse(content("Newer task", "").as_bytes()).unwrap();
        let newer = NoticeContent::decode(&registry, told.scope(), &newer).unwrap();
        let came_after = let_go.with_folded(vec![newer.clone()]);
        let came_between = notice.with_folded(vec![newer]).dismissed_as_read(told.as_read());
        for notice in [came_after, came_between] {
            let back = Refusal::new(&notice).unwrap();
            assert_eq!(labels(&back), [label(first, "Newer task")]);
            assert_eq!(back.as_read(), &ReadNotice::new("notice:g1/0", 2));
        }
    }
}

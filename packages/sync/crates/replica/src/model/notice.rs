use std::iter;

use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ScopeRef};
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

use crate::errors::{BodyError, KeyError};
use crate::model::intent::{Cmd, Intent, RecordDelta, ScopedPrediction};
use crate::model::outbox_entry::{EntryPart, LocalId, OutboxEntry};
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, SearchKey, Table};

// What was refused: the deltas, the command and the predictions of an intent, with those of the entries that hung on it.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeContent {
    scope: Option<ScopeRef>,
    deltas: Option<Vec<RecordDelta>>,
    cmd: Option<Cmd>,
    predictions: Option<Vec<ScopedPrediction>>,
    dependents: Option<Vec<NoticeContent>>,
}

impl NoticeContent {
    // The containers a written delta lies under in the deepest form the law keeps one in, a notice's where the delta is a dependent's: the notice, its content, the dependents, the dependent's content and its deltas. An entry holds its deltas under fewer, so a written delta that fits here fits wherever it comes to lie. What a command predicts in a scope of its own lies there whole, its scope around its deltas. The number is the law's form's, so that every client takes or refuses one gesture alike: this store keeps that form one container down, beside its position, in a body its own parser reads.
    pub const CONTAINERS_OVER_A_DELTA: usize = 5;

    // What a commit refused before it enqueued it: the deltas of the gesture and the command it called, in the notice's own scope.
    pub fn new(deltas: Vec<RecordDelta>, cmd: Option<Cmd>) -> Self {
        Self {
            scope: None,
            deltas: Some(deltas).filter(|deltas| !deltas.is_empty()),
            cmd,
            predictions: None,
            dependents: None,
        }
    }

    // What an entry the server refused holds: everything it wrote, its command and what that predicted in scopes of their own. A text names the one it was edited from, since the entry that kept it goes and its revision may.
    pub fn refused(entry: &OutboxEntry) -> Self {
        let written = entry.clone().with_text_bases().intent().written().to_vec();

        Self {
            predictions: entry.is_scoped().then(|| entry.predictions().to_vec()),
            ..Self::new(written, entry.intent().cmd().cloned())
        }
    }

    // What of a later entry goes with a refused one, under the scope that entry was committed in: the part that depends on it.
    pub fn folded(entry: &OutboxEntry, part: &EntryPart) -> Self {
        let based = entry.clone().with_text_bases();
        let written = based.intent().written().iter().enumerate();
        let deltas = written.filter(|(place, _)| part.deltas().contains(place));
        let deltas = deltas.map(|(_, delta)| delta.clone()).collect();
        let cmd = entry.intent().cmd().filter(|_| part.cmd()).cloned();
        let predictions = part.cmd() && entry.is_scoped();

        Self {
            scope: Some(entry.intent().scope().clone()),
            predictions: predictions.then(|| entry.predictions().to_vec()),
            ..Self::new(deltas, cmd)
        }
    }

    // The whole of a later entry that was sent already, which the notice holds until its own result comes.
    pub fn orphaned(entry: &OutboxEntry) -> Self {
        Self {
            scope: Some(entry.intent().scope().clone()),
            ..Self::refused(entry)
        }
    }

    // The content with what folds into it, after what folded before.
    pub fn with_dependents(self, folded: Vec<NoticeContent>) -> Self {
        let dependents = self.dependents.unwrap_or_default().into_iter().chain(folded);
        let dependents: Vec<NoticeContent> = dependents.collect();
        Self {
            dependents: Some(dependents).filter(|dependents| !dependents.is_empty()),
            ..self
        }
    }

    // The scope it was committed in, where it is a dependent's: what a notice holds for itself is of the notice's own.
    pub fn scope(&self) -> Option<&ScopeRef> {
        self.scope.as_ref()
    }

    pub fn deltas(&self) -> &[RecordDelta] {
        self.deltas.as_deref().unwrap_or_default()
    }

    // The command it called.
    pub fn cmd(&self) -> Option<&Cmd> {
        self.cmd.as_ref()
    }

    // What hung on it, each as it folded in.
    pub fn dependents(&self) -> &[NoticeContent] {
        self.dependents.as_deref().unwrap_or_default()
    }

    // What was refused in `scope`, the notice's own or the content's above, unless this content names its own: a dependent's is its entry's.
    pub fn decode(
        registry: &Registry,
        scope: &ScopeRef,
        content: &Json,
    ) -> Result<Self, BodyError> {
        let table = Table::Notice;
        let names = ["scope", "d", "cmd", "predictions", "dependents"];
        let members = Members::new(table, "content", content, &names)?;

        let named_scope = match members.optional_text("scope")? {
            Some(scope) => {
                Some(ScopeRef::new(scope).map_err(|_| members.not_a("scope", "a scope"))?)
            }
            None => None,
        };
        let scope = named_scope.as_ref().unwrap_or(scope);
        let deltas = match members.optional_items("d")? {
            Some(deltas) => Some(Intent::deltas(table, registry, scope, deltas)?),
            None => None,
        };
        let cmd = match members.get("cmd") {
            Some(cmd) => Some(Cmd::decode(table, registry, scope, cmd)?),
            None => None,
        };
        let predictions = match members.optional_items("predictions")? {
            Some(predictions) => {
                let predictions = predictions.iter().map(|prediction| {
                    ScopedPrediction::decode(table, registry, prediction, prediction)
                });
                Some(predictions.collect::<Result<Vec<ScopedPrediction>, BodyError>>()?)
            }
            None => None,
        };
        let dependents = match members.optional_items("dependents")? {
            Some(dependents) => {
                let dependents =
                    dependents.iter().map(|dependent| Self::decode(registry, scope, dependent));
                Some(dependents.collect::<Result<Vec<Self>, BodyError>>()?)
            }
            None => None,
        };

        Ok(Self {
            scope: named_scope,
            deltas,
            cmd,
            predictions,
            dependents,
        })
    }

    pub fn to_json(&self) -> Json {
        let mut content = ObjectBuilder::new();
        if let Some(scope) = &self.scope {
            content = content.str("scope", &scope.to_string());
        }
        if let Some(deltas) = &self.deltas {
            content = content.json(
                "d",
                Json::Array(deltas.iter().map(RecordDelta::to_json).collect()),
            );
        }
        if let Some(cmd) = &self.cmd {
            content = content.json("cmd", cmd.to_json());
        }
        if let Some(predictions) = &self.predictions {
            let predictions = predictions
                .iter()
                .map(|prediction| prediction.standing(prediction.written()).object());
            content = content.json("predictions", Json::Array(predictions.collect()));
        }
        if let Some(dependents) = &self.dependents {
            content = content.json(
                "dependents",
                Json::Array(dependents.iter().map(Self::to_json).collect()),
            );
        }

        content.object()
    }
}

// What a notice tells where its type reads it. One it does not read hides only itself, and is kept as it came.
#[derive(Clone, Debug, PartialEq)]
enum Told {
    Read {
        scope: ScopeRef,
        code: Box<str>,
        detail: Option<Json>,
        content: Box<NoticeContent>,
        at: u64,
        dismissed: bool,
    },
    Hidden(Json),
}

impl Told {
    const LAW: [&str; 7] = [
        "id",
        "scope",
        "code",
        "detail",
        "content",
        "at",
        "dismissed",
    ];

    // What the law's form of a notice tells under its id; a form its type does not read is hidden, and kept byte for byte. So is one whose scope belongs to no product the registry declares: no product reads it.
    fn new(registry: &Registry, id: &str, notice: &Json) -> Self {
        let read = || {
            let members = Members::new(Table::Notice, "notice", notice, &Self::LAW)?;
            if members.text("id")? != id {
                return Err(members.not_a("id", "the id its key names"));
            }

            let scope = members.scope("scope")?;
            if registry.owning_product(&scope).is_none() {
                return Err(members.not_a("scope", "a scope of a product its registry declares"));
            }
            let content = NoticeContent::decode(registry, &scope, members.required("content")?)?;

            Ok::<Self, BodyError>(Self::Read {
                scope,
                code: members.text("code")?.into(),
                detail: members.get("detail").cloned(),
                content: Box::new(content),
                at: members.count("at")?,
                dismissed: members.mark("dismissed")?,
            })
        };

        read().unwrap_or_else(|_| Self::Hidden(notice.clone()))
    }
}

// A notice as someone read it: by its id, with how many dependents it held. What folds into it after that reading, the reader has not met.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadNotice {
    id: Box<str>,
    // None for all that it holds, however much came to it.
    dependents: Option<u64>,
}

impl ReadNotice {
    pub fn new(id: &str, dependents: u64) -> Self {
        Self {
            id: id.into(),
            dependents: Some(dependents),
        }
    }

    pub fn whole(id: &str) -> Self {
        Self {
            id: id.into(),
            dependents: None,
        }
    }

    pub fn decode(read: &Json) -> Option<Self> {
        let members = read.as_object()?;
        if !members.holds_only(&["id", "dependents"]) {
            return None;
        }

        let id = members.get("id")?.as_str()?;
        let dependents = members.get("dependents")?.as_number()?.safe_count()?;
        Some(Self::new(id, dependents))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn dependents(&self) -> Option<u64> {
        self.dependents
    }

    pub fn to_json(&self) -> Json {
        match self.dependents {
            Some(dependents) => {
                let read = ObjectBuilder::new().str("id", &self.id);
                read.count("dependents", dependents).object()
            }
            None => Json::String(self.id.clone()),
        }
    }
}

// A refusal a person is told of, with what was refused. Its position keeps the order its replica's notices were written in.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    handle: Handle,
    position: u64,
    id: Box<str>,
    told: Told,
    // How many of its dependents its last dismissal had met, where it holds more than those. A store keeps it beside the position, and the law's form has neither.
    dismissed_dependents: Option<u64>,
}

impl Notice {
    const TABLE: Table = Table::Notice;

    pub fn key(handle: &Handle, id: &str) -> Key {
        Key::new(
            Self::TABLE,
            [handle.as_str(), id].map(KeyPart::text).to_vec(),
        )
    }

    // A notice from the law's form and its position among its replica's notices; a form that names no id is no notice, hidden or not.
    pub fn new(handle: Handle, position: u64, registry: &Registry, notice: &Json) -> Option<Self> {
        let id = notice.get("id").and_then(Json::as_str)?;

        Some(Self {
            handle,
            position,
            id: id.into(),
            told: Told::new(registry, id, notice),
            dismissed_dependents: None,
        })
    }

    // The notice a commit writes of a gesture it refused, under the gesture's first local id, after the replica's last.
    pub fn refused(
        handle: Handle,
        position: u64,
        local_id: &LocalId,
        scope: ScopeRef,
        code: &str,
        content: NoticeContent,
        at: u64,
    ) -> Self {
        Self {
            handle,
            position,
            id: format!("notice:{}", local_id.text()).into(),
            told: Told::Read {
                scope,
                code: code.into(),
                detail: None,
                content: Box::new(content),
                at,
                dismissed: false,
            },
            dismissed_dependents: None,
        }
    }

    // The notice with what the server said beside its code.
    pub fn with_detail(mut self, said: Option<Json>) -> Self {
        match &mut self.told {
            Told::Read { detail, .. } => *detail = said,
            Told::Hidden(_) => {}
        }

        self
    }

    // The notice once more content folds into it, which shows it again where its product had dismissed it: it tells something new.
    pub fn with_folded(mut self, folded: Vec<NoticeContent>) -> Self {
        match &mut self.told {
            Told::Read {
                content, dismissed, ..
            } => {
                if *dismissed {
                    self.dismissed_dependents = Some(content.dependents().len() as u64);
                }
                **content = (**content).clone().with_dependents(folded);
                *dismissed = false;
            }
            Told::Hidden(_) => {}
        }

        self
    }

    // The position a notice holds among its replica's, by the search key a walk of those positions met it at: the next one's follows the last. No body is read for it, so a notice that does not decode hides itself and nothing after it. A position is one whose next is a safe count still: no build writes a notice past that, which none could read back, so a number past it is no position, as a search key that ends with no number has none.
    pub fn met_position(met_at: &SearchKey) -> Result<u64, BodyError> {
        match met_at.parts() {
            [_, _, KeyPart::Number(position)] if *position < Number::MAX_SAFE_COUNT => {
                Ok(*position)
            }
            [..] => {
                let names = "a position another notice can follow, which the search key of a replica's notices ends with";
                Err(KeyError::new(Self::TABLE, 2, names).into())
            }
        }
    }

    // The notice a read or a dismissal meets under a key: none where it does not decode, bytes that do not parse among them. Such a notice hides itself alone, so it is passed over and ends nothing, and nothing rewrites it. A key its table does not write, or one that names another notice than its body, is no notice to pass over.
    pub fn decoded(body: &Body, registry: &Registry) -> Result<Option<Self>, BodyError> {
        match Self::read(body, &[], registry) {
            Ok(notice) if notice.is_hidden() => Ok(None),
            Ok(notice) => Ok(Some(notice)),
            Err(error) if error.key_fault().is_some() => Err(error),
            Err(_) => Ok(None),
        }
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    // The id its key names it by, whether or not its type reads the rest.
    pub fn id(&self) -> &str {
        &self.id
    }

    // Whether the person has had enough of it. One its type does not read says so in the form it came in.
    pub fn is_dismissed(&self) -> bool {
        match &self.told {
            Told::Read { dismissed, .. } => *dismissed,
            Told::Hidden(kept) => kept.get("dismissed") == Some(&Json::Bool(true)),
        }
    }

    // The notice among another replica's, at a place of its own there, telling what it told.
    pub fn moved_to(self, handle: Handle, position: u64) -> Self {
        Self {
            handle,
            position,
            ..self
        }
    }

    // Whether no read shows the notice: its type does not read what it holds.
    pub fn is_hidden(&self) -> bool {
        match &self.told {
            Told::Read { .. } => false,
            Told::Hidden(_) => true,
        }
    }

    // What the notice tells of; none where its type does not read it.
    pub fn content(&self) -> Option<&NoticeContent> {
        match &self.told {
            Told::Read { content, .. } => Some(content),
            Told::Hidden(_) => None,
        }
    }

    // What the notice tells that no dismissal has met: all of it, or after one only what folded into it since. None where it stands dismissed, and none where its type does not read it.
    pub fn undismissed_content(&self) -> Vec<&NoticeContent> {
        let Told::Read {
            content, dismissed, ..
        } = &self.told
        else {
            return Vec::new();
        };
        if *dismissed {
            return Vec::new();
        }

        match self.dismissed_dependents {
            None => vec![&**content],
            Some(met) => content.dependents().iter().skip(met as usize).collect(),
        }
    }

    // Why it was refused, by the word the law has for it; none where its type does not read it.
    pub fn code(&self) -> Option<&str> {
        match &self.told {
            Told::Read { code, .. } => Some(code),
            Told::Hidden(_) => None,
        }
    }

    // What the service said beside the code; none where it said nothing, or where its type does not read it.
    pub fn detail(&self) -> Option<&Json> {
        match &self.told {
            Told::Read { detail, .. } => detail.as_ref(),
            Told::Hidden(_) => None,
        }
    }

    // The scope whose product's reads show the notice; none where no read does, since its type does not read it or its product dismissed it.
    pub fn shown_in(&self) -> Option<&ScopeRef> {
        match &self.told {
            Told::Read {
                scope,
                dismissed: false,
                ..
            } => Some(scope),
            Told::Read {
                dismissed: true, ..
            }
            | Told::Hidden(_) => None,
        }
    }

    // Whether a product's read shows the notice: its type reads it, it tells of a refusal in one of the product's scopes, and the product has not dismissed it.
    pub fn is_shown_to(&self, registry: &Registry, product: &ProductName) -> bool {
        let owning = self.shown_in().and_then(|scope| registry.owning_product(scope));
        owning.is_some_and(|owning| owning.name() == product)
    }

    // The notice as its product dismissed it: no read shows it until content folds into it again. One dismissed already is the same notice.
    pub fn dismissed(mut self) -> Self {
        match &mut self.told {
            Told::Read { dismissed, .. } => *dismissed = true,
            Told::Hidden(_) => {}
        }

        self
    }

    // The notice once its product dismissed what it had read of it. Where more folded in since, the notice stands and tells that alone. A reading older than the last dismissal takes nothing of that back.
    pub fn dismissed_as_read(self, read: &ReadNotice) -> Self {
        let held = self.content().map_or(0, |content| content.dependents().len() as u64);
        let Some(met) = read.dependents().filter(|met| *met < held && !self.is_dismissed()) else {
            return self.dismissed();
        };

        Self {
            dismissed_dependents: self.dismissed_dependents.max(Some(met)),
            ..self
        }
    }

    // The notice as whoever reads it now met it.
    pub fn as_read(&self) -> ReadNotice {
        match self.content() {
            Some(content) => ReadNotice::new(&self.id, content.dependents().len() as u64),
            None => ReadNotice::whole(&self.id),
        }
    }

    // The law's form: what the notice tells, or what a hidden one holds as it came.
    pub fn to_json(&self) -> Json {
        match &self.told {
            Told::Hidden(kept) => kept.clone(),
            Told::Read {
                scope,
                code,
                detail,
                content,
                at,
                dismissed,
            } => {
                let mut notice = ObjectBuilder::new()
                    .str("id", &self.id)
                    .str("scope", &scope.to_string())
                    .str("code", code)
                    .json("content", content.to_json())
                    .count("at", *at);
                if let Some(detail) = detail {
                    notice = notice.json("detail", detail.clone());
                }
                if *dismissed {
                    notice = notice.bool("dismissed", true);
                }

                notice.object()
            }
        }
    }

    pub fn canonical(&self) -> Canonical {
        Canonical::new(&self.to_json())
    }
}

impl Entity for Notice {
    fn keys(&self) -> Vec<Key> {
        vec![Self::key(&self.handle, &self.id)]
    }

    // A notice from its body: the law's form of it, and beside that the position a store keeps for it. Its id is its form's to say, and `read` holds its key to it.
    fn decode(bodies: &Bodies<'_>, registry: &Registry) -> Result<Self, BodyError> {
        let body = bodies.whole();
        let json = body.json()?;
        let members = Members::new(
            Self::TABLE,
            "body",
            &json,
            &["dismissedDependents", "notice", "position"],
        )?;

        let position = members.count("position")?;
        let law = members.required("notice")?;
        let notice = Self::new(body.key().handle()?, position, registry, law);
        let notice = notice.ok_or_else(|| members.not_a("notice", "a notice with its id"))?;
        let dismissed_dependents = match members.get("dismissedDependents") {
            Some(_) => Some(members.count("dismissedDependents")?),
            None => None,
        };

        Ok(Self {
            dismissed_dependents,
            ..notice
        })
    }
}

impl Stored for Notice {
    // A notice carries its position among its replica's, and the gesture id its own id holds: `notice:<local id>`. The law's form stands whole beside its position.
    fn stored(&self) -> Vec<StoredRecord> {
        let mut body = ObjectWriter::new();
        if let Some(met) = self.dismissed_dependents {
            body.count("dismissedDependents", met);
        }
        body.canonical("notice", &self.canonical());
        body.count("position", self.position);
        let body = Body::new(Self::key(&self.handle, &self.id), body.finish());

        let local_id = self.id.strip_prefix("notice:").and_then(LocalId::parse);
        let gesture = local_id.map(|local_id| SearchKey::gesture(local_id.gesture()));
        let position = SearchKey::position(&self.handle, self.position);

        vec![StoredRecord::new(
            body,
            iter::once(position).chain(gesture).collect(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::ReplicaId;

    use super::*;

    // A walk of a replica's positions meets a notice at the search key its position ends. One that ends with none is no notice's, and says so: the next notice is given no place after it. Nor is it after the last safe count, where the next would be a number no build reads back, or after any number past that.
    #[test]
    fn a_notices_position_is_the_one_the_search_key_it_was_met_at_ends_with() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let at_a_text = SearchKey::positions(&handle).then(KeyPart::text("last"));

        let seventh = Notice::met_position(&SearchKey::position(&handle, 7));
        let of_no_position = Notice::met_position(&SearchKey::positions(&handle));
        let of_a_text = Notice::met_position(&at_a_text);

        let last_followed = SearchKey::position(&handle, 9_007_199_254_740_990);
        let last_followed = Notice::met_position(&last_followed);
        let last_safe_count = SearchKey::position(&handle, 9_007_199_254_740_991);
        let last_safe_count = Notice::met_position(&last_safe_count);
        let last_number = Notice::met_position(&SearchKey::position(&handle, u64::MAX));

        let names = "a position another notice can follow, which the search key of a replica's notices ends with";
        let no_position = BodyError::from(KeyError::new(Table::Notice, 2, names));
        assert_eq!([seventh, last_followed], [Ok(7), Ok(9_007_199_254_740_990)]);
        assert_eq!(
            [of_no_position, of_a_text, last_safe_count, last_number],
            [
                Err(no_position.clone()),
                Err(no_position.clone()),
                Err(no_position.clone()),
                Err(no_position)
            ]
        );
    }

    // The number a commit bounds a delta by is held to the form it counts: the law's form of a notice one of whose dependents holds the delta, which the store's body keeps one container down.
    #[test]
    fn a_dependents_delta_lies_as_many_containers_down_in_a_notice_as_a_commit_counts() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        let delta = r#"{"t":"card","id":"cardAAAA0001","born":"5000:0:r_aaaaaaaaaaaa",
                        "f":{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}"#;
        let law = format!(
            r#"{{"id":"notice:g1/0","scope":"self/probe","code":"invalid","at":1000,
                 "content":{{"dependents":[{{"d":[{delta}]}}]}}}}"#
        );
        let law = Json::parse(law.as_bytes()).unwrap();
        let notice = Notice::new(handle, 0, &registry, &law).unwrap();

        let form = Json::parse(notice.canonical().as_str().as_bytes()).unwrap();
        let stored = notice.stored();
        let body = stored[0].body().json().unwrap();
        let delta = Json::parse(delta.as_bytes()).unwrap();

        assert!(!notice.is_hidden());
        assert_eq!(
            form.depth(),
            delta.depth() + NoticeContent::CONTAINERS_OVER_A_DELTA
        );
        assert_eq!(body.depth(), form.depth() + 1);
    }

    // A notice is dismissed, content folds into it, and a sign-in moves it to another replica. Read back there, it still tells what came since the dismissal from what that met, and its law's form says nothing of it.
    #[test]
    fn what_a_dismissal_met_is_known_wherever_the_notice_is_moved_and_stored() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let handle = |id: &str| Handle::new(&ReplicaId::new(id).unwrap());

        let content = |title: &str| {
            let written = format!(
                r#"{{"d":[{{"t":"card","id":"card0001","born":"5000:0:r_aaaaaaaaaaaa",
                            "f":{{"title":["{title}","5000:0:r_aaaaaaaaaaaa"]}}}}]}}"#
            );
            let written = Json::parse(written.as_bytes()).unwrap();
            NoticeContent::decode(&registry, &ScopeRef::new("self/probe").unwrap(), &written)
                .unwrap()
        };
        let refused = Notice::refused(
            handle("rp_00000000000000000000000000000001"),
            0,
            &LocalId::parse("g1/0").unwrap(),
            ScopeRef::new("self/probe").unwrap(),
            "invalid",
            content("First title"),
            1000,
        );

        let folded = refused.with_folded(vec![content("Next title")]);
        assert_eq!(
            folded.undismissed_content(),
            vec![folded.content().unwrap()]
        );

        // A reading from before the fold finds a dismissed notice the same, so it is written no second time.
        let dismissed = folded.dismissed();
        let before = ReadNotice::new(dismissed.id(), 0);
        assert_eq!(dismissed.clone().dismissed_as_read(&before), dismissed);

        let folded = dismissed.with_folded(vec![content("Newer title")]);
        let moved = folded.moved_to(handle("rp_00000000000000000000000000000002"), 4);
        let stored = moved.stored();
        let read = Notice::read(stored[0].body(), &[], &registry).unwrap();
        assert_eq!(read.undismissed_content(), [&content("Newer title")]);
        assert_eq!(read, moved);

        let law: Vec<Box<str>> = read
            .to_json()
            .as_object()
            .unwrap()
            .members()
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        assert_eq!(law, ["at", "code", "content", "id", "scope"].map(Box::from));

        assert!(read.dismissed().undismissed_content().is_empty());
    }
}

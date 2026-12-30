use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use actions::errors::{
    BlockFailure, CallFailure, ClosingFailure, ForkFailure, GalleryFailure, ReadFailure,
};
use axum::http::StatusCode;
use binding::errors::{BindError, CallRefusal, StoredAccountError};
use domain::errors::{AskError, BlockError, ForkError, IdError as DomainIdError, TextError};
use domain::ids::TreeId;
use domain::records::Parent;
use service_shell::errors::{InternalError, StartError as HostError, UnreadBody};
use service_shell::public::app_admission::AppInadmissible;
use service_web::failure::{BodyFault, Failure};
use sync_server::errors::{CallError, StoreFault};

use crate::public::pages::shell::ShellFile;

// Why the service never served: the web it serves pages from, roadmap's own rails, or a step every product's start has.
#[derive(Debug)]
pub enum StartError {
    WebRootUnread(UnreadShell),
    WebRootUnmarked(UnmarkedShell),
    Binding(BindError),
    Host(HostError),
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WebRootUnread(unread) => write!(
                formatter,
                "WINDMILL_WEB_ROOT holds no web the pages can be served from: {unread}"
            ),
            Self::WebRootUnmarked(unmarked) => write!(
                formatter,
                "WINDMILL_WEB_ROOT holds no web the pages can be served from: {unmarked}"
            ),
            Self::Binding(error) => write!(formatter, "roadmap's rails did not bind: {error}"),
            Self::Host(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for StartError {}

impl From<HostError> for StartError {
    fn from(error: HostError) -> Self {
        Self::Host(error)
    }
}

impl From<UnreadShell> for StartError {
    fn from(unread: UnreadShell) -> Self {
        Self::WebRootUnread(unread)
    }
}

impl From<UnmarkedShell> for StartError {
    fn from(unmarked: UnmarkedShell) -> Self {
        Self::WebRootUnmarked(unmarked)
    }
}

// A page's shell the web root could not give: the file, where it was looked for, and why. No roadmap's text.
#[derive(Debug)]
pub struct UnreadShell {
    file: ShellFile,
    path: PathBuf,
    error: io::Error,
}

impl UnreadShell {
    pub fn new(file: ShellFile, path: PathBuf, error: io::Error) -> Self {
        Self { file, path, error }
    }
}

impl fmt::Display for UnreadShell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the web root's {} was not read from {}: {}",
            self.file.name(),
            self.path.display(),
            self.error
        )
    }
}

impl Error for UnreadShell {}

// The marker a shell as read lacks: its start, or an end after its start.
#[derive(Clone, Copy, Debug)]
pub enum MissingMarker {
    Start,
    End,
}

// A shell as read with no place for a page's content: the file, and the marker it lacks.
#[derive(Debug)]
pub struct UnmarkedShell {
    file: ShellFile,
    missing: MissingMarker,
}

impl UnmarkedShell {
    pub fn new(file: ShellFile, missing: MissingMarker) -> Self {
        Self { file, missing }
    }

    pub fn missing(&self) -> MissingMarker {
        self.missing
    }
}

impl fmt::Display for UnmarkedShell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.file;
        match self.missing {
            MissingMarker::Start => write!(
                formatter,
                "the web root's {} holds no {}",
                file.name(),
                file.start_marker()
            ),
            MissingMarker::End => write!(
                formatter,
                "the web root's {} holds no {} after its {}",
                file.name(),
                file.end_marker(),
                file.start_marker()
            ),
        }
    }
}

impl Error for UnmarkedShell {}

// The read that fills a page, failed, named by its page.
#[derive(Debug)]
pub enum ContentFault {
    Share(ReadFailure),
    Gallery(GalleryFailure),
}

impl ContentFault {
    pub fn file(&self) -> ShellFile {
        match self {
            Self::Share(_) => ShellFile::Index,
            Self::Gallery(_) => ShellFile::Gallery,
        }
    }
}

impl fmt::Display for ContentFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Share(failure) => write!(formatter, "the shared roadmap was not read: {failure}"),
            Self::Gallery(failure) => write!(formatter, "the gallery was not read: {failure}"),
        }
    }
}

impl Error for ContentFault {}

// Why a page went out without its content, each cause once, the file named by the cause that holds it.
#[derive(Debug)]
pub enum PageFault {
    // Its read failed: its shell went out with its stand-in between the markers, or as read where it has none.
    ReadFailed {
        failure: ContentFault,
        stand_in: bool,
    },
    // Its shell lacked a marker, so it went out as read.
    Unmarked(UnmarkedShell),
    // Its shell lacked a marker and its read failed too, so it went out as read.
    UnmarkedAndReadFailed {
        missing: MissingMarker,
        failure: ContentFault,
    },
}

impl PageFault {
    pub fn failure(&self) -> Option<&ContentFault> {
        match self {
            Self::ReadFailed { failure, .. } | Self::UnmarkedAndReadFailed { failure, .. } => {
                Some(failure)
            }
            Self::Unmarked(_) => None,
        }
    }
}

impl fmt::Display for PageFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadFailed {
                failure,
                stand_in: false,
            } => write!(
                formatter,
                "{failure}, so {} went out as read",
                failure.file().name()
            ),
            Self::ReadFailed {
                failure,
                stand_in: true,
            } => write!(
                formatter,
                "{failure}, so {} went out saying it didn't load",
                failure.file().name()
            ),
            Self::Unmarked(unmarked) => write!(formatter, "{unmarked}, so it went out as read"),
            Self::UnmarkedAndReadFailed { missing, failure } => {
                let unmarked = UnmarkedShell::new(failure.file(), *missing);
                write!(
                    formatter,
                    "{unmarked}, and {failure}, so it went out as read"
                )
            }
        }
    }
}

impl Error for PageFault {}

// Why a page was not made at all: its shell was not read, and its read failed too or not.
#[derive(Debug)]
pub struct UnmadePage {
    unread: UnreadShell,
    failure: Option<ContentFault>,
}

impl UnmadePage {
    pub fn new(unread: UnreadShell, failure: Option<ContentFault>) -> Self {
        Self { unread, failure }
    }
}

impl fmt::Display for UnmadePage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unread = &self.unread;
        match &self.failure {
            None => write!(formatter, "{unread}"),
            Some(failure) => write!(formatter, "{unread}, and {failure}"),
        }
    }
}

impl Error for UnmadePage {}

// What a sign-up fork door answers in place of its success: what any internal door refuses, or a refusal of its own.
#[derive(Debug)]
pub enum SignupError {
    Asked(InternalError),
    Source(DomainIdError),
    NoSource(TreeId),
    Describe(ReadFailure),
    Fork(ForkFailure),
}

impl fmt::Display for SignupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Asked(error) => write!(formatter, "{error}"),
            Self::Source(error) => write!(formatter, "the source is no tree id: {error}"),
            Self::NoSource(tree) => write!(
                formatter,
                "{} is no open roadmap's root: link the root of an open roadmap",
                tree.text()
            ),
            Self::Describe(failure) => write!(formatter, "{failure}"),
            Self::Fork(failure) => write!(formatter, "{failure}"),
        }
    }
}

impl Error for SignupError {}

impl From<InternalError> for SignupError {
    fn from(error: InternalError) -> Self {
        Self::Asked(error)
    }
}

impl From<ReadFailure> for SignupError {
    fn from(failure: ReadFailure) -> Self {
        Self::Describe(failure)
    }
}

impl From<ForkFailure> for SignupError {
    fn from(failure: ForkFailure) -> Self {
        Self::Fork(failure)
    }
}

// A plant fails as the apps' fork does; a source nobody may read is no source.
impl From<SignupError> for Failure {
    fn from(error: SignupError) -> Self {
        match error {
            SignupError::Asked(asked) => Self::from(asked),
            SignupError::Source(_) => Self::refused_quoting(
                StatusCode::BAD_REQUEST,
                "invalid",
                &error,
                "the source is no tree id".to_owned(),
            ),
            SignupError::NoSource(_) | SignupError::Describe(ReadFailure::NoSuchTree(_)) => {
                Self::refused(StatusCode::NOT_FOUND, "no-source", &error)
            }
            SignupError::Describe(failure) => ApiError::from(failure).into_failure(),
            SignupError::Fork(failure) => ApiError::from(failure).into_failure(),
        }
    }
}

// What a REST request sent that its route takes nothing from, worded from what was sent.
#[derive(Debug)]
pub enum SentError {
    Tree(String),
    Card(String),
    Body(serde_json::Error),
    CopyId(DomainIdError),
    CopyTitle(TextError),
    Request(DomainIdError),
    KeyNotText,
    RequestsDiffer { body: String, header: String },
    NoRequest,
    SignedOut { to: &'static str },
    ContentType { sent: Option<String> },
}

impl SentError {
    // The refusal as its line tells it: nothing a body said, which may be a roadmap's text in the wrong place.
    pub fn logged(&self) -> String {
        match self {
            Self::Body(error) => BodyFault::new(error).to_string(),
            Self::CopyId(_) => "the copy's id is no tree id".to_owned(),
            Self::Request(_) => "the request id is not one".to_owned(),
            Self::RequestsDiffer { .. } => {
                "the body's requestId and the Idempotency-Key name two requests".to_owned()
            }
            Self::Tree(_)
            | Self::Card(_)
            | Self::CopyTitle(_)
            | Self::KeyNotText
            | Self::NoRequest
            | Self::SignedOut { .. }
            | Self::ContentType { .. } => self.to_string(),
        }
    }
}

impl fmt::Display for SentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tree(sent) => write!(formatter, "no such tree: {sent} is no tree id"),
            Self::Card(sent) => write!(
                formatter,
                "no such card: {sent} is no tree id followed by .png"
            ),
            Self::Body(error) => {
                write!(
                    formatter,
                    "the body is not the JSON object the route takes: {error}"
                )
            }
            Self::CopyId(error) => write!(formatter, "the copy's id is refused: {error}"),
            Self::CopyTitle(error) => write!(formatter, "the copy's title is refused: {error}"),
            Self::Request(error) => write!(formatter, "{error}"),
            Self::KeyNotText => write!(
                formatter,
                "the Idempotency-Key must be visible ASCII text: send the id as requestId in the body instead"
            ),
            Self::RequestsDiffer { body, header } => write!(
                formatter,
                "the body's requestId {body} and the Idempotency-Key {header} name two requests: send one, or the same id in both"
            ),
            Self::NoRequest => write!(
                formatter,
                "send a requestId in the body or an Idempotency-Key header: a fork is made once for each request id"
            ),
            Self::SignedOut { to } => write!(formatter, "sign in to {to}"),
            Self::ContentType { sent: None } => write!(
                formatter,
                "a fork is sent as JSON, with Content-Type: application/json; got no Content-Type"
            ),
            Self::ContentType { sent: Some(sent) } => write!(
                formatter,
                "a fork is sent as JSON, with Content-Type: application/json; got {sent}"
            ),
        }
    }
}

impl Error for SentError {}

// Where a roadmap that is no root hangs, and the root it hangs under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HangingPlace {
    parent: Parent,
    root: TreeId,
}

impl HangingPlace {
    pub fn new(parent: Parent, root: TreeId) -> Self {
        Self { parent, root }
    }

    pub fn parent(&self) -> &Parent {
        &self.parent
    }

    pub fn root(&self) -> TreeId {
        self.root
    }
}

// Why a REST route or a page did not answer, with where the roadmap asked for hangs if it had to be a root.
#[derive(Debug)]
pub struct ApiError {
    failure: Failure,
    hangs: Option<HangingPlace>,
}

impl ApiError {
    pub fn failure(&self) -> &Failure {
        &self.failure
    }

    pub fn into_failure(self) -> Failure {
        self.failure
    }

    pub fn hangs(&self) -> Option<&HangingPlace> {
        self.hangs.as_ref()
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.failure)
    }
}

impl Error for ApiError {}

impl From<Failure> for ApiError {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            hangs: None,
        }
    }
}

// An internal door tells the failure alone, as it tells every other.
impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        error.failure
    }
}

impl From<UnreadBody> for ApiError {
    fn from(unread: UnreadBody) -> Self {
        Self::from(Failure::from(&unread))
    }
}

impl From<AppInadmissible> for ApiError {
    fn from(inadmissible: AppInadmissible) -> Self {
        Self::from(Failure::from(inadmissible))
    }
}

impl From<SentError> for ApiError {
    fn from(error: SentError) -> Self {
        let (status, code) = match &error {
            SentError::Tree(_) => (StatusCode::NOT_FOUND, "no-such-tree"),
            SentError::Card(_) => (StatusCode::NOT_FOUND, "no-such-card"),
            SentError::Body(_) => (StatusCode::BAD_REQUEST, "bad-body"),
            SentError::CopyId(_) => (StatusCode::BAD_REQUEST, "bad-id"),
            SentError::CopyTitle(_) => (StatusCode::BAD_REQUEST, "bad-title"),
            SentError::Request(_)
            | SentError::KeyNotText
            | SentError::RequestsDiffer { .. }
            | SentError::NoRequest => (StatusCode::BAD_REQUEST, "bad-request-id"),
            SentError::SignedOut { .. } => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            SentError::ContentType { .. } => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, "bad-content-type")
            }
        };

        Self::from(Failure::refused_quoting(
            status,
            code,
            &error,
            error.logged(),
        ))
    }
}

impl From<AskError> for ApiError {
    fn from(error: AskError) -> Self {
        let code = match &error {
            AskError::Limit { .. } => "bad-limit",
            AskError::Offset { .. } => "bad-offset",
            AskError::Since { .. } => "bad-since",
            AskError::Cursor { .. } => "bad-cursor",
        };

        Self::from(Failure::refused(StatusCode::BAD_REQUEST, code, &error))
    }
}

impl From<ReadFailure> for ApiError {
    fn from(failure: ReadFailure) -> Self {
        let failure = match failure {
            ReadFailure::NoSuchTree(_) => {
                Failure::refused(StatusCode::NOT_FOUND, "no-such-tree", &failure)
            }
            ReadFailure::Store(StoreFault::Transient(_))
            | ReadFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Failure::busy(&failure)
            }
            ReadFailure::Store(StoreFault::Fault(_))
            | ReadFailure::Account(
                StoredAccountError::Store(StoreFault::Fault(_))
                | StoredAccountError::Codec(_)
                | StoredAccountError::Roadmap(_)
                | StoredAccountError::Account(_)
                | StoredAccountError::Folders(_),
            ) => Failure::fault(&failure),
        };

        Self::from(failure)
    }
}

impl From<StoreFault> for ApiError {
    fn from(fault: StoreFault) -> Self {
        let failure = match fault {
            StoreFault::Transient(_) => Failure::busy(&fault),
            StoreFault::Fault(_) => Failure::fault(&fault),
        };

        Self::from(failure)
    }
}

impl From<BlockFailure> for ApiError {
    fn from(failure: BlockFailure) -> Self {
        match failure {
            BlockFailure::Store(fault) => Self::from(fault),
            BlockFailure::Account(error) => Self::from(ReadFailure::from(error)),
            BlockFailure::Refused(refusal @ BlockError::NoSuchTree { .. }) => Self::from(
                Failure::refused(StatusCode::NOT_FOUND, "no-such-tree", &refusal),
            ),
            BlockFailure::Refused(refusal @ BlockError::Limit { .. }) => Self::from(
                Failure::refused(StatusCode::CONFLICT, "block-limit", &refusal),
            ),
        }
    }
}

impl From<GalleryFailure> for ApiError {
    fn from(failure: GalleryFailure) -> Self {
        let failure = match failure {
            GalleryFailure::Store(StoreFault::Transient(_))
            | GalleryFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Failure::busy(&failure)
            }
            GalleryFailure::Store(StoreFault::Fault(_))
            | GalleryFailure::Account(
                StoredAccountError::Store(StoreFault::Fault(_))
                | StoredAccountError::Codec(_)
                | StoredAccountError::Roadmap(_)
                | StoredAccountError::Account(_)
                | StoredAccountError::Folders(_),
            ) => Failure::fault(&failure),
        };

        Self::from(failure)
    }
}

impl From<UnmadePage> for ApiError {
    fn from(unmade: UnmadePage) -> Self {
        Self::from(Failure::fault(&unmade))
    }
}

impl From<&CallFailure> for ApiError {
    fn from(failure: &CallFailure) -> Self {
        let told = match failure {
            CallFailure::Declined
            | CallFailure::Unserved(_)
            | CallFailure::Exchanges { .. }
            | CallFailure::Call(CallError::Transient(StoreFault::Transient(_))) => {
                Failure::busy(failure)
            }
            CallFailure::Caller(_)
            | CallFailure::Call(
                CallError::Transient(StoreFault::Fault(_)) | CallError::Unrecorded { .. },
            ) => Failure::fault(failure),
        };

        Self::from(told)
    }
}

impl From<ClosingFailure> for ApiError {
    fn from(failure: ClosingFailure) -> Self {
        match failure {
            ClosingFailure::NoSuchTree(_) => Self::from(Failure::refused(
                StatusCode::NOT_FOUND,
                "no-such-tree",
                &failure,
            )),
            ClosingFailure::TooLarge { .. } => {
                Self::from(Failure::failed(StatusCode::CONFLICT, "too-large", &failure))
            }
            ClosingFailure::Crowded { .. } => Self::from(Failure::busy(&failure)),
            ClosingFailure::Unanswered { .. } => Self::from(Failure::fault(&failure)),
            ClosingFailure::Call(called) => Self::from(&called),
            ClosingFailure::Store(fault) => Self::from(fault),
            ClosingFailure::Account(error) => Self::from(ReadFailure::from(error)),
        }
    }
}

// A fork's failure, told alike by the apps' route and the sign-up plant; a non-root also names where it hangs.
impl From<ForkFailure> for ApiError {
    fn from(failure: ForkFailure) -> Self {
        let conflict = |code: &'static str| Failure::refused(StatusCode::CONFLICT, code, &failure);

        let told = match &failure {
            ForkFailure::Refused(CallRefusal::Own(ForkError::NoSuchTree { .. })) => {
                Failure::refused(StatusCode::NOT_FOUND, "no-source", &failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::NotARoot { place, root, .. })) => {
                return Self {
                    failure: conflict("not-a-root"),
                    hangs: Some(HangingPlace::new(place.clone(), *root)),
                };
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::TreeIdTaken { .. })) => {
                conflict("id-taken")
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::OverCapacity { .. })) => {
                conflict("cap")
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::SourceMoved { .. })) => {
                conflict("source-moved")
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::CopyGone { .. })) => {
                conflict("copy-gone")
            }
            ForkFailure::Refused(CallRefusal::RequestConflict) => conflict("request-conflict"),
            ForkFailure::Refused(CallRefusal::TooLarge) => conflict("too-large"),
            ForkFailure::Stored(_) => {
                Failure::failed(StatusCode::CONFLICT, "fork-failed", &failure)
            }
            ForkFailure::Call(called) => return Self::from(called),
            ForkFailure::Crowded { .. }
            | ForkFailure::Refused(CallRefusal::RequestRunning)
            | ForkFailure::Store(StoreFault::Transient(_))
            | ForkFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Failure::busy(&failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::NotGranted))
            | ForkFailure::Store(StoreFault::Fault(_))
            | ForkFailure::Account(
                StoredAccountError::Store(StoreFault::Fault(_))
                | StoredAccountError::Codec(_)
                | StoredAccountError::Roadmap(_)
                | StoredAccountError::Account(_)
                | StoredAccountError::Folders(_),
            ) => Failure::fault(&failure),
        };

        Self::from(told)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use actions::errors::StoredFailure;
    use axum::http::header::CONTENT_TYPE;
    use axum::http::{HeaderMap, HeaderValue};
    use domain::errors::{Capacity, CopyId};
    use domain::ids::{AccountId as DomainAccount, RequestId, StepId};
    use serde_json::{Value, json};
    use service_process::telemetry::CapturedLines;
    use service_shell::internal::doors::InternalDoor;
    use service_web::failure::Sender;
    use sync_server::errors::{AdapterReport, EngineRefusal, FaultCause, TransientCause};

    use super::*;
    use crate::internal::routes::signup_forks::SignupForkIn;
    use crate::product::ROADMAP;
    use crate::public::routes::fork_tree::ForkTreeIn;
    use crate::public::routes::{AppRoute, ErrorOut};

    #[test]
    fn a_title_in_the_wrong_place_is_told_to_the_app_that_sent_it_alone_and_never_logged() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let title = br#""Learn to sail""#;
        let mut json = HeaderMap::new();
        json.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        let as_body = ApiError::from(ForkTreeIn::new(&json, title).err().unwrap());
        let as_id = ForkTreeIn::new(&json, br#"{"id": "Learn to sail"}"#).unwrap();
        let as_id = ApiError::from(as_id.asked(TreeId::derived(1)).err().unwrap());
        let planted = serde_json::from_slice::<SignupForkIn>(title).map_err(InternalError::Body);
        let planted = planted.err().unwrap();
        let cut_short = serde_json::from_slice::<SignupForkIn>(b"{").map_err(InternalError::Body);
        let source = TreeId::new("Learn to sail").map_err(SignupError::Source);

        let told = [
            as_body.failure().sentence(ROADMAP.service(), Sender::App),
            as_id.failure().sentence(ROADMAP.service(), Sender::App),
        ];
        let told_to_the_platform = planted.to_string();
        let began = Instant::now();
        let plant = InternalDoor::new(ROADMAP, "plant_signup_fork");
        AppRoute::ForkTree.answer(began, Err(as_body));
        AppRoute::ForkTree.answer(began, Err(as_id));
        plant.answer(began, Err(planted));
        plant.answer(began, Err(cut_short.err().unwrap()));
        plant.answer(began, Err(source.err().unwrap()));

        let captured = captured.lines();
        let logged: Vec<Value> = captured
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["error"].take())
            .collect();
        assert_eq!(told.map(|told| told.contains("Learn to sail")), [true; 2]);
        assert_eq!(
            told_to_the_platform,
            "the body is not what the door takes at line 1 column 15"
        );
        assert_eq!(
            logged,
            [
                "the body is not what the door takes at line 1 column 15",
                "the copy's id is no tree id",
                "the body is not what the door takes at line 1 column 15",
                "the body ends early, at line 1 column 1",
                "the source is no tree id",
            ]
        );
    }

    #[test]
    fn both_fork_doors_tell_each_failure_by_one_code_status_and_outcome() {
        let failures = || {
            let tree = |id: u64| TreeId::derived(id);
            let transient = || {
                StoreFault::Transient(TransientCause::Connection(AdapterReport::new(
                    "postgres", "Big lag",
                )))
            };
            let fault = || {
                StoreFault::Fault(FaultCause::Adapter(AdapterReport::new(
                    "postgres",
                    "Big outage",
                )))
            };
            let request = RequestId::new("fork-1").unwrap();
            [
                ForkFailure::from(ForkError::NoSuchTree { tree: tree(1) }),
                ForkFailure::from(ForkError::NotARoot {
                    tree: tree(2),
                    place: Parent::new(tree(1), StepId::new("big-task").unwrap()),
                    root: tree(1),
                }),
                ForkFailure::from(ForkError::TreeIdTaken {
                    tree: tree(0xb1),
                    id: CopyId::Asked,
                }),
                ForkFailure::from(ForkError::OverCapacity {
                    source: tree(1),
                    capacity: Capacity::Steps,
                    count: 600,
                    max: 500,
                }),
                ForkFailure::from(ForkError::SourceMoved { tree: tree(1) }),
                ForkFailure::from(ForkError::CopyGone { tree: tree(0xb1) }),
                ForkFailure::Stored(StoredFailure::new(request, Some("forbidden"))),
                ForkFailure::Refused(CallRefusal::RequestConflict),
                ForkFailure::Refused(CallRefusal::TooLarge),
                ForkFailure::Crowded { most: 1 },
                ForkFailure::Refused(CallRefusal::RequestRunning),
                ForkFailure::Call(CallFailure::Unserved(EngineRefusal::QueueFull)),
                ForkFailure::Call(CallFailure::Exchanges { most: 16 }),
                ForkFailure::Call(CallFailure::Call(CallError::Transient(transient()))),
                ForkFailure::Store(transient()),
                ForkFailure::Account(StoredAccountError::Store(transient())),
                ForkFailure::from(ForkError::NotGranted),
                ForkFailure::Call(CallFailure::Caller(DomainAccount::new("John/Doe"))),
                ForkFailure::Call(CallFailure::Call(CallError::Transient(fault()))),
                ForkFailure::Call(CallFailure::Call(CallError::Unrecorded {
                    fault: fault(),
                    recording: Box::new(fault()),
                })),
                ForkFailure::Store(fault()),
                ForkFailure::Account(StoredAccountError::Store(fault())),
            ]
        };

        let rest: Vec<(u16, &str, &str)> = failures()
            .map(|failure| {
                let failure = ApiError::from(failure).into_failure();
                (
                    failure.status().as_u16(),
                    failure.code(),
                    failure.outcome().name(),
                )
            })
            .into_iter()
            .collect();
        let plant: Vec<(u16, &str, &str)> = failures()
            .map(|failure| {
                let failure = Failure::from(SignupError::Fork(failure));
                (
                    failure.status().as_u16(),
                    failure.code(),
                    failure.outcome().name(),
                )
            })
            .into_iter()
            .collect();
        let [_, not_a_root, ..] = failures();
        let not_a_root = serde_json::to_value(ErrorOut::from(&ApiError::from(not_a_root))).unwrap();

        assert_eq!(
            rest,
            [
                (404, "no-source", "refused"),
                (409, "not-a-root", "refused"),
                (409, "id-taken", "refused"),
                (409, "cap", "refused"),
                (409, "source-moved", "refused"),
                (409, "copy-gone", "refused"),
                (409, "fork-failed", "failed"),
                (409, "request-conflict", "refused"),
                (409, "too-large", "refused"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
            ]
        );
        assert_eq!(plant, rest);
        assert_eq!(
            not_a_root,
            json!({
                "error": "t_0000000000000002 hangs from step big-task of t_0000000000000001: fork its root t_0000000000000001, which copies it too",
                "code": "not-a-root",
                "parent": {"tree": "t_0000000000000001", "step": "big-task"},
                "root": "t_0000000000000001",
            })
        );
    }
}

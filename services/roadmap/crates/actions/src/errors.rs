use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

use binding::calls::built::CallAnswer;
use binding::calls::planned::{
    AdmitPart, AdmitScope, CallPlan, LandedAdmits, PlannedFailure, PlannedRefusal,
};
use binding::calls::settle_reach::RootGone;
use binding::errors::{CallRefusal, StoredAccountError, StoredRefusal};
use domain::errors::{BlockError, ForkError, PlanError, RefreshError};
use domain::ids::{AccountId, RequestId, StepId, TreeId, TreeSeq};
use domain::intent::MetaRegister;
use sync_server::errors::{CallError, EngineRefusal, StoreFault};
use sync_server::refusal::RefusalCode;

// Why a listing worker's action did not finish.
#[derive(Debug)]
pub enum RefreshFailure {
    Store(StoreFault),
    Account(StoredAccountError),
    Claim(RefreshError),
    Contended {
        tree: Option<TreeId>,
        attempts: usize,
    },
}

impl fmt::Display for RefreshFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RefreshFailure::Store(fault) => write!(formatter, "{fault}"),
            RefreshFailure::Account(error) => write!(formatter, "{error}"),
            RefreshFailure::Claim(error) => write!(formatter, "{error}"),
            RefreshFailure::Contended {
                tree: Some(tree),
                attempts,
            } => write!(
                formatter,
                "the refresh of {} moved under each of {attempts} attempts",
                tree.text()
            ),
            RefreshFailure::Contended {
                tree: None,
                attempts,
            } => write!(
                formatter,
                "another worker claimed the refresh found under each of {attempts} attempts"
            ),
        }
    }
}

impl Error for RefreshFailure {}

impl From<StoreFault> for RefreshFailure {
    fn from(fault: StoreFault) -> Self {
        RefreshFailure::Store(fault)
    }
}

impl From<StoredAccountError> for RefreshFailure {
    fn from(error: StoredAccountError) -> Self {
        RefreshFailure::Account(error)
    }
}

impl From<RefreshError> for RefreshFailure {
    fn from(error: RefreshError) -> Self {
        RefreshFailure::Claim(error)
    }
}

// Why a read did not answer: the store or the stored account failed it, or the caller may read no such tree.
#[derive(Debug)]
pub enum ReadFailure {
    Store(StoreFault),
    Account(StoredAccountError),
    NoSuchTree(TreeId),
}

impl fmt::Display for ReadFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadFailure::Store(fault) => write!(formatter, "{fault}"),
            ReadFailure::Account(error) => write!(formatter, "{error}"),
            ReadFailure::NoSuchTree(tree) => {
                write!(formatter, "no tree {} the caller may read", tree.text())
            }
        }
    }
}

impl Error for ReadFailure {}

impl ReadFailure {
    // The store failed the read for a moment: asked again, it may answer.
    pub fn is_transient(&self) -> bool {
        match self {
            ReadFailure::Store(fault) | ReadFailure::Account(StoredAccountError::Store(fault)) => {
                matches!(fault, StoreFault::Transient(_))
            }
            ReadFailure::Account(_) | ReadFailure::NoSuchTree(_) => false,
        }
    }
}

impl From<StoreFault> for ReadFailure {
    fn from(fault: StoreFault) -> Self {
        ReadFailure::Store(fault)
    }
}

impl From<StoredAccountError> for ReadFailure {
    fn from(error: StoredAccountError) -> Self {
        ReadFailure::Account(error)
    }
}

// Why an account's blocks were not read or changed: the store or the stored roadmaps failed it, or the press is refused.
#[derive(Debug)]
pub enum BlockFailure {
    Store(StoreFault),
    Account(StoredAccountError),
    Refused(BlockError),
}

impl fmt::Display for BlockFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BlockFailure::Store(fault) => write!(formatter, "{fault}"),
            BlockFailure::Account(error) => write!(formatter, "{error}"),
            BlockFailure::Refused(refusal) => write!(formatter, "{refusal}"),
        }
    }
}

impl Error for BlockFailure {}

impl From<StoreFault> for BlockFailure {
    fn from(fault: StoreFault) -> Self {
        BlockFailure::Store(fault)
    }
}

impl From<StoredAccountError> for BlockFailure {
    fn from(error: StoredAccountError) -> Self {
        BlockFailure::Account(error)
    }
}

impl From<BlockError> for BlockFailure {
    fn from(refusal: BlockError) -> Self {
        BlockFailure::Refused(refusal)
    }
}

// Why a roadmap was not closed, or not opened again: none is there, the engine was busy, or a failure.
#[derive(Debug)]
pub enum ClosingFailure {
    NoSuchTree(TreeId),
    Crowded { most: usize },
    TooLarge { root: TreeId },
    Unanswered { code: Option<Box<str>> },
    Call(CallFailure),
    Store(StoreFault),
    Account(StoredAccountError),
}

impl ClosingFailure {
    // What the root's call answered: done, or why its reach stands as it stood. It has no request, so none is refused.
    pub fn unless_done(
        root: TreeId,
        answer: CallAnswer<TreeId, RootGone>,
    ) -> Result<(), ClosingFailure> {
        match answer {
            CallAnswer::Done(_) => Ok(()),
            CallAnswer::Refused(CallRefusal::Own(RootGone)) => {
                Err(ClosingFailure::NoSuchTree(root))
            }
            CallAnswer::Refused(CallRefusal::TooLarge) => Err(ClosingFailure::TooLarge { root }),
            CallAnswer::Refused(CallRefusal::RequestConflict | CallRefusal::RequestRunning) => {
                Err(ClosingFailure::Unanswered { code: None })
            }
            CallAnswer::Undecoded { code } => Err(ClosingFailure::Unanswered { code }),
        }
    }
}

impl fmt::Display for ClosingFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClosingFailure::NoSuchTree(tree) => {
                write!(formatter, "no roadmap stands at {}", tree.text())
            }
            ClosingFailure::Crowded { most } => write!(
                formatter,
                "{most} roadmaps are being closed or opened already, as many as the engine runs at once: retry shortly"
            ),
            ClosingFailure::TooLarge { root } => write!(
                formatter,
                "too much hangs under {} for one admission, so its reach did not move",
                root.text()
            ),
            ClosingFailure::Unanswered { code: Some(code) } => {
                write!(formatter, "the engine refused the reach's call: `{code}`")
            }
            ClosingFailure::Unanswered { code: None } => {
                formatter.write_str("the reach's call answered no receipt")
            }
            ClosingFailure::Call(failure) => write!(formatter, "{failure}"),
            ClosingFailure::Store(fault) => write!(formatter, "{fault}"),
            ClosingFailure::Account(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for ClosingFailure {}

impl From<CallFailure> for ClosingFailure {
    fn from(failure: CallFailure) -> Self {
        ClosingFailure::Call(failure)
    }
}

impl From<StoreFault> for ClosingFailure {
    fn from(fault: StoreFault) -> Self {
        ClosingFailure::Store(fault)
    }
}

impl From<StoredAccountError> for ClosingFailure {
    fn from(error: StoredAccountError) -> Self {
        ClosingFailure::Account(error)
    }
}

// Why a gallery page has no answer: the store failed, or held what no listing's source decodes from.
#[derive(Debug)]
pub enum GalleryFailure {
    Store(StoreFault),
    Account(StoredAccountError),
}

impl fmt::Display for GalleryFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GalleryFailure::Store(fault) => write!(formatter, "{fault}"),
            GalleryFailure::Account(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for GalleryFailure {}

impl From<StoreFault> for GalleryFailure {
    fn from(fault: StoreFault) -> Self {
        GalleryFailure::Store(fault)
    }
}

impl From<StoredAccountError> for GalleryFailure {
    fn from(error: StoredAccountError) -> Self {
        GalleryFailure::Account(error)
    }
}

// Why a server-origin call has no answer: an admit failed, no turn was free for it, or the caller is no account.
#[derive(Debug)]
pub enum CallFailure {
    Declined,
    Call(CallError),
    Unserved(EngineRefusal),
    Exchanges { most: usize },
    Caller(AccountId),
}

impl fmt::Display for CallFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallFailure::Declined => formatter
                .write_str("the call's first admit declined: a head its plan read had moved"),
            CallFailure::Call(error) => write!(formatter, "{error}"),
            CallFailure::Unserved(refusal) => {
                write!(formatter, "the engine took no call: {refusal}")
            }
            CallFailure::Exchanges { most } => write!(
                formatter,
                "the caller has {most} exchanges under way already, as many as one account may: retry once one ends"
            ),
            CallFailure::Caller(caller) => {
                write!(
                    formatter,
                    "the account id {} is none the engine names",
                    caller.as_str()
                )
            }
        }
    }
}

impl Error for CallFailure {}

impl From<PlannedFailure> for CallFailure {
    fn from(failure: PlannedFailure) -> Self {
        match failure {
            PlannedFailure::Declined => CallFailure::Declined,
            PlannedFailure::Call(error) => CallFailure::Call(error),
        }
    }
}

// Why a fork answered no copy: crowded out, refused before anything was written or by its stored answer, or failed.
#[derive(Debug)]
pub enum ForkFailure {
    Crowded { most: usize },
    Refused(CallRefusal<ForkError>),
    Stored(StoredFailure),
    Call(CallFailure),
    Store(StoreFault),
    Account(StoredAccountError),
}

impl fmt::Display for ForkFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForkFailure::Crowded { most } => write!(
                formatter,
                "{most} forks are running already, as many as the engine runs at once: retry shortly"
            ),
            ForkFailure::Refused(refusal) => write!(formatter, "{refusal}"),
            ForkFailure::Stored(failure) => write!(formatter, "{failure}"),
            ForkFailure::Call(failure) => write!(formatter, "{failure}"),
            ForkFailure::Store(fault) => write!(formatter, "{fault}"),
            ForkFailure::Account(error) => write!(formatter, "{error}"),
        }
    }
}

// A stored answer that is no fork outcome, final as stored: named by its request and code, never by its values.
#[derive(Debug)]
pub struct StoredFailure {
    request: RequestId,
    code: Option<Box<str>>,
}

impl StoredFailure {
    pub fn new(request: RequestId, code: Option<&str>) -> Self {
        Self {
            request,
            code: code.map(Box::from),
        }
    }
}

impl fmt::Display for StoredFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let request = self.request.as_str();
        match &self.code {
            Some(code) => write!(
                formatter,
                "the fork's request {request} holds a refusal no fork makes, `{code}`: the fork failed for good"
            ),
            None => write!(
                formatter,
                "the fork's request {request} holds an answer with no receipt: the fork failed for good"
            ),
        }
    }
}

impl Error for ForkFailure {}

impl From<ForkError> for ForkFailure {
    fn from(refused: ForkError) -> Self {
        ForkFailure::Refused(CallRefusal::Own(refused))
    }
}

impl From<StoreFault> for ForkFailure {
    fn from(fault: StoreFault) -> Self {
        ForkFailure::Store(fault)
    }
}

impl From<StoredAccountError> for ForkFailure {
    fn from(error: StoredAccountError) -> Self {
        ForkFailure::Account(error)
    }
}

// Why an edit answered no reply: its read or plan refused, the engine refused, the engine was busy, or a failure.
#[derive(Debug)]
pub enum EditFailure {
    NoSuchTree(TreeId),
    NotYours(TreeId),
    SeqConflict {
        expected: TreeSeq,
        current: TreeSeq,
    },
    Plan(PlanError),
    Subtree(SubtreeRefused),
    RequestConflict,
    Refused {
        code: Box<str>,
    },
    RefusedPartly {
        code: Box<str>,
        written: Vec<EditPart>,
        refused: Vec<EditPart>,
    },
    RefusedEarlier {
        code: Box<str>,
    },
    OpenedGone {
        tree: TreeId,
    },
    Busy(Resend),
    Unanswered {
        code: Option<Box<str>>,
    },
    Call(CallFailure),
    Store(StoreFault),
    Account(StoredAccountError),
}

// Why the planting command refused a subtree its plan allowed: the holder's step changed between the read and the call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubtreeRefused {
    StepOpensATree { step: StepId },
    DepthLimit { limit: usize },
    StepGone { step: StepId },
}

impl fmt::Display for SubtreeRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubtreeRefused::StepOpensATree { step } => write!(
                formatter,
                "the step {:?} opens a tree, so it takes no subtree",
                step.as_str()
            ),
            SubtreeRefused::DepthLimit { limit } => {
                write!(
                    formatter,
                    "a subtree under the step would sit deeper than {limit}"
                )
            }
            SubtreeRefused::StepGone { step } => {
                write!(formatter, "the holder holds no step {:?}", step.as_str())
            }
        }
    }
}

impl Error for SubtreeRefused {}

// One part of an edit's call, by what its admit writes: his account, the edited tree's meta, another tree, or his own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditPart {
    Account,
    Edited(BTreeSet<MetaRegister>),
    Reached(TreeId),
    Own,
}

impl EditPart {
    pub fn new(edited: Option<TreeId>, part: &AdmitPart) -> EditPart {
        match part.scope() {
            AdmitScope::Account => EditPart::Account,
            AdmitScope::Overlay(_) => EditPart::Own,
            AdmitScope::Tree(tree) if edited == Some(tree) => EditPart::Edited(part.meta().clone()),
            AdmitScope::Tree(tree) => EditPart::Reached(tree),
        }
    }
}

impl fmt::Display for EditPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditPart::Account => formatter.write_str("the caller's account"),
            EditPart::Edited(_) => formatter.write_str("the edit's tree"),
            EditPart::Reached(tree) => write!(formatter, "the tree {}", tree.text()),
            EditPart::Own => formatter.write_str("the caller's marks or pointers"),
        }
    }
}

// What a busy edit's caller sends next, by what may have been written and whether a request can finish it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resend {
    Same,
    Finish(Vec<EditPart>),
    AfterReading(Vec<EditPart>),
    Uncertain,
    Running,
}

impl Resend {
    // A call that failed once its admits began, by the parts its own plan writes, in the order they land.
    pub fn after_failure(writing: Vec<EditPart>, request: Option<&RequestId>) -> Resend {
        match (writing.len(), request) {
            (0, _) => Resend::Same,
            (1, _) => Resend::Uncertain,
            (_, Some(_)) => Resend::Finish(writing),
            (_, None) => Resend::AfterReading(writing),
        }
    }
}

// Parts named in a sentence in the order they land: `a`, `a and b`, `a, b and c`.
pub struct PartList<'p, T>(pub &'p [T]);

impl<T: fmt::Display> fmt::Display for PartList<'_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, part) in self.0.iter().enumerate() {
            let left = self.0.len() - at;
            let joint = match (at, left) {
                (0, _) => "",
                (_, 1) => " and ",
                (_, _) => ", ",
            };
            write!(formatter, "{joint}{part}")?;
        }
        Ok(())
    }
}

impl fmt::Display for EditFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditFailure::NoSuchTree(tree) => {
                write!(formatter, "no tree {} the caller may read", tree.text())
            }
            EditFailure::SeqConflict { expected, current } => write!(
                formatter,
                "the edit expected seq {} and the tree stands at {}",
                expected.value(),
                current.value()
            ),
            EditFailure::NotYours(tree) => {
                write!(
                    formatter,
                    "the engine refused the caller a write of {}",
                    tree.text()
                )
            }
            EditFailure::Plan(error) => write!(formatter, "{error}"),
            EditFailure::Subtree(refused) => write!(formatter, "{refused}"),
            EditFailure::RequestConflict => {
                write!(
                    formatter,
                    "{}",
                    CallRefusal::<StoredRefusal>::RequestConflict
                )
            }
            EditFailure::Refused { code } => {
                write!(formatter, "the engine refused a write of the edit: {code}")
            }
            EditFailure::RefusedPartly {
                code,
                written,
                refused,
            } => write!(
                formatter,
                "the engine wrote {}, then refused {}: {code}",
                PartList(written),
                PartList(refused)
            ),
            EditFailure::RefusedEarlier { code } => write!(
                formatter,
                "an earlier send of the edit's request was refused ({code}), and may have written the edit's tree"
            ),
            EditFailure::OpenedGone { tree } => write!(
                formatter,
                "the edit wrote its tree, and {} its pointers open was gone before they were written",
                tree.text()
            ),
            EditFailure::Busy(Resend::Same) => {
                formatter.write_str("the engine was busy, and this send wrote nothing")
            }
            EditFailure::Busy(Resend::Finish(writing)) => match writing.split_last() {
                Some((last, before)) => write!(
                    formatter,
                    "the engine was busy and the edit may have written {}, and perhaps {last}; its request finishes it",
                    PartList(before)
                ),
                None => formatter.write_str("the engine was busy, and this send wrote nothing"),
            },
            EditFailure::Busy(Resend::AfterReading(writing)) => match writing.split_last() {
                Some((last, before)) => write!(
                    formatter,
                    "the engine was busy and the edit, sent without a request, may have written {}, and perhaps {last}",
                    PartList(before)
                ),
                None => formatter.write_str("the engine was busy, and this send wrote nothing"),
            },
            EditFailure::Busy(Resend::Uncertain) => formatter.write_str(
                "the engine failed as it wrote the edit, which may have been written whole",
            ),
            EditFailure::Busy(Resend::Running) => formatter.write_str(
                "another send of the edit's request is still running, and may have written",
            ),
            EditFailure::Unanswered { code: Some(code) } => write!(
                formatter,
                "the edit's request holds a refusal no edit makes, `{code}`"
            ),
            EditFailure::Unanswered { code: None } => {
                formatter.write_str("the edit's request holds an answer with no reply")
            }
            EditFailure::Call(failure) => write!(formatter, "{failure}"),
            EditFailure::Store(fault) => write!(formatter, "{fault}"),
            EditFailure::Account(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for EditFailure {}

impl EditFailure {
    // Nothing was written and the same call may go through the next time: an edit reads before it writes.
    pub fn is_transient(&self) -> bool {
        match self {
            EditFailure::Busy(Resend::Same) => true,
            EditFailure::Store(fault) | EditFailure::Account(StoredAccountError::Store(fault)) => {
                matches!(fault, StoreFault::Transient(_))
            }
            EditFailure::Busy(
                Resend::Finish(_) | Resend::AfterReading(_) | Resend::Uncertain | Resend::Running,
            )
            | EditFailure::NoSuchTree(_)
            | EditFailure::NotYours(_)
            | EditFailure::SeqConflict { .. }
            | EditFailure::Plan(_)
            | EditFailure::Subtree(_)
            | EditFailure::RequestConflict
            | EditFailure::Refused { .. }
            | EditFailure::RefusedPartly { .. }
            | EditFailure::RefusedEarlier { .. }
            | EditFailure::OpenedGone { .. }
            | EditFailure::Unanswered { .. }
            | EditFailure::Call(_)
            | EditFailure::Account(_) => false,
        }
    }

    // A call that failed before any answer, its last attempt's decline among them: `writing` is what its plan writes.
    pub fn failed_call(
        failure: CallFailure,
        writing: Vec<EditPart>,
        request: Option<&RequestId>,
    ) -> EditFailure {
        match failure {
            CallFailure::Declined | CallFailure::Unserved(_) | CallFailure::Exchanges { .. } => {
                EditFailure::Busy(Resend::Same)
            }
            CallFailure::Caller(_) => EditFailure::Call(failure),
            CallFailure::Call(_) => EditFailure::Busy(Resend::after_failure(writing, request)),
        }
    }

    // The engine's refusal of an edit of `tree`, if any; only one before any admit landed says nothing was written.
    pub fn engine(tree: Option<TreeId>, refusal: CallRefusal<PlannedRefusal>) -> EditFailure {
        match refusal {
            CallRefusal::RequestConflict => EditFailure::RequestConflict,
            CallRefusal::RequestRunning => EditFailure::Busy(Resend::Running),
            CallRefusal::TooLarge => EditFailure::Refused {
                code: RefusalCode::TooLarge.name().into(),
            },
            CallRefusal::Own(refused) => {
                let stored = refused.stored();

                let gone = stored.tree(CallPlan::GONE).filter(|_| stored.is(&RefusalCode::Stale));
                if let Some(tree) = gone {
                    return EditFailure::OpenedGone { tree };
                }

                match refused.landed() {
                    LandedAdmits::Counted { written, .. } if written.is_empty() => {}
                    LandedAdmits::Counted { written, unwritten } => {
                        let part = |part: &AdmitPart| EditPart::new(tree, part);
                        return EditFailure::RefusedPartly {
                            code: stored.code().into(),
                            written: written.iter().map(part).collect(),
                            refused: unwritten.iter().map(part).collect(),
                        };
                    }
                    LandedAdmits::Replayed => {
                        return EditFailure::RefusedEarlier {
                            code: stored.code().into(),
                        };
                    }
                }

                let gone = stored.is(&RefusalCode::NotFound) || stored.is(&RefusalCode::ScopeDead);
                if let (true, Some(tree)) = (gone, tree) {
                    return EditFailure::NoSuchTree(tree);
                }
                if let (true, Some(tree)) = (stored.is(&RefusalCode::Forbidden), tree) {
                    return EditFailure::NotYours(tree);
                }
                EditFailure::Refused {
                    code: stored.code().into(),
                }
            }
        }
    }
}

impl From<StoreFault> for EditFailure {
    fn from(fault: StoreFault) -> Self {
        EditFailure::Store(fault)
    }
}

impl From<StoredAccountError> for EditFailure {
    fn from(error: StoredAccountError) -> Self {
        EditFailure::Account(error)
    }
}

impl From<PlanError> for EditFailure {
    fn from(error: PlanError) -> Self {
        EditFailure::Plan(error)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::json::{Json, Object};

    use super::*;

    #[test]
    fn an_engine_refusal_says_nothing_was_written_only_where_this_send_counted_no_admit_landed() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let holder = TreeId::new("t_0000000000000002").unwrap();
        let too_large = StoredRefusal::new("too-large", None);
        let gone = Json::Object(Object::new(
            [(
                Box::from(CallPlan::GONE),
                Json::String("t_0000000000000002".into()),
            )]
            .into(),
        ));
        let stale = StoredRefusal::new("stale", Some(&gone));
        let parts = |scopes: &[AdmitScope]| {
            let parts = scopes.iter().map(|&scope| AdmitPart::new(scope, BTreeSet::new()));
            parts.collect()
        };
        let counted = |written: &[AdmitScope], unwritten: &[AdmitScope]| LandedAdmits::Counted {
            written: parts(written),
            unwritten: parts(unwritten),
        };

        let refusals = [
            CallRefusal::Own(PlannedRefusal::new(too_large.clone(), counted(&[], &[]))),
            CallRefusal::Own(PlannedRefusal::new(
                too_large.clone(),
                counted(&[AdmitScope::Tree(tree)], &[AdmitScope::Overlay(tree)]),
            )),
            CallRefusal::Own(PlannedRefusal::new(
                StoredRefusal::new("stale", None),
                counted(
                    &[AdmitScope::Account],
                    &[AdmitScope::Tree(holder), AdmitScope::Tree(tree)],
                ),
            )),
            CallRefusal::Own(PlannedRefusal::new(too_large, LandedAdmits::Replayed)),
            CallRefusal::Own(PlannedRefusal::new(
                stale.clone(),
                counted(&[AdmitScope::Tree(tree)], &[AdmitScope::Overlay(tree)]),
            )),
            CallRefusal::Own(PlannedRefusal::new(stale, LandedAdmits::Replayed)),
            CallRefusal::RequestRunning,
        ];
        let failures: Vec<String> = refusals
            .into_iter()
            .map(|refusal| EditFailure::engine(Some(tree), refusal).to_string())
            .collect();

        assert_eq!(
            failures,
            [
                "the engine refused a write of the edit: too-large",
                "the engine wrote the edit's tree, then refused the caller's marks or pointers: too-large",
                "the engine wrote the caller's account, then refused the tree t_0000000000000002 and the edit's \
                 tree: stale",
                "an earlier send of the edit's request was refused (too-large), and may have written the edit's tree",
                "the edit wrote its tree, and t_0000000000000002 its pointers open was gone before they were written",
                "the edit wrote its tree, and t_0000000000000002 its pointers open was gone before they were written",
                "another send of the edit's request is still running, and may have written",
            ]
        );
    }
}

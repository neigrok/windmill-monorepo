use std::borrow::Cow;

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::BodyError;
use crate::model::notice::Notice;
use crate::model::unread::Unread;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Table};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// Every notice a replica keeps, as an account change counts and moves them: in the order they were written, and last those whose bytes do not decode, which hide themselves alone and are a person's work all the same.
#[derive(Debug, PartialEq)]
pub struct KeptNotices {
    told: Vec<Notice>,
    unread: Vec<Unread>,
}

impl KeptNotices {
    // What a slice holds of a replica's; none where it lacks them. A notice is asked by its key and not by its position, since one that does not decode may have none.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<Option<Self>, BodyError> {
        let kept = Selection::new(KeySet::replica(Table::Notice, handle));
        let Some(kept) = reader.select(&kept) else {
            return Ok(None);
        };

        let mut told = Vec::new();
        let mut unread = Vec::new();
        for body in kept {
            match Notice::read(body, &[], registry) {
                Ok(notice) => told.push(notice),
                Err(error) => unread.push(Unread::kept(body, error)?),
            }
        }
        told.sort_by_key(Notice::position);

        Ok(Some(Self { told, unread }))
    }

    // The ids of those nobody dismissed. One that does not decode may still say that it was, by a newer build that read it.
    pub fn undismissed(&self) -> Vec<Cow<'_, str>> {
        let says_dismissed = |notice: &Unread| {
            let body = notice.text().and_then(|text| Json::parse(text.as_str().as_bytes()).ok());
            let told = body.as_ref().and_then(|body| body.get("notice"));
            told.and_then(|told| told.get("dismissed")) == Some(&Json::Bool(true))
        };

        let told = self.told.iter().filter(|notice| !notice.is_dismissed()).map(Notice::id);
        let unread = self.unread.iter().filter(|notice| !says_dismissed(notice));
        let unread = unread.filter_map(Unread::named);
        told.map(Cow::Borrowed).chain(unread).collect()
    }

    // Each among another replica's, in the order they were written, from a position that follows that replica's last. Bytes that do not decode are moved as they are.
    pub fn moved_to(self, handle: &Handle, position: u64) -> Self {
        let told = (position..).zip(self.told);
        let told = told.map(|(position, notice)| notice.moved_to(handle.clone(), position));
        let unread = self.unread.into_iter().map(|notice| notice.moved_to(handle));

        Self {
            told: told.collect(),
            unread: unread.collect(),
        }
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        for notice in &self.told {
            batch.put(notice);
        }
        for notice in &self.unread {
            batch.put(notice);
        }
    }
}

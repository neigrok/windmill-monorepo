use std::collections::{BTreeMap, VecDeque};

use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;
use sync_core::json::{Json, Object};

use crate::errors::{Refusal, Stopped};
use crate::hooks::answered_push::{
    HeardResult, HeardResults, LandedRows, RenamedRecord, ResultEdits,
};
use crate::hooks::questions::{AskedHooks, Hook, HookAnswer, Question, RowValues};
use crate::model::device_row::DeviceRow;
use crate::model::references::Mapping;
use crate::outcome::StoreChange;
use crate::store::batch::Batch;
use crate::store::key::Handle;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The device rows of the replica that sends, as its products change them while an answer is taken in. A product is asked, and what it answers is held to what it was asked of before any of it counts: one that is not ends the turn with nothing written.
#[derive(Debug)]
pub struct ProductRows<'h> {
    hooks: AskedHooks<'h>,
    handle: Handle,
    // How many questions the call asked so far, each of which its answers hold one for in this order.
    asked: usize,
    // What each product does with the results that come next, which one question asked of several.
    next_edits: VecDeque<BTreeMap<ProductName, ResultEdits>>,
    // Every row written or dropped, by its product and its key.
    changed: BTreeMap<(ProductName, Box<str>), Option<DeviceRow>>,
}

impl<'h> ProductRows<'h> {
    pub fn new(hooks: AskedHooks<'h>, handle: Handle) -> Self {
        Self {
            hooks,
            handle,
            asked: 0,
            next_edits: VecDeque::new(),
            changed: BTreeMap::new(),
        }
    }

    // Whether any product wants to hear of a result.
    pub fn hears_results(&self) -> bool {
        !self.hooks.hooks().products(Hook::PushResults).is_empty()
    }

    // Whether the results asked about last are all applied, so that the next is to be asked about.
    pub fn is_heard_out(&self) -> bool {
        self.next_edits.is_empty()
    }

    // The products hear the results that come next, all in one question.
    pub(crate) fn ask_results(
        &mut self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        results: &[HeardResult],
        notices: &BTreeMap<Box<str>, Json>,
    ) -> Result<(), Stopped> {
        let products = self.hooks.hooks().products(Hook::PushResults);
        let mut heard = BTreeMap::new();
        for &product in &products {
            let rows = self.rows(Hook::PushResults, product, reader, registry)?;
            let heard_by = HeardResults::new(results.to_vec(), rows, notices.clone());
            heard.insert(product.clone(), heard_by);
        }

        let HookAnswer::PushResults(edited) = self.answer(Question::PushResults(heard))? else {
            return Err(Self::misanswered(Hook::PushResults));
        };
        let whole =
            edited.keys().eq(products) && edited.values().all(|edits| edits.len() == results.len());
        let mut dismissed = edited.values().flatten().flat_map(ResultEdits::dismissed);
        if !whole || !dismissed.all(|notice| notices.contains_key(notice)) {
            return Err(Self::misanswered(Hook::PushResults));
        }

        for place in 0..results.len() {
            let edits =
                edited.iter().map(|(product, edits)| (product.clone(), edits[place].clone()));
            self.next_edits.push_back(edits.collect());
        }
        Ok(())
    }

    // What the products do with the next result is done to their rows. It answers the notices they dismiss.
    pub(crate) fn apply_next(&mut self, registry: &Registry) -> Result<Vec<Box<str>>, Stopped> {
        let mut dismissed = Vec::new();
        for (product, edits) in self.next_edits.pop_front().unwrap_or_default() {
            for (row_key, value) in edits.rows() {
                self.put(
                    Hook::PushResults,
                    registry,
                    &product,
                    row_key,
                    value.clone(),
                )?;
            }
            dismissed.extend(edits.dismissed().iter().cloned());
        }
        Ok(dismissed)
    }

    // A record took another name: a product's rows that name it, or stand under a key of it, follow. They move in the order of their old keys, and one that comes to a key another holds is that product's to merge; where it merges none, the row there stays and the other goes.
    pub(crate) fn rename(
        &mut self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        product: &ProductName,
        mapping: &Mapping,
    ) -> Result<(), Stopped> {
        let rows = self.rows(Hook::RenamedRows, product, reader, registry)?;
        if rows.rows().is_empty() {
            return Ok(());
        }

        let asked = RenamedRecord::new(mapping.from().clone(), mapping.name(), rows.clone());
        let asked = Question::RenamedRows(BTreeMap::from([(product.clone(), asked)]));
        let HookAnswer::RenamedRows(kept) = self.answer(asked)? else {
            return Err(Self::misanswered(Hook::RenamedRows));
        };
        let kept = kept.get(product).filter(|kept| kept.keys().eq(rows.rows().keys()));
        let kept = kept.ok_or(Self::misanswered(Hook::RenamedRows))?;

        let mut standing: BTreeMap<&str, Json> = BTreeMap::new();
        let mut moving = Vec::new();
        for (row_key, row) in kept {
            if row.row_key() == Some(row_key) {
                standing.insert(row_key, row.value().clone());
            } else {
                self.put(Hook::RenamedRows, registry, product, row_key, None)?;
                moving.push((row_key, row));
            }
        }
        moving.sort_by(|(a, _), (b, _)| Object::compare_keys(a, b));

        let mut landed: BTreeMap<Box<str>, LandedRows> = BTreeMap::new();
        for (_, row) in moving {
            let Some(row_key) = row.row_key() else {
                continue;
            };
            match standing.get(row_key) {
                None => {
                    standing.insert(row_key, row.value().clone());
                }
                Some(there) => {
                    let rows = landed.remove(row_key);
                    let rows = rows.unwrap_or_else(|| LandedRows::new(there.clone()));
                    landed.insert(row_key.into(), rows.with_moved(row.value().clone()));
                }
            }
        }
        for (row_key, value) in standing {
            let stayed = kept.get(row_key).is_some_and(|row| row.row_key() == Some(row_key));
            if !stayed || rows.rows().get(row_key) != Some(&value) {
                self.put(Hook::RenamedRows, registry, product, row_key, Some(value))?;
            }
        }

        self.merge(registry, product, landed)
    }

    // The rows that came under one key, each key's as its product makes them one. A kind its hook does not read keeps the row that stood there.
    fn merge(
        &mut self,
        registry: &Registry,
        product: &ProductName,
        mut landed: BTreeMap<Box<str>, LandedRows>,
    ) -> Result<(), Stopped> {
        landed.retain(|row_key, rows| {
            let row = self.row(registry, product, row_key, rows.kept().clone());
            self.hooks.hooks().reads(Hook::LandedRows, &row)
        });
        if landed.is_empty() {
            return Ok(());
        }

        let asked = Question::LandedRows(BTreeMap::from([(product.clone(), landed.clone())]));
        let HookAnswer::LandedRows(merged) = self.answer(asked)? else {
            return Err(Self::misanswered(Hook::LandedRows));
        };
        let merged = merged.get(product).filter(|merged| merged.rows().keys().eq(landed.keys()));
        let merged = merged.ok_or(Self::misanswered(Hook::LandedRows))?;
        for (row_key, value) in merged.rows() {
            self.put(
                Hook::LandedRows,
                registry,
                product,
                row_key,
                Some(value.clone()),
            )?;
        }
        Ok(())
    }

    // A product's rows of the kinds a hook reads, as they are by now.
    fn rows(
        &self,
        hook: Hook,
        product: &ProductName,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
    ) -> Result<RowValues, Stopped> {
        let stored =
            self.hooks.hooks().product_rows(hook, product, reader, registry, &self.handle)?;
        let mut rows = stored.ok_or(Stopped::Lacking)?.rows().clone();
        for ((changed, row_key), row) in &self.changed {
            if changed != product {
                continue;
            }
            match row {
                Some(row) if self.hooks.hooks().reads(hook, row) => {
                    rows.insert(row_key.clone(), row.value().clone());
                }
                Some(_) => {}
                None => {
                    rows.remove(row_key);
                }
            }
        }
        Ok(RowValues::new(rows))
    }

    // The answer the call carries to the question it asks next, or the question where it carries none yet.
    fn answer(&mut self, question: Question) -> Result<HookAnswer, Stopped> {
        let answer = self.hooks.answer_at(self.asked).cloned();
        self.asked += 1;
        answer.ok_or(Stopped::Asking(question))
    }

    // A row under a key its product declares none for, or of a kind the hook that writes it does not read, is an answer nobody can apply.
    fn put(
        &mut self,
        hook: Hook,
        registry: &Registry,
        product: &ProductName,
        row_key: &str,
        value: Option<Json>,
    ) -> Result<(), Stopped> {
        let row = value.map(|value| self.row(registry, product, row_key, value));
        if row.as_ref().is_some_and(|row| !self.hooks.hooks().reads(hook, row)) {
            return Err(Self::misanswered(hook));
        }
        self.changed.insert((product.clone(), row_key.into()), row);
        Ok(())
    }

    fn row(
        &self,
        registry: &Registry,
        product: &ProductName,
        row_key: &str,
        value: Json,
    ) -> DeviceRow {
        DeviceRow::new(
            self.handle.clone(),
            registry,
            product.as_str(),
            row_key,
            value,
        )
    }

    fn misanswered(hook: Hook) -> Stopped {
        Stopped::Refused(Refusal::Misanswered(hook))
    }

    pub fn change(&self, mut change: StoreChange) -> StoreChange {
        for (product, row_key) in self.changed.keys() {
            change = change.with_row(product.as_str(), row_key);
        }
        change
    }

    pub(crate) fn offload(&self, batch: &mut Batch) {
        for ((product, row_key), row) in &self.changed {
            match row {
                Some(row) => batch.put(row),
                None => {
                    let key = DeviceRow::key(&self.handle, product.as_str(), row_key);
                    batch.delete(KeySet::keys([key].into()));
                }
            }
        }
    }
}

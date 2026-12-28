use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};

use crate::errors::{BodyError, FrameFault, Refusal, Stopped};
use crate::model::device_row::DeviceRow;
use crate::store::key::Handle;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// What a decision asks a product of its device rows, whose values this library does not read. A hook is a question: a decision asks it as it asks for rows, and its host calls the product and comes again with the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hook {
    // Which of a replica's rows hold work the server never had, which an account change counts beside the entries.
    PendingRows,
    // What the rows of the work made signed out and those the account left here become, once they meet in one replica.
    AdoptedRows,
    // Which of a replica's rows end with a sign-out that keeps the rest.
    EndingRows,
}

impl Hook {
    pub const ALL: [Self; 3] = [Self::PendingRows, Self::AdoptedRows, Self::EndingRows];

    pub fn name(self) -> &'static str {
        match self {
            Self::PendingRows => "pendingRows",
            Self::AdoptedRows => "adoptedRows",
            Self::EndingRows => "endingRows",
        }
    }
}

// Device rows of one product, each value under the key the product chose.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowValues(BTreeMap<Box<str>, Json>);

impl RowValues {
    pub fn new(rows: BTreeMap<Box<str>, Json>) -> Self {
        Self(rows)
    }

    pub fn decode(rows: &Json) -> Option<Self> {
        let rows = rows.as_object()?.members().iter().cloned();
        Some(Self(rows.collect()))
    }

    pub fn rows(&self) -> &BTreeMap<Box<str>, Json> {
        &self.0
    }

    pub fn to_json(&self) -> Json {
        Json::Object(Object::new(self.0.clone()))
    }
}

// The rows of one product in two replicas that become one: those of the work made signed out, and those the account's own replica holds.
#[derive(Clone, Debug, PartialEq)]
pub struct MetRows {
    incoming: RowValues,
    kept: RowValues,
}

impl MetRows {
    pub fn new(incoming: RowValues, kept: RowValues) -> Self {
        Self { incoming, kept }
    }

    pub fn incoming(&self) -> &RowValues {
        &self.incoming
    }

    pub fn kept(&self) -> &RowValues {
        &self.kept
    }

    pub fn to_json(&self) -> Json {
        let met = ObjectBuilder::new().json("incoming", self.incoming.to_json());
        met.json("kept", self.kept.to_json()).object()
    }
}

// The hooks a host registers for its products, each with the kinds of device row it reads. A hook is asked about rows of those kinds and of no other, so a kind that holds a photo is loaded for a hook that names it alone; and a product that registers none is asked nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hooks(BTreeMap<Hook, BTreeMap<ProductName, BTreeSet<Box<str>>>>);

impl Hooks {
    // With one hook of a product's, which reads these kinds.
    pub fn with_hook(mut self, hook: Hook, product: ProductName, kinds: &[&str]) -> Self {
        let kinds = kinds.iter().map(|kind| Box::from(*kind)).collect();
        self.0.entry(hook).or_default().insert(product, kinds);
        self
    }

    // The form a host in another language registers them in: by the hook, the product and the names of the kinds.
    pub fn decode(hooks: &Json) -> Option<Self> {
        let mut read = Self::default();
        for (hook, products) in hooks.as_object()?.members() {
            let hook = Hook::ALL.into_iter().find(|known| known.name() == &**hook)?;
            for (product, kinds) in products.as_object()?.members() {
                let kinds = kinds.as_array()?.iter().map(Json::as_str);
                let kinds = kinds.collect::<Option<Vec<&str>>>()?;
                read = read.with_hook(hook, ProductName::new(product).ok()?, &kinds);
            }
        }
        Some(read)
    }

    // Held to the registry they are to be asked under: each reads kinds of row its product declares.
    pub(crate) fn check(&self, registry: &Registry) -> Result<(), FrameFault> {
        let undeclared = self.0.values().flatten().any(|(product, kinds)| {
            let declared = registry.product_id(product.as_str()).map(|id| registry.product(id));
            declared.is_none_or(|declared| {
                kinds.iter().any(|kind| declared.device_kind(kind).is_none())
            })
        });
        match undeclared {
            true => Err(FrameFault::shape(
                "hooks",
                "hooks that read kinds of row their products declare",
            )),
            false => Ok(()),
        }
    }

    // Whether a product's hook reads the kind a row is of.
    pub(crate) fn reads(&self, hook: Hook, row: &DeviceRow) -> bool {
        let mut registered = self.0.get(&hook).into_iter().flatten();
        row.kind().is_some_and(|kind| {
            registered
                .any(|(product, kinds)| product.as_str() == row.product() && kinds.contains(kind))
        })
    }

    // The rows of a replica a hook is asked about, by each product that registered it and has some; none where the slice lacks them. A walk names candidates: a row the registry declares under another kind by now is not one of them.
    pub(crate) fn rows(
        &self,
        hook: Hook,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<Option<BTreeMap<ProductName, RowValues>>, BodyError> {
        let registered = self.0.get(&hook).into_iter().flatten();
        let registered: Vec<(&ProductName, &Box<str>)> = registered
            .flat_map(|(product, kinds)| kinds.iter().map(move |kind| (product, kind)))
            .collect();
        let of_kinds: Vec<Selection> = registered
            .iter()
            .map(|(product, kind)| KeySet::device_rows(handle, product.as_str(), kind))
            .map(Selection::new)
            .collect();
        let Some(met) = reader.select_all(&of_kinds) else {
            return Ok(None);
        };

        let mut rows: BTreeMap<ProductName, RowValues> = BTreeMap::new();
        for ((product, kind), bodies) in registered.into_iter().zip(met) {
            for body in bodies {
                // A row whose bytes are no value has nothing to hand its product.
                let Some(row) = DeviceRow::legible(body, registry)? else {
                    continue;
                };
                if row.kind() == Some(kind) {
                    let asked = rows.entry(product.clone()).or_default();
                    asked.0.insert(row.row_key().into(), row.value().clone());
                }
            }
        }
        Ok(Some(rows))
    }
}

// One question of a decision, with all its products' rows, so that one round answers them.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    PendingRows(BTreeMap<ProductName, RowValues>),
    AdoptedRows(BTreeMap<ProductName, MetRows>),
    EndingRows(BTreeMap<ProductName, RowValues>),
}

impl Question {
    pub fn hook(&self) -> Hook {
        match self {
            Self::PendingRows(_) => Hook::PendingRows,
            Self::AdoptedRows(_) => Hook::AdoptedRows,
            Self::EndingRows(_) => Hook::EndingRows,
        }
    }

    // A host in the products' own language answers by calling them.
    pub fn answered_by(&self, products: &dyn ProductHooks) -> HookAnswer {
        match self {
            Self::PendingRows(asked) => {
                let pending = asked
                    .iter()
                    .map(|(product, rows)| (product.clone(), products.pending_rows(product, rows)));
                HookAnswer::PendingRows(pending.collect())
            }
            Self::AdoptedRows(asked) => {
                let adopted = asked
                    .iter()
                    .map(|(product, met)| (product.clone(), products.adopted_rows(product, met)));
                HookAnswer::AdoptedRows(adopted.collect())
            }
            Self::EndingRows(asked) => {
                let ending = asked
                    .iter()
                    .map(|(product, rows)| (product.clone(), products.ending_rows(product, rows)));
                HookAnswer::EndingRows(ending.collect())
            }
        }
    }

    // What it asks about, by product, as it crosses to a host in another language.
    pub fn canonical(&self) -> Canonical {
        let asked = match self {
            Self::PendingRows(asked) | Self::EndingRows(asked) => asked
                .iter()
                .map(|(product, rows)| (product.as_str().into(), rows.to_json()))
                .collect(),
            Self::AdoptedRows(asked) => asked
                .iter()
                .map(|(product, met)| (product.as_str().into(), met.to_json()))
                .collect(),
        };
        Canonical::new(&Json::Object(Object::new(asked)))
    }
}

// What the products answered one question, each of those it asked.
#[derive(Clone, Debug, PartialEq)]
pub enum HookAnswer {
    // The keys of the rows that hold work.
    PendingRows(BTreeMap<ProductName, BTreeSet<Box<str>>>),
    // The rows as they are to stand in the one replica, of the kinds the hook reads and whole: one it leaves out is dropped.
    AdoptedRows(BTreeMap<ProductName, RowValues>),
    // The keys of the rows that end.
    EndingRows(BTreeMap<ProductName, BTreeSet<Box<str>>>),
}

// The products of a host written in Rust, which it calls between two evaluations of a decision, inside its transaction. A hook that panics ends the transaction with nothing written.
pub trait ProductHooks: Send + Sync {
    // The hooks its products have, and what each reads: a hook that is not among them is never called.
    fn hooks(&self) -> Hooks;

    fn pending_rows(&self, product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>>;

    fn adopted_rows(&self, product: &ProductName, met: &MetRows) -> RowValues;

    fn ending_rows(&self, product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>>;
}

// The products of a host that has no hook.
pub struct NoHooks;

impl ProductHooks for NoHooks {
    fn hooks(&self) -> Hooks {
        Hooks::default()
    }

    fn pending_rows(&self, _product: &ProductName, _rows: &RowValues) -> BTreeSet<Box<str>> {
        unreachable!("no hook is registered, so none is asked")
    }

    fn adopted_rows(&self, _product: &ProductName, _met: &MetRows) -> RowValues {
        unreachable!("no hook is registered, so none is asked")
    }

    fn ending_rows(&self, _product: &ProductName, _rows: &RowValues) -> BTreeSet<Box<str>> {
        unreachable!("no hook is registered, so none is asked")
    }
}

// The answers a call carries so far. A decision takes each where it would ask, and is evaluated again over the same rows, so an answer is of the rows its question carried.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HookAnswers(Vec<HookAnswer>);

impl HookAnswers {
    pub fn with(mut self, answer: HookAnswer) -> Self {
        self.0.push(answer);
        self
    }

    // The form a host in another language answers in: by the hook and the product, the keys of rows, or the rows adopted.
    pub fn decode(answers: &Json) -> Option<Self> {
        let mut read = Self::default();
        for (hook, products) in answers.as_object()?.members() {
            let hook = Hook::ALL.into_iter().find(|known| known.name() == &**hook)?;
            let products = products.as_object()?.members().iter();
            let named =
                products.map(|(product, told)| Some((ProductName::new(product).ok()?, told)));
            let named = named.collect::<Option<BTreeMap<ProductName, &Json>>>()?.into_iter();

            let keys = |told: &Json| {
                let keys = told.as_array()?.iter().map(|key| key.as_str().map(Box::from));
                keys.collect::<Option<BTreeSet<Box<str>>>>()
            };
            let answer = match hook {
                Hook::PendingRows => HookAnswer::PendingRows(
                    named
                        .map(|(product, told)| Some((product, keys(told)?)))
                        .collect::<Option<_>>()?,
                ),
                Hook::AdoptedRows => {
                    let adopted =
                        named.map(|(product, told)| Some((product, RowValues::decode(told)?)));
                    HookAnswer::AdoptedRows(adopted.collect::<Option<_>>()?)
                }
                Hook::EndingRows => HookAnswer::EndingRows(
                    named
                        .map(|(product, told)| Some((product, keys(told)?)))
                        .collect::<Option<_>>()?,
                ),
            };
            read = read.with(answer);
        }
        Some(read)
    }
}

// The hooks of a host's products beside what they answered the call that asks. A decision takes each answer here, and stops to ask for one that did not come yet.
#[derive(Clone, Copy, Debug)]
pub struct AskedHooks<'h> {
    hooks: &'h Hooks,
    answers: &'h HookAnswers,
}

impl<'h> AskedHooks<'h> {
    pub fn new(hooks: &'h Hooks, answers: &'h HookAnswers) -> Self {
        Self { hooks, answers }
    }

    pub fn hooks(&self) -> &'h Hooks {
        self.hooks
    }

    // The rows of a replica that hold work, as their products say, by each product that has some.
    pub(crate) fn pending_rows(
        &self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<BTreeMap<ProductName, RowValues>, Stopped> {
        let asked = self.hooks.rows(Hook::PendingRows, reader, registry, handle)?;
        let asked = asked.ok_or(Stopped::Lacking)?;
        if asked.is_empty() {
            return Ok(asked);
        }

        let answered = self.answers.0.iter().find_map(|answer| match answer {
            HookAnswer::PendingRows(pending) => Some(pending),
            HookAnswer::AdoptedRows(_) | HookAnswer::EndingRows(_) => None,
        });
        match answered {
            Some(pending) => Self::named(Hook::PendingRows, asked, pending),
            None => Err(Stopped::Asking(Question::PendingRows(asked))),
        }
    }

    // The rows of a replica that end with its account's sign-out, the same way.
    pub(crate) fn ending_rows(
        &self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
    ) -> Result<BTreeMap<ProductName, RowValues>, Stopped> {
        let asked = self.hooks.rows(Hook::EndingRows, reader, registry, handle)?;
        let asked = asked.ok_or(Stopped::Lacking)?;
        if asked.is_empty() {
            return Ok(asked);
        }

        let answered = self.answers.0.iter().find_map(|answer| match answer {
            HookAnswer::EndingRows(ending) => Some(ending),
            HookAnswer::PendingRows(_) | HookAnswer::AdoptedRows(_) => None,
        });
        match answered {
            Some(ending) => Self::named(Hook::EndingRows, asked, ending),
            None => Err(Stopped::Asking(Question::EndingRows(asked))),
        }
    }

    // What rows that meet become in the one replica, by product: rows of the kinds the hook reads, whatever their keys.
    pub(crate) fn adopted_rows(
        &self,
        registry: &Registry,
        to: &Handle,
        met: &BTreeMap<ProductName, MetRows>,
    ) -> Result<Vec<DeviceRow>, Stopped> {
        if met.is_empty() {
            return Ok(Vec::new());
        }

        let answered = self.answers.0.iter().find_map(|answer| match answer {
            HookAnswer::AdoptedRows(adopted) => Some(adopted),
            HookAnswer::PendingRows(_) | HookAnswer::EndingRows(_) => None,
        });
        let adopted =
            answered.ok_or_else(|| Stopped::Asking(Question::AdoptedRows(met.clone())))?;

        let rows = adopted.iter().flat_map(|(product, rows)| {
            rows.0.iter().map(|(row_key, value)| {
                DeviceRow::new(
                    to.clone(),
                    registry,
                    product.as_str(),
                    row_key,
                    value.clone(),
                )
            })
        });
        let rows: Vec<DeviceRow> = rows.collect();
        let of_its_kinds = rows.iter().all(|row| self.hooks.reads(Hook::AdoptedRows, row));
        if !adopted.keys().eq(met.keys()) || !of_its_kinds {
            return Err(Stopped::Refused(Refusal::Misanswered(Hook::AdoptedRows)));
        }
        Ok(rows)
    }

    // The rows an answer names of those asked about. It speaks of each product it was asked of, and of no other row.
    fn named(
        hook: Hook,
        mut asked: BTreeMap<ProductName, RowValues>,
        answered: &BTreeMap<ProductName, BTreeSet<Box<str>>>,
    ) -> Result<BTreeMap<ProductName, RowValues>, Stopped> {
        let of_the_asked = asked
            .values()
            .zip(answered.values())
            .all(|(rows, named)| named.iter().all(|row_key| rows.0.contains_key(row_key)));
        if !asked.keys().eq(answered.keys()) || !of_the_asked {
            return Err(Stopped::Refused(Refusal::Misanswered(hook)));
        }

        for (rows, named) in asked.values_mut().zip(answered.values()) {
            rows.0.retain(|row_key, _| named.contains(row_key));
        }
        asked.retain(|_, rows| !rows.0.is_empty());
        Ok(asked)
    }
}

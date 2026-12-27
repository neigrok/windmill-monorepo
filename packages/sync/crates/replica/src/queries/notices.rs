use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;

use crate::errors::{BodyError, FrameFault, Stopped};
use crate::model::notice::Notice;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// The refusals a product tells a person of: the notices of the active replica whose scope is one of the product's, whole and in the order they were written, but a dismissed one. Beside them, how many notices that replica holds that do not decode. Every body the replica keeps as a notice is read for it, and no scope's rows, so a notice outlives its scope.
#[derive(Debug)]
pub struct NoticesQuery {
    product: ProductName,
}

impl NoticesQuery {
    pub const NAME: &'static str = "notices";

    const NO_PRODUCT: FrameFault =
        FrameFault::shape("args.product", "a product its registry declares");

    // The notices of a product by its name, which is held to the registry where the query is made: a product it does not declare is shown none, and asks for none.
    pub fn new(registry: &Registry, product: &str) -> Result<Self, FrameFault> {
        let declared = registry.product_id(product).ok_or(Self::NO_PRODUCT)?;
        let product = registry.product(declared).name().clone();

        Ok(Self { product })
    }

    // The arguments of the corpus's step: the product.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["product"]));
        let members = members.ok_or(FrameFault::shape("args", "a product and nothing else"))?;
        let product = members.get("product").and_then(Json::as_str).ok_or(Self::NO_PRODUCT)?;

        Self::new(registry, product)
    }
}

impl TypedQuery for NoticesQuery {
    type Answer = Notices;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Notices)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no notice.
        let Some(active) = replicas.active() else {
            let none = Notices::new(Vec::new(), registry, &self.product);
            return Ok(none);
        };

        // Every body the replica keeps as a notice, by its key and not by its position: one that does not decode may have none.
        let kept = Selection::new(KeySet::replica(Table::Notice, active.handle()));
        let Some(kept) = reader.select(&kept) else {
            return Err(Stopped::Lacking);
        };

        // A key its table does not write is no notice to pass over: the reading ends at it.
        let decoded = kept.iter().map(|body| Notice::decoded(body, registry));
        let decoded = decoded.collect::<Result<Vec<Option<Notice>>, BodyError>>()?;

        let notices = Notices::new(decoded, registry, &self.product);
        Ok(notices)
    }
}

// What `notices` answers: the notices of the active replica a product is shown, in the order they were written, and how many notices that replica holds that do not decode.
#[derive(Clone, Debug, PartialEq)]
pub struct Notices {
    shown: Vec<Notice>,
    unread: u64,
}

impl Notices {
    // What a product is told of every body its replica keeps as a notice, each as it decodes. One that does not is passed over and counted, whatever product it was of; the rest are shown where they are the product's and not dismissed.
    pub(crate) fn new(
        kept: Vec<Option<Notice>>,
        registry: &Registry,
        product: &ProductName,
    ) -> Self {
        let unread = kept.iter().filter(|notice| notice.is_none()).count() as u64;

        let decoded = kept.into_iter().flatten();
        let mut shown: Vec<Notice> =
            decoded.filter(|notice| notice.is_shown_to(registry, product)).collect();
        shown.sort_by_key(Notice::position);

        Self { shown, unread }
    }

    pub fn shown(&self) -> &[Notice] {
        &self.shown
    }

    pub fn unread(&self) -> u64 {
        self.unread
    }

    // The corpus's form of the step's answer: each notice whole, in the law's form, and the count.
    pub fn canonical(&self) -> Canonical {
        let mut answer = ObjectWriter::new();
        let mut notices = answer.array("notices");
        self.shown.iter().for_each(|notice| notices.canonical(&notice.canonical()));
        drop(notices);
        answer.count("unread", self.unread);

        answer.finish()
    }
}
